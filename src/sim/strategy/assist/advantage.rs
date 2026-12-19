//! AP-024 native L0 projection and L2/L4 adapter. The portable core scores
//! evidence; the existing task ledger, production budget and admission
//! funnel remain the sole owners of commitments and commands.
use std::collections::BTreeMap;
use crate::rules::{object_type::{ObjectCategory,ObjectType},ruleset::RuleSet};
use crate::sim::{control::{Goal,brain::Outbox,observation::Observation},intern::InternedId,
    mission::MissionType,production::CanBuild};
use vera20k_skylyn_core::advantage::{self as policy,CargoChange,WalletFlow,WalletSample};
use super::{AssistBrain,advance::cell_distance,census::{self,Unit},tasks::{JobKind,EndReason},
    tracked::TrackedKind,pilots::Pilot};

#[derive(Debug,Default)]
pub(super) struct Advantage {
    anchor:Option<WalletSample>,
    flow:Option<WalletFlow>,
    cargo:BTreeMap<u64,(u32,bool)>,
    collected:u64,
    unloading:u64,
    unexplained:u64,
    next_raid:u64,
    // One deferred cancellation, never a second actor lease. Only a still
    // matching native target may be stopped after an unconfirmed task end.
    ended_raid:Option<(u64,u64)>,
}

impl Advantage {
    pub(super) fn release_actor(&mut self,actor:u64) {
        if self.ended_raid.is_some_and(|(id,_)|id==actor){self.ended_raid=None;}
    }
    pub(super) fn release_forces(&mut self) { self.ended_raid=None; }

    pub(super) fn raid_ended(&mut self,now:u64,actor:u64,target:Option<u64>,reason:EndReason) {
        self.next_raid=now.saturating_add(180);
        if !matches!(reason,EndReason::EffectObserved|EndReason::ScopeReleased|EndReason::ActorUnavailable) {
            self.ended_raid=target.map(|id|(actor,id));
        }
        log::info!("auto play: skylyn_advantage_raid_end tick={now} actor={actor} target={target:?} reason={reason:?}");
    }
}

pub(super) fn observe(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>) {
    let now=obs.tick();
    if now%15!=0 {return;}
    let current=WalletSample{tick:now,cash:obs.credits(),spent:obs.spent_credits()};
    let state=&mut brain.advantage;
    let mut next=BTreeMap::new();
    let mut idle=0usize;
    for u in &brain.census.units {
        if !u.traits.harvester {continue;}
        let Some(cargo)=obs.miner_cargo_bales(u.entity_id) else{continue;};
        let docking=u.mission.known()==Some(MissionType::Unload)
            ||obs.own_destination_object(u.entity_id).is_some_and(|id|
                obs.owns_object(id)&&obs.entity_type(rules,id).is_some_and(|ty|ty.resource_destination));
        if cargo==0&&!docking&&obs.destination(u.entity_id).is_none(){idle+=1;}
        if let Some(&(before,was_docking))=state.cargo.get(&u.entity_id){
            match policy::cargo_change(before,cargo,docking||was_docking) {
                CargoChange::Collected(n)=>state.collected=state.collected.saturating_add(u64::from(n)),
                CargoChange::UnloadCandidate(n)=>state.unloading=state.unloading.saturating_add(u64::from(n)),
                CargoChange::UnexplainedDecrease(n)=>state.unexplained=state.unexplained.saturating_add(u64::from(n)),
                CargoChange::Unchanged=>{},
            }
        }
        next.insert(u.entity_id,(cargo,docking));
    }
    state.cargo=next;
    match state.anchor {
        None=>state.anchor=Some(current),
        Some(before) if now<before.tick||current.spent<before.spent=>{
            state.anchor=Some(current);state.flow=None;
            state.collected=0;state.unloading=0;state.unexplained=0;
        }
        Some(before) if now.saturating_sub(before.tick)>=600=>{
            state.flow=policy::WalletFlow::between(before,current);
            log::info!("auto play: skylyn_advantage_economy tick={now} cash={} gross={} spending={} elapsed={} miners={} idle={} collected={} unloading_candidate={} unexplained_decrease={}",
                current.cash,state.flow.map_or(-1,|f|f.gross),state.flow.map_or(-1,|f|f.spending),
                now.saturating_sub(before.tick),state.cargo.len(),idle,state.collected,state.unloading,state.unexplained);
            state.anchor=Some(current);
            state.collected=0;state.unloading=0;state.unexplained=0;
        }
        _=>{},
    }
}

