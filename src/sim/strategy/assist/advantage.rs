//! AP-024 native L0 projection and L2/L4 adapter. The portable core scores
//! evidence; the existing task ledger, production budget and admission
//! funnel remain the sole owners of commitments and commands.
use std::collections::{BTreeMap,BTreeSet};
use crate::rules::{object_type::{ObjectCategory,ObjectType},ruleset::RuleSet};
use crate::sim::{control::observation::{Observation,OwnManagedMiner},intern::InternedId,
    mission::MissionType,production::CanBuild};
use vera20k_skylyn_core::advantage::{self as policy,CargoChange,WalletFlow,WalletSample};
use super::{AssistBrain,advance::cell_distance,census::{self,Unit},tasks::{JobKind,EndReason},
    pilots::Pilot};

use crate::sim::slave_manager_state::SlaveState;

// Match the existing L0 15-tick sample and 900-tick income window.
// Collection is short-lived startup evidence, never money or a delivery.
const MANAGED_SAMPLE:u64=15;
const MANAGED_PROGRESS:u64=180;
const MANAGED_RECEIPT:u64=900;

#[derive(Debug, Default)]
struct ManagedIncome {
    last:Option<(u64,i32)>,
    rows:BTreeMap<(u64,u64),OwnManagedMiner>,
    collected:BTreeMap<(u64,u64),u64>,
    delivered:BTreeMap<u64,u64>,
}
impl ManagedIncome {
    fn observe(&mut self,now:u64,earned:i32,rows:Vec<OwnManagedMiner>)->Vec<u64>{
        // No receipt across missing samples, clock rewind, ownership loss,
        // deployment conversion, or a replaced worker.
        let paid=self.last.filter(|&(at,_)|now.checked_sub(at)==Some(MANAGED_SAMPLE))
            .map(|(_,before)|earned.wrapping_sub(before)>0);
        if paid.is_none(){
            self.rows.clear();self.collected.clear();self.delivered.clear();
        }
        let next:BTreeMap<_,_>=rows.into_iter().map(|r|((r.master,r.worker),r)).collect();
        let masters:BTreeSet<_>=next.keys().map(|&(master,_)|master).collect();
        self.delivered.retain(|master,at|masters.contains(master)&&now.saturating_sub(*at)<=MANAGED_RECEIPT);
        self.collected.retain(|id,at|now.saturating_sub(*at)<=MANAGED_PROGRESS&&next.get(id)
            .is_some_and(|r|r.cargo>0&&matches!(r.state,SlaveState::Harvesting|SlaveState::Returning)));
        let mut receipts=BTreeSet::new();
        for (id,row) in &next {
            let Some(before)=self.rows.get(id)else{continue;};
            if row.cargo>before.cargo&&matches!(row.state,SlaveState::Harvesting|SlaveState::Returning){
                self.collected.insert(*id,now);
            }
            // Returning -> Reloading is the native deposit path. An empty
            // return (no ore) also reloads, so require the same worker's
            // previously loaded hold, cleared cargo, AND positive gross
            // house receipts in this sample. Do not attribute an exact sum.
            if before.cargo>0&&matches!(before.state,SlaveState::Harvesting|SlaveState::Returning)
                &&row.cargo==0&&row.state==SlaveState::Reloading&&paid==Some(true){
                self.delivered.insert(row.master,now);
                receipts.insert(row.master);
            }
        }
        self.rows=next;
        self.last=Some((now,earned));
        receipts.into_iter().collect()
    }
    fn fresh(&self,now:u64)->bool{
        self.last.is_some_and(|(at,_)|now.checked_sub(at).is_some_and(|age|age<MANAGED_SAMPLE))
    }
    fn working(&self,now:u64,mut running:impl FnMut(u64)->bool)->bool{
        self.fresh(now)&&self.delivered.iter().any(|(&master,&at)|
            now.saturating_sub(at)<=MANAGED_RECEIPT&&running(master))
    }
    fn startup(&self,now:u64,mut running:impl FnMut(u64)->bool)->bool{
        self.fresh(now)&&self.collected.iter().any(|(&(master,_),&at)|
            now.saturating_sub(at)<=MANAGED_PROGRESS&&running(master))
    }
}

