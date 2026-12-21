// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Experimental native Scenario+214 admission, independent of stable IDs.
pub use vera20k_sim_world::sim::native_identity_state::{
    NativeNumericBootstrap, NativeNumericGrant, NativeNumericReceipt,
};
use crate::sim::native_identity::NativeUniqueIdCursor;
use super::Simulation;

impl Simulation {
    fn numeric_lane(&self) -> Result<super::StableIdLane, String> {
        if self.frame_continuation.is_some() || self.object_placement_scope_active() {
            return Err("numeric admission requires a zero-turn boundary".into());
        }
        self.substrate.next_stable_object_id.federation_lane()
            .ok_or_else(|| "numeric admission requires an authority creation lane".into())
    }

    /// Observed individual native IDs, separate from the stable-ID registry.
    /// None and nonpositive values are retained for review (some native
    /// terrain records use sentinels). Type/cell/tube and retired prefix
    /// history are not fully enumerated by this live-object census.
    pub fn federation_numeric_inventory(&self) -> Vec<(&'static str, Option<i32>)> {
        let mut rows = Vec::new();
        rows.extend(self.substrate.entities.iter_sorted().map(|(_,o)| ("actor",Some(o.native_unique_id()))));
        rows.extend(self.houses.iter().map(|(_,o)| ("house",o.native_unique_id())));
        rows.extend(self.super_weapons.iter().flat_map(|(_,s)| s.values().map(|o| ("superweapon",o.native_unique_id()))));
        rows.extend(self.terrain_objects.objects().values().map(|o| ("terrain",o.native_unique_id())));
        rows.extend(self.projectiles.iter().map(|(_,o)| ("projectile",Some(o.native_unique_id()))));
        rows.extend(self.substrate.anims.iter().map(|(_,o)| ("animation",Some(o.native_unique_id()))));
        rows.extend(self.substrate.voxel_anims.iter().map(|(_,o)| ("voxel_animation",Some(o.native_unique_id()))));
        rows.extend(self.substrate.particle_systems.iter().map(|(_,o)| ("particle_system",Some(o.native_unique_id()))));
        rows.extend(self.substrate.particle_systems.all_particles().map(|o| ("particle",Some(o.native_unique_id()))));
        rows.extend(self.substrate.spotlights.iter().map(|(_,o)| ("spotlight",Some(o.numeric_id()))));
        rows.extend(self.load_objects.numeric_ids().map(|id| ("load_overlay",id)));
        if let Some(grid)=&self.map.smudge_grid {
            rows.extend(grid.objects().map(|(_,o)| ("smudge",Some(o.native_unique_id()))));
        }
        rows.sort_unstable();
        rows
    }

    /// Preserve the actual stock bootstrap's cursor and authored native IDs.
    /// Live object census is a partial fence check; the full numeric history
    /// audit (including type/cell/tube and bootstrap shadow reservations) is
    /// still required before these grants can be used by a live federation.
    pub fn federation_seal_numeric_bootstrap(&mut self, session: u64)
        -> Result<NativeNumericBootstrap, String>
    {
        let lane = self.numeric_lane()?;
        if lane.owner() != 0 || self.session().tick() != 0 {
            return Err("numeric bootstrap must be the single lane-0 startup".into());
        }
        let ceiling = self.native_unique_ids.as_ref().ok_or("missing native numeric cursor")?.value();
        let mut seen = std::collections::BTreeSet::new();
        for (kind, id) in self.federation_numeric_inventory() {
            match id {
                Some(id) if id > 0 => {
                    if id as u32 > ceiling || !seen.insert(id) {
                        return Err(format!("{kind} numeric ID outside unique bootstrap fence: {id}"));
                    }
                }
                _ if kind == "actor" => return Err("actor has missing or nonpositive numeric ID".into()),
                _ => {}
            }
        }
        let cursor = self.native_unique_ids.as_mut().ok_or("missing native numeric cursor")?;
        Ok(cursor.seal_federation_bootstrap(session, lane.count())?)
    }

    /// Only a pristine, non-running receiver may adopt the bootstrap fence.
    /// This does not create Houses, map state, or move any native object.
    pub fn federation_admit_numeric_receiver(&mut self, boot: NativeNumericBootstrap)
        -> Result<(), String>
    {
        let lane = self.numeric_lane()?;
        if lane.count() != boot.lanes || self.session().tick() != 0
            || self.substrate.next_stable_object_id.federation_next_ordinal() != Some(1)
            || !self.houses.is_empty() || !self.federation_identity_inventory()?.is_empty()
            || self.native_unique_ids.as_ref().is_none_or(|c| c.value() != 0
                || c.federation_receipt().is_some())
        { return Err("numeric receiver must be pristine and share the cohort".into()); }
        self.native_unique_ids = Some(NativeUniqueIdCursor::federation_receiver(boot, lane.owner())?);
        Ok(())
    }

