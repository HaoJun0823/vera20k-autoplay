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
            if let Some(prior)=brain.asset_intel.prior(obs,target){
                if matches!(need.goal,Goal::SurveyAsset(_)){
                    return super::regional_knowledge::observation_post(rules,obs,ty,from,prior.cell,&[],|_|true).is_some();
                }
                if matches!(need.goal,Goal::Capture(_)){
                    return obs.authored_perimeter_for(rules,prior,zone).into_iter().any(|post|
                        obs.authored_reachable(zone,from,post)&&obs.has_zone_grid()&&obs.can_reach(zone,from,post));
                }
            }
            return matches!(need.goal,Goal::SurveyAsset(_)|Goal::Capture(_))
                &&brain.asset_intel.hypothesis(rules,obs,target).is_some_and(|(_,posts)|
                    zone==MovementZone::Fly||obs.has_zone_grid()&&posts.iter().any(|&(x,y)|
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
/// AP111: exact physical attack stock does not need a walk to the
/// target's footprint when it is already a native-ready gun. This is
/// qualification of inventory, never a grant of an Attack or a safety veto
/// override. Future production continues to require route_from.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum AttackStockAccess { Ready, Approach, Missing }

pub(super) fn attack_stock_access(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    ty:&ObjectType,need:Need,u:&Unit)->AttackStockAccess{
    use crate::sim::control::observation::Engage;
    let Goal::Attack(target)=need.goal else{return AttackStockAccess::Missing;};
    if need.key.area!=Area::Target(target){return AttackStockAccess::Missing;}
    let actor=u.entity_id;
    // Do not pass a remembered/hidden enemy ID into a native pair query.
    if !u.controllable()||!obs.owns_object(actor)||obs.owned_by_hand(actor)
        ||obs.observed_object_cell(actor).is_none()
        ||!obs.visible_enemy_contains(target)||!obs.is_hostile(target){
        return AttackStockAccess::Missing;
    }
    if obs.engage(rules,actor,target)==Engage::Ready&&!obs.out_of_ammo(actor)
        &&obs.can_contribute_attack(rules,actor,target){
        return AttackStockAccess::Ready;
    }
    if route_from(brain,rules,obs,ty,need,u.cell){AttackStockAccess::Approach}
    else{AttackStockAccess::Missing}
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

/// A previous exact duty has ended at L1 but L3 has not yet removed its
/// native context. This is a one-allocation-pass reason to wait for stock,
/// NOT available stock, a new lease, or a reason to dispatch an engineer.
pub(super) fn settling_candidate(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    need:Need,u:&Unit,visible:&[EnemyEntity])->Option<vera20k_skylyn_core::contracts::TaskId>{
    let actor=u.entity_id;
    if !matches!(need.goal,Goal::Capture(_)|Goal::Survey|Goal::SurveyAsset(_))
        ||!u.controllable()||!obs.owns_object(actor)||obs.owned_by_hand(actor)
        ||u.health_permille<600||obs.observed_object_cell(actor).is_none()
        ||obs.inside_transport(actor).is_some()||obs.own_warp_in_progress(actor)
        ||brain.joint_ops.reserves(actor)||brain.census.factory_handoffs.contains_key(&actor)
        ||brain.tracked.held(obs.tick(),actor)||brain.safety.specialist_returning(actor)
        ||obs.attack_target(actor).is_some()||visible.len()>512{return None;}
    let live=brain.tasking.goal(actor).and_then(|g|brain.director.l1.council().demand(obs.tick(),g));
    let (old,task)=brain.tasking.settling_duty(actor,live)?;
    if old==need.goal||brain.director.l1.actor_paused(obs.tick(),need.goal,actor)
        ||brain.tracked.tasks.get(actor).is_some_and(|j|j.duty!=Some(task))
        ||!super::safety::safe_attack_leg(rules,obs,u,u.cell,visible){return None;}
    let ty=obs.object_type(rules,u.type_id)?;
    if !super::mandates::fits(rules,ty,u.traits,need.key.capability){return None;}
    if let Goal::Capture(target)=need.goal{
        if let Some(site)=obs.current_contact(rules,target){
            if !super::site_risk::capture_site_safe(&brain.census,rules,obs,target,visible)
                ||super::site_risk::engineer_route_risk(rules,obs,ty,visible,u.cell,site.cell)>2
                ||!route_from(brain,rules,obs,ty,need,u.cell){return None;}
        }else{
            let post=super::asset_intel::approach(&brain.asset_intel,rules,obs,u,target,visible)?;
            if !super::safety::engineer_leg_safe(brain,rules,obs,actor,u.cell,post,visible){return None;}
        }
    }else if need.goal!=Goal::Survey&&!route_from(brain,rules,obs,ty,need,u.cell){return None;}
    Some(task)
}

/// On-map currently qualified, distinguish exclusive native work from
/// unrelated idle stock. An exact matching existing task is evidence for the
/// *same* goal only. No movement orders are authorized by this predicate.
pub(super) fn stock_qualified(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    need:Need,u:&Unit,visible:&[EnemyEntity])->bool{
    stock_qualified_with_owner(brain,rules,obs,need,u,visible,brain.procurement.stock_owner(u.entity_id))
}
/// Qualification must use the actual allocating ledger, not a default
/// AssistBrain slot during the L2 transaction.
pub(super) fn stock_qualified_with_owner(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    need:Need,u:&Unit,visible:&[EnemyEntity],owner:Option<vera20k_skylyn_core::contracts::DemandRef>)->bool{
    let live=brain.tasking.goal(u.entity_id).and_then(|g|
        brain.director.l1.council().demand(obs.tick(),g));
    let desired=brain.director.l1.council().demand(obs.tick(),need.goal);
    if owner.is_some()&&owner!=desired&&!brain.tasking.duty_snapshot(u.entity_id)
        .is_some_and(|(_,spec,_)|Some(spec.lease.demand)==owner){return false;}
    if brain.director.l1.actor_paused(obs.tick(),need.goal,u.entity_id)
        ||brain.tasking.review_holds_stock(u.entity_id,live)||brain.tasking.rotating(u.entity_id){return false;}
    if super::ferry_work::is_ferry(need.goal){
        return brain.director.l1.ferry().is_some_and(|p|super::ferry_work::stock(obs,p,need.goal,u.entity_id));
    }
    if brain.director.l1.ferry().is_some_and(|p|u.entity_id==p.passenger||u.entity_id==p.carrier){
        return false;
    }
    if brain.director.l1.ferry_handoff(obs.tick()).is_some_and(|(site,actor)|actor==u.entity_id&&need.goal!=Goal::Capture(site)){
        return false;
    }
    if !obs.owns_object(u.entity_id)||obs.observed_object_cell(u.entity_id).is_none()
        ||obs.health(u.entity_id).is_none_or(|hp|hp<=0){return false;}
    let Some(ty)=obs.object_type(rules,u.type_id)else{return false;};
    if super::siege_work::missile_type(rules,ty)&&!matches!(need.goal,
        Goal::Breach(_)|Goal::Muster|Goal::MobileStandby|Goal::Reserve){return false;}
    let actual_defense=matches!(need.goal,Goal::Defense|Goal::AirDefense)&&!need.forecast_readiness();
    if brain.director.l1.income_reserved(u.entity_id)&&!actual_defense&&!matches!(need.goal,Goal::ProtectIncome(_)){
        return false;
    }
    if brain.director.l1.pressure_reserved_elsewhere(need.goal,u.entity_id)
        &&!actual_defense
        // Keep the still-live flexible donor qualified until the recipient
        // is actually validated; L2 releases before reserving the same ID.
        &&!(brain.tasking.matches(u.entity_id,need.goal)&&matches!(need.goal,
            Goal::Survey|Goal::Muster|Goal::Reserve|Goal::MobileStandby|Goal::Rebuild)){return false;}

    if let Some((site,air))=super::branch_defense::target(need){
        return super::branch_defense::subject(brain,rules,obs,site).is_some_and(|at|
            super::branch_defense::covers(rules,obs,u.entity_id,at,air));
    }
    if let Area::Support{step,..}|Area::Infrastructure{step,..}=need.key.area{
        return u.slot==Slot::Building&&provider_step(Provider{category:ty.category,type_id:u.type_id})==step;
    }
    if let Goal::Contest(id)=need.goal{
        if !u.controllable()||!super::mandates::fits(rules,ty,u.traits,C::Screen)
            ||obs.observed_object_cell(id).is_none_or(|at|cell_distance(u.cell,at)>24){return false;}
        return obs.forces_enabled()&&super::economic_control::contest_defender(brain,rules,obs,id,visible)
            .is_some_and(|e|super::economic_control::contest_actor_with_stock(brain,rules,obs,u,id,e,owner.is_some()));
    }
    if let Goal::ProtectIncome(id)=need.goal{
        if !brain.director.l1.income_stock(id,u.entity_id)||!u.controllable()||!super::mandates::fits(rules,ty,u.traits,C::Screen)
            ||obs.observed_object_cell(id).is_none_or(|at|cell_distance(u.cell,at)>24){return false;}
        let opponents=super::economic_control::threats(rules,obs,id,visible);
        return obs.forces_enabled()&&super::economic_control::guard_actor(brain,rules,obs,u,id,&opponents,visible,owner.is_some());
    }
    if let Goal::Garrison(id)=need.goal{
        return obs.forces_enabled()&&obs.observed_object_cell(id).is_some_and(|at|
            super::field_service::can_stage(brain,rules,obs,u,id,at,visible));
    }
    if let Goal::Raid(id)|Goal::Intercept(id)=need.goal{
        return obs.forces_enabled()&&super::advantage::raid_actor_eligible_with_stock(brain,rules,obs,u,id,owner.is_some());
    }
    // A present armed scout can cover a visible engineer near an owned
    // vulnerable structure. This exception applies to physical stock only;
    // it does not change the Screen production catalog or specialist jobs.
    let capture_scout=need.goal==Goal::Defense&&u.traits.scout&&u.traits.armed
        &&!u.traits.irreplaceable&&!u.traits.suicide&&!u.traits.carries
        &&super::regional_advantage::usable(brain,obs,u)&&u.health_permille>=650
        &&visible.len()<=512&&visible.iter().copied().any(|e|
            cell_distance(u.cell,e.cell)<=18&&super::tasking::capture_risk(brain,rules,obs,e).is_some()
            &&obs.can_contribute_attack(rules,u.entity_id,e.entity_id)
            &&super::advance::ordinary::route_ok(brain,rules,obs,u,e));
    if !(super::mandates::fits(rules,ty,u.traits,need.key.capability)||capture_scout
        ||need.goal==Goal::MobileStandby&&super::advantage::parasite_stock(rules,ty,u.traits)){
        return false;
    }
    if u.slot==Slot::Building{
        // A standing commissioned/constructing footprint is actual
        // infrastructure. Native CanBuild remains the operational gate.
        return true;
    }
    if !u.controllable()||obs.owned_by_hand(u.entity_id)
        ||brain.census.factory_handoffs.contains_key(&u.entity_id){return false;}
    if let Goal::SurveyAsset(target)=need.goal{
        if brain.director.l1.regional_survey(obs.tick())==Some(target){
            let Some(prior)=brain.asset_intel.prior(obs,target)else{return false;};
            if super::regional_knowledge::observation_post(rules,obs,ty,u.cell,prior.cell,visible,|post|
                obs.has_zone_grid()&&obs.can_reach(ty.movement_zone,u.cell,post)).is_none(){
                return false;
            }
        }
    }
    if let Goal::SupportFront(front)=need.goal{
        let Some(plan)=brain.director.l1.support_plan(front,obs.tick())else{return false;};
        if !plan.stock_or_product(u.entity_id,Provider{category:ty.category,type_id:u.type_id}){return false;}
        // A current target-specific compatible gun, not merely the class
        // name or an old paid production receipt.
        if plan.threats.is_empty()&&matches!(plan.parent,Goal::Capture(_))&&plan.stock.contains(&u.entity_id)
            &&plan.product.is_none()&&need.max_new==0{
            let Some(a)=super::front_support::anchor_for(brain,rules,obs,&plan.primary,plan.parent,front)else{return false;};
            if !super::front_support::quiet_capture_guard(brain,rules,obs,u,&a,visible,
                plan.until.saturating_sub(obs.tick())){return false;}
        }else if !visible.iter().any(|&e|plan.threats.contains(&e.entity_id)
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
        &&!u.in_service()&&super::tasking::open_attack_interruptible(brain,rules,obs,u.entity_id)&&task.is_none());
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
            &&!matches!(need.key.area,Area::Target(id) if id==current)
            &&!recallable{return false;}
    }
    // A responder on a disconnected outpost or at an active refinery
    // can defend a currently witnessed contact without walking to the
    // primary base. This qualifies existing stock, not a remote purchase.
    let local_defense=matches!(need.goal,Goal::Defense|Goal::AirDefense)&&visible.len()<=512
        &&visible.iter().copied().any(|e|cell_distance(u.cell,e.cell)<=18
            &&super::tasking::home_threat(brain,rules,obs,e)
            &&obs.can_contribute_attack(rules,u.entity_id,e.entity_id)
            &&(obs.engage(rules,u.entity_id,e.entity_id)==crate::sim::control::observation::Engage::Ready
                ||obs.has_zone_grid()&&obs.can_reach(ty.movement_zone,u.cell,e.cell)));
    if matches!(need.goal,Goal::Defense|Goal::AirDefense)&&!local_defense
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
            ||(super::siege_work::waiting_at_post(rules,obs,u,target)
                &&super::siege_work::safe_here(rules,obs,u,visible))
            ||super::siege_work::post(rules,obs,u,target,visible,None).is_some());
    }
    // Stock-only staging can happen on a currently safe field/island
    // without proving a route to the primary base. Never grants a purchase.
    let local_standby=matches!(need.goal,Goal::EngineerStandby|Goal::MobileStandby)
        &&need.max_new==0&&super::tasking::safe_standby_position(brain,rules,obs,u,visible);
    let local_survey=need.goal==Goal::Survey&&u.traits.scout
        &&super::tasking::safe_standby_position(brain,rules,obs,u,visible);
    let local_field=matches!(need.goal,Goal::Muster|Goal::MobileStandby)&&super::regional_advantage::usable(brain,obs,u)
        &&obs.has_zone_grid()&&obs.is_ground_walkable(u.cell.0,u.cell.1);
    // Actual existing engineer stock uses the same observed layer as L3
    // and final admission. Producer/future stock still uses route_from.
    let attack_access=matches!(need.goal,Goal::Attack(_)).then(||
        attack_stock_access(brain,rules,obs,ty,need,u));
    let stock_route=||match need.goal{
        Goal::Attack(_)=>attack_access.is_some_and(|a|a!=AttackStockAccess::Missing),
        Goal::Capture(id)=>obs.current_contact(rules,id).is_some_and(|contact|
            !contact.own&&obs.object_type(rules,contact.type_id).is_some_and(|victim|
                victim.capturable&&(obs.visible_passive_structure(id)||obs.is_hostile(id)))
            &&super::orders::engineer_perimeter_access(rules,obs,u.entity_id,id)==Some(true)),
        _=>route_from(brain,rules,obs,ty,need,u.cell),
    };
    if !(native_mining||survey||local_standby||local_survey||local_field||local_defense||stock_route())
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
        if !obs.can_take_building(rules,u.entity_id,id)
            ||!super::site_risk::capture_site_safe(&brain.census,rules,obs,id,visible){return false;}
        if super::site_risk::engineer_route_risk(rules,obs,ty,visible,u.cell,site.cell)>2
            ||!super::safety::engineer_current_approach(brain,rules,obs,u.entity_id,id,visible){
            let posts=super::orders::building_perimeter(rules,obs,id);
            if super::action_tools::capture_detour(&brain.safety,rules,obs,u,&posts,visible,None).is_none(){return false;}
        }
    }
    // Sample only the changed physical qualification, not every ready
    // unit. This does not certify a lease, queued attack or combat effect.
    if attack_access==Some(AttackStockAccess::Ready)&&obs.tick()%120<15
        &&!route_from(brain,rules,obs,ty,need,u.cell){
        log::info!("auto play: ap111_ready_stock_access {}",serde_json::json!({
            "tick":obs.tick(),"house":obs.house().index(),"actor":u.entity_id,
            "goal":format!("{:?}",need.goal),"native_ready":true,
            "legacy_approach":false,"stock_qualified":true,
            "l1_preferred":matches!(need.goal,Goal::Attack(target) if brain.director.l1.front_preferred(target,u.entity_id)),
            "already_assigned":assigned
        }));
    }
    true
}

