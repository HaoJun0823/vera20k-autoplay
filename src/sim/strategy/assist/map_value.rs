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

/// Before contact, a resource-cover outpost can be a real objective. This
/// does not pretend there is a target already in the building's gun range.
/// Current visible hostile contacts near the site require the old stricter
/// combat exchange evaluation instead; unseen threats remain unknown.
pub(super) fn quiet_cover(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    at:Cell,ty:&ObjectType,visible:&[EnemyEntity])->Option<MineralCover>{
    if !obs.is_cell_visible(at.0,at.1)||visible.len()>512
        ||visible.iter().any(|e|cell_distance(e.cell,at)<=18){return None;}
    let cover=live_cover(brain,rules,obs,at,ty);
    cover.meaningful().then_some(cover)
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
