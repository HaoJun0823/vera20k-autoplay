//! AP070 L0 adapter. The opening survey reads the immutable map receipt;
//! later cover estimates use the observed/remembered ore ledger, not hidden
//! current terrain, and never confer native command authority.
use crate::{rules::{locomotor_type::MovementZone,object_type::{ObjectCategory,ObjectType},ruleset::RuleSet},
    sim::control::observation::{EnemyEntity,Observation}};
use vera20k_skylyn_core::knowledge::{map_advantage::{self as model,MineralCover,RouteField},topology::Access};
use super::{AssistBrain,advance::cell_distance,build,orders};
type Cell=(u16,u16);

pub(super) fn live_cover(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    at:Cell,ty:&ObjectType)->MineralCover{
    mineral_cover_at(brain,rules,obs,at,orders::occupier_range(rules,ty).max(0) as u16)
}

pub(super) fn mineral_cover_at(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    at:Cell,reach:u16)->MineralCover{
    let registry=rules.overlay_registry();
    let prior=obs.initial_map_intel();
    let reach=reach.min(24);
    let stages=brain.ore_known.range((at.0.saturating_sub(reach),0)..=(at.0.saturating_add(reach),u16::MAX))
        .filter(|(p,_)|p.1.abs_diff(at.1)<=reach&&(!obs.is_cell_visible(p.0,p.1)
            ||obs.overlay_id_at(p.0,p.1).is_some_and(|id|registry.flags(id).is_some_and(|f|f.tiberium))))
        .map(|(&p,&stage)|(p,if obs.is_cell_visible(p.0,p.1){
            obs.overlay_data_at(p.0,p.1).unwrap_or(stage)
        }else{stage})).collect();
    model::mineral_cover(&stages,at,reach,|p|{
        if obs.is_cell_visible(p.0,p.1){
            // Do not resurrect depleted visible ore or assume a changed ore
            // type has its old value.
            let id=obs.overlay_id_at(p.0,p.1)?;
            if !registry.flags(id).is_some_and(|f|f.tiberium){return None;}
            let key=registry.tiberium_type_for_overlay(&rules.tiberium_types,id).ok().flatten()?;
            u64::try_from(rules.tiberium_types.live(key)?.value).ok()
        }else{prior.and_then(|m|m.ore_unit_value.get(&p).copied())}
    })
}

/// Nearby authored mineral-control nodes, whether currently revealed or
/// not. These are observation/control posts, never permission to enter a
/// building or to assume its present ownership. L3 admits the native route.
pub(super) fn field_nodes(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    from:Cell,zone:MovementZone)->Vec<(Cell,u64)>{
    let Some(map)=obs.initial_map_intel()else{return Vec::new();};
    let mut rows=Vec::new();
    for b in map.buildings.iter().filter(|b|b.initially_passive&&cell_distance(from,b.site.cell)<=18){
        let Some(ty)=obs.object_type(rules,b.site.type_id)else{continue;};
        if !ty.can_be_occupied{continue;}
        let cover=mineral_cover_at(brain,rules,obs,b.site.cell,5);
        if !cover.meaningful(){continue;}
        let value=cover.control_value(0);
        for post in obs.authored_perimeter_for(rules,b.site,zone){
            let d=cell_distance(from,post);
            if (3..=16).contains(&d)&&obs.authored_reachable(zone,from,post){
                rows.push((std::cmp::Reverse(value),d,b.site.entity_id,post));
            }
        }
    }
    rows.sort_unstable();
    let mut sites=std::collections::BTreeSet::new();
    rows.into_iter().filter(|&(_,_,site,_)|sites.insert(site)).take(4)
        .map(|(v,_,_,post)|(post,v.0)).collect()
}