pub(super) fn income_priority(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->bool {
    let floor=super::economy::line_vehicle_floor(rules,obs).unwrap_or(700);
    brain.advantage.flow.is_some_and(|f|f.strained(floor))
        && obs.credits()<floor.saturating_mul(3)
        && brain.census.ore_targets.is_some_and(|t|t.harvesters>brain.census.harvesters)
        && !brain.director.core_at_risk() && !brain.director.under_attack_now()
        // Don't buy a new miner as the first answer to a fleet of parked ones.
        && brain.advantage.cargo.values().any(|(cargo,docking)|*cargo>0||*docking)
}

fn core_safe(brain:&AssistBrain)->bool {
    !brain.director.core_at_risk()&&!brain.director.under_attack_now()
        &&!brain.director.recovering_income()&&!brain.director.recovering_under_fire()
}

fn screen(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,exclude:u64)->usize {
    brain.census.units.iter().filter(|u|u.entity_id!=exclude
        &&brain.census.main_available(u)&&census::ground_combatant(rules,obs,u)
        &&brain.tracked.tasks.get(u.entity_id).is_none()
        &&brain.census.home_cells.iter().any(|at|cell_distance(*at,u.cell)<=16))
        .count()
}

fn chain(brain:&AssistBrain)->bool {
    brain.census.yards>0&&brain.census.refineries>0&&brain.census.harvesters>0
}

fn specialist(rules:&RuleSet,ty:&ObjectType,u:&Unit)->bool {
    u.traits.scout||Pilot::of(rules,ty)==Pilot::Parasite
}

fn eligible_target(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,ty:&ObjectType,
    id:u64,target:&ObjectType,cell:(u16,u16))->bool {
    if !obs.visible_enemy_contains(id)||!obs.is_hostile(id)||obs.visible_enemy_invulnerable(id)
        ||cell_distance(u.cell,cell)>24 {return false;}
    let parasite=Pilot::of(rules,ty)==Pilot::Parasite;
    let compatible=if parasite {
        target.resource_gatherer&&target.category==ObjectCategory::Vehicle
            &&obs.parasite_reach_against(rules,u.entity_id,id)>0
    }else{
        u.traits.scout&&target.category==ObjectCategory::Infantry
            &&(target.engineer||(cell_distance(u.cell,cell)<=8
                &&obs.visible_enemy_entities().any(|asset|cell_distance(asset.cell,cell)<=12
                    &&obs.object_type(rules,asset.type_id).is_some_and(|t|
                        t.resource_destination||t.resource_gatherer))))
            &&obs.can_hurt(rules,u.entity_id,id)
    };
    compatible&&super::micro::raid_target_reachable(rules,obs,u.entity_id,target,cell)
        &&super::micro::safe_mining_raid_leg(rules,obs,u.entity_id,u.cell,cell)
}

fn cancel_native_attack(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    out:&mut Outbox,actor:u64,target:u64) {
    if brain.census.unit(actor).is_some_and(|u|u.controllable()&&!u.in_service())
        &&brain.tracked.tasks.get(actor).is_none()&&!out.ordered_this_frame(actor)
        &&obs.attack_target(actor)==Some(target)
        &&super::orders::admits(rules,obs,actor,&Goal::Stop) {
        let _=out.want(actor,0,Goal::Stop);
    }
}

pub(super) fn raids(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox) {
    let now=obs.tick();
    if let Some((actor,target))=brain.advantage.ended_raid.take(){
        cancel_native_attack(brain,rules,obs,out,actor,target);
    }
    let active=brain.tracked.tasks.entries().find(|(_,job)|job.kind==JobKind::EconomicRaid);
    if let Some((actor,job))=active {
        if now%15!=0&&core_safe(brain){return;}
        let Some(target)=job.target else{return;};
        let safe=core_safe(brain)&&chain(brain)&&screen(brain,rules,obs,actor)>=2
            &&brain.census.unit(actor).is_some_and(|u|u.controllable()&&!u.in_service()
                &&u.health_permille>=600&&obs.visible_enemy_contains(target)&&obs.entity_type(rules,actor).zip(obs.entity_type(rules,target))
                .zip(obs.observed_object_cell(target)).is_some_and(|((ty,enemy),cell)|
                    eligible_target(rules,obs,u,ty,target,enemy,cell)));
        if !safe {
            brain.tracked.cancel_for_safety(actor);
            brain.advantage.raid_ended(now,actor,Some(target),EndReason::SafetyBlocked);
            brain.advantage.ended_raid=None;
            cancel_native_attack(brain,rules,obs,out,actor,target);
            return;
        }
        if now.saturating_sub(job.last_requested)>=90 && obs.attack_target(actor)!=Some(target)
            &&!out.ordered_this_frame(actor) && !brain.tracked.held(now,actor) {
            let goal=Goal::Attack{target};
            if super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                actor,TrackedKind::Attack,Some(target),job.cell,goal) {
                let from=brain.census.unit(actor).unwrap().cell;
                brain.tracked.tasks.claim_requested(now,actor,JobKind::EconomicRaid,
                    Some(target),job.cell,from,goal);
            }
        }
        return;
    }
    if now<brain.advantage.next_raid||now%30!=0
        ||!policy::raid_allowed(core_safe(brain),chain(brain),screen(brain,rules,obs,0),false) {return;}
    let mut choices=Vec::new();
    for u in brain.census.units.iter().filter(|u|u.controllable()&&!u.in_service()
        &&u.health_permille>=750&&brain.tracked.tasks.get(u.entity_id).is_none()
        &&!brain.tracked.held(now,u.entity_id)&&!out.ordered_this_frame(u.entity_id)
        &&obs.attack_target(u.entity_id).is_none()
        &&!super::advance::ordinary::member(brain,u.entity_id)
        &&!super::advance::siege_member(brain,now,u.entity_id)
        &&!brain.census.detached.contains(&u.entity_id)) {
        let Some(ty)=obs.entity_type(rules,u.entity_id) else{continue;};
        if !specialist(rules,ty,u)||screen(brain,rules,obs,u.entity_id)<2 {continue;}
        let mut targets:Vec<_>=obs.visible_enemy_entities().filter(|e|
            cell_distance(u.cell,e.cell)<=24).collect();
        targets.sort_by_key(|e|(cell_distance(u.cell,e.cell),e.entity_id));
        for e in targets.into_iter().filter(|e|obs.object_type(rules,e.type_id).is_some_and(|t|
            t.resource_gatherer||t.category==ObjectCategory::Infantry)).take(12) {
            let Some(enemy)=obs.object_type(rules,e.type_id)else{continue;};
            if obs.destination(u.entity_id).is_some()&&cell_distance(u.cell,e.cell)>8 {continue;}
            if eligible_target(rules,obs,u,ty,e.entity_id,enemy,e.cell) {
                let priority=if enemy.resource_gatherer{0}else if enemy.engineer{1}else{2};
                choices.push((priority,cell_distance(u.cell,e.cell),u.entity_id,e.entity_id,e.cell,u.cell));
            }
        }
    }
    choices.sort_unstable();
    for (_,_,actor,target,cell,from) in choices {
        if !super::mission::owner_ready(brain,obs,actor,from){continue;}
        let goal=Goal::Attack{target};
        if super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
            actor,TrackedKind::Attack,Some(target),Some(cell),goal) {
            brain.tracked.tasks.claim_requested(now,actor,JobKind::EconomicRaid,Some(target),Some(cell),from,goal);
            brain.advantage.next_raid=now.saturating_add(180);
            log::info!("auto play: skylyn_advantage_raid_proposed tick={now} actor={actor} target={target} cell={cell:?}");
            break;
        }
    }
}

