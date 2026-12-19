//! AP035 native L0 adapter. Portable memory stores only facts that were
//! actually observed. The host revalidates current terrain and local risk.
use crate::{rules::ruleset::RuleSet,sim::control::observation::{EnemyEntity,Observation}};
use vera20k_skylyn_core::{asset_memory::{Cell,Memory},decision::Asset};
pub(super) use vera20k_skylyn_core::asset_memory::Sighting;
use super::{advance::cell_distance,census::Unit,orders,safety};

#[derive(Debug,Default)]
pub(super) struct State{memory:Memory}
impl State{
    pub(super) fn update(&mut self,obs:&Observation<'_>,fresh:Vec<Sighting>)->Vec<Asset>{
        self.memory.update(obs.tick(),fresh,|id,cell|
            obs.owns_object(id)||obs.is_cell_visible(cell.0,cell.1))
    }
    pub(super) fn remembered(&self,obs:&Observation<'_>,target:u64)->Option<&Sighting>{
        self.memory.remembered(obs.tick(),target,|id,cell|
            obs.owns_object(id)||obs.is_cell_visible(cell.0,cell.1))
    }
}

/// A remembered perimeter is a navigation hypothesis only. Recheck current
/// terrain and actor-specific *observed* fire before every approach request.
pub(super) fn approach(state:&State,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    target:u64,visible:&[EnemyEntity])->Option<Cell>{
    let sight=state.remembered(obs,target)?;
    let id=u.entity_id;
    sight.posts.iter().copied().filter(|&(x,y)|obs.is_ground_walkable(x,y)
        &&orders::reachable(rules,obs,id,(x,y))
        &&safety::capture_leg_safe(rules,obs,id,u.cell,(x,y),visible))
        .min_by_key(|&at|(cell_distance(u.cell,at),at))
}
