//! F2.2b storage slice: actual EntityStore ownership, without an independent
//! native frame runner yet. These stores own cold actor records and hot rows;
//! other world authorities, derived indexes and phase readers still need
//! integration. Do not install this as a running Simulation's substrate.

use std::collections::BTreeMap;
use crate::sim::entity_store::EntityStore;
use super::spatial_contract::{ContractError, OwnerDirectory, RegionId};

#[derive(Debug)]
pub struct RegionEntityOwners {
    directory: OwnerDirectory,
    stores: BTreeMap<RegionId, EntityStore>,
}

impl RegionEntityOwners {
    /// Consume the source store. Validate the entire directory before moving
    /// anything. On refusal the caller receives the untouched original store.
    /// Requires a quiescent frame boundary supplied by the future coordinator.
    pub fn split(
        source: EntityStore, directory: OwnerDirectory,
    ) -> Result<Self, (EntityStore, ContractError)> {
        if !source.spatial_rows_extractable() {
            return Err((source, ContractError::UnsupportedNativeState));
        }
        if directory.actors().count() != source.len()
            || source.iter_with_hot().any(|(id, entity, hot)| {
                directory.owner(id).is_none() || entity.stable_id() != id
                    || !hot.is_alive() || !hot.status().is_active()
                    || hot.status().in_limbo() || !hot.status().in_playfield()
            })
        {
            return Err((source, ContractError::WrongWorkset));
        }
        let mut stores: BTreeMap<_, _> = directory.regions()
            .map(|region| (region, EntityStore::new())).collect();
        let rows = source.into_spatial_rows()
            .map_err(|source| (source, ContractError::UnsupportedNativeState))?;
        for (entity, hot) in rows {
            let id = entity.stable_id();
            let owner = directory.owner(id).expect("validated actor");
            stores.get_mut(&owner).expect("validated region").insert_with_hot(entity, hot);
        }
        Ok(Self { directory, stores })
    }

    pub fn directory(&self) -> &OwnerDirectory { &self.directory }

    /// Read only the specified region's actual store. Slot handles are local
    /// to that store and epoch, never usable as cross-owner identities.
    pub fn region(&self, region: RegionId) -> Option<&EntityStore> {
        self.stores.get(&region)
    }

    /// Rebind a native actor to its own physical store. Callers must use a
    /// fresh slot from this store, never a slot from the pre-split planner.
    pub(crate) fn local_pose_store(
        &mut self, region: RegionId, actor: u64,
    ) -> Result<&mut EntityStore, ContractError> {
        if self.directory.owner(actor) != Some(region) {
            return Err(ContractError::CrossOwnerWrite);
        }
        let store = self.stores.get_mut(&region).ok_or(ContractError::UnknownRegion)?;
        if !store.contains(actor) { return Err(ContractError::UnknownActor); }
        Ok(store)
    }

    /// First real local kernel: the native per-actor visit/stage clock.
    /// This is not an entire native turn or an assertion of turn eligibility.
    /// The caller must obtain eligibility and stage_now from native planning.
    pub fn count_local_visit(
        &mut self, region: RegionId, actor: u64, stage_now: Option<i32>,
    ) -> Result<(), ContractError> {
        if self.directory.owner(actor) != Some(region) {
            return Err(ContractError::CrossOwnerWrite);
        }
        let store = self.stores.get_mut(&region).ok_or(ContractError::UnknownRegion)?;
        let slot = store.slot_of(actor).ok_or(ContractError::UnknownActor)?;
        store.count_visit_and_tick_stage_at_slot(slot, actor, stage_now);
        Ok(())
    }

    /// A detached comparison owner, NOT a live commit or migration protocol.
    /// Recombine only at a quiescent boundary; all derived world readers must
    /// be rebuilt before use. Does not preserve source slot generations.
    #[cfg(any(test, feature = "test-support"))]
    pub fn into_comparison_store(self) -> EntityStore {
        let mut joined = EntityStore::new();
        for (_, store) in self.stores {
            let rows = store.into_spatial_rows().expect("comparison stores quiescent");
            for (entity, hot) in rows {
                assert!(!joined.contains(entity.stable_id()), "duplicate native owner");
                joined.insert_with_hot(entity, hot);
            }
        }
        joined
    }
}

