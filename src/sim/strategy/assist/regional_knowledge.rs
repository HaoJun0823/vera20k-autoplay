//! AP062 native evidence adapter. No orders and no spending. Initial map
//! connectivity is a conditional hypothesis; current land entry, L2 product
//! delivery, and native execution remain independently qualified.
use crate::{rules::{locomotor_type::MovementZone,object_type::{FactoryType,ObjectCategory,ObjectType},ruleset::RuleSet},
    sim::control::observation::{EnemyEntity,Observation}};
use vera20k_skylyn_core::{decision::{Asset,AssetKind},knowledge::topology::{self,Access,Cell,RegionalMethod}};
use super::{AssistBrain,advance::cell_distance,census::{Slot,Unit},orders,site_risk};

#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub(super) enum Basis{Engineer,Factory,PotentialBase}
#[derive(Clone,Copy)]
pub(super) struct Origin<'r>{pub at:Cell,pub ty:&'r ObjectType,pub basis:Basis}
fn physical(obs:&Observation<'_>,u:&Unit)->bool{
    obs.owns_object(u.entity_id)&&obs.observed_object_cell(u.entity_id)==Some(u.cell)
        &&obs.health(u.entity_id).is_some_and(|h|h>0)
}
fn factory_class(ty:&ObjectType)->Option<FactoryType>{
    match ty.category{
        ObjectCategory::Infantry=>Some(FactoryType::InfantryType),
        ObjectCategory::Vehicle=>Some(FactoryType::UnitType),
        ObjectCategory::Aircraft=>Some(FactoryType::AircraftType),
        _=>None,
    }
}
pub(super) fn origins<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,
    prospective:Option<&'r ObjectType>)->Vec<Origin<'r>>{
    let mut rows=Vec::new();
    for u in brain.census.units.iter().filter(|u|u.traits.engineer&&u.controllable()&&physical(obs,u)
        &&obs.inside_transport(u.entity_id).is_none()&&!obs.owned_by_hand(u.entity_id)).take(12){
        if let Some(ty)=obs.object_type(rules,u.type_id){
            rows.push(Origin{at:u.cell,ty,basis:Basis::Engineer});
        }
    }
    if let Some(ty)=prospective.filter(|_|obs.production_enabled()){
        let category=factory_class(ty);
        let producers:Vec<_>=brain.census.units.iter().filter(|u|u.slot==Slot::Building&&physical(obs,u)
            &&obs.object_type(rules,u.type_id).is_some_and(|t|t.factory_type()==category&&category.is_some())).take(6).collect();
        for u in &producers{
            for at in orders::building_perimeter(rules,obs,u.entity_id).into_iter()
                .filter(|&(x,y)|obs.is_ground_walkable(x,y)).take(6){
                rows.push(Origin{at,ty,basis:Basis::Factory});
            }
        }
        // Opening bootstrap only: a real yard/yard-maker is conditional
        // production evidence, never an arbitrary field unit on an island.
        if producers.is_empty(){
            for u in brain.census.units.iter().filter(|u|physical(obs,u)
                &&(u.traits.yard||u.traits.yard_maker&&u.controllable())).take(4){
                if u.traits.yard{
                    for at in orders::building_perimeter(rules,obs,u.entity_id).into_iter()
                        .filter(|&(x,y)|obs.is_ground_walkable(x,y)).take(6){
                        rows.push(Origin{at,ty,basis:Basis::PotentialBase});
                    }
                }else if obs.is_ground_walkable(u.cell.0,u.cell.1){
                    rows.push(Origin{at:u.cell,ty,basis:Basis::PotentialBase});
                }
                if let Some(at)=brain.census.rally.filter(|&at|cell_distance(at,u.cell)<=8
                    &&obs.is_ground_walkable(at.0,at.1)&&obs.has_zone_grid()
                    &&obs.can_reach(ty.movement_zone,u.cell,at)){
                    rows.push(Origin{at,ty,basis:Basis::PotentialBase});
                }
            }
        }
    }
    rows.sort_by(|a,b|(a.basis,a.at,a.ty.id.as_str()).cmp(&(b.basis,b.at,b.ty.id.as_str())));
    rows.dedup_by(|a,b|a.at==b.at&&a.ty.id==b.ty.id&&a.basis==b.basis);
    rows.truncate(48);
    rows
}
pub(super) fn live_entry(obs:&Observation<'_>,origin:Origin<'_>,posts:&[Cell])->bool{
    obs.has_zone_grid()&&posts.iter().any(|&post|obs.is_cell_visible(post.0,post.1)
        &&obs.can_reach(origin.ty.movement_zone,origin.at,post))
}
pub(super) fn authored_entry(rules:&RuleSet,obs:&Observation<'_>,origin:Origin<'_>,site:EnemyEntity,
    visible:&[EnemyEntity])->(bool,bool){
    let zone=origin.ty.movement_zone;
    let posts=obs.authored_perimeter_for(rules,site,zone);
    let entry=obs.authored_access(zone,&[origin.at],&posts)==Access::Connected;
    let safe=entry&&visible.len()<=512&&posts.iter().any(|&post|obs.authored_reachable(zone,origin.at,post)
        &&site_risk::prospective_ground_leg(rules,obs,origin.ty,visible,origin.at,post));
    (entry,safe)
}
/// The static comparison is deliberately independent of the actual live
/// carrier quote. Ground and alternative mobility labels never mix.
pub(super) fn approach_method(rules:&RuleSet,obs:&Observation<'_>,sources:&[Origin<'_>],site:EnemyEntity)->RegionalMethod{
    if sources.is_empty(){return RegionalMethod::Unknown;}
    let mut separated=false;let mut unknown=false;let mut amphibious=false;let mut alt_unknown=false;
    let mut by_zone=std::collections::BTreeMap::<MovementZone,Vec<Cell>>::new();
    for source in sources{by_zone.entry(source.ty.movement_zone).or_default().push(source.at);}
    for (zone,origins) in by_zone{
        let posts=obs.authored_perimeter_for(rules,site,zone);
        match obs.authored_access(zone,&origins,&posts){
            Access::Connected=>return RegionalMethod::Direct,
            Access::Separated=>{
                separated=true;
                for zone in [MovementZone::Amphibious,MovementZone::AmphibiousCrusher,MovementZone::AmphibiousDestroyer]{
                    match obs.authored_access(zone,&origins,&posts){
                        Access::Connected=>amphibious=true,
                        Access::Unknown=>alt_unknown=true,
                        _=>{}
                    }
                }
            }
            Access::Unknown|Access::NoEntry=>unknown=true,
        }
    }
    if unknown||!separated{return RegionalMethod::Unknown;}
    topology::method(Access::Separated,if amphibious{Access::Connected}
        else if alt_unknown{Access::Unknown}else{Access::Separated})
}

