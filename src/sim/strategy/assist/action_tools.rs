//! Native L0 adapter for known-world movement quotes. This module never
//! issues commands. L3 chooses a waypoint; L4/native admission revalidates it.
use crate::{rules::ruleset::RuleSet,sim::control::observation::{EnemyEntity,Observation}};
use vera20k_skylyn_core::knowledge::{navigation::{self,Cell,Status},QueryBudget};
use super::{census::Unit,orders,safety};
/// Local detours are intentionally small. Native Move still owns movement;
/// a safe grid prefix is not a guarantee of the native route.
pub(super) fn capture_detour(director:&safety::Director,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    posts:&[Cell],visible:&[EnemyEntity],excluded:Option<Cell>)->Option<(Cell,u64)>{
    if visible.len()>512{return None;}
    let id=u.entity_id;let from=u.cell;
    let risk=safety::CaptureRisk::with_control(director,rules,obs,id,from,visible);
    let targets:Vec<_>=posts.iter().copied().filter(|&(x,y)|obs.is_cell_visible(x,y)
        &&obs.is_ground_walkable(x,y)&&orders::reachable(rules,obs,id,(x,y))).take(32).collect();
    let route=navigation::search(from,&targets,&mut QueryBudget::new(1800),|a,b|{
        (Some(b)!=excluded&&obs.is_cell_in_playfield(b.0,b.1)&&obs.is_cell_visible(b.0,b.1)
            &&obs.is_ground_walkable(b.0,b.1)&&risk.route(a,b)
            &&director.specialist_route(false,a,b)).then_some(1)
    });
    if route.status!=Status::Reached{return None;}
    // Use a short straight prefix (rather than cut corners through blocked
    // cells), and keep the original capture target separate from this move.
    let mut first=route.cells.iter().skip(1).copied();
    let mut post=first.next()?;
    let dx=i32::from(post.0)-i32::from(from.0);
    let dy=i32::from(post.1)-i32::from(from.1);
    for at in first.take(4){
        if i32::from(at.0)-i32::from(post.0)!=dx||i32::from(at.1)-i32::from(post.1)!=dy{break;}
        if !risk.route(from,at)||!director.specialist_route(false,from,at){break;}
        post=at;
    }
    (orders::reachable(rules,obs,id,post)&&risk.route(from,post)
        &&director.specialist_route(false,from,post)).then_some((post,route.cost))
}

/// Type speed is a native conversion, but terrain/turns and the actual
/// route remain unknown. Expose a conditional interval, not a promised ETA.
pub(super) fn travel_time(ty:&crate::rules::object_type::ObjectType,from:Cell,to:Cell)->Option<vera20k_skylyn_core::knowledge::time::TickRange>{
    let dx=u64::from(from.0.abs_diff(to.0));
    let dy=u64::from(from.1.abs_diff(to.1));
    let per=crate::util::lepton::LEPTONS_PER_CELL_I32 as u64;
    let speed=crate::util::fixed_math::ra2_speed_to_leptons_per_frame(ty.speed).max(0) as u64;
    vera20k_skylyn_core::knowledge::time::conditional_leg(dx.max(dy).saturating_mul(per),
        dx.saturating_add(dy).saturating_mul(per),speed)
}
/// A distance-only quote when a regional assessment intentionally does
/// not export the native candidate cell. Use a diagonal upper proxy.
pub(super) fn travel_cells(ty:&crate::rules::object_type::ObjectType,cells:u32)
    ->Option<vera20k_skylyn_core::knowledge::time::TickRange>{
    let distance=u64::from(cells).saturating_mul(crate::util::lepton::LEPTONS_PER_CELL_I32 as u64);
    let speed=crate::util::fixed_math::ra2_speed_to_leptons_per_frame(ty.speed).max(0) as u64;
    vera20k_skylyn_core::knowledge::time::conditional_leg(distance,distance.saturating_mul(2),speed)
}

/// Known line occupancy; not a promised native completion date.
pub(super) fn production_wait(rules:&RuleSet,obs:&Observation<'_>,ty:&crate::rules::object_type::ObjectType)->Option<u64>{
    let line=crate::sim::production::category_for_object(ty);
    let Some(f)=obs.factory_line(line)else{return Some(0);};
    if f.suspended{return None;}
    let Some(id)=f.product else{return (f.queued==0).then_some(0);};
    let product=obs.object_type(rules,id)?;
    let ticks=u64::try_from(obs.base_build_ticks(rules,product)).ok()?.max(1);
    Some(ticks.saturating_mul(1u64.saturating_add(f.queued as u64)))
}