/// A visible, blocked objective is evidence of demand, not evidence that
/// the damaged bridge will connect it. Native repair admission stays unchanged.
pub(super) fn bridge_score(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    hut:(u16,u16))->Option<i32> {
    if !core_safe(brain)||!obs.has_zone_grid(){return None;}
    let target=super::composition::cross_region_target(brain,rules,obs);
    if let Some((id,cell))=target.and_then(|id|obs.observed_object_cell(id).map(|cell|(id,cell))) {
        for u in brain.census.units.iter().filter(|u|brain.census.main_available(u)
            &&census::ground_combatant(rules,obs,u)&&cell_distance(u.cell,hut)<=32).take(8) {
            let Some(ty)=obs.entity_type(rules,u.entity_id)else{continue;};
            if ty.teleporter{continue;}
            let blocked=!super::orders::building_perimeter_reachable(rules,obs,ty.movement_zone,u.cell,id);
            if policy::bridge_demand(blocked,cell_distance(u.cell,cell),
                cell_distance(u.cell,hut),cell_distance(hut,cell)){return Some(3);}
        }
    }
    // A previously assigned, now blocked mining journey is a concrete
    // economic demand. Never create speculative bridge demand from fog ore.
    for (actor,field) in brain.mining.route_demands() {
        let Some(u)=brain.census.unit(actor)else{continue;};
        let Some(ty)=obs.entity_type(rules,actor)else{continue;};
        if !u.controllable()||ty.teleporter||!obs.is_cell_revealed(field.0,field.1) {continue;}
        let blocked=!obs.can_reach(ty.movement_zone,u.cell,field);
        if policy::bridge_demand(blocked,cell_distance(u.cell,field),
            cell_distance(u.cell,hut),cell_distance(hut,field)){return Some(2);}
    }
    None
}

