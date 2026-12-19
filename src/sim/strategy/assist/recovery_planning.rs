//! Native fact adapter for strategic recovery. A missing dependency is an
//! investment/capture objective, never permission to create or seize it.
//! Both procurement and the existing engineer task owner use this ranking.
use std::collections::BTreeSet;
use crate::rules::{object_type::{FactoryType,ObjectCategory,ObjectType},prerequisite::Prerequisite,ruleset::RuleSet};
use crate::sim::{control::observation::Observation,intern::InternedId,production::CanBuild};
use vera20k_skylyn_core::{AssetCapability,RecoveryNeed};
use super::{AssistBrain,build,expand};

#[derive(Debug,Default)]
pub(super) struct RecoveryProfile {
    need:RecoveryNeed,
    missing:BTreeSet<InternedId>,
}
impl RecoveryProfile {
    pub(super) fn read(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->Self {
        let mut p=Self::default();
        if !super::strategic_projects_enabled() || !super::p3_asset_enabled()
            || !obs.forces_enabled() || brain.director.field_operation(){return p;}
        p.need.yard=!expand::yard_stands(&brain.census)&&!expand::owns_yard_maker(&brain.census);
        p.need.income=brain.director.recovering_income();
        if !p.need.yard{return p;}
        let mut maker_seen=false;
        let mut producer_seen=false;
        for (maker,_) in build::all_class_types(rules,obs,ObjectCategory::Vehicle)
            .filter(|(ty,_)|expand::makes_a_yard(rules,ty)&&expand::yard_is_ours(rules,obs,ty)
                &&!build::explicit_tech_exclusion(obs.tech_level(),obs.object_tech_level(ty)))
            .take(8) {
            maker_seen=true;
            producer_seen|=obs.has_producer(rules,maker);
            // If one route already works, a speculative prerequisite is
            // unnecessary. Actual purchase uses the existing critical line.
            if obs.can_build(rules,maker,true)==CanBuild::Yes&&obs.has_producer(rules,maker) {
                p.missing.clear();return p;
            }
            if !maker.prerequisite_override.is_empty(){continue;}
            for req in &maker.prerequisite {
                let members:Vec<_>=match *req {
                    Prerequisite::Building(i)=>vec![i],
                    Prerequisite::Group(group)=>rules.prerequisite_list(group).iter().filter_map(|r|
                        if let Prerequisite::Building(i)=*r{Some(i)}else{None}).collect(),
                    Prerequisite::GenericGroup(_)=>Vec::new(),
                };
                let ids:Vec<_>=members.into_iter().filter_map(|i|rules.type_array_at(ObjectCategory::Building,i))
                    .filter_map(|ty|obs.type_id(&ty.id)).collect();
                if !ids.iter().any(|id|brain.census.type_count(*id)>0) {
                    p.missing.extend(ids);
                }
            }
        }
        p.need.maker_factory=maker_seen&&!producer_seen;
        p.need.maker_prerequisite=!p.missing.is_empty();
        p
    }
    pub(super) fn rank(&self,rules:&RuleSet,ty:&ObjectType,id:InternedId)->u8 {
        if ty.category!=ObjectCategory::Building||!ty.capturable{return 0;}
        self.need.rank(AssetCapability{
            yard:ty.build_const_eligible(),
            income:ty.resource_destination||ty.produce_cash_amount>0,
            maker_factory:ty.factory_type()==Some(FactoryType::UnitType)&&!ty.naval
                &&!rules.shipyard_types.iter().any(|name|name==&ty.id),
            maker_prerequisite:self.missing.contains(&id),
        })
    }
}
