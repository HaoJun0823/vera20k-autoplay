//! AP034 native L0 garrison opportunity. No order, inventory lease or cost
//! authorization lives here. L1 may choose a single stock-only cover duty.
use crate::{rules::{ruleset::RuleSet,object_type::{ObjectType,ObjectCategory}},
    sim::{control::observation::{EnemyEntity,Observation},production::CanBuild}};
use vera20k_skylyn_core::{decision::Goal, combat_value::Verdict, integration::garrison_control_additions};
use super::{AssistBrain,advance::cell_distance,census::Unit,orders,safety};

pub(super) fn can_stage(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    u:&Unit,site:u64,at:(u16,u16),visible:&[EnemyEntity])->bool{
    let id=u.entity_id;
    if !u.controllable()||!u.traits.occupier||u.health_permille<700
        ||obs.owned_by_hand(id)||brain.census.factory_handoffs.contains_key(&id)
        ||obs.inside_transport(id).is_some()||cell_distance(u.cell,at)>40
        ||!obs.can_garrison(rules,id,site){return false;}
    let Some(ty)=obs.entity_type(rules,id)else{return false;};
    let same=brain.tasking.matches(id,Goal::Garrison(site));
    if !same&&(brain.tasking.goal(id).is_some_and(|g|!matches!(g,Goal::Muster|Goal::MobileStandby))
        ||u.in_service()||brain.tracked.tasks.get(id).is_some()
        ||obs.attack_target(id).is_some()||brain.joint_ops.reserves(id)){return false;}
    let quiet=super::map_value::quiet_cover(brain,rules,obs,at,ty,visible).is_some();
    orders::building_perimeter_reachable(rules,obs,ty.movement_zone,u.cell,site)
        &&safety::CaptureRisk::read(rules,obs,id,u.cell,visible).route(u.cell,at)
        &&(quiet||cell_distance(u.cell,at)<=12
            &&orders::occupier_covers(rules,obs,ty,at,visible)
            &&super::combat_value::billet(rules,obs,site,at,ty,obs.own_elite(id),
                (cell_distance(u.cell,at).max(0) as u64).saturating_mul(12),visible)==Verdict::Useful)
}

/// Use visible legal seats. Current fire or meaningful prospective mineral
/// coverage can justify control. Preserve the mobile screen; a new purchase
/// requires exact producer and route evidence plus L1 economic authorization.
pub(super) fn opportunity(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],allow_buy:bool)->Option<(u64,u32,bool)>{
    if visible.len()>512||!obs.has_zone_grid(){return None;}
    let free_mobile=brain.census.available_ground_fighters(rules,obs);
    if free_mobile<2{return None;}
    let reach=super::build::all_class_types(rules,obs,ObjectCategory::Infantry)
        .filter(|(ty,_)|ty.occupier&&super::build::house_owns(rules,obs,ty))
        .map(|(ty,_)|orders::occupier_range(rules,ty)).max().unwrap_or(0).max(0) as u16;
    let prior=obs.initial_map_intel();
    let mut sites:Vec<_>=obs.occupiable_buildings(rules).filter(|b|
        obs.is_cell_visible(b.cell.0,b.cell.1)
        &&(obs.owns_object(b.building_id)||obs.visible_passive_structure(b.building_id))).collect();
    // Rank all visible legal sites cheaply BEFORE limiting expensive actor
    // route and producer queries. Revalidate terrain and admission below.
    sites.sort_by_cached_key(|b|{
        let value=vera20k_skylyn_core::knowledge::map_advantage::mineral_cover(
            &brain.ore_known,b.cell,reach,|p|prior.and_then(|m|m.ore_unit_value.get(&p).copied()));
        (std::cmp::Reverse(visible.iter().any(|e|cell_distance(e.cell,b.cell)<=18)),
            std::cmp::Reverse(obs.passengers(b.building_id)),
            std::cmp::Reverse(value.control_value(0)),b.building_id)
    });
    let mut best=None;
    for b in sites.into_iter().take(48){
        let id=b.building_id;
        if brain.garrison_release_after.get(&id).is_some_and(|&until|obs.tick()<until){continue;}
        let Some(ty)=obs.entity_type(rules,id)else{continue;};
        if ty.strength<=0||obs.health(id).is_none_or(|hp|i64::from(hp)*1000<i64::from(ty.strength)*700){continue;}
        let installed=obs.own_occupants(id).len();
        if installed!=obs.passengers(id){continue;}
        let mut ready=brain.census.units.iter().filter(|u|
            (!brain.tasking.owns(u.entity_id)||brain.tasking.matches(u.entity_id,Goal::MobileStandby)
                ||brain.tasking.matches(u.entity_id,Goal::Muster)
                ||brain.tasking.matches(u.entity_id,Goal::Garrison(id)))
            &&can_stage(brain,rules,obs,u,id,b.cell,visible)).collect::<Vec<_>>();
        let mobile=mobile_before(brain,rules,obs,&ready);
        let contacts=contacts(rules,obs,&ready,b.cell,visible);
        let mut cover=quiet_value(brain,rules,obs,&ready,b.cell,visible);
        let mut need=garrison_control_additions(installed,b.room as usize,ready.len(),mobile,contacts,
            cover.is_some_and(|q|q.mineral.meaningful()),cover.map_or(0,|q|q.protected_assets));
        if need==0&&allow_buy&&contacts==0&&installed<3
            &&b.room as usize>=3-installed&&ready.len()<3-installed
            &&mobile.saturating_sub(ready.len())>=2{
            // Only a real reachable producer/type and a meaningful quiet
            // site can generate missing-seat investment. One L1 tranche,
            // not an unrestricted standing purchase grant.
            let wanted=3-installed;
            let prospective=super::build::all_class_types(rules,obs,ObjectCategory::Infantry)
                .filter(|(ty,_)|ty.occupier)
                .filter_map(|(ty,_)|purchase_cover(brain,rules,obs,ty,id,b.cell,visible))
                .max_by_key(|q|(q.score(),q.mineral.known_weight,q.mineral.cells));
            if let Some(q)=prospective{cover=Some(q);need=wanted;}
        }
        if need==0{continue;}
        ready.sort_by_key(|u|(cell_distance(u.cell,b.cell),u.entity_id));
        let shortage=need.saturating_sub(ready.len());
        let distance=ready.into_iter().take(need).map(|u|cell_distance(u.cell,b.cell)).sum::<i32>();
        let rank=(std::cmp::Reverse(contacts>0),std::cmp::Reverse(installed),
            std::cmp::Reverse(cover.map_or(0,|c|c.score())),
            std::cmp::Reverse(cover.map_or(0,|c|c.mineral.density)),shortage,distance,id);
        if best.as_ref().is_none_or(|(old,_,_)|rank<*old){
            best=Some((rank,(id,need as u32,shortage>0&&allow_buy),serde_json::json!({
                "tick":obs.tick(),"house":obs.house().index(),"site":id,"installed":installed,
                "required":need,"shortage":shortage,"contacts":contacts,
                "quiet_control":cover.is_some(),"quiet_cells":cover.map(|q|q.mineral.cells),
                "ore_weight":cover.map(|q|q.mineral.known_weight),"protected_assets":cover.map(|q|q.protected_assets),"free_mobile":free_mobile,
                "purchase_considered":shortage>0&&allow_buy
            })));
        }
    }
    best.map(|(_,goal,evidence)|{
        log::info!("auto play: ap070_garrison_choice {}",evidence);
        goal
    })
}