/// Buy at most one parasite specialist when a visible nearby miner creates
/// a concrete opportunity, after critical vehicle needs and line commitments.
pub(super) fn raid_purchase<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,free:i32)
    ->Option<(&'r ObjectType,InternedId)> {
    if !core_safe(brain)||!chain(brain)||screen(brain,rules,obs,0)<2
        ||brain.census.units.iter().any(|u|obs.entity_type(rules,u.entity_id)
            .is_some_and(|ty|Pilot::of(rules,ty)==Pilot::Parasite)) {return None;}
    let floor=super::economy::line_vehicle_floor(rules,obs).unwrap_or(700);
    let targets:Vec<_>=obs.visible_enemy_entities().filter(|e|obs.is_hostile(e.entity_id)
        &&!obs.visible_enemy_invulnerable(e.entity_id)&&!obs.has_parasite(e.entity_id)
        &&obs.object_type(rules,e.type_id).is_some_and(|ty|ty.category==ObjectCategory::Vehicle&&ty.resource_gatherer)
        &&brain.census.home_cells.iter().any(|cell|cell_distance(*cell,e.cell)<=36)).collect();
    if targets.is_empty(){return None;}
    super::build::class_types(rules,obs,ObjectCategory::Vehicle).filter(|(ty,id)|
        Pilot::of(rules,ty)==Pilot::Parasite&&obs.can_build(rules,ty,true)==CanBuild::Yes
        &&obs.has_producer(rules,ty)&&!obs.in_production(rules,*id)
        &&obs.cost_of(rules,ty)<=floor
        &&free>=obs.cost_of(rules,ty).saturating_add(floor.saturating_mul(2))
        &&targets.iter().any(|e|obs.object_type(rules,e.type_id).is_some_and(|target|
            (0..ty.weapon_record_count()).filter_map(|slot|rules.weapon(ty.weapon_at(slot)?)).any(|w|
                crate::rules::combat_capability::weapon_match(rules,w,target,false)
                    ==crate::rules::combat_capability::WeaponMatch::Unmodeled(
                        crate::rules::combat_capability::WeaponEffect::Parasite)
                &&rules.weapon_warhead(w).is_some_and(|wh|wh.parasite
                    &&wh.interaction(target.armor_id()).can_fire()
                    &&f64::from_bits(wh.interaction(target.armor_id()).multiplier().bits())>0.0)))
            &&obs.own_entities().any(|site|
            obs.object_type(rules,site.type_id).is_some_and(|factory|
                factory.factory_type()==Some(crate::rules::object_type::FactoryType::UnitType))
            &&super::orders::building_perimeter_reachable(rules,obs,ty.movement_zone,e.cell,site.entity_id))))
        .min_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id))
}
