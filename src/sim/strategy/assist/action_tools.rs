//! Native L0 adapter for known-world movement quotes. This module never
//! issues commands. L3 chooses a waypoint; L4/native admission revalidates it.
use crate::{rules::ruleset::RuleSet,sim::control::observation::{EnemyEntity,Observation}};
use vera20k_skylyn_core::knowledge::{navigation::{self,Cell,Status},QueryBudget};
use super::{census::Unit,orders,safety};
/// Local detours are intentionally small. Native Move still owns movement;
/// a safe grid prefix is not a guarantee of the native route.
pub(super) fn capture_detour(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    posts:&[Cell],visible:&[EnemyEntity],excluded:Option<Cell>)->Option<(Cell,u64)>{
    if visible.len()>512{return None;}
    let id=u.entity_id;let from=u.cell;
    let risk=safety::CaptureRisk::read(rules,obs,id,from,visible);
    let targets:Vec<_>=posts.iter().copied().filter(|&(x,y)|obs.is_cell_visible(x,y)
        &&obs.is_ground_walkable(x,y)&&orders::reachable(rules,obs,id,(x,y))).take(32).collect();
    let route=navigation::search(from,&targets,&mut QueryBudget::new(1800),|a,b|{
        (Some(b)!=excluded&&obs.is_cell_in_playfield(b.0,b.1)&&obs.is_cell_visible(b.0,b.1)
            &&obs.is_ground_walkable(b.0,b.1)&&risk.route(a,b)).then_some(1)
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
        if !risk.route(from,at){break;}
        post=at;
    }
    orders::reachable(rules,obs,id,post).then_some((post,route.cost))
}
