// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Experimental shared namespace contract. No worker accesses a remote
//! interner or allocation lock in its native turn. Names are admitted by
//! the coordinator before construction and validated exactly at boundaries.
//! This does NOT make per-Simulation House, world or native numeric IDs shared.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::rules::ruleset::RuleSet;
use crate::sim::intern::{InternedId, StringInterner};
pub use crate::sim::sim_geo::WorldCoordinate;
use super::{Simulation, StableIdCursor, StableIdLane};

/// Immutable ordered dictionary; clones share the admission list, not a
/// mutable StringInterner. A worker retains the existing fast local lookup.
#[derive(Clone, Debug)]
pub struct NativeDictionary(Arc<[String]>);

impl NativeDictionary {
    pub fn new(names: Vec<String>) -> Result<Self, String> {
        let mut seen = BTreeSet::new();
        if names.len() > u32::MAX as usize { return Err("dictionary exceeds InternedId".into()); }
        for name in &names {
            if !seen.insert(name.to_ascii_uppercase()) {
                return Err(format!("duplicate normalized dictionary name: {name:?}"));
            }
        }
        Ok(Self(names.into()))
    }

    pub fn from_interner(interner: &StringInterner) -> Result<Self, String> {
        if interner.len() > u32::MAX as usize { return Err("dictionary exceeds InternedId".into()); }
        Self::new((0..interner.len()).map(|i| interner.resolve(InternedId::from_index(i as u32))
            .to_owned()).collect())
    }

    pub fn names(&self) -> &[String] { &self.0 }

    /// Extend by a coordinator-owned collection of announced names. Preserve
    /// every existing raw handle; sort new normalized names and select a
    /// deterministic spelling independent of arrival order.
    pub fn with_additions<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Result<Self, String> {
        let existing: BTreeSet<_> = self.0.iter().map(|s| s.to_ascii_uppercase()).collect();
        let mut additions: BTreeMap<String, String> = BTreeMap::new();
        for name in names {
            let key = name.to_ascii_uppercase();
            if existing.contains(&key) { continue; }
            additions.entry(key).and_modify(|old| {
                if name < old.as_str() { *old = name.to_owned(); }
            }).or_insert_with(|| name.to_owned());
        }
        let mut result = self.0.to_vec();
        result.extend(additions.into_values());
        Self::new(result)
    }

    /// All existing IDs, not merely the strings currently used by migrating
    /// actors, must have exactly the same value. Never remap a live dictionary.
    pub fn validate_prefix(&self, interner: &StringInterner) -> Result<(), String> {
        if interner.len() > self.0.len() {
            return Err(format!("unadmitted interned name at index {} (local={} shared={})",
                self.0.len(), interner.len(), self.0.len()));
        }
        for (i, expected) in self.0.iter().take(interner.len()).enumerate() {
            if interner.try_resolve(InternedId::from_index(i as u32)) != Some(expected.as_str())
                || interner.get(expected) != Some(InternedId::from_index(i as u32))
            {
                return Err(format!("dictionary diverged at raw handle {i}: expected {expected:?}"));
            }
        }
        Ok(())
    }

    pub fn validate_exact(&self, interner: &StringInterner) -> Result<(), String> {
        self.validate_prefix(interner)?;
        if self.0.len() != interner.len() { return Err("dictionary not fully admitted".into()); }
        Ok(())
    }

    // Called only after prefix preflight. Existing IDs remain valid, including
    // cache handles. No insertion order depends on a worker scheduling race.
    fn append(&self, interner: &mut StringInterner) {
        for name in self.0.iter().skip(interner.len()) {
            interner.intern(name);
        }
    }
}

#[derive(Clone, Debug)]
pub struct NativeNamespacePlan {
    pub lane: StableIdLane,
    pub dictionary: NativeDictionary,
}

#[derive(Debug)]
pub struct NativeNamespaceAudit {
    pub lane: StableIdLane,
    pub next_ordinal: u64,
    /// Real keys from the same complete authoritative store inventory used by
    /// snapshot validation (including non-entity objects and retained overlays).
    pub objects: BTreeMap<u64, &'static str>,
}

impl Simulation {
    /// An authority checkpoint must retain the whole session, never one
    /// ordinary player-save envelope for a creation-lane world.
    pub fn federation_creation_lane_active(&self) -> bool {
        self.substrate.next_stable_object_id.has_federation_marker()
    }

    fn namespace_boundary(&self) -> Result<(), String> {
        if self.frame_continuation.is_some() || self.object_placement_scope_active() {
            return Err("namespace operations require a committed zero-turn boundary".into());
        }
        Ok(())
    }

