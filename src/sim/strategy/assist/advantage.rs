//! AP-024 native L0 projection and L2/L4 adapter. The portable core scores
//! evidence; the existing task ledger, production budget and admission
//! funnel remain the sole owners of commitments and commands.
use std::collections::{BTreeMap,BTreeSet};
use crate::rules::{object_type::{ObjectCategory,ObjectType},ruleset::RuleSet};
use crate::sim::{control::observation::Observation,intern::InternedId,
    mission::MissionType,production::CanBuild};
use vera20k_skylyn_core::advantage::{self as policy,CargoChange,WalletFlow,WalletSample};
use super::{AssistBrain,advance::cell_distance,census::{self,Unit},tasks::{JobKind,EndReason},
    pilots::Pilot};

#[derive(Debug,Default)]
pub(super) struct Advantage {
    anchor:Option<WalletSample>,
    flow:Option<WalletFlow>,
    cargo:BTreeMap<u64,(u32,bool)>,
    // Intersection of miner IDs continuously observed through the window;
    // missing telemetry is neither productive nor a confirmed stall.
    continuous:BTreeSet<u64>,
    progressed:BTreeSet<u64>,
    fleet_stalled:bool,
    last_sample:Option<u64>,
    collected:u64,
    unloading:u64,
    unexplained:u64,
    congested_since:Option<u64>,
}

impl Advantage {
    pub(super) fn raid_ended(&mut self,now:u64,actor:u64,target:Option<u64>,reason:EndReason) {
        log::info!("auto play: skylyn_advantage_raid_end tick={now} actor={actor} target={target:?} reason={reason:?}");
    }
}

pub(super) fn observe(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>) {
    let now=obs.tick();
    if now%15!=0 {return;}
    let current=WalletSample{tick:now,cash:obs.credits(),spent:obs.spent_credits()};
    let state=&mut brain.advantage;
    if super::opportunity_enabled() && state.last_sample.is_some_and(|at|now<=at||now-at>15){
        state.anchor=None;state.flow=None;state.fleet_stalled=false;
        state.cargo.clear();state.continuous.clear();state.progressed.clear();
        state.collected=0;state.unloading=0;state.unexplained=0;state.congested_since=None;
    }
    state.last_sample=Some(now);
    let mut next=BTreeMap::new();
    let mut idle=0usize;
    let mut harvesting=0usize;let mut docking_count=0usize;let mut moving=0usize;
    let mut bay_wait:BTreeMap<u64,usize>=BTreeMap::new();
    for u in &brain.census.units {
        if !u.traits.harvester {continue;}
        let Some(cargo)=obs.miner_cargo_bales(u.entity_id) else{continue;};
        let docking=u.mission.known()==Some(MissionType::Unload)
            ||obs.own_destination_object(u.entity_id).is_some_and(|id|
                obs.owns_object(id)&&obs.entity_type(rules,id).is_some_and(|ty|ty.resource_destination));
        if docking{docking_count+=1;
            if obs.miner_cargo_full(u.entity_id)==Some(true){
                if let Some(bay)=obs.own_destination_object(u.entity_id).filter(|&b|obs.owns_object(b)){
                    *bay_wait.entry(bay).or_default()+=1;
                }
            }
        }
        else if u.mission.known()==Some(MissionType::Harvest){harvesting+=1;}
        else if obs.destination(u.entity_id).is_some(){moving+=1;}
        if cargo==0&&!docking&&obs.destination(u.entity_id).is_none(){idle+=1;}
        if let Some(&(before,was_docking))=state.cargo.get(&u.entity_id){
            if before!=cargo {state.progressed.insert(u.entity_id);state.fleet_stalled=false;}
            match policy::cargo_change(before,cargo,docking||was_docking) {
                CargoChange::Collected(n)=>state.collected=state.collected.saturating_add(u64::from(n)),
                CargoChange::UnloadCandidate(n)=>state.unloading=state.unloading.saturating_add(u64::from(n)),
                CargoChange::UnexplainedDecrease(n)=>state.unexplained=state.unexplained.saturating_add(u64::from(n)),
                CargoChange::Unchanged=>{},
            }
        }
        next.insert(u.entity_id,(cargo,docking));
    }
    if next.len()!=state.cargo.len()||next.keys().any(|id|!state.cargo.contains_key(id)){
        state.fleet_stalled=false;
    }
    state.continuous.retain(|id|next.contains_key(id));
    if bay_wait.values().any(|&n|n>=2){state.congested_since.get_or_insert(now);}
    else{state.congested_since=None;}
    state.cargo=next;
    match state.anchor {
        None=>{
            state.anchor=Some(current);
            state.continuous=state.cargo.keys().copied().collect();
            state.progressed.clear();
        }
        Some(before) if now<before.tick||current.spent<before.spent=>{
            state.anchor=Some(current);state.flow=None;state.fleet_stalled=false;
            state.continuous=state.cargo.keys().copied().collect();state.progressed.clear();
            state.collected=0;state.unloading=0;state.unexplained=0;
        }
        Some(before) if now.saturating_sub(before.tick)>=600=>{
            state.flow=policy::WalletFlow::between(before,current);
            let continuous=state.continuous.len();
            let progressed=state.continuous.intersection(&state.progressed).count();
            state.fleet_stalled=vera20k_skylyn_core::opportunity::stalled_fleet(
                continuous,progressed,now.saturating_sub(before.tick));
            if super::opportunity_enabled(){
                log::info!("auto play: skylyn_mining_window tick={now} observed={} continuous={continuous} cargo_changed={progressed} harvesting={harvesting} docking={docking_count} moving={moving} empty_no_destination={idle} fleet_stalled={}",
                    state.cargo.len(),state.fleet_stalled);
            }
            state.continuous=state.cargo.keys().copied().collect();state.progressed.clear();
            log::info!("auto play: skylyn_advantage_economy tick={now} cash={} gross={} spending={} elapsed={} miners={} idle={} collected={} unloading_candidate={} unexplained_decrease={}",
                current.cash,state.flow.map_or(-1,|f|f.gross),state.flow.map_or(-1,|f|f.spending),
                now.saturating_sub(before.tick),state.cargo.len(),idle,state.collected,state.unloading,state.unexplained);
            state.anchor=Some(current);
            state.collected=0;state.unloading=0;state.unexplained=0;
        }
        _=>{},
    }
}