/// A coastal observer can see a known site without walking onto its island.
/// For hidden candidates only the frozen row qualifies a waypoint; current
/// visible endpoints and native execution may independently veto it.
pub(super) fn observation_post(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,from:Cell,
    site:Cell,visible:&[EnemyEntity],mut extra:impl FnMut(Cell)->bool)->Option<Cell>{
    if visible.len()>512||ty.sight<2{return None;}
    let guns=site_risk::ProspectiveLegs::read(rules,obs,ty,visible);
    topology::observation_post(from,site,ty.sight.clamp(0,12) as u16,|at|{
        let reachable=if obs.is_cell_visible(at.0,at.1){
            obs.has_zone_grid()&&obs.can_reach(ty.movement_zone,from,at)
        }else{
            obs.authored_reachable(ty.movement_zone,from,at)
        };
        reachable&&guns.safe(from,at)&&extra(at)
    })
}
#[derive(Debug,Clone,Copy)]
pub(super) struct RegionalSite{pub target:u64,pub cell:Cell,pub method:RegionalMethod,pub value:i64}
/// Only an existing independent observer, without committing a new unit,
/// can turn one unreachable authored opportunity into a regional survey.
pub(super) fn regional_survey(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    sites:&[RegionalSite],assets:&[Asset],visible:&[EnemyEntity],opening:bool,preferred:Option<u64>,excluded:impl Fn(u64)->bool)->Option<u64>{
    let scouts:Vec<_>=brain.census.units.iter().filter(|u|u.traits.scout&&u.controllable()&&physical(obs,u)
        &&u.health_permille>=700&&!obs.owned_by_hand(u.entity_id)
        &&brain.tasking.goal(u.entity_id).is_none_or(|g|match g{
            vera20k_skylyn_core::decision::Goal::Survey=>obs.attack_target(u.entity_id).is_none(),
            vera20k_skylyn_core::decision::Goal::SurveyAsset(id)=>preferred==Some(id),
            _=>false,
        })).take(6).collect();
    if scouts.is_empty(){return None;}
    if opening&&scouts.len()<2&&assets.iter().any(|a|a.entry_candidate&&a.risk_known_acceptable
        &&a.kind==AssetKind::Income&&a.own_net.is_some_and(|m|m.low()>0)){return None;}
    let mut candidates:Vec<_>=sites.iter().filter(|s|matches!(s.method,RegionalMethod::AmphibiousCandidate|RegionalMethod::AirCandidate)
        &&s.value>0&&!excluded(s.target)&&!obs.is_cell_visible(s.cell.0,s.cell.1)).collect();
    candidates.sort_by_key(|s|(preferred!=Some(s.target),std::cmp::Reverse(s.value),s.target));
    candidates.into_iter().take(6).find_map(|s|scouts.iter().any(|u|
        obs.object_type(rules,u.type_id).is_some_and(|ty|observation_post(rules,obs,ty,u.cell,s.cell,visible,|_|true).is_some()))
        .then_some(s.target))
}


