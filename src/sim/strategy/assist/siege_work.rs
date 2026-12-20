//! Native L0 adapter for standoff work. A rule-compatible weapon and a
//! currently observed safe annulus are independent of direct-fire DPS.
use crate::{rules::{object_type::{ObjectCategory,ObjectType},ruleset::RuleSet},
    sim::control::observation::{Engage,Observation,EnemyEntity}};
use vera20k_skylyn_core::knowledge::siege::Annulus;
use super::{advance::cell_distance,census::Unit,orders,safety,siege_counter};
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
    actor_ring(rules,obs,u,id).is_some()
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
    u.health_permille>=550&&actor_ring(rules,obs,u,id).is_some()&&obs.engage(rules,u.entity_id,id)==Engage::Ready
        &&safe_here(rules,obs,u,visible)
}
/// Only a stationary launcher in the known safe annulus may wait for its
/// own pool. Out-of-range is not a reload and never bypasses native range.
pub(super) fn waiting_at_post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,id:u64)->bool{
    missile_launcher(rules,obs,u.entity_id)
        &&obs.engage(rules,u.entity_id,id)==Engage::Cannot
        &&obs.observed_object_cell(id).is_some_and(|at|
            actor_ring(rules,obs,u,id).is_some_and(|r|r.contains(u.cell,at)))
        &&matches!(obs.own_missile_activity(u.entity_id,id),
            vera20k_skylyn_core::knowledge::effects::Activity::Missile{..})
}
pub(super) fn post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,id:u64,visible:&[EnemyEntity],excluded:Option<Cell>)->Option<Cell>{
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
pub(super) fn missile_launcher(rules:&RuleSet,obs:&Observation<'_>,id:u64)->bool{
    obs.entity_type(rules,id).is_some_and(|ty|ty.spawns.as_deref()
        .is_some_and(|s|rules.missile_spawn.family_of(s).is_some()))
}
