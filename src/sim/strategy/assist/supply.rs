//! AP032 host-side supply qualification, shared by L1's exceptional delivery
//! choices and L2's current allocation. No spending, ownership or queue.
use crate::rules::{object_type::{ObjectCategory,ObjectType},locomotor_type::MovementZone,ruleset::RuleSet};
use crate::sim::{control::{knowledge_query::Provider,observation::{EnemyEntity,Observation}},
    production::{ProductionCategory,category_for_object}};
use vera20k_skylyn_core::decision::{Area,Capability as C,Goal,Need};
use super::{AssistBrain,advance::cell_distance,census::{Slot,Traits,Unit},tasks::JobKind};

type Cell=(u16,u16);
pub(super) fn provider_step(p:Provider)->u64{
    (u64::from(p.category as u8)<<32)|u64::from(p.type_id.index())
}
fn home(brain:&AssistBrain)->Option<Cell>{brain.census.rally.or(brain.census.base_cell)}

/// The current queue command contains only a name handle. Reject a registry
/// collision where the exact approved category cannot survive translation.
pub(super) fn exact_type<'r>(rules:&'r RuleSet,obs:&Observation<'_>,p:Provider)->Option<&'r ObjectType>{
    let ty=obs.object_type_in_category(rules,p.type_id,p.category)?;
    (obs.object_type(rules,p.type_id)?.category==p.category).then_some(ty)
}
pub(super) fn idle_line(obs:&Observation<'_>,line:ProductionCategory)->bool{
    obs.factory_line(line).is_none_or(|f|f.product.is_none()&&f.product_entity.is_none()
        &&!f.suspended&&f.queued==0)
}
pub(super) fn route_from(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,
    need:Need,from:Cell)->bool{
    if ty.category==ObjectCategory::Building{return true;}
    let zone=ty.movement_zone;
    if let Goal::Breach(target)=need.goal{
        return super::siege_work::product_post(rules,obs,ty,target,from).is_some();
    }
    if let Goal::SupportFront(front)=need.goal{
        let Some(plan)=brain.director.l1.support_plan(front,obs.tick())else{return false;};
        let Some(anchor)=super::front_support::anchor_for(brain,rules,obs,&plan.primary,plan.parent,front)else{return false;};
        return super::front_support::route(obs,ty,from,anchor.cell);
    }
    if let Goal::ProtectIncome(target)=need.goal{
        let Some(at)=super::economic_control::own_subject(rules,obs,target)else{return false;};
        return obs.has_zone_grid()&&super::orders::building_approachable(obs,zone,from,at);
    }
    if let Goal::Garrison(target)=need.goal{
        return obs.observed_object_cell(target).is_some_and(|at|obs.is_cell_visible(at.0,at.1))
            &&obs.has_zone_grid()&&super::orders::building_perimeter_reachable(rules,obs,zone,from,target);
    }
    if let Goal::BridgeRepair(target)=need.goal{
        return obs.visible_bridge_needs_repair(rules,target)==Some(true)&&obs.has_zone_grid()
            &&super::orders::building_perimeter_reachable(rules,obs,zone,from,target);
    }
    if let Area::Target(target)=need.key.area{
        let Some(contact)=obs.current_contact(rules,target)else{
            // Known perimeter coordinates can qualify a survey route or
            // the arrival of already purchased stock. Actual new Capture
            // procurement separately requires a current visible contact.
            return matches!(need.goal,Goal::SurveyAsset(_)|Goal::Capture(_))
                &&brain.asset_intel.remembered(obs,target).is_some_and(|s|
                    zone==MovementZone::Fly||obs.has_zone_grid()&&s.posts.iter().any(|&(x,y)|
                        obs.is_ground_walkable(x,y)&&obs.can_reach(zone,from,(x,y))));
        };
        if contact.own{return false;}
        let Some(victim)=obs.object_type(rules,contact.type_id)else{return false;};
        if matches!(need.goal,Goal::Capture(_))&&(!victim.capturable
            ||(!obs.visible_passive_structure(target)&&!obs.is_hostile(target))){return false;}
        if zone==MovementZone::Fly{return true;}
        if !obs.has_zone_grid(){return false;}
        if victim.category==ObjectCategory::Building {
            super::orders::building_perimeter_reachable(rules,obs,zone,from,target)
        }else{
            obs.can_reach(zone,from,contact.cell)
                ||super::orders::building_approachable(obs,zone,from,contact.cell)
        }
    }else if ty.naval||zone==MovementZone::Fly{
        // Regional naval goals need a target/water component separately.
        !ty.naval||matches!(need.key.capability,C::Naval)
    }else{
        if let Some(at)=home(brain){
            (cell_distance(from,at)<=4&&obs.is_ground_walkable(from.0,from.1))
                ||(obs.has_zone_grid()&&super::orders::building_approachable(obs,zone,from,at))
        }else{
            // A field/yard-loss force may lack a base anchor. Native own
            // on-map stock is still evidence, never a fictitious base.
            matches!(need.key.capability,C::YardMaker|C::Scout|C::LineCombat|C::CombatSupport)
        }
    }
}
fn target_combat_compatible(rules:&RuleSet,obs:&Observation<'_>,need:Need,u:&Unit)->bool{
    match need.goal{
        Goal::Attack(id)|Goal::Breach(id)=>obs.current_contact(rules,id).is_some_and(|c|
            !c.own&&obs.is_hostile(id)&&obs.can_hurt(rules,u.entity_id,id)),
        _=>true,
    }
}
fn matching_task(brain:&AssistBrain,need:Need,u:&Unit)->Option<bool>{
    brain.tracked.tasks.get(u.entity_id).map(|job|match need.goal{
        Goal::Capture(id)=>job.kind==JobKind::Engineer&&job.target==Some(id),
        Goal::BridgeRepair(id)=>job.kind==JobKind::Bridge&&job.target==Some(id),
        Goal::Garrison(id)=>job.kind==JobKind::Garrison&&job.target==Some(id),
        Goal::EngineerStandby=>job.kind==JobKind::Disarm,
        Goal::Raid(id)|Goal::Intercept(id)=>job.kind==JobKind::EconomicRaid&&job.target==Some(id),
        Goal::Foundation(C::YardMaker)=>job.kind==JobKind::Yard,
        // A dedicated expansion maker is allowed to finish its existing
        // work, but not to be bought again as an unrelated attacker.
        Goal::Expansion=>job.kind==JobKind::Yard,
        Goal::Survey|Goal::SurveyAsset(_)=>job.kind==JobKind::Crate,
        _=>false,
    })
}