    /// Install BEFORE any native stable-ID construction. The stock Scenario
    /// numeric ID prefix and its RNG are deliberately left untouched.
    pub fn federation_install_namespace(&mut self, plan: &NativeNamespacePlan) -> Result<(), String> {
        self.namespace_boundary()?;
        if self.session().tick() != 0 || self.substrate.next_stable_object_id != StableIdCursor::new()
            || !self.federation_identity_inventory()?.is_empty()
        { return Err("creation lane must be installed before first object allocation".into()); }
        plan.dictionary.validate_prefix(&self.interner)?;
        plan.dictionary.append(&mut self.interner);
        self.substrate.next_stable_object_id = StableIdCursor::for_federation(plan.lane);
        Ok(())
    }

    /// Append a coordinator-admitted dictionary epoch between native turns.
    /// The coordinator must preflight every participant before calling this.
    /// Unknown names already interned differently are a hard error, NOT a
    /// request to reinterpret their raw handles.
    pub fn federation_validate_dictionary(&self, dictionary: &NativeDictionary) -> Result<(), String> {
        self.namespace_boundary()?;
        if !self.substrate.next_stable_object_id.has_federation_marker() {
            return Err("world has no federation creation lane".into());
        }
        dictionary.validate_prefix(&self.interner)
    }

    pub fn federation_append_dictionary(&mut self, dictionary: &NativeDictionary, rules: &RuleSet)
        -> Result<(), String>
    {
        self.federation_validate_dictionary(dictionary)?;
        dictionary.append(&mut self.interner);
        self.interner.cover_types(rules);
        dictionary.validate_exact(&self.interner)
    }

    /// Diagnostic-only: current probe has NOT imported any foreign actor.
    /// Check every authoritative stable ID against actual cursor provenance.
    /// General residency audits must later validate imports through Directory.
    pub fn federation_namespace_audit(&self, plan: &NativeNamespacePlan) -> Result<NativeNamespaceAudit, String> {
        self.namespace_boundary()?;
        plan.dictionary.validate_exact(&self.interner)?;
        let cursor = self.substrate.next_stable_object_id;
        let lane = cursor.federation_lane().ok_or("world has no federation creation lane")?;
        if lane != plan.lane { return Err("world creation lane mismatches admission".into()); }
        let next_ordinal = cursor.federation_next_ordinal().ok_or("missing creation ordinal")?;
        let objects = self.federation_identity_inventory()?;
        for (&id, kind) in &objects {
            let (origin, ordinal) = StableIdLane::decode(lane.count(), id)
                .ok_or_else(|| format!("non-authority stable ID {id} ({kind})"))?;
            if origin != lane || ordinal >= next_ordinal {
                return Err(format!("unissued/foreign stable ID {id} ({kind})"));
            }
        }
        Ok(NativeNamespaceAudit { lane, next_ordinal, objects })
    }
}