/// Same L0 quote must be used by L1 and L3. A quiet site is not an enemy.
/// Existing en-route garrison actors are already excluded from available
/// mobile stock. Add those physically committed actors back for this local
/// calculation, then subtraction of the proposed entrants leaves the real
/// remaining mobile screen; do not charge their absence twice.
pub(super) fn mobile_before(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,ready:&[&Unit])->usize{
    brain.census.available_ground_fighters(rules,obs).saturating_add(
        ready.iter().filter(|u|!brain.census.available(u)).count())
}

pub(super) fn purchase_cover(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    ty:&ObjectType,site:u64,at:(u16,u16),visible:&[EnemyEntity])
    ->Option<super::map_value::QuietCover>{
    if !ty.occupier||!super::build::house_owns(rules,obs,ty)
        ||obs.can_build(rules,ty,true)!=CanBuild::Yes{return None;}
    let cover=super::map_value::quiet_cover(brain,rules,obs,at,ty,visible)?;
    if !cover.mineral.meaningful(){return None;}
    let producer=obs.current_producer(rules,ty)?;
    if !obs.owns_object(producer)||obs.owned_by_hand(producer){return None;}
    let reachable=orders::building_perimeter(rules,obs,producer).into_iter().any(|from|
        obs.is_cell_visible(from.0,from.1)&&obs.is_ground_walkable(from.0,from.1)
        &&cell_distance(from,at)<=40
        &&orders::building_perimeter_reachable(rules,obs,ty.movement_zone,from,site)
        &&super::site_risk::prospective_ground_leg(rules,obs,ty,visible,from,at));
    reachable.then_some(cover)
}

pub(super) fn quiet_value(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,units:&[&Unit],
    at:(u16,u16),visible:&[EnemyEntity])->Option<super::map_value::QuietCover>{
    units.iter().filter_map(|u|obs.object_type(rules,u.type_id))
        .filter_map(|ty|super::map_value::quiet_cover(brain,rules,obs,at,ty,visible))
        .max_by_key(|c|(c.score(),c.mineral.known_weight,c.mineral.cells))
}

pub(super) fn contacts(rules:&RuleSet,obs:&Observation<'_>,units:&[&Unit],at:(u16,u16),
    visible:&[EnemyEntity])->usize{
    units.iter().filter_map(|u|obs.object_type(rules,u.type_id))
        .map(|ty|orders::occupier_contacts(rules,obs,ty,at,visible,0)).max().unwrap_or(0)
}