/// Product capability for an already held external item or an authorized
/// exact quote. Complex raid abilities require the specialist L1 candidate,
/// not a generic direct-fire guess.
pub(super) fn product_matches(rules:&RuleSet,obs:&Observation<'_>,need:Need,p:Provider,
    candidates:&[vera20k_skylyn_core::decision::Product<Provider>])->bool{
    let Some(ty)=exact_type(rules,obs,p)else{return false;};
    if let Some((_,air))=super::branch_defense::target(need){
        return ty.category==ObjectCategory::Building&&super::branch_defense::range(rules,ty,air)>0
            &&candidates.iter().any(|c|c.key==p);
    }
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
    if let Some((site,air))=super::branch_defense::target(need){
        return super::branch_defense::subject(brain,rules,obs,site).is_some_and(|at|
            super::branch_defense::range(rules,ty,air)>0&&!super::branch_defense::has_cover(rules,obs,at,air));
    }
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
        if visible.len()>512{return false;}
        let Some(site)=obs.current_contact(rules,id)else{
            // Only an unrefuted authored opportunity can buy new stock;
            // last-seen memory is approach-only. Real producer exit + actual
            // route pressure are independently checked before purchasing.
            let Some(prior)=brain.asset_intel.prior(obs,id)else{return false;};
            let posts=obs.authored_perimeter_for(rules,prior,ty.movement_zone);
            return super::orders::building_perimeter(rules,obs,producer).into_iter().any(|from|
                posts.iter().any(|&post|obs.authored_reachable(ty.movement_zone,from,post)
                    &&obs.has_zone_grid()&&obs.can_reach(ty.movement_zone,from,post)
                    &&super::site_risk::prospective_ground_leg(rules,obs,ty,visible,from,post)));
        };
        if !super::site_risk::capture_site_safe(&brain.census,rules,obs,id,visible){return false;}
        if !obs.engineering_site(rules,id).is_some_and(|(_,repair)|!repair)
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

#[cfg(all(test, tests_sim_p_s))]
pub(in crate::sim::strategy::assist) mod ap111_tests {
    use super::*;
    use crate::sim::{control::observation::Engage,pathfinding::{PathGrid,zone_map::ZoneGrid}};
    use vera20k_skylyn_core::{decision::NeedKey,demand::Purpose};

    pub(in crate::sim::strategy::assist) fn scene()->(crate::sim::world::Simulation,RuleSet,u64,u64,u64){
        let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n1=ARTY\n[BuildingTypes]\n0=PRIZE\n\
             [TANK]\nStrength=100\nSpeed=5\nPrimary=Gun\nArmor=none\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [ARTY]\nStrength=100\nSpeed=5\nPrimary=LongGun\nArmor=none\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [Gun]\nDamage=20\nROF=20\nRange=4\nWarhead=SA\nProjectile=Bullet\n\
             [LongGun]\nDamage=20\nROF=20\nRange=12\nWarhead=SA\nProjectile=Bullet\n\
             [Bullet]\nAG=yes\nAA=no\nInviso=yes\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [PRIZE]\nStrength=500\nFoundation=1x1\n",
        )).expect("attack stock fixture rules");
        let mut sim=crate::sim::arena_fixture::rival_arena_known(&rules,0xA436);
        sim.intern_rule_type_ids(&rules);sim.resolve_type_handles(&rules);
        let arty=sim.spawn_object("ARTY","Americans",10,20,255,&rules).unwrap();
        let tank=sim.spawn_object("TANK","Americans",10,21,255,&rules).unwrap();
        let target=sim.spawn_object("PRIZE","Russians",19,20,255,&rules).unwrap();
        (sim,rules,arty,tank,target)
    }
    pub(in crate::sim::strategy::assist) fn need(target:u64)->Need{
        Need{goal:Goal::Attack(target),key:NeedKey{capability:C::LineCombat,area:Area::Target(target)},
            purpose:Purpose::ImmediateTask,threshold:1,max_new:0,priority:90,window:Some(2700),requires_forces:true}
    }

    #[test]
    fn ap111_ready_fire_qualifies_existing_stock_across_disconnected_ground(){
        use super::super::advance::ordinary::{route_check,AttackRouteCheck};
        let (mut sim,rules,arty,tank,target)=scene();
        let owner=sim.interner.intern("Americans");
        let mut grid=PathGrid::new(40,40);
        for y in 0..40{grid.set_blocked(15,y,true);}
        *sim.zone_grid_mut_for_test()=Some(ZoneGrid::following_path_grid(&grid));
        let obs=Observation::new(&sim,owner);
        let mut brain=AssistBrain::new(0xA436);
        brain.rebuild_census(&rules,&obs);
        let a=brain.census.unit(arty).unwrap();
        let t=brain.census.unit(tank).unwrap();
        let a_ty=obs.object_type(&rules,a.type_id).unwrap();
        let t_ty=obs.object_type(&rules,t.type_id).unwrap();
        let n=need(target);
        let contact=obs.visible_enemy_entities().find(|e|e.entity_id==target).unwrap();
        assert!(obs.has_zone_grid()&&obs.is_hostile(target));
        assert_eq!(obs.engage(&rules,arty,target),Engage::Ready);
        assert_eq!(obs.engage(&rules,tank,target),Engage::OutOfRange);
        // The original producer/approach route is genuinely absent.
        assert!(!route_from(&brain,&rules,&obs,a_ty,n,a.cell));
        assert!(!route_from(&brain,&rules,&obs,t_ty,n,t.cell));
        assert_eq!(attack_stock_access(&brain,&rules,&obs,a_ty,n,a),AttackStockAccess::Ready);
        assert_eq!(attack_stock_access(&brain,&rules,&obs,t_ty,n,t),AttackStockAccess::Missing);
        assert_eq!(route_check(&brain,&rules,&obs,a,contact),AttackRouteCheck::Allowed);
        assert_eq!(route_check(&brain,&rules,&obs,t,contact),AttackRouteCheck::TargetRoute);
    }

    #[test]
    fn ap111_approaching_stock_requires_route_and_exact_target_key(){
        let (mut sim,rules,arty,tank,target)=scene();
        let owner=sim.interner.intern("Americans");
        *sim.zone_grid_mut_for_test()=Some(ZoneGrid::following_path_grid(&PathGrid::new(40,40)));
        let obs=Observation::new(&sim,owner);
        let mut brain=AssistBrain::new(0xA436);
        brain.rebuild_census(&rules,&obs);
        let t=brain.census.unit(tank).unwrap();
        let ty=obs.object_type(&rules,t.type_id).unwrap();
        let n=need(target);
        assert_eq!(obs.engage(&rules,tank,target),Engage::OutOfRange);
        assert!(route_from(&brain,&rules,&obs,ty,n,t.cell));
        assert_eq!(attack_stock_access(&brain,&rules,&obs,ty,n,t),AttackStockAccess::Approach);
        let a=brain.census.unit(arty).unwrap();
        let a_ty=obs.object_type(&rules,a.type_id).unwrap();
        let mut wrong=n;wrong.key.area=Area::Target(target.saturating_add(1));
        assert_eq!(attack_stock_access(&brain,&rules,&obs,a_ty,wrong,a),AttackStockAccess::Missing);
        let friendly=need(tank);
        assert_eq!(attack_stock_access(&brain,&rules,&obs,a_ty,friendly,a),AttackStockAccess::Missing);
    }
}
