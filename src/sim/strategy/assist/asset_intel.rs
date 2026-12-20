//! AP035 native L0 adapter. Portable memory stores only facts that were
//! actually observed. The host revalidates current terrain and local risk.
use crate::{rules::ruleset::RuleSet,sim::control::observation::{EnemyEntity,Observation}};
use vera20k_skylyn_core::{asset_memory::{AuthoredEvidence,Cell,Memory},decision::Asset};
pub(super) use vera20k_skylyn_core::asset_memory::Sighting;
use super::{advance::cell_distance,census::Unit,orders,safety};

#[derive(Debug,Default)]
pub(super) struct State{memory:Memory,authored:AuthoredEvidence}
impl State{
    pub(super) fn refresh_map(&mut self,obs:&Observation<'_>){
        if let Some(map)=obs.initial_map_intel(){
            for b in &map.buildings{
                let e=b.site;
                if !self.authored.pending(e.entity_id){continue;}
                if obs.owns_object(e.entity_id)||obs.is_cell_visible(e.cell.0,e.cell.1){
                    self.authored.witness(e.entity_id);
                }
            }
        }
    }
    pub(super) fn prior(&self,obs:&Observation<'_>,target:u64)->Option<EnemyEntity>{
        if !self.authored.pending(target)||obs.owns_object(target){return None;}
        obs.initial_map_intel()?.buildings.iter().find(|b|b.initially_passive&&b.site.entity_id==target
            &&!obs.is_cell_visible(b.site.cell.0,b.site.cell.1)).map(|b|b.site)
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
    let prior=state.prior(obs,target);
    let posts=if let Some(site)=prior{obs.authored_perimeter_for(rules,site,ty.movement_zone)}
        else{state.hypothesis(rules,obs,target)?.1};
    posts.into_iter().filter(|&(x,y)|{
        let static_ok=obs.authored_reachable(ty.movement_zone,u.cell,(x,y));
        (prior.is_none()||static_ok)&&Some((x,y))!=excluded&&(x,y)!=u.cell
            &&obs.is_ground_walkable(x,y)&&orders::reachable(rules,obs,id,(x,y))
            &&safety::capture_leg_safe(rules,obs,id,u.cell,(x,y),visible)
        })
        .min_by_key(|&at|(cell_distance(u.cell,at),at))
}