    pub fn federation_numeric_receipt(&self) -> Result<NativeNumericReceipt, String> {
        let lane = self.numeric_lane()?;
        let receipt = self.native_unique_ids.as_ref().and_then(|c| c.federation_receipt())
            .ok_or("native numeric fence not admitted")?;
        if receipt.grant.lane != lane.owner() { return Err("numeric lane mismatch".into()); }
        Ok(receipt)
    }

    pub fn federation_validate_numeric_grant(&self, expected: NativeNumericReceipt, next: NativeNumericGrant)
        -> Result<(), String>
    {
        if self.federation_numeric_receipt()? != expected { return Err("numeric receipt mismatch".into()); }
        Ok(self.native_unique_ids.as_ref().ok_or("missing numeric cursor")?
            .validate_federation_grant(expected, next)?)
    }

    pub fn federation_apply_numeric_grant(&mut self, expected: NativeNumericReceipt, next: NativeNumericGrant)
        -> Result<(), String>
    {
        self.federation_validate_numeric_grant(expected, next)?;
        Ok(self.native_unique_ids.as_mut().ok_or("missing numeric cursor")?
            .admit_federation_grant(expected, next)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{rules::{ini_parser::IniFile,ruleset::RuleSet},sim::house_state::HouseState};
    use super::super::{FrameEffects, StableIdLane, native_namespace::{NativeDictionary, NativeNamespacePlan}};

    #[test]
    fn actual_constructors_spend_disjoint_grants_and_receiver_rejects_without_change() {
        let rules=RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TESTV\n[TESTV]\nStrength=400\nSpeed=5\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n"
        )).unwrap();
        let setup=|sim:&mut Simulation| {
            sim.intern_rule_type_ids(&rules);
            let house=sim.intern("Americans");
            sim.register_house(HouseState::new(house,0,None,true,0,10));
            sim.resolve_type_handles(&rules);
            house
        };
        let mut source=Simulation::with_seed(3);
        let base=NativeDictionary::from_interner(source.interner()).unwrap();
        source.federation_install_namespace(&NativeNamespacePlan {
            lane:StableIdLane::new(0,2).unwrap(),dictionary:base,
        }).unwrap();
        let house=setup(&mut source);
        let create=|sim:&mut Simulation,house| sim.construct_object_limbo_at_height(
            "TESTV",house,10,10,32,0,&rules,&mut FrameEffects::default()).unwrap();
        let id=create(&mut source,house);
        let original=source.entities().get(id).unwrap().native_unique_id();
        let dictionary=NativeDictionary::from_interner(source.interner()).unwrap();
        let boot=source.federation_seal_numeric_bootstrap(7).unwrap();
        let mut receiver=Simulation::with_seed(3);
        receiver.federation_install_namespace(&NativeNamespacePlan {
            lane:StableIdLane::new(1,2).unwrap(),dictionary,
        }).unwrap();
        receiver.federation_admit_numeric_receiver(boot).unwrap();
        let start=boot.reserved_through;
        let a=NativeNumericGrant {session:7,lane:0,sequence:1,start,end:start+256};
        let b=NativeNumericGrant {session:7,lane:1,sequence:1,start:a.end,end:a.end+256};
        source.federation_apply_numeric_grant(source.federation_numeric_receipt().unwrap(),a).unwrap();
        receiver.federation_apply_numeric_grant(receiver.federation_numeric_receipt().unwrap(),b).unwrap();
        let report=source.federation_receiver_roundtrip(&mut receiver,&[id]).unwrap();
        assert_eq!((report.accepted,report.rejected),(1,1));
        assert_eq!(report.rows[0].numeric_id,original);
        assert_eq!(source.entities().get(id).unwrap().native_unique_id(),original);
        assert!(receiver.entities().is_empty());
        let receiver_house=setup(&mut receiver); // synthetic test fixture only, not production House split
        let a_id=create(&mut source,house);
        let b_id=create(&mut receiver,receiver_house);
        let a_id=source.entities().get(a_id).unwrap().native_unique_id() as u32;
        let b_id=receiver.entities().get(b_id).unwrap().native_unique_id() as u32;
        assert!(a_id>a.start && a_id<=a.end);
        assert!(b_id>b.start && b_id<=b.end);
        assert_ne!(a_id,b_id);
    }
}