#[cfg(all(test, tests_sim_world_p_s))]
mod tests {
    use super::*;
    use super::super::Simulation;
    use super::super::spatial_contract::OwnershipEpoch;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::arena_fixture::rival_arena;

    fn arena() -> (Simulation, u64, u64) {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\n[Sides]\nGDI=Americans\nNod=Russians\n\
             [Countries]\n0=Americans\n1=Russians\n\
             [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=100\nArmor=heavy\nSpeed=7\nSight=8\n",
        )).expect("native actor rules");
        let mut sim = rival_arena(&rules, 0xF2_0001);
        let a = sim.spawn_object("MTNK", "Americans", 10, 10, 0, &rules).unwrap();
        let b = sim.spawn_object("MTNK", "Russians", 12, 10, 0, &rules).unwrap();
        (sim, a, b)
    }

    #[test]
    fn spatial_entity_owners_move_native_rows_and_run_local_kernel() {
        let (mut native, a, b) = arena();
        let (mut partitioned, aa, bb) = arena();
        assert_eq!((a,b), (aa,bb));
        assert_eq!(native.state_hash(), partitioned.state_hash());
        let epoch = OwnershipEpoch(1);
        let dir = OwnerDirectory::propose_native_vertical_split(&partitioned, epoch, 11).unwrap();
        let r0 = RegionId(0);
        let r1 = RegionId(1);
        assert_eq!(dir.owner(a), Some(r0));
        assert_eq!(dir.owner(b), Some(r1));
        let source = std::mem::take(&mut partitioned.substrate.entities);
        let old_a = source.hot_of(a).unwrap();
        let old_b = source.hot_of(b).unwrap();
        let mut owners = RegionEntityOwners::split(source, dir).unwrap();
        assert!(partitioned.substrate.entities.is_empty());
        assert_eq!(owners.region(r0).unwrap().len(), 1);
        assert_eq!(owners.region(r1).unwrap().len(), 1);
        assert!(owners.region(r0).unwrap().get(b).is_none());
        assert!(owners.region(r1).unwrap().get(a).is_none());
        assert_eq!(owners.region(r0).unwrap().hot_of(a), Some(old_a));
        assert_eq!(owners.region(r1).unwrap().hot_of(b), Some(old_b));
        assert_eq!(owners.count_local_visit(r0, b, None), Err(ContractError::CrossOwnerWrite));
        assert_eq!(owners.region(r1).unwrap().hot_of(b), Some(old_b));

        for (region, actor) in [(r0,a), (r1,b)] {
            let counter = native.substrate.entities.mission_ai_counter(actor).unwrap();
            let slot = native.substrate.entities.slot_of(actor).unwrap();
            native.substrate.entities.count_visit_and_tick_stage_at_slot(slot, actor, Some(1));
            owners.count_local_visit(region, actor, Some(1)).unwrap();
            let owned = owners.region(region).unwrap();
            assert_eq!(owned.mission_ai_counter(actor), native.substrate.entities.mission_ai_counter(actor));
            assert_ne!(owned.mission_ai_counter(actor), Some(counter));
            assert_eq!(owned.hot_of(actor), native.substrate.entities.hot_of(actor));
        }
        partitioned.substrate.entities = owners.into_comparison_store();
        assert_eq!(native.state_hash(), partitioned.state_hash());
        eprintln!("f2_native_rows owners=2 rows=2 source_empty=true foreign_write_refused=true local_kernel_visits=2 rejoined_hash_equal=true");
        // Deliberately do not advance either reconstructed world: the
        // original per-world slot/read caches have not been rebuilt.
    }

    #[test]
    fn spatial_entity_owners_refuses_incomplete_directory_without_consuming_source() {
        let (mut sim, a, b) = arena();
        let before = sim.state_hash();
        let dir = OwnerDirectory::new(OwnershipEpoch(1), [RegionId(0),RegionId(1)], [(a,RegionId(0))]).unwrap();
        let source = std::mem::take(&mut sim.substrate.entities);
        let (source, error) = RegionEntityOwners::split(source, dir).unwrap_err();
        assert_eq!(error, ContractError::WrongWorkset);
        assert_eq!(source.len(), 2);
        assert!(source.contains(a) && source.contains(b));
        sim.substrate.entities = source;
        assert_eq!(sim.state_hash(), before);
    }
}
