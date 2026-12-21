//! AP061 native geometry/evidence adapter. The only new operation is delivery
//! of existing engineer stock to an observed passive asset. No buying,
//! opportunistic boarding, or offensive unload. L1 owns the exact plan; L2
//! owns both leases; L3 owns the portable journey; native rules own orders.
use std::cmp::Reverse;
use crate::{rules::ruleset::RuleSet,sim::control::{Goal as Native,observation::{EnemyEntity,Observation}}};
use vera20k_skylyn_core::{decision::{Asset,AssetKind,Goal},knowledge::transport::{Cell,Evidence,Plan,Stage}};
use super::{AssistBrain,advance::cell_distance,orders,safety,site_risk};

pub(super) fn actor_for(plan:Plan,goal:Goal)->Option<u64>{
    match goal{
        Goal::FerryPassenger(t) if t==plan.target=>Some(plan.passenger),
        Goal::FerryCarrier(t) if t==plan.target=>Some(plan.carrier),
        _=>None,
    }
}
pub(super) fn is_ferry(goal:Goal)->bool{matches!(goal,Goal::FerryPassenger(_)|Goal::FerryCarrier(_))}
fn alive(obs:&Observation<'_>,actor:u64)->bool{
    obs.owns_object(actor)&&!obs.owned_by_hand(actor)&&obs.health(actor).is_some_and(|hp|hp>0)
}
pub(super) fn stock(obs:&Observation<'_>,plan:Plan,goal:Goal,actor:u64)->bool{
    actor_for(plan,goal)==Some(actor)&&alive(obs,actor)
        &&(obs.observed_object_cell(actor).is_some()
            ||actor==plan.passenger&&obs.inside_transport(actor)==Some(plan.carrier))
}
fn site(rules:&RuleSet,obs:&Observation<'_>,id:u64)->Option<EnemyEntity>{
    if !obs.visible_passive_structure(id)||obs.owns_object(id){return None;}
    obs.engineering_sites(rules).find_map(|(e,repair)|
        (!repair&&e.entity_id==id&&obs.is_cell_visible(e.cell.0,e.cell.1)).then_some(e))
}
fn idle(brain:&AssistBrain,obs:&Observation<'_>,id:u64,passenger:bool)->bool{
    alive(obs,id)&&brain.census.unit(id).is_some_and(|u|u.controllable()&&!u.in_service()
        &&u.health_permille>=650&&!brain.census.exclusive.contains(&id)
        &&!brain.census.factory_handoffs.contains_key(&id))
        &&brain.tracked.tasks.get(id).is_none()&&obs.attack_target(id).is_none()
        &&brain.tasking.goal(id).is_none_or(|g|if passenger{g==Goal::EngineerStandby}else{g==Goal::MobileStandby})
        &&brain.procurement.stock_lease(id).is_none_or(|lease|
            brain.director.l1.council().demand(obs.tick(),if passenger{Goal::EngineerStandby}else{Goal::MobileStandby})==Some(lease.demand))
}
fn walking_distance(a:Cell,b:Cell)->u32{u32::from(a.0.abs_diff(b.0))+u32::from(a.1.abs_diff(b.1))}
fn post(obs:&Observation<'_>,cell:Cell)->bool{
    obs.is_cell_visible(cell.0,cell.1)&&obs.is_cell_in_playfield(cell.0,cell.1)&&obs.is_ground_walkable(cell.0,cell.1)
}
fn leg(rules:&RuleSet,obs:&Observation<'_>,id:u64,from:Cell,to:Cell,visible:&[EnemyEntity])->bool{
    safety::safe_leg(&safety::envelopes(rules,obs,id,visible,true),from,to,false)
}
pub(super) fn live(rules:&RuleSet,obs:&Observation<'_>,plan:Plan)->bool{
    obs.forces_enabled()&&obs.tick()<plan.until&&alive(obs,plan.passenger)&&alive(obs,plan.carrier)
        &&site(rules,obs,plan.target).is_some()
}
fn safe_route(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,plan:Plan,visible:&[EnemyEntity])->bool{
    if visible.len()>512||!live(rules,obs,plan){return false;}
    let Some(person)=obs.entity_type(rules,plan.passenger)else{return false;};
    let Some(boat)=obs.entity_type(rules,plan.carrier)else{return false;};
    let Some(mode)=orders::ferry_mode(rules,boat)else{return false;};
    let Some(at)=obs.observed_object_cell(plan.carrier)else{return false;};
    let Some(target)=site(rules,obs,plan.target)else{return false;};
    if !person.engineer||!post(obs,plan.pickup)||!post(obs,plan.landing)
        ||!site_risk::capture_site_safe(&brain.census,rules,obs,plan.target,visible)
        ||!orders::building_perimeter_reachable(rules,obs,person.movement_zone,plan.landing,plan.target)
        ||!site_risk::ProspectiveLegs::read(rules,obs,person,visible).safe(plan.landing,target.cell){return false;}
    let boarded=obs.inside_transport(plan.passenger)==Some(plan.carrier);
    if boarded {
        orders::ferry_reachable(obs,boat,mode,at,plan.landing)&&leg(rules,obs,plan.carrier,at,plan.landing,visible)
    }else{
        let Some(from)=obs.observed_object_cell(plan.passenger)else{return false;};
        // The post-unload witness must not require connectivity back to the old island.
        if walking_distance(from,plan.landing)<=4&&orders::building_perimeter_reachable(rules,obs,person.movement_zone,from,plan.target){
            return leg(rules,obs,plan.passenger,from,target.cell,visible);
        }
        obs.can_enter_transport(rules,plan.passenger,plan.carrier)
            &&obs.can_reach(person.movement_zone,from,plan.pickup)
            &&orders::ferry_reachable(obs,boat,mode,at,plan.pickup)
            &&orders::ferry_reachable(obs,boat,mode,plan.pickup,plan.landing)
            &&leg(rules,obs,plan.passenger,from,plan.pickup,visible)
            &&leg(rules,obs,plan.carrier,at,plan.pickup,visible)
            &&leg(rules,obs,plan.carrier,plan.pickup,plan.landing,visible)
    }
}
pub(super) fn quote(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,assets:&[Asset],
    visible:&[EnemyEntity],excluded:impl Fn(u64)->bool)->Option<Plan>{
    if !obs.forces_enabled()||!obs.has_zone_grid()||visible.len()>512{return None;}
    if assets.iter().any(|a|a.kind==AssetKind::Income&&a.entry_candidate&&a.risk_known_acceptable
        &&a.own_net.is_some_and(|m|m.low()>0)
        &&brain.director.l1.council().demand(obs.tick(),Goal::Capture(a.target)).is_none()){
        return None;
    }
    let mut prizes:Vec<_>=assets.iter().filter(|a|!a.authored&&!a.remembered&&!a.entry_candidate
        &&!a.contestable&&!excluded(a.target)
        &&(a.kind==AssetKind::ImmediateCapability||a.kind==AssetKind::Income&&a.own_net.is_some_and(|m|m.low()>0)))
        .collect();
    prizes.sort_by_key(|a|(a.kind!=AssetKind::Income,Reverse(a.own_net.map_or(0,|m|m.low())),a.distance,a.target));
    let engineers:Vec<_>=brain.census.units.iter().filter(|u|u.traits.engineer&&idle(brain,obs,u.entity_id,true)).take(3).collect();
    let carriers:Vec<_>=brain.census.units.iter().filter(|u|idle(brain,obs,u.entity_id,false)
        &&obs.passengers(u.entity_id)==0&&obs.entity_type(rules,u.entity_id).is_some_and(|ty|
            matches!(orders::ferry_mode(rules,ty),Some(orders::FerryMode::Air|orders::FerryMode::Sea)))).take(3).collect();
    let mut probes=0;
    for a in prizes.into_iter().take(4){
        let Some(e)=site(rules,obs,a.target)else{continue;};
        let mut best=None;
        for person in &engineers{
            let Some(ty)=obs.entity_type(rules,person.entity_id)else{continue;};
            if orders::building_perimeter_reachable(rules,obs,ty.movement_zone,person.cell,a.target){continue;}
            for boat in &carriers{
                if probes>=12{break;}probes+=1;
                if !obs.can_enter_transport(rules,person.entity_id,boat.entity_id){continue;}
                let Some((pickup,landing))=orders::ferry_destination(brain,rules,obs,person.entity_id,boat.entity_id,boat.cell,e,true,visible)else{continue;};
                let p=Plan{target:a.target,passenger:person.entity_id,carrier:boat.entity_id,pickup,landing,
                    started:obs.tick(),until:obs.tick().saturating_add(1800)};
                if pickup==person.cell||!safe_route(brain,rules,obs,p,visible){continue;}
                let score=(cell_distance(person.cell,pickup).max(cell_distance(boat.cell,pickup))
                    +cell_distance(pickup,landing)+cell_distance(landing,e.cell),p.passenger,p.carrier);
                if best.as_ref().is_none_or(|(old,_)|score<*old){best=Some((score,p));}
            }
        }
        if let Some((_,p))=best{return Some(p);}
    }
    None
}
pub(super) fn evidence(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,plan:Plan,visible:&[EnemyEntity])->Evidence{
    let leased=|actor,goal|brain.procurement.stock_lease(actor).is_some_and(|l|
        brain.director.l1.council().demand(obs.tick(),goal)==Some(l.demand));
    let passenger=obs.observed_object_cell(plan.passenger).filter(|_|obs.inside_transport(plan.passenger).is_none());
    let aboard=obs.inside_transport(plan.passenger)==Some(plan.carrier);
    Evidence{live:live(rules,obs,plan),safe:safe_route(brain,rules,obs,plan,visible),
        leases:leased(plan.passenger,Goal::FerryPassenger(plan.target))&&leased(plan.carrier,Goal::FerryCarrier(plan.target)),
        passenger,carrier:obs.observed_object_cell(plan.carrier),aboard,
        exact_manifest:aboard&&obs.passengers(plan.carrier)==1,empty:obs.passengers(plan.carrier)==0,
        landed_route:passenger.is_some_and(|at|obs.entity_type(rules,plan.passenger).is_some_and(|ty|
            orders::building_perimeter_reachable(rules,obs,ty.movement_zone,at,plan.target)
                &&obs.can_take_building(rules,plan.passenger,plan.target)))}
}
// The same evidence gate is repeated at the final native boundary. It
// prevents a stale planned Move/Enter/Unload from winning after a change.
pub(super) fn command(plan:Plan,stage:Stage,e:Evidence,actor:u64)->Option<Native>{
    if !e.live||!e.safe||!e.leases{return None;}
    match (stage,actor){
        (Stage::Gather,id) if e.empty&&!e.aboard&&id==plan.carrier
            &&e.carrier.is_some_and(|at|at!=plan.pickup)=>Some(Native::Move{cell:plan.pickup}),
        (Stage::Board,id) if id==plan.passenger&&e.empty&&!e.aboard&&e.carrier==Some(plan.pickup)
            &&e.passenger.is_some()=>Some(Native::Enter{target:plan.carrier}),
        (Stage::Transit,id) if id==plan.carrier&&e.exact_manifest&&e.aboard&&e.carrier!=Some(plan.landing)=>
            Some(Native::Move{cell:plan.landing}),
        (Stage::Unload,id) if id==plan.carrier&&e.exact_manifest&&e.aboard&&e.carrier==Some(plan.landing)=>Some(Native::Unload),
        _=>None,
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests{
    use super::*;
    fn plan()->Plan{Plan{target:1,passenger:2,carrier:3,pickup:(5,5),landing:(20,20),started:0,until:1800}}
    fn evidence()->Evidence{Evidence{live:true,safe:true,leases:true,passenger:Some((5,6)),
        carrier:Some((5,5)),aboard:false,exact_manifest:false,empty:true,landed_route:false}}
    #[test]
    fn exact_roles_and_manifest_gate_native_orders(){
        let p=plan();let mut e=evidence();
        assert_eq!(command(p,Stage::Board,e,2),Some(Native::Enter{target:3}));
        assert_eq!(command(p,Stage::Board,e,3),None);
        assert_eq!(command(p,Stage::Transit,e,3),None);
        e.aboard=true;e.empty=false;e.exact_manifest=true;
        assert_eq!(command(p,Stage::Transit,e,3),Some(Native::Move{cell:(20,20)}));
        assert_eq!(command(p,Stage::Unload,e,3),None);
        e.carrier=Some((20,20));
        assert_eq!(command(p,Stage::Unload,e,3),Some(Native::Unload));
        e.exact_manifest=false;
        assert_eq!(command(p,Stage::Unload,e,3),None);
        e.exact_manifest=true;e.leases=false;
        assert_eq!(command(p,Stage::Unload,e,3),None);
    }
}