/// Read-only guidance for open field work. Authored points are observation
/// destinations, not claims of hostile ownership. Never inspect a hidden
/// current unit or send an object-target command using a map prior.
pub(super) fn field_guides(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    u:&super::census::Unit,visible:&[EnemyEntity])->Vec<Cell>{
    let Some(ty)=obs.object_type(rules,u.type_id)else{return Vec::new();};
    let from=u.cell;
    let base=brain.census.base_cell.or(brain.census.rally);
    let mut rows=Vec::new();
    let mut contacts:Vec<_>=visible.iter().filter(|e|obs.is_hostile(e.entity_id)
        &&cell_distance(from,e.cell)>12
        &&obs.object_type(rules,e.type_id).is_some_and(|t|
            t.factory_type().is_some()||t.resource_gatherer||t.resource_destination||t.produce_cash_amount>0
                ||t.engineer||(u.traits.scout&&t.category==ObjectCategory::Infantry))).collect();
    contacts.sort_by_key(|e|(cell_distance(from,e.cell),e.entity_id));
    for e in contacts.into_iter().take(12).filter(|e|
        obs.can_contribute_attack(rules,u.entity_id,e.entity_id)){
        rows.push((0,cell_distance(from,e.cell),e.cell));
    }
    // Already witnessed nearby conventional threats can guide a bounded
    // safe field transit even after the last economic contact is gone.
    // No native pursuit is authorized by a guide.
    let mut pressure:Vec<_>=visible.iter().filter(|e|obs.is_hostile(e.entity_id)
        &&(13..=24).contains(&cell_distance(from,e.cell))
        &&!super::orders::active_capture_prize(brain,rules,obs,**e)
        &&obs.object_type(rules,e.type_id).is_some_and(|t|super::orders::is_combat_unit(rules,t)
            ||t.category==ObjectCategory::Building&&obs.visible_enemy_building_operational(rules,e.entity_id)))
        .collect();
    pressure.sort_by_key(|e|(cell_distance(from,e.cell),e.entity_id));
    for e in pressure.into_iter().take(8).filter(|e|obs.can_contribute_attack(rules,u.entity_id,e.entity_id)){
        rows.push((1,cell_distance(from,e.cell),e.cell));
    }
    if let Some(map)=obs.initial_map_intel(){
        let mut sites:Vec<_>=map.buildings.iter().filter(|b|b.initially_passive
            &&!obs.is_cell_revealed(b.site.cell.0,b.site.cell.1)
            &&obs.object_type(rules,b.site.type_id).is_some_and(|t|
                super::orders::strategic_public_asset(t)||t.can_be_occupied)).collect();
        sites.sort_by_key(|b|(cell_distance(from,b.site.cell),b.site.entity_id));
        for b in sites.into_iter().take(12){
            if let Some(at)=obs.authored_perimeter_for(rules,b.site,ty.movement_zone).into_iter()
                .filter(|&at|obs.authored_reachable(ty.movement_zone,from,at))
                .min_by_key(|&at|(cell_distance(from,at),at)){
                rows.push((1,cell_distance(from,at),at));
            }
        }
        // On a duel map, inspect possible starts rather than guessing the
        // opponent's actual spawn. Never guide back to an own launch marker.
        if brain.census.enemy_houses==1{
            for &at in &map.launch_markers{
                if base.is_some_and(|b|cell_distance(b,at)<=12)
                    ||obs.is_cell_revealed(at.0,at.1)
                    ||!obs.authored_reachable(ty.movement_zone,from,at){continue;}
                rows.push((2,cell_distance(from,at),at));
            }
        }
    }
    rows.sort_unstable();
    let mut seen=std::collections::BTreeSet::new();
    rows.into_iter().filter(|r|seen.insert(r.2)).take(4).map(|(_,_,at)|at).collect()
}

/// Observed outlying structures that justify conventional local control
/// even without ore. No hidden ownership or remembered structure is used.
pub(super) fn control_anchors(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,from:Cell)->Vec<Cell>{
    let home=brain.census.base_cell.or(brain.census.rally);
    let mut rows:Vec<_>=obs.visible_map_structures().filter(|e|
        cell_distance(from,e.cell)<=24&&home.is_some_and(|at|cell_distance(at,e.cell)>12)
        &&obs.is_cell_visible(e.cell.0,e.cell.1)&&obs.object_type(rules,e.type_id).is_some_and(|ty|
            if obs.owns_object(e.entity_id){
                ty.resource_destination||ty.produce_cash_amount>0||orders::strategic_public_asset(ty)
            }else{obs.visible_passive_structure(e.entity_id)&&orders::strategic_public_asset(ty)}))
        .map(|e|e.cell).collect();
    rows.sort_unstable_by_key(|&at|(cell_distance(from,at),at));
    rows.dedup();rows.truncate(12);rows
}

/// Distinguish ore density from witnessed protected assets; assets are
/// control utility, not ore cells or a predicted cash receipt.
#[derive(Debug,Clone,Copy)]
pub(super) struct QuietCover{
    pub mineral:MineralCover,
    pub protected_assets:usize,
    pub traffic:usize,
}
impl QuietCover{
    pub(super) fn score(self)->u64{
        self.mineral.control_value(0).saturating_add((self.protected_assets.min(4) as u64)*160)
            .saturating_add((self.traffic.min(4) as u64)*80)
    }
}
/// Before contact, a resource/asset-cover outpost can be a real objective.
/// No enemy position is inferred, and the occupied weapon's range must
/// actually cover a currently witnessed friendly or passive asset.
pub(super) fn quiet_cover_at(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    at:Cell,range:i32,visible:&[EnemyEntity],traffic:usize)->Option<QuietCover>{
    if !obs.is_cell_visible(at.0,at.1)||visible.len()>512||range<=0
        ||visible.iter().any(|e|cell_distance(e.cell,at)<=18){return None;}
    let range=range.min(24);
    let mineral=mineral_cover_at(brain,rules,obs,at,range as u16);
    let assets=obs.visible_map_structures().filter(|e|e.cell!=at
        &&obs.is_cell_visible(e.cell.0,e.cell.1)&&super::squared_distance(e.cell,at)<=range*range
        &&obs.object_type(rules,e.type_id).is_some_and(|t|
            if obs.owns_object(e.entity_id){
                t.resource_destination||t.construction_yard||t.factory_type().is_some()
                    ||t.produce_cash_amount>0||orders::strategic_public_asset(t)
            }else{obs.visible_passive_structure(e.entity_id)&&orders::strategic_public_asset(t)}))
        .take(4).count();
    (mineral.meaningful()||assets>0||traffic>=2).then_some(QuietCover{mineral,protected_assets:assets,traffic})
}

