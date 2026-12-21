//! Native L0 adapter for standoff work. A rule-compatible weapon and a
//! currently observed safe annulus are independent of direct-fire DPS.
use crate::{rules::{object_type::{ObjectCategory,ObjectType},ruleset::RuleSet},
    sim::control::observation::{Engage,Observation,EnemyEntity}};
use vera20k_skylyn_core::knowledge::siege::Annulus;
use super::{AssistBrain,advance::cell_distance,census::Unit,orders,safety,siege_counter};
type Cell=(u16,u16);

fn target<'a>(rules:&'a RuleSet,obs:&Observation<'_>,id:u64)->Option<&'a ObjectType>{
    if !obs.visible_enemy_contains(id)||!obs.is_hostile(id)||obs.visible_enemy_invulnerable(id){return None;}
    let ty=obs.entity_type(rules,id)?;
    (ty.category==ObjectCategory::Building).then_some(ty)
}
fn ring(rules:&RuleSet,ty:&ObjectType,victim:&ObjectType,w:&crate::rules::weapon_type::WeaponType)->Option<Annulus>{
    if ty.gunner||ty.naval||ty.speed<=0||ty.spawned||w.never_use||w.suicide||w.damage<=0
        ||siege_counter::max_range_cells(w)<7
        ||!rules.weapon_projectile(w).is_some_and(|p|p.ag)
        ||!siege_counter::effective_ground_warhead(rules,ty,w,victim){return None;}
    Annulus::from_range(w.minimum_range_leptons,w.range_leptons,crate::util::lepton::LEPTONS_PER_CELL_I32)
}
pub(super) fn product_ring(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,id:u64)->Option<Annulus>{
    let victim=target(rules,obs,id)?;
    (0..ty.weapon_record_count()).filter_map(|i|ring(rules,ty,victim,rules.weapon(ty.weapon_at(i)?)?))
        .max_by_key(|r|(r.outer,-r.inner))
}
fn actor_ring(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,id:u64)->Option<Annulus>{
    if obs.is_deployed(u.entity_id)||!obs.can_hurt(rules,u.entity_id,id){return None;}
    let ty=obs.object_type(rules,u.type_id)?;
    let victim=target(rules,obs,id)?;
    (0..ty.weapon_record_count()).filter_map(|i|ring(rules,ty,victim,obs.observed_actor_weapon(rules,u.entity_id,i)?))
        .max_by_key(|r|(r.outer,-r.inner))
}
pub(super) fn compatible(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,id:u64)->bool{
    (!missile_launcher(rules,obs,u.entity_id)||value(rules,obs,id).is_some())&&actor_ring(rules,obs,u,id).is_some()
}
/// Prospective route: use a conservative all-ground threat envelope. No
/// damage prediction for a future actor, nor a hidden producer assumption.
pub(super) fn product_post(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,id:u64,from:Cell)->Option<Cell>{
    let r=product_ring(rules,obs,ty,id)?;
    let at=obs.observed_object_cell(id)?;
    if !obs.has_zone_grid(){return None;}
    let visible:Vec<_>=obs.visible_enemy_entities().take(513).collect();
    if visible.len()>512{return None;}
    let danger=super::site_risk::ProspectiveLegs::read(rules,obs,ty,&visible);
    let guns:Vec<_>=visible.into_iter().filter_map(|e|{
        let t=obs.object_type(rules,e.type_id)?;
        if t.category==ObjectCategory::Building&&!obs.visible_enemy_building_operational(rules,e.entity_id){return None;}
        let reach=siege_counter::ground_reach(rules,t).max(super::tactics::actor_control_reach(rules,obs,e.entity_id).unwrap_or(0));
        (reach>0).then_some(safety::Envelope{at:e.cell,reach:reach.saturating_add(1)})
    }).collect();
    r.posts(at).filter(|&p|obs.is_cell_visible(p.0,p.1)&&obs.is_ground_walkable(p.0,p.1)
        &&obs.can_reach(ty.movement_zone,from,p)&&danger.safe(from,p)&&safety::safe_leg(&guns,from,p,false))
        .min_by_key(|&p|(cell_distance(from,p),p))
}
pub(super) fn safe_here(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,visible:&[EnemyEntity])->bool{
    visible.len()<=512&&safety::safe_attack_leg(rules,obs,u,u.cell,visible)
}
pub(super) fn ready(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,id:u64,visible:&[EnemyEntity])->bool{
    u.health_permille>=550&&(!missile_launcher(rules,obs,u.entity_id)||value(rules,obs,id).is_some())&&actor_ring(rules,obs,u,id).is_some()&&obs.engage(rules,u.entity_id,id)==Engage::Ready
        &&safe_here(rules,obs,u,visible)
}
/// Only a stationary launcher in the known safe annulus may wait for its
/// own pool. Out-of-range is not a reload and never bypasses native range.
pub(super) fn waiting_at_post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,id:u64)->bool{
    missile_launcher(rules,obs,u.entity_id)&&value(rules,obs,id).is_some()
        &&obs.engage(rules,u.entity_id,id)==Engage::Cannot
        &&obs.observed_object_cell(id).is_some_and(|at|
            actor_ring(rules,obs,u,id).is_some_and(|r|r.contains(u.cell,at)))
        &&matches!(obs.own_missile_activity(u.entity_id,id),
            vera20k_skylyn_core::knowledge::effects::Activity::Missile{..})
}
pub(super) fn post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,id:u64,visible:&[EnemyEntity],excluded:Option<Cell>)->Option<Cell>{
    if missile_launcher(rules,obs,u.entity_id)&&value(rules,obs,id).is_none(){return None;}
    let ring=actor_ring(rules,obs,u,id)?;
    let at=obs.observed_object_cell(id)?;
    if !obs.has_zone_grid()||!safe_here(rules,obs,u,visible){return None;}
    let guns=safety::envelopes(rules,obs,u.entity_id,visible,true);
    let valid=|p:Cell|Some(p)!=excluded&&p!=u.cell&&ring.contains(p,at)
        &&obs.is_cell_visible(p.0,p.1)&&obs.is_ground_walkable(p.0,p.1)
        &&orders::reachable(rules,obs,u.entity_id,p)&&safety::safe_leg(&guns,u.cell,p,false);
    obs.destination(u.entity_id).filter(|&p|valid(p)).or_else(||
        ring.posts(at).filter(|&p|valid(p)).min_by_key(|&p|(cell_distance(u.cell,p),p)))
}
/// Missile spawners must not fall through to a native remote chase when
/// allocated as ordinary combat stock or left without a duty.
pub(super) fn missile_type(rules:&RuleSet,ty:&ObjectType)->bool{
    ty.spawns.as_deref().is_some_and(|s|rules.missile_spawn.family_of(s).is_some())
}
pub(super) fn missile_launcher(rules:&RuleSet,obs:&Observation<'_>,id:u64)->bool{
    obs.entity_type(rules,id).is_some_and(|ty|missile_type(rules,ty))
}