/// A fully observed nonproductive fleet should be diagnosed before optional
/// extra trucks. Missing telemetry and last/second worker are never vetoed.
pub(super) fn refinery_pressure(brain:&AssistBrain,now:u64)->bool{
    brain.advantage.congested_since.is_some_and(|at|now.saturating_sub(at)>=90)
}

pub(super) fn optional_miner_allowed(brain:&AssistBrain)->bool {
    !super::opportunity_enabled()||!super::advantage_enabled()
        ||brain.census.harvesters<2||!brain.advantage.fleet_stalled
}

pub(super) fn income_priority(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->bool {
    let floor=super::economy::line_vehicle_floor(rules,obs).unwrap_or(700);
    optional_miner_allowed(brain)
        && brain.advantage.flow.is_some_and(|f|f.strained(floor))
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
    let compatible=if super::opportunity_enabled()&&target.engineer
        &&target.category==ObjectCategory::Infantry&&!parasite {
        obs.can_hurt(rules,u.entity_id,id)
    }else if super::opportunity_enabled()&&!parasite&&!u.traits.scout
        &&target.resource_gatherer&&target.category==ObjectCategory::Vehicle {
        // A nearby idle conventional fighter may take an immediate safe
        // shot at a miner, never chase it beyond native ready range.
        cell_distance(u.cell,cell)<=8&&obs.can_hurt(rules,u.entity_id,id)
            &&obs.engage(rules,u.entity_id,id)==crate::sim::control::observation::Engage::Ready
    }else if parasite {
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

fn pressure_kind(rules:&RuleSet,ty:&ObjectType,target:&ObjectType)->vera20k_skylyn_core::opportunity::PressureKind {
    use vera20k_skylyn_core::opportunity::PressureKind;
    if target.engineer&&target.category==ObjectCategory::Infantry&&Pilot::of(rules,ty)!=Pilot::Parasite{
        PressureKind::LocalIntercept
    }else{PressureKind::EconomicRaid}
}

fn pressure_gate(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,ty:&ObjectType,
    target:&ObjectType,cell:(u16,u16))->bool{
    if !super::opportunity_enabled(){
        return core_safe(brain)&&chain(brain)&&screen(brain,rules,obs,u.entity_id)>=2;
    }
    use vera20k_skylyn_core::opportunity::{self as policy,PressureKind};
    let kind=pressure_kind(rules,ty,target);
    let home_distance=|at|brain.census.home_cells.iter().map(|home|cell_distance(*home,at)).min().unwrap_or(i32::MAX);
    // An engineer is itself classified as a raider by the director. Allow
    // the intercept only when that is the entire local threat, not when
    // armed raiders or hostile buildings require the same defenders.
    let other_threat=brain.director.under_attack_now() && obs.visible_enemy_entities().any(|e|
        (home_distance(e.cell)<=24||super::convergence::near_income(&brain.census,e.cell))
        && obs.object_type(rules,e.type_id).is_some_and(|enemy|
            (super::convergence::mobile_threat(rules,obs,&e)
                &&(!enemy.engineer||enemy.weapon_list.iter().any(Option::is_some)))
            || (enemy.category==ObjectCategory::Building&&enemy.weapon_list.iter().any(Option::is_some)
                &&obs.visible_enemy_building_operational(rules,e.entity_id))));
    let local_safe=!brain.director.core_at_risk()&&!other_threat;
    // A first-income intercept must stay within home response range; a
    // later local intercept can occur during the income stabilization window.
    let safe=if kind==PressureKind::LocalIntercept {local_safe}else{core_safe(brain)};
    policy::pressure_allowed(kind,safe,chain(brain),brain.director.before_first_income(),
        screen(brain,rules,obs,u.entity_id),cell_distance(u.cell,cell),
        home_distance(cell),home_distance(u.cell))
}

/// Current observed damaged route, not speculative engineer dispatch.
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
    raid_purchase_inner(brain,rules,obs,free,None)
}

/// L1 can request the same proven specialist opportunity for one exact
/// observed economic target rather than buying for an unrelated miner.
pub(super) fn raid_purchase_for<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,free:i32,
    target:u64)->Option<(&'r ObjectType,InternedId)> {
    raid_purchase_inner(brain,rules,obs,free,Some(target))
}
fn raid_purchase_inner<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,free:i32,
    exact:Option<u64>)->Option<(&'r ObjectType,InternedId)> {
    if !core_safe(brain)||!chain(brain)||screen(brain,rules,obs,0)<2
        ||brain.census.units.iter().any(|u|obs.entity_type(rules,u.entity_id)
            .is_some_and(|ty|Pilot::of(rules,ty)==Pilot::Parasite)) {return None;}
    let floor=super::economy::line_vehicle_floor(rules,obs).unwrap_or(700);
    let targets:Vec<_>=obs.visible_enemy_entities().filter(|e|exact.is_none_or(|id|id==e.entity_id)&&obs.is_hostile(e.entity_id)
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

/// A positive currently usable raid witness, including an existing exact
/// assignment. Reuse L4/legacy safety and compatibility rules, not a second
/// approximation. L2 will later reserve the actual eligible member.
pub(super) fn raid_stock_for(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,target:u64)->usize{
    let Some(cell)=obs.observed_object_cell(target)else{return 0;};
    brain.census.units.iter().filter(|u|u.controllable()&&!u.in_service()&&u.health_permille>=600
        &&cell_distance(u.cell,cell)<=24).take(64)
        .filter(|u|raid_actor_eligible(brain,rules,obs,u,target)).count()
}

/// Exact per-actor witness shared by L1 inventory and L2 allocation.
pub(super) fn raid_actor_eligible(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    u:&Unit,target:u64)->bool{
    let Some(cell)=obs.observed_object_cell(target)else{return false;};
    if !obs.intelligence_contact(rules,target){return false;}
    let Some(victim)=obs.entity_type(rules,target)else{return false;};
    u.controllable()&&!u.in_service()&&u.health_permille>=600
        &&brain.tracked.tasks.get(u.entity_id).is_none_or(|job|
            job.kind==JobKind::EconomicRaid&&job.target==Some(target))
        &&cell_distance(u.cell,cell)<=24
        &&obs.entity_type(rules,u.entity_id).is_some_and(|ty|
            pressure_gate(brain,rules,obs,u,ty,victim,cell)
                &&eligible_target(rules,obs,u,ty,target,victim,cell))
}