pub(super) fn opening_review(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    let Some(map)=obs.initial_map_intel()else{return;};
    let zone=MovementZone::Infantry;
    let Some(row)=zone.matrix_row().and_then(|r|u8::try_from(r).ok())else{return;};
    let Some(plane)=map.topology.row(row)else{return;};
    let base=brain.census.base_cell.or(brain.census.rally).or_else(||
        brain.census.units.iter().find(|u|u.traits.yard_maker&&u.controllable()
            &&obs.observed_object_cell(u.entity_id)==Some(u.cell)).map(|u|u.cell))
        .or_else(||brain.census.units.iter().find(|u|u.controllable()
            &&obs.observed_object_cell(u.entity_id)==Some(u.cell)).map(|u|u.cell));
    let mut origins:Vec<_>=brain.census.rally.into_iter().chain(base)
        .filter(|&at|plane.region(at).is_some()).collect();
    if origins.is_empty(){
        // Adjacent authored ground is only a potential production exit.
        if let Some(base)=base{
            origins.extend(model::perimeter(base,1,1).into_iter().filter(|&at|plane.region(at).is_some()));
        }
    }
    let routes=RouteField::read(plane,&origins,&map.walls,131_072);
    let reach=build::all_class_types(rules,obs,ObjectCategory::Infantry)
        .filter(|(ty,_)|ty.occupier&&ty.tech_level>=0&&build::house_owns(rules,obs,ty))
        .map(|(ty,_)|orders::occupier_range(rules,ty)).max().unwrap_or(0).max(0) as u16;
    // Layout slots, not claims about rival spawn location or intent.
    let corridors:Vec<_>=map.launch_markers.iter().filter(|&&at|base.is_some_and(|base|cell_distance(base,at)>12))
        .filter_map(|&at|{
            let q=routes.quote(&[at]);
            (q.method==model::GroundRoute::Direct).then(||routes.path(at)).flatten()
        }).collect();
    let mut rows=Vec::new();
    for b in map.buildings.iter().filter(|b|b.initially_passive){
        let e=b.site;
        let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
        if !ty.can_be_occupied&&!ty.capturable&&!ty.bridge_repair_hut{continue;}
        let (w,h)=ty.foundation.dimensions();
        let posts=model::perimeter(e.cell,w.max(1) as u16,h.max(1) as u16);
        let q=routes.quote(&posts);
        let cover=model::mineral_cover(&map.ore,e.cell,reach,|p|map.ore_unit_value.get(&p).copied());
        let route_overlap=corridors.iter().filter(|path|path.iter().any(|&p|cell_distance(p,e.cell)<=i32::from(reach))).count();
        let control_value=if ty.can_be_occupied&&reach>0{cover.control_value(route_overlap)}else{0};
        // Conditional distance penalty only; do not discard an intrinsically
        // valuable blocked site. Engineers and attackers use different native
        // abilities and must re-quote actual costs.
        let priority=q.steps.map(|steps|control_value.saturating_mul(1024)/
            (32+u64::from(steps)+u64::from(q.walls.unwrap_or(0))*64));
        let amphibious=obs.authored_access(MovementZone::Amphibious,&origins,&posts)==Access::Connected;
        rows.push(serde_json::json!({
            "id":e.entity_id,"type":&ty.id,"cell":e.cell,"occupiable":ty.can_be_occupied,
            "seats":ty.max_number_occupants,"capture":ty.capturable,"bridge":ty.bridge_repair_hut,
            "potential_occupier_reach":reach,"ore_cells":cover.cells,"ore_density":cover.density,
            "ore_weight":cover.known_weight,"unpriced_ore":cover.unpriced_cells,"potential_corridors":route_overlap,
            "control_value":control_value,"ground_priority":priority,
            "cash_startup":ty.produce_cash_startup,"cash_periodic":ty.produce_cash_amount,
            "immediate_capability":super::asset_ops::immediate_public(rules,ty),
            "repair_service":ty.hospital||ty.unit_repair,
            "ground":format!("{:?}",q.method),"route_steps":q.steps,"wall_cells":q.walls,"post":q.post,
            "amphibious_candidate":amphibious,"live_admission":false
        }));
    }
    rows.sort_by_key(|row|(std::cmp::Reverse(row["control_value"].as_u64().unwrap_or(0)),
        row["id"].as_u64().unwrap_or(0)));
    // Every authored eligible site is quoted, including zero-utility and
    // inaccessible rows; no nearest-first truncation hides a central site.
    log::info!("auto play: ap070_map_value {}",serde_json::json!({
        "tick":obs.tick(),"house":obs.house().index(),"origin":origins,"authored":true,
        "sites":rows,"actual_enemy_positions_inferred":false
    }));
}