/// Conditional opening shape from possible launch markers, never active
/// enemy positions. The representative Normal row is not a claim that
/// every future combat type shares its mobility or combat advantage.
pub(super) fn opening_layout(brain:&AssistBrain,obs:&Observation<'_>)->Option<topology::OpeningShape>{
    let map=obs.initial_map_intel()?;
    let base=brain.census.base_cell.or(brain.census.rally)?;
    let zone=MovementZone::Normal;
    let nearest=map.launch_markers.iter().copied().min_by_key(|&p|(cell_distance(base,p),p))
        .filter(|&p|cell_distance(base,p)<=12)?;
    let mut origins=Vec::new();
    if let Some(at)=brain.census.rally.filter(|&at|cell_distance(at,base)<=12&&obs.authored_region(zone,at).is_some()){
        origins.push(at);
    }
    for u in brain.census.units.iter().filter(|u|u.controllable()&&physical(obs,u)
        &&matches!(u.slot,Slot::Infantry|Slot::Vehicle)&&cell_distance(base,u.cell)<=12
        &&obs.authored_region(zone,u.cell).is_some()).take(8){
        origins.push(u.cell);
    }
    if origins.is_empty()&&obs.authored_region(zone,nearest).is_some(){origins.push(nearest);}
    let routes:Vec<_>=map.launch_markers.iter().filter(|&&at|at!=nearest).map(|&at|{
        // A blocked marker may have nearby valid starting ground; no radius
        // jump across a known barrier when the marker itself is passable.
        let posts=if obs.authored_region(zone,at).is_some(){vec![at]}else{
            let mut posts=Vec::new();
            for (dx,dy) in [(1i32,0),(-1,0),(0,1),(0,-1)]{
                if let (Ok(x),Ok(y))=(u16::try_from(i32::from(at.0)+dx),u16::try_from(i32::from(at.1)+dy)){
                    if obs.authored_region(zone,(x,y)).is_some(){posts.push((x,y));}
                }
            }
            posts
        };
        // If a blocked marker touches multiple regions its exit is ambiguous.
        let regions=posts.iter().filter_map(|&p|obs.authored_region(zone,p)).collect::<std::collections::BTreeSet<_>>();
        let access=if regions.len()!=1{Access::Unknown}else{obs.authored_access(zone,&origins,&posts)};
        topology::LaunchRoute{marker:at,access,distance:cell_distance(base,at).max(0) as u32}
    }).collect();
    (!routes.is_empty()).then(||topology::opening_shape(&routes))
}