pub(super) fn value(rules:&RuleSet,obs:&Observation<'_>,id:u64)
    ->Option<vera20k_skylyn_core::knowledge::siege::TargetValue>{
    let ty=target(rules,obs,id)?;
    if orders::public_map_technology(ty){return None;}
    vera20k_skylyn_core::knowledge::siege::target_value(true,
        ty.super_weapon.is_some()||ty.super_weapon2.is_some(),
        siege_counter::dangerous_battery(rules,ty)&&obs.visible_enemy_building_operational(rules,id),
        ty.construction_yard||ty.factory_type().is_some(),
        ty.resource_destination||ty.produce_cash_amount>0,
        ty.power>0||ty.radar||ty.tech_level>=7)
}

/// A bounded read-only quote for otherwise flexible physical launchers.
/// It can nominate one exact stock-only objective alongside a conventional
/// front, not authorize new spending or claim an allocation.
pub(super) fn stock_breach(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity])->Option<vera20k_skylyn_core::decision::Need>{
    use vera20k_skylyn_core::{decision::{self,Goal},knowledge::siege::target_rank};
    if visible.len()>512{return None;}
    let now=obs.tick();
    let stock:Vec<_>=brain.census.units.iter().filter(|u|
        super::regional_advantage::usable(brain,obs,u)&&missile_launcher(rules,obs,u.entity_id)
        &&brain.tasking.goal(u.entity_id).is_none_or(|g|matches!(g,
            Goal::Breach(_)|Goal::Muster|Goal::MobileStandby|Goal::Reserve))
        &&!brain.director.l1.reserved_front_stock(u.entity_id))
        .take(8).collect();
    if stock.is_empty(){return None;}
    let mut contacts:Vec<_>=visible.iter().filter_map(|&e|{
        let v=value(rules,obs,e.entity_id)?;
        if brain.director.l1.goal_paused(now,Goal::Breach(e.entity_id))
            ||orders::active_capture_prize(brain,rules,obs,e){return None;}
        let distance=stock.iter().map(|u|cell_distance(u.cell,e.cell)).min()?;
        if distance>40{return None;}
        let continuing=stock.iter().any(|u|brain.tasking.matches(u.entity_id,Goal::Breach(e.entity_id)));
        Some((std::cmp::Reverse(continuing),std::cmp::Reverse(v),distance,e.entity_id))
    }).collect();
    contacts.sort_unstable();
    let mut best=None;
    for (continuing,v,_,id) in contacts.into_iter().take(12){
        let need=decision::stock_breach_need(id,1)?;
        let mut count=0usize;let mut fire=0usize;let mut distance=i32::MAX;
        for u in &stock{
            if !super::supply::stock_qualified(brain,rules,obs,need,u,visible){continue;}
            let ready=ready(rules,obs,u,id,visible)
                ||(waiting_at_post(rules,obs,u,id)&&safe_here(rules,obs,u,visible));
            let leg=if ready{Some(0)}else{post(rules,obs,u,id,visible,None)
                .map(|p|cell_distance(u.cell,p))};
            if let Some(leg)=leg{count+=1;fire+=if ready{1}else{0};distance=distance.min(leg);}
        }
        if count==0{continue;}
        let rank=target_rank(continuing.0,v.0,fire,count,distance,id);
        if best.as_ref().is_none_or(|(old,_)|rank>*old){
            best=Some((rank,decision::stock_breach_need(id,count as u32)?));
        }
    }
    best.map(|(_,need)|need)
}