/// On-map currently qualified, distinguish exclusive native work from
/// unrelated idle stock. An exact matching existing task is evidence for the
/// *same* goal only. No movement orders are authorized by this predicate.
pub(super) fn stock_qualified(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    need:Need,u:&Unit,visible:&[EnemyEntity])->bool{
    if !obs.owns_object(u.entity_id)||obs.observed_object_cell(u.entity_id).is_none()
        ||obs.health(u.entity_id).is_none_or(|hp|hp<=0){return false;}
    let Some(ty)=obs.object_type(rules,u.type_id)else{return false;};
    if brain.director.l1.income_reserved(u.entity_id)&&!matches!(need.goal,Goal::ProtectIncome(_)|Goal::Defense|Goal::AirDefense){
        return false;
    }
    if let Area::Support{step,..}|Area::Infrastructure{step,..}=need.key.area{
        return u.slot==Slot::Building&&provider_step(Provider{category:ty.category,type_id:u.type_id})==step;
    }
    if let Goal::Contest(id)=need.goal{
        if !u.controllable()||!super::mandates::fits(rules,ty,u.traits,C::Screen)
            ||obs.observed_object_cell(id).is_none_or(|at|cell_distance(u.cell,at)>24){return false;}
        return obs.forces_enabled()&&super::economic_control::contest_defender(brain,rules,obs,id,visible)
            .is_some_and(|e|super::economic_control::contest_actor(brain,rules,obs,u,id,e));
    }
    if let Goal::ProtectIncome(id)=need.goal{
        if !brain.director.l1.income_stock(id,u.entity_id)||!u.controllable()||!super::mandates::fits(rules,ty,u.traits,C::Screen)
            ||obs.observed_object_cell(id).is_none_or(|at|cell_distance(u.cell,at)>24){return false;}
        let opponents=super::economic_control::threats(rules,obs,id,visible);
        return obs.forces_enabled()&&super::economic_control::guard_actor(brain,rules,obs,u,id,&opponents,visible);
    }
    if let Goal::Garrison(id)=need.goal{
        return obs.forces_enabled()&&obs.observed_object_cell(id).is_some_and(|at|
            super::field_service::can_stage(brain,rules,obs,u,id,at,visible));
    }
    if let Goal::Raid(id)|Goal::Intercept(id)=need.goal{
        return obs.forces_enabled()&&super::advantage::raid_actor_eligible(brain,rules,obs,u,id);
    }
    if !super::mandates::fits(rules,ty,u.traits,need.key.capability){return false;}
    if u.slot==Slot::Building{
        // A standing commissioned/constructing footprint is actual
        // infrastructure. Native CanBuild remains the operational gate.
        return true;
    }
    if !u.controllable()||obs.owned_by_hand(u.entity_id)
        ||brain.census.factory_handoffs.contains_key(&u.entity_id){return false;}
    if let Goal::SupportFront(front)=need.goal{
        let Some(plan)=brain.director.l1.support_plan(front,obs.tick())else{return false;};
        if !plan.stock_or_product(u.entity_id,Provider{category:ty.category,type_id:u.type_id}){return false;}
        // A current target-specific compatible gun, not merely the class
        // name or an old paid production receipt.
        if !visible.iter().any(|&e|plan.threats.contains(&e.entity_id)
            &&obs.visible_enemy_contains(e.entity_id)&&obs.is_hostile(e.entity_id)
            &&super::front_support::compatible_guard(rules,obs,u,e,plan.parent)){return false;}
    }
    if let Goal::Attack(target)=need.goal{
        if !brain.director.l1.front_stock(target,u.entity_id,Provider{category:ty.category,type_id:u.type_id},
            u.health_permille){return false;}
    }
    let task=matching_task(brain,need,u);
    // Holding an already delegated specialist is not permission to enter a
    // dangerous site. Preserve the exact lease during L3/L4 recovery instead
    // of treating temporary exposure as loss of stock and buying a replacement.
    if let Goal::Capture(id)=need.goal{
        if brain.tasking.matches(u.entity_id,need.goal)&&task!=Some(false)&&!obs.owns_object(id){
            return true;
        }
    }
    if u.health_permille<400{return false;}
    if task==Some(false)||brain.joint_ops.reserves(u.entity_id){return false;}
    let assigned=brain.tasking.matches(u.entity_id,need.goal);
    let recallable=brain.tasking.goal(u.entity_id).is_some_and(|goal|
        (brain.director.l1.support_handoff(goal,need.goal,u.entity_id,obs.tick())
            ||brain.director.l1.council().records().find(|r|r.need.goal==goal)
                .is_some_and(|donor|vera20k_skylyn_core::decision::recall_allowed(donor.need,need)))
        &&!u.in_service()&&obs.attack_target(u.entity_id).is_none()&&task.is_none());
    let native_mining=need.goal==Goal::Foundation(C::Harvester)
        &&matches!(u.mission.known(),Some(crate::sim::mission::MissionType::Harvest
            |crate::sim::mission::MissionType::Unload));
    let survey=matches!(need.goal,Goal::Survey|Goal::SurveyAsset(_))
        &&u.traits.scout&&brain.recon.sweeping(u.entity_id);
    if task!=Some(true)&&!assigned&&!recallable&&!native_mining&&!survey
        &&(u.in_service()||brain.census.exclusive.contains(&u.entity_id)){return false;}
    if survey&&task==Some(false){return false;}
    if let Some(current)=obs.attack_target(u.entity_id){
        if matches!(need.key.capability,C::LineCombat|C::Siege|C::Screen|C::AntiAir)
            &&!matches!(need.goal,Goal::Defense|Goal::AirDefense|Goal::Muster|Goal::Rebuild)
            &&!matches!(need.key.area,Area::Target(id) if id==current){return false;}
    }
    if matches!(need.goal,Goal::Defense|Goal::AirDefense)
        &&!brain.census.home_cells.iter().any(|&at|cell_distance(at,u.cell)<=18){return false;}
    // A last-seen asset can hold or allocate EXISTING engineer stock
    // for a safe bounded approach. Native purchase/capture gates below
    // remain current-contact-only; no fog lookup is authorized.
    if let Goal::Capture(target)=need.goal{
        if obs.current_contact(rules,target).is_none(){
            if obs.owns_object(target)||visible.len()>512{return false;}
            let ongoing=assigned&&task==Some(true)
                &&super::safety::native_capture_target(obs,u)==Some(target)
                &&brain.tracked.tasks.get(u.entity_id).and_then(|j|j.cell).is_some_and(|at|
                    !obs.is_cell_visible(at.0,at.1)
                    &&super::safety::capture_leg_safe(rules,obs,u.entity_id,u.cell,at,visible));
            return ongoing||super::asset_intel::approach(&brain.asset_intel,rules,obs,u,target,visible).is_some();
        }
    }
    if let Goal::Breach(target)=need.goal{
        // Hold actual assigned stock through a temporary danger/reposition
        // episode; do not purchase a replacement for a brief blocked route.
        return super::siege_work::compatible(rules,obs,u,target)&&(assigned
            ||super::siege_work::ready(rules,obs,u,target,visible)
            ||super::siege_work::post(rules,obs,u,target,visible,None).is_some());
    }
    if !(native_mining||survey||route_from(brain,rules,obs,ty,need,u.cell))
        ||!target_combat_compatible(rules,obs,need,u){return false;}
    if let Goal::BridgeRepair(id)=need.goal{
        if !obs.can_take_building(rules,u.entity_id,id)
            ||!super::safety::specialist_approach_safe(rules,obs,u.entity_id,id){return false;}
    }
    if let Goal::Capture(id)=need.goal{
        // Existing endangered engineers are an L3 recovery problem, not
        // a pretext to send more. Independent purchase qualification also
        // checks the current site and exact producer-to-site route.
        if visible.len()>512{return false;}
        let Some(site)=obs.current_contact(rules,id)else{return false;};
        if !super::site_risk::capture_site_safe(&brain.census,rules,obs,id,visible){return false;}
        if super::site_risk::engineer_route_risk(rules,obs,ty,visible,u.cell,site.cell)>2{
            let posts=super::orders::building_perimeter(rules,obs,id);
            if super::action_tools::capture_detour(rules,obs,u,&posts,visible,None).is_none(){return false;}
        }
    }
    true
}

