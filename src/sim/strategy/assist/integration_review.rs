//! AP068 bounded read-only research witness. A native order/queue proposal
//! is not an admission, and an authored income asset is not actual cash.
use std::collections::BTreeMap;
use crate::{rules::ruleset::RuleSet,sim::{control::{brain::Outbox,observation::Observation},
    production::ProductionCategory}};
use super::{AssistBrain,census::Slot};

pub(super) fn trace(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&Outbox){
    let now=obs.tick();
    if now%120!=0{return;}
    let orders:BTreeMap<_,_>=out.orders.iter().map(|o|(o.actor,o.goal)).collect();
    let mut units:Vec<_>=brain.census.units.iter().filter(|u|u.slot!=Slot::Building&&obs.owns_object(u.entity_id)).collect();
    units.sort_by_key(|u|(!(u.traits.engineer||u.traits.scout||u.traits.harvester),u.entity_id));
    let unit_count=units.len();
    let actors:Vec<_>=units.into_iter().take(128).map(|u|{
        let id=u.entity_id;let lease=brain.procurement.stock_lease(id);
        let duty=brain.tasking.duty_snapshot(id);
        let dest=obs.destination(id);let object=obs.own_destination_object(id);let target=obs.attack_target(id);
        let service=u.in_service()||u.traits.harvester&&obs.own_miner_service(rules,id).1;
        let handoff=brain.census.factory_handoffs.contains_key(&id);
        let rotating=brain.tasking.rotating(id);
        let field_post=brain.tasking.field_post(id);
        let watch=brain.tasking.watch_asset(id).filter(|(asset,_)|obs.owns_object(*asset));
        let at_watch=watch.is_some_and(|(_,at)|super::advance::cell_distance(u.cell,at)<=1);
        let manual=obs.owned_by_hand(id)||u.hand;
        let phase=if u.traits.harvester{obs.own_miner_phase(id)}else{None};
        let idle=obs.forces_enabled()&&u.controllable()&&!manual&&!service&&!handoff&&!rotating
            &&dest.is_none_or(|at|at==u.cell)&&object.is_none()&&target.is_none()
            &&!phase.is_some_and(|p|matches!(p,0|1|2|3));
        let role=if u.traits.engineer{"Engineer"}else if u.traits.scout{"Scout"}
            else if u.traits.harvester{"Harvester"}else if u.traits.combat{"Combat"}else{"Other"};
        serde_json::json!({"actor":id,"role":role,"cell":u.cell,"hp":u.health_permille,
            "lease":lease.map(|l|l.id),"task":duty.map(|(t,_,_)|t.0),
            "task_lease":duty.map(|(_,s,_)|s.lease.id),
            "mission":brain.tasking.mission_id(id),
            "goal":duty.map(|(_,s,_)|format!("{:?}",s.goal)),
            "phase":duty.map(|(_,_,p)|format!("{p:?}")),
            "manual":manual,"controllable":u.controllable(),"service":service,"handoff":handoff,
            "rotating":rotating,"idle_sample":idle,"field_post":field_post,
            "watch_asset":watch.map(|(asset,_)|asset),"at_watch_post":at_watch,
            "idle_context":idle.then(||if orders.contains_key(&id){"OrderProposed"}else if at_watch{"AtWatchPost"}else if field_post.is_some_and(|at|super::advance::cell_distance(u.cell,at)<=1){"AtFieldPost"}
                else if duty.is_some_and(|(_,_,p)|p==vera20k_skylyn_core::assignment::Phase::AwaitReview){"AwaitReview"}
                else if duty.is_some(){"DutyWithoutObservedMotion"}else if lease.is_some(){"LeaseWithoutDuty"}else{"NoDutyObserved"}),
            "field_distance":field_post.map(|at|super::advance::cell_distance(u.cell,at)),"native_mission":format!("{:?}",u.mission),
            "mining_phase":phase,"destination":dest,"object":object,"target":target,
            "final_proposal":orders.get(&id).map(|g|format!("{g:?}"))})
    }).collect();
    use ProductionCategory::*;
    let lines:Vec<_>=[Building,Defense,Infantry,Vehicle,Aircraft,Ship].into_iter().map(|line|{
        let f=obs.factory_line(line);
        serde_json::json!({"line":format!("{line:?}"),"known":f.is_some(),
            "product":f.as_ref().and_then(|v|v.product).map(|t|t.index()),
            "entity":f.as_ref().and_then(|v|v.product_entity),
            "suspended":f.as_ref().is_some_and(|v|v.suspended),"queued":f.as_ref().map(|v|v.queued),
            "assistant_available":super::procurement::line_available(&brain.procurement,obs,line)})
    }).collect();
    // Presence of a sidebar product is not a factory census. Report the
    // actual own producer footprint separately; operational eligibility
    // remains product-specific (see AP069 L1 native quotes).
    let mut producers:Vec<_>=obs.own_entities().filter_map(|e|{
        let ty=obs.object_type(rules,e.type_id)?;
        if e.health<=0||!ty.build_const_eligible()&&ty.factory_type().is_none(){return None;}
        let cell=obs.observed_object_cell(e.entity_id)?;
        Some((e.entity_id,serde_json::json!({"actor":e.entity_id,"type":e.type_id.index(),
            "name":ty.id.as_str(),"cell":cell,"hp":e.health,"factory":ty.factory_type().map(|t|format!("{t:?}")),
            "yard":ty.build_const_eligible(),"constructing":obs.building_under_construction(e.entity_id),
            "manual":obs.owned_by_hand(e.entity_id)})))
    }).collect();
    producers.sort_by_key(|(actor,_)|*actor);
    let producer_count=producers.len();producers.truncate(128);
    let producers:Vec<_>=producers.into_iter().map(|(_,row)|row).collect();
    let ready:Vec<_>=obs.ready_buildings().map(|b|serde_json::json!({
        "line":format!("{:?}",b.category),"type":b.type_id.index(),"entity":b.entity_id,
        "placement_method":super::build::site_phase(brain,b.type_id)})).collect();
    let mut income=Vec::new();
    if let Some(map)=obs.initial_map_intel(){
        for b in map.buildings.iter().filter(|b|b.initially_passive){
            let e=b.site;
            let Some(ty)=obs.object_type(rules,e.type_id).filter(|ty|ty.capturable
                &&(ty.produce_cash_startup>0||ty.produce_cash_amount>0))else{continue;};
            let owned=obs.owns_object(e.entity_id);
            let contact=obs.current_contact(rules,e.entity_id).is_some();
            let status=if owned{"Own"}else if contact&&obs.is_hostile(e.entity_id){"HostileVisible"}
                else if contact{"OtherVisible"}else{"Unconfirmed"};
            income.push(serde_json::json!({"site":e.entity_id,"cell":e.cell,"status":status,
                "authored_startup":ty.produce_cash_startup,"authored_periodic":ty.produce_cash_amount}));
        }
    }
    let income_count=income.len();income.truncate(128);
    log::info!("auto play: ap068_snapshot {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"version":super::SKYLYN_REVISION,"forces":obs.forces_enabled(),
        "production":obs.production_enabled(),"credits":obs.credits(),"unit_count":unit_count,
        "actors":actors,"lines":lines,"producer_count":producer_count,"producers":producers,"ready":ready,"income_count":income_count,"income":income,
        "final_intent_count":out.intents.len(),"final_order_count":out.orders.len()}));
}
