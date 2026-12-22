//! AP035 native L0 adapter. Portable memory stores only facts that were
//! actually observed. The host revalidates current terrain and local risk.
use crate::{rules::ruleset::RuleSet,sim::control::observation::{EnemyEntity,Observation}};
use vera20k_skylyn_core::{asset_memory::{Cell,Memory},decision::Asset};
pub(super) use vera20k_skylyn_core::asset_memory::Sighting;
use super::{advance::cell_distance,census::Unit,orders,safety};

#[derive(Debug,Default)]
pub(super) struct State{
    memory:Memory,
    // Index the frozen initially passive map once. Removal is irreversible:
    // once the authored cell is seen it becomes a current/remembered matter,
    // never again an unrefuted initial opportunity.
    pending:std::collections::BTreeMap<u64,EnemyEntity>,
    loaded:bool,
}
impl State{
    pub(super) fn refresh_map(&mut self,obs:&Observation<'_>){
        if !self.loaded{
            let Some(map)=obs.initial_map_intel()else{return;};
            self.pending=map.buildings.iter().filter(|b|b.initially_passive)
                .map(|b|(b.site.entity_id,b.site)).collect();
            self.loaded=true;
        }
        self.pending.retain(|&id,e|!obs.owns_object(id)&&!obs.is_cell_visible(e.cell.0,e.cell.1));
    }
    pub(super) fn prior(&self,obs:&Observation<'_>,target:u64)->Option<EnemyEntity>{
        if obs.owns_object(target){return None;}
        let e=if self.loaded{*self.pending.get(&target)?}else{
            obs.initial_map_intel()?.buildings.iter().find(|b|b.initially_passive&&b.site.entity_id==target)?.site
        };
        (!obs.is_cell_visible(e.cell.0,e.cell.1)).then_some(e)
    }
    /// Coordinate-only hypothesis. Neither source authorizes native Capture.
    pub(super) fn hypothesis(&self,rules:&RuleSet,obs:&Observation<'_>,target:u64)->Option<(Cell,Vec<Cell>)>{
        if let Some(s)=self.remembered(obs,target){return Some((s.cell,s.posts.clone()));}
        let e=self.prior(obs,target)?;
        Some((e.cell,obs.authored_perimeter(rules,e)))
    }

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
    approach_except(state,rules,obs,u,target,visible,None)
}
pub(super) fn approach_except(state:&State,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    target:u64,visible:&[EnemyEntity],excluded:Option<Cell>)->Option<Cell>{
    let id=u.entity_id;
    let ty=obs.object_type(rules,u.type_id)?;
    if !obs.has_zone_grid()||visible.len()>512{return None;}
    let prior=state.prior(obs,target);
    let posts=if let Some(site)=prior{obs.authored_perimeter_for(rules,site,ty.movement_zone)}
        else{state.hypothesis(rules,obs,target)?.1};
    let safe=|(x,y):Cell|Some((x,y))!=excluded&&(x,y)!=u.cell
        &&obs.is_ground_walkable(x,y)&&orders::reachable(rules,obs,id,(x,y))
        &&safety::capture_leg_safe(rules,obs,id,u.cell,(x,y),visible);
    let direct=posts.iter().copied().filter(|&at|{
        (prior.is_none()||obs.authored_reachable(ty.movement_zone,u.cell,at))&&safe(at)
    }).min_by_key(|&at|(cell_distance(u.cell,at),at));
    if direct.is_some(){return direct;}
    let site=prior?;
    // A temporary blocked perimeter is not proof of a disconnected island.
    // A strictly advancing coordinate-only stage is allowed only when the
    // initial topology connects actor to the target perimeter, the actual
    // waypoint is reachable, and its observed fire envelope is acceptable.
    let anchor=posts.iter().copied().filter(|&p|obs.authored_reachable(ty.movement_zone,u.cell,p))
        .min_by_key(|&p|(cell_distance(u.cell,p),p))?;
    vera20k_skylyn_core::coordination::capture_staging_cells(u.cell,anchor,site.cell)
        .into_iter().filter(|&post|obs.authored_reachable(ty.movement_zone,u.cell,post)
            &&obs.authored_reachable(ty.movement_zone,post,anchor)&&safe(post))
        .min_by_key(|&post|(cell_distance(post,site.cell),cell_distance(u.cell,post),post))
}

/// A reached intermediate waypoint for an unrefuted authored asset is a
/// successful movement stage, not a completed capture or a failed attempt.
pub(super) fn is_staging_post(state:&State,rules:&RuleSet,obs:&Observation<'_>,
    u:&Unit,target:u64,post:Cell)->bool{
    let Some(site)=state.prior(obs,target)else{return false;};
    let Some(ty)=obs.object_type(rules,u.type_id)else{return false;};
    !obs.authored_perimeter_for(rules,site,ty.movement_zone).contains(&post)
}