/// Product capability for an already held external item or an authorized
/// exact quote. Complex raid abilities require the specialist L1 candidate,
/// not a generic direct-fire guess.
pub(super) fn product_matches(rules:&RuleSet,obs:&Observation<'_>,need:Need,p:Provider,
    candidates:&[vera20k_skylyn_core::decision::Product<Provider>])->bool{
    let Some(ty)=exact_type(rules,obs,p)else{return false;};
    if let Area::Support{step,..}|Area::Infrastructure{step,..}=need.key.area{return provider_step(p)==step;}
    if matches!(need.key.capability,C::Raider)||matches!(need.goal,Goal::Attack(_)|Goal::Breach(_)|Goal::Contest(_)|Goal::Defense|Goal::AirDefense|Goal::SupportFront(_)){
        // L1 queried these candidates against its local target context.
        return candidates.iter().any(|c|c.key==p);
    }
    super::mandates::fits(rules,ty,Traits::of(rules,ty),need.key.capability)
}

/// Validate an exact current/alternate producer for the selected L1 goal.
/// Never substitute a factory across a disconnected island. This is a route
/// witness, not a path ETA or a native admission.
pub(super) fn producer_appropriate(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    need:Need,ty:&ObjectType,producer:u64,visible:&[EnemyEntity])->bool{
    if !obs.owns_object(producer)||obs.owned_by_hand(producer)
        ||obs.observed_object_cell(producer).is_none(){return false;}
    if ty.category==ObjectCategory::Building{return true;}
    if let Goal::SupportFront(front)=need.goal{
        let Some(plan)=brain.director.l1.support_plan(front,obs.tick())else{return false;};
        let Some(target)=plan.purchase_target else{return false;};
        let Some(anchor)=super::front_support::anchor_for(brain,rules,obs,&plan.primary,plan.parent,front)else{return false;};
        // Recheck that the quoted threat actually still endangers the
        // protected force and has not been answered. This is a purchase
        // admission witness, not an instruction to chase that contact.
        if !super::front_support::opponents(brain,rules,obs,&anchor,front,visible).iter().any(|e|
            e.quote.target==target&&e.quote.hp.saturating_sub(e.quote.responding90.saturating_mul(2))>=e.quote.hp.div_ceil(3)){
            return false;
        }
    }
    if let Goal::Raid(id)=need.goal{
        if visible.len()>512{return false;}
        let Some(contact)=obs.current_contact(rules,id).filter(|c|!c.own)else{return false;};
        return obs.is_hostile(id)&&super::regional_production::ground_route(rules,obs,ty,
            producer,contact.cell,None,visible,true);
    }
    if let Goal::Capture(id)=need.goal{
        if visible.len()>512||!super::site_risk::capture_site_safe(&brain.census,rules,obs,id,visible){return false;}
        let Some(site)=obs.current_contact(rules,id)else{return false;};
        if !obs.object_type(rules,site.type_id).is_some_and(|t|t.capturable)
            ||(!obs.visible_passive_structure(id)&&!obs.is_hostile(id)){return false;}
        return super::regional_production::ground_route(rules,obs,ty,producer,site.cell,Some(id),visible,true);
    }
    let exits=super::orders::building_perimeter(rules,obs,producer);
    if ty.movement_zone==MovementZone::Fly{
        return obs.observed_object_cell(producer).is_some_and(|at|route_from(brain,rules,obs,ty,need,at));
    }
    exits.into_iter().any(|from|route_from(brain,rules,obs,ty,need,from))
}

/// L1 owns non-standard primary routing. Ordinary current reachable producer
/// is enough; only an inaccessible current exit can justify an alternate.
/// Observe current holder before switching; no paid line is disturbed.
pub(super) fn strategic_producer(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    need:Need,p:Provider,visible:&[EnemyEntity])->Option<u64>{
    let ty=exact_type(rules,obs,p)?;
    let current=obs.current_producer(rules,ty)?;
    if producer_appropriate(brain,rules,obs,need,ty,current,visible){return Some(current);}
    if !matches!(category_for_object(ty),ProductionCategory::Infantry|ProductionCategory::Vehicle|ProductionCategory::Ship)
        ||!idle_line(obs,category_for_object(ty)){return None;}
    super::regional_production::options(brain,rules,obs,ty).into_iter().filter(|&other|other!=current)
        .filter(|&other|producer_appropriate(brain,rules,obs,need,ty,other,visible))
        .min_by_key(|&other|{
            let at=obs.observed_object_cell(other);
            let target=match need.key.area{Area::Target(id)=>obs.current_contact(rules,id).map(|c|c.cell),_=>home(brain)};
            (at.zip(target).map_or(i32::MAX,|(a,b)|cell_distance(a,b)),other)
        })
}