/// In-process committed-boundary implementation of dictionary admission.
/// Validate the entire cohort before modifying one local registry. In the
/// threaded runtime this same contract becomes prepare/ack then append/ack;
/// do not hold multiple worker locks or allow a half-committed native turn.
pub fn admit_dictionary_epoch(owners: &mut [(&mut Simulation, &RuleSet)], dictionary: &NativeDictionary)
    -> Result<(), String>
{
    let mut lanes = BTreeSet::new();
    let first = owners.first().ok_or("dictionary epoch has no owners")?;
    let tick = first.0.session().tick();
    let rules_hash = first.1.simulation_config_hash();
    let inputs_hash = first.1.file_inputs_hash();
    for (sim, rules) in owners.iter() {
        sim.federation_validate_dictionary(dictionary)?;
        let lane = sim.substrate.next_stable_object_id.federation_lane().ok_or("missing creation lane")?;
        if usize::from(lane.count()) != owners.len() || !lanes.insert(lane.owner())
            || sim.session().tick() != tick || rules.simulation_config_hash() != rules_hash
            || rules.file_inputs_hash() != inputs_hash
        { return Err("dictionary epoch has wrong/duplicate lane, frontier or rules".into()); }
    }
    for (sim, rules) in owners.iter_mut() {
        sim.federation_append_dictionary(dictionary, rules)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictionary_keeps_handles_and_rejects_divergent_prefix() {
        let base = NativeDictionary::new(vec!["MTNK".into(), "HouseA".into()]).unwrap();
        let a = base.with_additions(["z", "a", "Z", "mtnk"]).unwrap();
        let b = base.with_additions(["Z", "mtnk", "a", "z"]).unwrap();
        assert_eq!(a.names(), b.names());
        let mut local = StringInterner::new();
        local.intern("MTNK");
        a.validate_prefix(&local).unwrap();
        a.append(&mut local);
        assert_eq!(local.get("HouseA"), Some(InternedId::from_index(1)));
        assert!(a.validate_exact(&local).is_ok());
        local.intern("unannounced");
        assert!(a.validate_exact(&local).is_err());
        let mut wrong = StringInterner::new();
        wrong.intern("HouseA");
        assert!(a.validate_prefix(&wrong).is_err());
    }

    #[test]
    fn installs_once_and_audits_empty_real_world() {
        let mut sim = Simulation::with_seed(5);
        let plan = NativeNamespacePlan { lane: StableIdLane::new(1, 2).unwrap(),
            dictionary: NativeDictionary::new(vec!["MTNK".into()]).unwrap() };
        let rng = sim.rng_state();
        let native = sim.native_unique_ids().unwrap().value();
        sim.federation_install_namespace(&plan).unwrap();
        let audit = sim.federation_namespace_audit(&plan).unwrap();
        assert_eq!(audit.next_ordinal, 1);
        assert!(audit.objects.is_empty());
        assert_eq!(sim.rng_state(), rng);
        assert_eq!(sim.native_unique_ids().unwrap().value(), native);
        assert!(sim.federation_install_namespace(&plan).is_err());
    }

    #[test]
    fn cohort_preflight_rejects_divergence_without_partial_append() {
        let rules=RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str("")).unwrap();
        let base=NativeDictionary::new(vec!["A".into()]).unwrap();
        let mut a=Simulation::with_seed(1);
        let mut b=Simulation::with_seed(1);
        for (i,sim) in [&mut a,&mut b].into_iter().enumerate(){
            sim.federation_install_namespace(&NativeNamespacePlan{
                lane:StableIdLane::new(i as u16,2).unwrap(),dictionary:base.clone()
            }).unwrap();
        }
        let next=base.with_additions(["B"]).unwrap();
        admit_dictionary_epoch(&mut [(&mut a,&rules),(&mut b,&rules)],&next).unwrap();
        assert_eq!(a.interner().get("B"),b.interner().get("B"));
        b.intern("unexpected");
        let rejected=next.with_additions(["C"]).unwrap();
        assert!(admit_dictionary_epoch(&mut [(&mut a,&rules),(&mut b,&rules)],&rejected).is_err());
        assert!(a.interner().get("C").is_none());
    }


    #[test]
    fn actual_native_constructor_and_roundtrip_use_the_admitted_lane() {
        use crate::sim::house_state::HouseState;
        use super::super::FrameEffects;
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[VehicleTypes]\n0=TESTV\n[TESTV]\nStrength=400\nSpeed=5\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n"
        )).unwrap();
        let construct = |sim:&mut Simulation| {
            sim.intern_rule_type_ids(&rules);
            let house=sim.intern("Americans");
            sim.register_house(HouseState::new(house,0,None,true,0,10));
            sim.resolve_type_handles(&rules);
            sim.construct_object_limbo_at_height("TESTV",house,10,10,32,0,&rules,&mut FrameEffects::default()).unwrap()
        };
        let mut control=Simulation::with_seed(3);
        let ordinal=construct(&mut control);
        let dict=NativeDictionary::from_interner(control.interner()).unwrap();
        let native=control.entities().get(ordinal).unwrap().native_unique_id();
        let mut stable_ids=BTreeSet::new();
        for owner in 0..2 {
            let plan=NativeNamespacePlan{lane:StableIdLane::new(owner,2).unwrap(),dictionary:dict.clone()};
            let mut sim=Simulation::with_seed(3);
            sim.federation_install_namespace(&plan).unwrap();
            let id=construct(&mut sim);
            assert_eq!(plan.lane.id_at(ordinal),Some(id));
            assert!(stable_ids.insert(id));
            assert_eq!(sim.entities().get(id).unwrap().native_unique_id(),native);
            assert!(sim.federation_namespace_audit(&plan).unwrap().objects.contains_key(&id));
            let roundtrip=sim.federation_residency_roundtrip(&[id]).unwrap();
            assert_eq!(roundtrip.hash_before,roundtrip.hash_after);
            assert!(roundtrip.rng_equal);
            assert!(sim.federation_namespace_audit(&plan).is_ok());
        }
    }

}
