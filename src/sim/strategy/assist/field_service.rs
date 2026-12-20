//! AP034 native L0 garrison opportunity. No order, inventory lease or cost
//! authorization lives here. L1 may choose a single stock-only cover duty.
use crate::{rules::ruleset::RuleSet,sim::control::observation::{EnemyEntity,Observation}};
use vera20k_skylyn_core::{decision::Goal, combat_value::Verdict, integration::garrison_additions};
use super::{AssistBrain,advance::cell_distance,census::Unit,orders,safety};

pub(super) fn can_stage(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    u:&Unit,site:u64,at:(u16,u16),visible:&[EnemyEntity])->bool{
    let id=u.entity_id;
    if !u.controllable()||!u.traits.occupier||u.health_permille<700
        ||obs.owned_by_hand(id)||brain.census.factory_handoffs.contains_key(&id)
        ||obs.inside_transport(id).is_some()||cell_distance(u.cell,at)>12
        ||!obs.can_garrison(rules,id,site){return false;}
    let Some(ty)=obs.entity_type(rules,id)else{return false;};
    let same=brain.tasking.matches(id,Goal::Garrison(site));
    if !same&&(u.in_service()||brain.tracked.tasks.get(id).is_some()
        ||obs.attack_target(id).is_some()||brain.joint_ops.reserves(id)){return false;}
    orders::building_perimeter_reachable(rules,obs,ty.movement_zone,u.cell,site)
        &&safety::CaptureRisk::read(rules,obs,id,u.cell,visible).route(u.cell,at)
        &&orders::occupier_covers(rules,obs,ty,at,visible)
        &&super::combat_value::billet(rules,obs,site,at,ty,obs.own_elite(id),
            (cell_distance(u.cell,at).max(0) as u64).saturating_mul(12),visible)==Verdict::Useful
}

/// Use only current visible legal seats with compatible reachable infantry.
/// A building in sight without useful fire is not an objective. Preserve
/// a mobile screen and prefer completing an existing useful firing group.
pub(super) fn opportunity(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity])->Option<(u64,u32)>{
    if visible.is_empty()||visible.len()>512||!obs.has_zone_grid(){return None;}
    let mobile=brain.census.available_ground_fighters(rules,obs);
    if mobile<3{return None;}
    let mut best=None;
    for b in obs.occupiable_buildings(rules).filter(|b|
        obs.is_cell_visible(b.cell.0,b.cell.1)
        &&(obs.owns_object(b.building_id)||obs.visible_passive_structure(b.building_id))).take(48){
        let id=b.building_id;
        if brain.garrison_release_after.get(&id).is_some_and(|&until|obs.tick()<until){continue;}
        let Some(ty)=obs.entity_type(rules,id)else{continue;};
        if ty.strength<=0||obs.health(id).is_none_or(|hp|i64::from(hp)*1000<i64::from(ty.strength)*700){continue;}
        let installed=obs.own_occupants(id).len();
        let mut ready=brain.census.units.iter().filter(|u|
            (!brain.tasking.owns(u.entity_id)||brain.tasking.matches(u.entity_id,Goal::MobileStandby)
                ||brain.tasking.matches(u.entity_id,Goal::Muster)
                ||brain.tasking.matches(u.entity_id,Goal::Garrison(id)))
            &&can_stage(brain,rules,obs,u,id,b.cell,visible)).collect::<Vec<_>>();
        let contacts=contacts(rules,obs,&ready,b.cell,visible);
        let need=garrison_additions(installed,b.room as usize,ready.len(),mobile,contacts);
        if need==0{continue;}
        ready.sort_by_key(|u|(cell_distance(u.cell,b.cell),u.entity_id));
        let distance=ready.into_iter().take(need).map(|u|cell_distance(u.cell,b.cell)).sum::<i32>();
        let rank=(std::cmp::Reverse(installed),distance,id);
        if best.as_ref().is_none_or(|(old,_)|rank<*old){best=Some((rank,(id,need as u32)));}
    }
    best.map(|(_,goal)|goal)
}

pub(super) fn contacts(rules:&RuleSet,obs:&Observation<'_>,units:&[&Unit],at:(u16,u16),
    visible:&[EnemyEntity])->usize{
    units.iter().filter_map(|u|obs.object_type(rules,u.type_id))
        .map(|ty|orders::occupier_contacts(rules,obs,ty,at,visible,0)).max().unwrap_or(0)
}
