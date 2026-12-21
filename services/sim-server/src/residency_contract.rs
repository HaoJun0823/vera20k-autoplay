// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Resolve the *observed* native entity references before fencing a group.
//! A successful resolution isn't proof of complete graph discovery. The
//! actual 12D/12E schema review and cross-Simulation attach gates remain closed.
use std::collections::BTreeSet;
use crate::identity::{Directory, GlobalId, NativeKey, Route};
use vera20k_core::sim::world::native_residency::ResidencyRow;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalReference {
    pub role: &'static str,
    pub slot: usize,
    pub target: GlobalId,
}

pub fn resolve_entity_references(directory: &Directory, source: Route, row: &ResidencyRow)
    -> Result<Vec<GlobalReference>, String>
{
    if directory.current(source.id).map_err(|e| format!("{e:?}"))? != source
        || row.id != source.native.local_id
        || directory.reference_source_house(source).is_none_or(|house| !house.eq_ignore_ascii_case(&row.house))
    { return Err("reference source route is stale or mismatched".into()); }
    if row.reaches_all_expiries {
        return Err("native receiver has unbounded expiry references; graph unresolved".into());
    }
    let mut slots = BTreeSet::new();
    let mut refs = Vec::with_capacity(row.references.len());
    for reference in &row.references {
        if !slots.insert((reference.role,reference.slot)) {
            return Err("duplicate native reference role/slot".into());
        }
        if reference.target_kind.as_deref() != Some("Entity") {
            return Err(format!("non-entity/unresolved native reference {}:{} -> {} ({:?})",
                reference.role,reference.slot,reference.target,reference.target_kind));
        }
        let target = (if directory.uses_native_namespace() {
            directory.by_global_native(reference.target)
        } else {
            directory.by_native(NativeKey { region: source.native.region, local_id: reference.target })
        }).map_err(|e| format!("reference target not routable: {e:?}"))?
            .ok_or_else(|| format!("native target {} has no global identity",reference.target))?;
        refs.push(GlobalReference { role: reference.role, slot: reference.slot, target: target.id });
    }
    Ok(refs)
}

#[cfg(test)]
mod tests {
    use vera20k_core::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use vera20k_core::sim::house_state::HouseState;
    use vera20k_core::sim::world::{FrameEffects, Simulation};

    #[test]
    fn native_constructor_rows_roundtrip_all_four_categories() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TESTV\n1=TESTM\n[InfantryTypes]\n0=TESTI\n[AircraftTypes]\n0=TESTA\n[BuildingTypes]\n0=TESTB\n\
            [TESTV]\nStrength=400\nSpeed=5\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
            [TESTM]\nStrength=600\nSpeed=4\nHarvester=yes\nStorage=20\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
            [TESTI]\nStrength=100\nSpeed=4\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
            [TESTA]\nStrength=150\nSpeed=10\nLocomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n\
            [TESTB]\nStrength=300\nFoundation=1x1\n"
        )).unwrap();
        let mut sim = Simulation::with_seed(3);
        sim.intern_rule_type_ids(&rules);
        let house = sim.intern("Americans");
        sim.register_house(HouseState::new(house,0,None,true,0,10));
        sim.resolve_type_handles(&rules);
        let mut ids = Vec::new();
        for (index, name) in ["TESTV","TESTM","TESTI","TESTA","TESTB"].into_iter().enumerate() {
            ids.push(sim.construct_object_limbo_at_height(name, house, 10 + index as u16, 10, 32, 0,
                &rules, &mut FrameEffects::default()).expect("native construction"));
        }
        ids.sort_unstable();
        let report = sim.federation_residency_roundtrip(&ids).unwrap();
        assert_eq!(report.staged, ids.len());
        assert_eq!(report.rolled_back, ids.len());
        assert_eq!(report.hash_before, report.hash_after);
        assert!(report.rng_equal && report.owners_equal);
        let categories = report.rows.iter().map(|r| r.category.as_str()).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(categories.len(), 4);
        let before = sim.state_hash();
        assert!(sim.federation_residency_roundtrip(&[ids[0],ids[0]]).is_err());
        assert_eq!(sim.state_hash(), before);
        let foot_ids:Vec<_>=ids.iter().copied().filter(|&id|sim.entities().get(id)
            .is_some_and(|actor|actor.category().is_foot())).collect();
        assert_eq!(foot_ids.len(),4);
        let relocated=sim.federation_foot_relocation_roundtrip(&foot_ids).unwrap();
        assert_eq!(relocated.staged,foot_ids.len());
        assert_eq!(relocated.rolled_back,foot_ids.len());
        assert_eq!(sim.state_hash(),before);
        assert!(sim.federation_foot_relocation_roundtrip(&ids).is_err());
        assert_eq!(sim.state_hash(),before);

    }
}