#[derive(Debug,Default)]
pub(super) struct Advantage {
    managed:ManagedIncome,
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
    let receipts=state.managed.observe(now,obs.earned(),obs.own_managed_miners(rules));
    for master in receipts {
        brain.procurement.capital.managed_witness(obs,master);
        log::info!("auto play: ap107_managed_income_witness tick={now} master={master} house={}",obs.house().index());
    }
    if now%600==0&&!state.managed.rows.is_empty(){
        log::info!("auto play: ap107_managed_income_state {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"workers":state.managed.rows.len(),
            "working":state.managed.working(now,|_|true),"startup":state.managed.startup(now,|_|true),
            "earned":obs.earned()
        }));
    }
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

/// Ordinary ore trucks use the AP045 local work witness. The older
/// aggregate remains diagnostic and a fallback for investment pressure.
/// Parent-managed income uses its own cargo/deposit witness instead; never
/// apply truck-specific vetoes to that evidence.
pub(super) fn refinery_pressure(brain:&AssistBrain,now:u64)->bool{
    if brain.mining.fleet().workers>0{return brain.mining.bay_pressure(now);}
    brain.advantage.congested_since.is_some_and(|at|now.saturating_sub(at)>=90)
}
pub(super) fn mining_stalled(brain:&AssistBrain)->bool{
    let fleet=brain.mining.fleet();
    if fleet.workers>0{fleet.blocked>0}else{brain.advantage.fleet_stalled}
}
#[cfg(all(test, tests_sim_p_s))]
mod ap107_tests {
    use super::*;
    fn row(worker:u64,cargo:usize,state:SlaveState)->OwnManagedMiner{
        OwnManagedMiner{master:10,worker,cargo,state}
    }
    #[test]
    fn ap107_managed_income_requires_same_loaded_worker_reload_and_positive_receipt(){
        let mut m=ManagedIncome::default();
        assert!(m.observe(0,10000,vec![row(11,0,SlaveState::Harvesting)]).is_empty());
        assert!(m.observe(15,10000,vec![row(11,4,SlaveState::Harvesting)]).is_empty());
        assert!(m.startup(15,|_|true));
        assert!(!m.working(15,|_|true));
        m.observe(30,10000,vec![row(11,4,SlaveState::Returning)]);
        assert_eq!(m.observe(45,10500,vec![row(11,0,SlaveState::Reloading)]),vec![10]);
        assert!(m.working(45,|id|id==10));
        assert!(!m.working(45,|_|false));
        assert!(!m.startup(45,|_|true));
        assert!(!m.working(60,|_|true)); // no recent sample
        for now in (60..=960).step_by(15){
            m.observe(now,10500,vec![row(11,0,SlaveState::Ready)]);
        }
        assert!(!m.working(960,|_|true)); // no repeat income
    }
    #[test]
    fn ap107_managed_income_rejects_empty_unpaid_replaced_and_discontinuous_returns(){
        for (before,after,earned,at) in [
            (row(11,0,SlaveState::Returning),row(11,0,SlaveState::Reloading),11000,15),
            (row(11,4,SlaveState::Returning),row(11,0,SlaveState::Reloading),10000,15),
            (row(11,4,SlaveState::Returning),row(12,0,SlaveState::Reloading),11000,15),
            (row(11,4,SlaveState::Returning),row(11,0,SlaveState::Reloading),11000,30),
            (row(11,4,SlaveState::Returning),row(11,0,SlaveState::Ready),11000,15),
        ]{
            let mut m=ManagedIncome::default();
            m.observe(0,10000,vec![before]);
            assert!(m.observe(at,earned,vec![after]).is_empty());
            assert!(!m.working(at,|_|true));
        }
        let mut m=ManagedIncome::default();
        m.observe(0,10000,vec![row(11,4,SlaveState::Returning)]);
        m.observe(15,10500,vec![row(11,0,SlaveState::Reloading)]);
        assert!(m.working(15,|_|true));
        m.observe(30,10500,vec![]);
        assert!(!m.working(30,|_|true));
        m.observe(45,10500,vec![row(11,0,SlaveState::Ready)]);
        assert!(!m.working(45,|_|true));
    }
    #[test]
    fn ap107_managed_startup_expires_without_further_collection_and_never_counts_as_income(){
        let mut m=ManagedIncome::default();
        m.observe(0,10000,vec![row(11,0,SlaveState::Harvesting)]);
        m.observe(15,10000,vec![row(11,4,SlaveState::Harvesting)]);
        for now in (30..=210).step_by(15){
            m.observe(now,10000,vec![row(11,4,SlaveState::Returning)]);
        }
        assert!(!m.startup(210,|_|true));
        assert!(!m.working(210,|_|true));
    }
}

/// Managed and ordinary channels are independent. A stalled truck must
/// not veto a working managed mine, nor does a mine authorize truck growth.
pub(super) fn managed_income_witness(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->bool{
    brain.advantage.managed.working(obs.tick(),|master|obs.own_managed_mine_running(rules,master))
}
pub(super) fn managed_startup_progress(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->bool{
    brain.advantage.managed.startup(obs.tick(),|master|obs.own_managed_mine_running(rules,master))
}

pub(super) fn ordinary_income_witness(brain:&AssistBrain)->Option<bool>{
    let fleet=brain.mining.fleet();
    (fleet.workers>0).then_some(fleet.healthy_receipts>0)
}
pub(super) fn optional_miner_allowed(brain:&AssistBrain)->bool {
    if !super::opportunity_enabled()||!super::advantage_enabled()||brain.census.harvesters==0{
        return true;
    }
    if brain.mining.fleet().workers>0{return brain.mining.worker_growth();}
    brain.census.harvesters<2||!brain.advantage.fleet_stalled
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
    // Dogs and terror drones share the native Parasite tag. Do not classify
    // the dog as a vehicle hunter just because the effect is called parasite.
    use vera20k_skylyn_core::knowledge::leverage::{pressure_method,PressureMethod};
    let method=pressure_method(u.traits.scout,parasite,target.category==ObjectCategory::Infantry,
        target.engineer,target.resource_gatherer&&target.category==ObjectCategory::Vehicle,
        u.traits.scout&&target.category==ObjectCategory::Infantry
            &&super::economic_control::contested_income(rules,obs,cell)>0);
    let bite=if method==Some(PressureMethod::ScoutBite){
        obs.parasite_reach_against(rules,u.entity_id,id)
    }else{0};
    let compatible=match method{
        Some(PressureMethod::ScoutBite)=>bite>0,
        Some(PressureMethod::InfantryIntercept)=>obs.can_hurt(rules,u.entity_id,id),
        Some(PressureMethod::ReadyFire)=>cell_distance(u.cell,cell)<=8
            &&obs.can_hurt(rules,u.entity_id,id)
            &&obs.engage(rules,u.entity_id,id)==crate::sim::control::observation::Engage::Ready,
        Some(PressureMethod::VehicleParasite)=>obs.parasite_reach_against(rules,u.entity_id,id)>0,
        None=>false,
    };
    if !compatible||!super::micro::raid_target_reachable(rules,obs,u.entity_id,target,cell){return false;}
    if super::micro::safe_mining_raid_leg(rules,obs,u.entity_id,u.cell,cell){return true;}
    // One native-legal bite already within reach can be worthwhile against
    // an armed isolated infantryman. Never invent a DPS for the special
    // effect or exempt an entire approach through infantry/tower fire.
    if bite<=0||cell_distance(u.cell,cell)>bite||u.health_permille<800
        ||obs.engage(rules,u.entity_id,id)!=crate::sim::control::observation::Engage::Ready
        ||super::tactics::actor_control_reach(rules,obs,id).is_some(){return false;}
    let visible:Vec<_>=obs.visible_enemy_entities().take(513).collect();
    if visible.len()>512{return false;}
    let other:Vec<_>=visible.into_iter().filter(|e|e.entity_id!=id).collect();
    let own_hp=obs.health(u.entity_id).unwrap_or(0).max(0) as u64*1000;
    let retaliation=obs.fire_estimate(rules,id,u.entity_id);
    own_hp>0&&!retaliation.uncertain&&retaliation.volley_milli<own_hp/2
        &&super::safety::safe_leg(&super::safety::envelopes(rules,obs,u.entity_id,&other,true),u.cell,cell,false)
}

fn pressure_kind(target:&ObjectType)->vera20k_skylyn_core::opportunity::PressureKind {
    use vera20k_skylyn_core::opportunity::PressureKind;
    if target.category==ObjectCategory::Infantry{
        PressureKind::LocalIntercept
    }else{PressureKind::EconomicRaid}
}

fn pressure_gate(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,ty:&ObjectType,
    target:&ObjectType,cell:(u16,u16))->bool{
    if !super::opportunity_enabled(){
        return core_safe(brain)&&chain(brain)&&screen(brain,rules,obs,u.entity_id)>=2;
    }
    use vera20k_skylyn_core::opportunity::{self as policy,PressureKind};
    let kind=pressure_kind(target);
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
    let distance=cell_distance(u.cell,cell);
    // AP044 existing stock has no acquisition cost. A safely reachable
    // contender near a seen oil prize need not be near our construction yard.
    // Ordinary economic raids do not remove an actively required defender;
    // exact stock ownership and safe native approach are checked below.
    if local_safe {
        if kind==PressureKind::LocalIntercept&&distance<=8
            &&super::economic_control::contested_income(rules,obs,cell)>0{return true;}
        if kind==PressureKind::EconomicRaid&&distance<=24
            &&(Pilot::of(rules,ty)==Pilot::Parasite
                ||!u.traits.scout&&distance<=8){return true;}
    }
    policy::pressure_allowed(kind,safe,chain(brain),brain.director.before_first_income(),
        screen(brain,rules,obs,u.entity_id),distance,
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
/// A non-scout native parasite is reusable specialist stock even when
/// the engine's ordinary DPS/combat classification says otherwise.
pub(super) fn parasite_stock(rules:&RuleSet,ty:&ObjectType,tr:super::census::Traits)->bool{
    !tr.scout&&!tr.harvester&&!tr.yard_maker&&!tr.irreplaceable&&!tr.captures
        &&!tr.carries&&!tr.suicide&&!tr.aircraft&&!tr.spawned
        &&Pilot::of(rules,ty)==Pilot::Parasite
}
pub(super) fn raid_witnesses_for<'a>(brain:&'a AssistBrain,rules:&RuleSet,obs:&Observation<'_>,target:u64,
    excluded:&std::collections::BTreeSet<u64>,exact:Option<&std::collections::BTreeSet<u64>>)->Vec<&'a Unit>{
    let Some(cell)=obs.observed_object_cell(target)else{return Vec::new();};
    let mut units:Vec<_>=brain.census.units.iter().filter(|u|!excluded.contains(&u.entity_id)
        &&exact.is_none_or(|ids|ids.contains(&u.entity_id))&&u.controllable()&&!u.in_service()
        &&(u.traits.combat||u.traits.scout||obs.object_type(rules,u.type_id)
            .is_some_and(|ty|parasite_stock(rules,ty,u.traits)))&&u.health_permille>=600
        &&cell_distance(u.cell,cell)<=24).take(128).collect();
    units.sort_by_key(|u|(obs.attack_target(u.entity_id)!=Some(target),cell_distance(u.cell,cell),u.entity_id));
    units.into_iter().take(16).filter(|u|raid_actor_eligible(brain,rules,obs,u,target)).take(4).collect()
}

/// Exact per-actor witness shared by L1 inventory and L2 allocation.
pub(super) fn raid_actor_eligible(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    u:&Unit,target:u64)->bool{
    raid_actor_eligible_with_stock(brain,rules,obs,u,target,brain.procurement.stock_owner(u.entity_id).is_some())
}
/// Use the caller's actual L2 read view, including while the broker is
/// temporarily detached from AssistBrain.
pub(super) fn raid_actor_eligible_with_stock(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    u:&Unit,target:u64,leased:bool)->bool{
    let Some(cell)=obs.observed_object_cell(target)else{return false;};
    if !obs.intelligence_contact(rules,target){return false;}
    let Some(victim)=obs.entity_type(rules,target)else{return false;};
    use vera20k_skylyn_core::decision::Goal;
    let goal=if victim.category==ObjectCategory::Infantry{Goal::Intercept(target)}else{Goal::Raid(target)};
    let assigned=brain.tasking.goal(u.entity_id);
    let live=assigned.and_then(|g|brain.director.l1.council().demand(obs.tick(),g));
    if brain.director.l1.actor_paused(obs.tick(),goal,u.entity_id)
        ||brain.tasking.review_holds_stock(u.entity_id,live){return false;}
    let same=assigned==Some(goal);
    let retired=brain.tasking.released_for_reassignment(u.entity_id,live)
        &&!brain.census.exclusive.contains(&u.entity_id)&&brain.tracked.tasks.get(u.entity_id).is_none()
        &&!u.in_service()&&obs.attack_target(u.entity_id).is_none();
    let flexible=retired||match assigned{
        None=>!brain.census.exclusive.contains(&u.entity_id)&&!leased,
        Some(Goal::Survey)=>victim.category==ObjectCategory::Infantry&&u.traits.scout,
        Some(Goal::MobileStandby|Goal::Reserve|Goal::Muster)=>true,
        Some(Goal::Rebuild)=>victim.category==ObjectCategory::Infantry,
        _=>same,
    };
    if !flexible||(!same&&!super::tasking::open_attack_interruptible(brain,rules,obs,u.entity_id))
        ||!super::regional_advantage::usable(brain,obs,u)||u.health_permille<600
        ||!obs.owns_object(u.entity_id)||brain.joint_ops.reserves(u.entity_id)
        ||u.traits.harvester||u.traits.yard_maker||u.traits.irreplaceable||u.traits.captures
        ||u.traits.carries||u.traits.suicide||u.traits.aircraft
        ||brain.tracked.tasks.get(u.entity_id).is_some_and(|job|
            job.kind!=JobKind::EconomicRaid||job.target!=Some(target))
        ||cell_distance(u.cell,cell)>24||!obs.has_zone_grid(){return false;}
    // A stock-only order is not a license to send a weak gun into a losing
    // exchange. Parasites have native ability matching, not synthetic DPS.
    obs.entity_type(rules,u.entity_id).is_some_and(|ty|
        (u.traits.combat||u.traits.scout||Pilot::of(rules,ty)==Pilot::Parasite)
        &&pressure_gate(brain,rules,obs,u,ty,victim,cell)
        &&eligible_target(rules,obs,u,ty,target,victim,cell)
        &&(Pilot::of(rules,ty)==Pilot::Parasite&&!obs.has_parasite(target)
            ||Pilot::of(rules,ty)!=Pilot::Parasite
                &&!super::tactics::unfavourable_direct_trade(rules,obs,u.entity_id,target)))
}
