//! L0-06: native production, wallet, power, and economic mechanisms.
//! No command, payment, queue edit, projected reservation, or persistent
//! forecast. Every conditional calculation is tied to this observation.
use super::{Answer, Coverage, Evidence, Query, ToolId};
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::sim::intern::InternedId;
use crate::sim::production::{CanBuild, FactoryHolder, ProductionCategory, PRODUCTION_STEPS};
use crate::sim::timer::CdTimer;
use std::collections::{BTreeMap,BTreeSet};

/// Only a caller's own holders are accepted, not arbitrary foreign houses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductionLine {
    Shared(ProductionCategory),
    Independent { building: u64, category: ProductionCategory },
    ComputerBuilding(u64),
}

impl ProductionLine {
    pub(crate) fn holder(self, house:InternedId) -> FactoryHolder {
        match self {
            Self::Shared(category)=>FactoryHolder::House(house,category),
            Self::Independent{building,category}=>FactoryHolder::PlayerBuilding(building,category),
            Self::ComputerBuilding(building)=>FactoryHolder::Building(building),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductionPhase {
    Empty,
    HeldComplete,
    Suspended,
    FrozenProducer,
    UnknownProducer,
    NoCadence,
    CashStalled,
    Running,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductionForecast {
    pub line: ProductionLine,
    pub category: ProductionCategory,
    pub phase: ProductionPhase,
    pub type_id: Option<InternedId>,
    /// The holder's retained product identity, not a delivered actor.
    pub held_entity: Option<u64>,
    pub queued: usize,
    pub progress: u16,
    pub total_steps: u16,
    /// Raw retained balance (can be stale with no held object).
    pub retained_balance: i32,
    pub unpaid: Option<i32>,
    pub native_frame: u32,
    pub step_rate_frames: u16,
    pub timer: CdTimer,
    pub last_step_cash_stalled: bool,
    pub suspended: bool,
    pub producer_frozen: Option<bool>,
    pub next_step_charge: Option<i32>,
    pub available_money: i32,
    pub can_afford_next_step_now: Option<bool>,
    /// From the next FUTURE native sweep, assuming unchanged rate, active
    /// timer, no suspension/freeze, and every charge paid. Zero is complete
    /// in the holder, never delivery. No deadline or exit-clearance promise.
    pub conditional_completion_frames: Option<u32>,
}

fn completion_frames(progress:u16, rate:u16, timer:CdTimer, frame:u32) -> Option<u32> {
    if progress==PRODUCTION_STEPS {return Some(0);}
    if progress>PRODUCTION_STEPS || rate==0 {return None;}
    let left=timer.remaining(frame as i32);
    if left<0 || (!timer.is_ticking() && left!=0) {return None;}
    // No prediction of a same-frame step: this is the next future sweep.
    let first=u32::try_from(left.max(1)).ok()?;
    Some(first+u32::from(PRODUCTION_STEPS-progress-1)*u32::from(rate))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueMode {
    SharedPlayer,
    IndependentPlayer,
    /// Native computer buildings and possible house orders coexist. Do not
    /// apply the player parallelism model to this mode.
    ComputerNative,
}

#[derive(Debug, Clone)]
pub struct ProductionCapacity {
    pub type_id: InternedId,
    pub category: ProductionCategory,
    pub mode: QueueMode,
    pub eligibility: CanBuild,
    pub current_cost: i32,
    /// Native MFB count, not count of currently eligible receivers.
    pub native_speed_factory_count: i32,
    pub eligible_producers: Vec<u64>,
    /// Native step-rate * PRODUCTION_STEPS; excludes queue, budget and exit.
    /// The +1 case assumes a new factory counts toward MFB AND is an eligible
    /// producer; some mod factory additions satisfy neither assumption.
    pub shared_duration_frames: u32,
    pub shared_plus_one_mfb_duration_frames: u32,
    pub single_factory_duration_frames: u32,
    /// Ideal homogeneous player lanes, not currently empty slots.
    pub player_lanes_now: Option<usize>,
    pub player_lanes_if_one_eligible_factory_added: Option<usize>,
    /// Per-lane duration in the stated player mode; no aggregate throughput
    /// is claimed for computer-controlled production.
    pub player_lane_duration_now: Option<u32>,
    pub player_lane_duration_after_one: Option<u32>,
}

fn lane_model(mode:QueueMode, eligible:usize, shared:u32, extra:u32, single:u32)
    -> (Option<usize>,Option<usize>,Option<u32>,Option<u32>) {
    match mode {
        QueueMode::SharedPlayer=>(Some(usize::from(eligible>0)),Some(1),Some(shared),Some(extra)),
        QueueMode::IndependentPlayer=>(Some(eligible),eligible.checked_add(1),Some(single),Some(single)),
        QueueMode::ComputerNative=>(None,None,None,None),
    }
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum EconomicAssetSubject {
    Type(InternedId),
    OwnBuilding(u64),
}

#[derive(Debug,Clone)]
pub struct EconomicMechanisms {
    pub type_id: InternedId,
    pub produce_cash_startup: i32,
    pub produce_cash_amount: i32,
    pub produce_cash_delay: i32,
    pub refinery: bool,
    pub resource_destination: bool,
    pub dock_unload: bool,
    pub ore_purifier: bool,
    pub factory_plant: bool,
    /// Native order: infantry, vehicle, aircraft, building, defense.
    /// Authored factor bits, not an applied price/discount; current cost
    /// uses the real house Cost_Of instead.
    pub cost_bonus_bits: [u32;5],
    pub cloning: bool,
    pub grinding: bool,
    pub storage: i32,
    pub free_unit: Option<String>,
    pub power: i32,
    pub powered: bool,
}

fn mechanisms(type_id:InternedId,ty:&ObjectType) -> EconomicMechanisms {
    EconomicMechanisms {
        type_id, produce_cash_startup:ty.produce_cash_startup,
        produce_cash_amount:ty.produce_cash_amount, produce_cash_delay:ty.produce_cash_delay,
        refinery:ty.refinery, resource_destination:ty.resource_destination, dock_unload:ty.dock_unload,
        ore_purifier:ty.ore_purifier, factory_plant:ty.factory_plant,
        cost_bonus_bits:ty.cost_bonuses.map(|factor|factor.bits()),
        cloning:ty.cloning, grinding:ty.grinding, storage:ty.storage,
        free_unit:ty.free_unit.clone(), power:ty.power, powered:ty.powered,
    }
}

/// Own retained cash timers: slot zero is the base type. Other slots are
/// installed Ares upgrades, not standalone simultaneous buildings.
#[derive(Debug,Clone,Copy)]
pub(crate) struct AssetCashRead {
    pub type_id: InternedId,
    pub binary_frame: u32,
    pub live: bool,
    pub passive_owner: bool,
    pub operational: Option<bool>,
    pub warped: bool,
    pub base_timer: Option<CdTimer>,
    pub upgrades: [Option<(InternedId,CdTimer)>;3],
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum CashMode { Stock, Ares }

/// Rule-form condition, not a capture eligibility check or promised receipt.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum StartupCashCondition {
    StockOldOwnerPassiveAndNonzeroStartup,
    AresOldOwnerPassiveAndNewOwnerNonpassive,
}

#[derive(Debug,Clone)]
pub struct CashStream {
    pub slot: usize,
    pub type_id: InternedId,
    pub raw_amount: i32,
    pub raw_delay: i32,
    pub timer: Option<CdTimer>,
    /// Excludes the current frame; native timer may be dead in stock.
    pub first_payment_in_frames: Option<u32>,
    pub recurring_interval_frames: Option<u32>,
    /// None means unsupported/missing evidence, Some(0) a evaluated zero.
    pub payments_in_horizon: Option<u32>,
    pub nominal_cash_in_horizon: Option<i64>,
}

const MAX_HORIZON_FRAMES:u32=1_000_000;

/// Model only consecutive future AI visits, no rearming except the native
/// periodic hook. Stock fires at left==1 and rearms D; Ares fires at left==1,
/// and rearms at left<2 to D+1 (including a dead timer, no initial payment).
/// No model of a skipped visit/ownership change or wrapped native frame.
    /// The current observation is the precondition: current-frame mutations
    /// are excluded rather than silently guessed.
fn cash_timing(mode:CashMode,timer:CdTimer,frame:u32,delay:i32,horizon:u32)
    -> Option<(Option<u32>,Option<u32>,u32)> {
    if horizon>MAX_HORIZON_FRAMES
        || (frame as i32).checked_add(horizon as i32).is_none() || delay<0 {return None;}
    let left=timer.remaining(frame as i32);
    if left<0 {return None;}
    let interval=match mode {
        CashMode::Stock=>u32::try_from(delay-1).ok().filter(|n|*n>0),
        CashMode::Ares if delay>0 && delay<i32::MAX=>Some(delay as u32),
        CashMode::Ares if delay==0=>return Some((None,None,0)),
        CashMode::Ares=>return None,
    };
    let first=if timer.is_ticking() && left>=2 {
        Some((left-1) as u32)
    }else if !timer.is_ticking() && left==1 {
        Some(1)
    }else if mode==CashMode::Ares && left<=1 {
        // First future update arms the timer, then delay frames pass.
        Some(1+delay as u32)
    }else{
        None
    };
    let count=match (first,interval) {
        (Some(f),Some(period)) if f<=horizon=>1+(horizon-f)/period,
        (Some(f),None) if f<=horizon=>1,
        _=>0,
    };
    Some((first,interval,count))
}

fn cash_stream(slot:usize,type_id:InternedId,ty:&ObjectType,timer:Option<CdTimer>,
    frame:u32,mode:CashMode,horizon:u32) -> CashStream {
    let amount=ty.produce_cash_amount;
    let timing=if amount==i32::MIN {None} else {
        timer.and_then(|t|cash_timing(mode,t,frame,ty.produce_cash_delay,horizon))
    };
    CashStream {
        slot,type_id,raw_amount:amount,raw_delay:ty.produce_cash_delay,timer,
        first_payment_in_frames:timing.and_then(|t|t.0),
        recurring_interval_frames:timing.and_then(|t|t.1),
        payments_in_horizon:timing.map(|t|t.2),
        nominal_cash_in_horizon:timing.map(|t|i64::from(amount)*i64::from(t.2)),
    }
}

#[derive(Debug,Clone)]
pub struct EconomicAssetQuote {
    pub subject: EconomicAssetSubject,
    pub mechanisms: EconomicMechanisms,
    pub mode: CashMode,
    pub startup_condition: StartupCashCondition,
    pub horizon_frames: u32,
    pub operational_now: Option<bool>,
    pub live_now: Option<bool>,
    pub passive_owner: Option<bool>,
    pub warped_now: Option<bool>,
    pub streams: Vec<CashStream>,
    pub missing_upgrade_types: usize,
    /// Nominal signed periodic transactions ONLY if all represented streams
    /// remain operative, live, nonpassive, unwarped and visited every frame.
    /// No startup, refunds, ore delivery, discount savings or grinding income.
    /// Does not simulate insufficient funds or signed-wallet overflow.
    pub conditional_nominal_cash: Option<i64>,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct CashScenario {
    pub horizon_frames:u32,
    /// Caller-supplied totals over the horizon, excluding the explicit
    /// periodic assets and the commitments already included below.
    pub assumed_other_inflow:u64,
    pub assumed_other_outflow:u64,
}

#[derive(Debug,Clone)]
pub struct EconomyForecast {
    pub scenario: CashScenario,
    pub credits:i32,
    pub available_money:i32,
    pub spent_credits:i32,
    pub active_unpaid:i128,
    pub queued_cost_at_current_prices:i128,
    pub independent_waiting_cost_at_current_prices:i128,
    pub repair_remaining:i128,
    pub own_holders_inspected:usize,
    pub queued_entries_inspected:usize,
    pub demands_inspected:usize,
    pub repairs_inspected:usize,
    pub unresolved_commitments:usize,
    pub unresolved_commitment_types:Vec<InternedId>,
    pub unresolved_repair_actors:Vec<u64>,
    /// Partial aggregate visible when the budget ends, not a final total.
    pub commitment_scan_complete:bool,
    pub assets:Vec<EconomicAssetQuote>,
    pub unresolved_assets:usize,
    pub unresolved_asset_ids:Vec<u64>,
    pub duplicate_asset_ids:Vec<u64>,
    pub assets_scan_complete:bool,
    pub conditional_periodic_cash:i128,
    /// Amount left IF every listed commitment and hypothetical expense is
    /// paid, and every modeled nominal transaction occurs. It is NOT an
    /// actual balance-at-horizon, spending authority or an interim cash-flow
    /// feasibility result. Negative values are a scenario shortfall.
    pub funds_after_all_commitments:Option<i128>,
}

fn summarize_funds(q:&EconomyForecast)->Option<i128> {
    if !q.commitment_scan_complete || q.unresolved_commitments!=0
        || !q.assets_scan_complete || q.unresolved_assets!=0 {return None;}
    Some(i128::from(q.available_money)+q.conditional_periodic_cash
        +i128::from(q.scenario.assumed_other_inflow)-i128::from(q.scenario.assumed_other_outflow)
        -q.active_unpaid-q.queued_cost_at_current_prices
        -q.independent_waiting_cost_at_current_prices-q.repair_remaining)
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum PowerChange {
    /// An additional building, assumed healthy and completed in the future.
    AddType(InternedId),
    /// Hypothetical transfer of a legally current foreign structure.
    Acquire(u64),
    /// Hypothetical removal (sale, loss, repack) of an own current structure.
    RemoveOwn(u64),
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum PowerChangeStatus { Modeled, Unknown, DuplicateActor, ConflictingActor }

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct PowerChangeFact {
    pub change:PowerChange,
    pub status:PowerChangeStatus,
    pub additional_drain:i128,
    pub own_rated_output_at_risk:i128,
    pub future_healthy_new_supply:i128,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct PowerSnapshot {
    pub retained_output:i32,
    pub retained_drain:i32,
    pub effective_output:i32,
    pub effective_drain:i32,
    pub low_power:bool,
    pub blackout_frames:i32,
}

#[derive(Debug,Clone)]
pub struct PowerForecast {
    pub current:PowerSnapshot,
    pub changes:Vec<PowerChangeFact>,
    pub next:Option<usize>,
    pub additional_drain:i128,
    pub own_rated_output_at_risk:i128,
    pub future_healthy_new_supply:i128,
    /// Conservative policy model using retained totals, removing rated
    /// supply at risk, reserving new demand, never crediting captured output,
    /// released demand or not-yet-built generation. Not exact native power.
    pub reserve_after_changes_without_new_generation:Option<i128>,
    /// Separate optimistic nameplate case: new healthy generators completed.
    /// Does not account for power enhancers, damage, toggle, blackout or EMP.
    pub reserve_after_healthy_new_generation:Option<i128>,
}

impl<'a,'world> Query<'a,'world> {
    pub fn production_forecast(&mut self,line:ProductionLine)->Answer<ProductionForecast> {
        let e=Evidence::Model;
        if !self.budget.take(3) {return self.answer(ToolId::ProductionForecast,e,Coverage::BudgetExhausted,None);}
        let Some((_,available_money,_))=self.obs.l0_wallet() else {
            return self.answer(ToolId::ProductionForecast,e,Coverage::Unknown,None);
        };
        let holder=line.holder(self.obs.house());
        let Some(factory)=self.obs.l0_own_factory(holder) else {
            return self.answer(ToolId::ProductionForecast,e,Coverage::Unknown,None);
        };
        let frame=self.obs.l0_binary_frame();
        let product=factory.object();
        let frozen=self.obs.l0_factory_frozen(holder);
        let progress=factory.progress();
        let rate=factory.step_rate_frames();
        let timer=*factory.step_timer();
        let phase=if product.is_none() {ProductionPhase::Empty}
            else if progress==PRODUCTION_STEPS {ProductionPhase::HeldComplete}
            else if frozen==Some(true) {ProductionPhase::FrozenProducer}
            else if frozen.is_none() {ProductionPhase::UnknownProducer}
            else if factory.suspended() {ProductionPhase::Suspended}
            else if rate==0 || completion_frames(progress,rate,timer,frame).is_none() {ProductionPhase::NoCadence}
            else if factory.on_hold() {ProductionPhase::CashStalled}
            else {ProductionPhase::Running};
        let charge=if matches!(phase,ProductionPhase::Running|ProductionPhase::CashStalled) {
            factory.next_step_charge()
        }else{None};
        let finish=match phase {
            ProductionPhase::HeldComplete=>Some(0),
            ProductionPhase::Running|ProductionPhase::CashStalled=>completion_frames(progress,rate,timer,frame),
            _=>None,
        };
        self.answer(ToolId::ProductionForecast,e,Coverage::Partial,Some(ProductionForecast{
            line,category:factory.category(),phase,type_id:product.map(|o|o.type_id),
            held_entity:product.and_then(|o|o.entity_id),queued:factory.queue().len(),
            progress,total_steps:PRODUCTION_STEPS,retained_balance:factory.balance(),
            unpaid:product.map(|_|factory.balance()),native_frame:frame,step_rate_frames:rate,timer,
            last_step_cash_stalled:factory.on_hold(),suspended:factory.suspended(),
            producer_frozen:frozen,next_step_charge:charge,available_money,
            can_afford_next_step_now:charge.map(|amount|available_money>=amount),
            conditional_completion_frames:finish,
        }))
    }

    pub fn production_capacity(&mut self,type_id:InternedId)->Answer<ProductionCapacity> {
        let e=Evidence::Model;
        if !self.budget.take(5) {return self.answer(ToolId::ProductionCapacity,e,Coverage::BudgetExhausted,None);}
        let Some(ty)=self.obs.object_type(self.rules,type_id) else {
            return self.answer(ToolId::ProductionCapacity,e,Coverage::Unknown,None);
        };
        let Some(mode)=self.obs.l0_queue_mode(self.rules) else {
            return self.answer(ToolId::ProductionCapacity,e,Coverage::Unknown,None);
        };
        let obs=self.obs;
        let (count,shared,extra,single)=obs.l0_production_cadence(self.rules,ty);
        // One nominal native producer-scan operation; no wall-clock bound.
        let producers=obs.with_l0_advisor_dummy_scope(||obs.eligible_producers(self.rules,ty));
        let (lanes,next_lanes,now,next)=lane_model(mode,producers.len(),shared,extra,single);
        let eligibility=obs.with_l0_advisor_dummy_scope(||obs.can_build(self.rules,ty,true));
        self.answer(ToolId::ProductionCapacity,e,Coverage::Partial,Some(ProductionCapacity{
            type_id,category:crate::sim::production::category_for_object(ty),mode,eligibility,
            current_cost:obs.cost_of(self.rules,ty),native_speed_factory_count:count,eligible_producers:producers,
            shared_duration_frames:shared,shared_plus_one_mfb_duration_frames:extra,
            single_factory_duration_frames:single,player_lanes_now:lanes,
            player_lanes_if_one_eligible_factory_added:next_lanes,player_lane_duration_now:now,
            player_lane_duration_after_one:next,
        }))
    }

    pub fn economic_asset_quote(&mut self,subject:EconomicAssetSubject,horizon:u32)->Answer<EconomicAssetQuote> {
        let e=Evidence::Model;
        if horizon>MAX_HORIZON_FRAMES {return self.answer(ToolId::EconomicAssetQuote,e,Coverage::Unknown,None);}
        if !self.budget.take(2) {return self.answer(ToolId::EconomicAssetQuote,e,Coverage::BudgetExhausted,None);}
        let obs=self.obs;
        let state=match subject {
            EconomicAssetSubject::OwnBuilding(actor)=>{
                if !self.budget.take(4) {return self.answer(ToolId::EconomicAssetQuote,e,Coverage::BudgetExhausted,None);}
                let Some(state)=obs.with_l0_advisor_dummy_scope(||obs.l0_asset_cash_read(self.rules,actor)) else {
                    return self.answer(ToolId::EconomicAssetQuote,e,Coverage::Unknown,None);
                };
                Some(state)
            }
            EconomicAssetSubject::Type(_)=>None,
        };
        let type_id=match (subject,state) {
            (EconomicAssetSubject::Type(id),_)=>id,
            (EconomicAssetSubject::OwnBuilding(_),Some(state))=>state.type_id,
            _=>return self.answer(ToolId::EconomicAssetQuote,e,Coverage::Unknown,None),
        };
        let Some(ty)=obs.object_type(self.rules,type_id).filter(|t|t.category==ObjectCategory::Building) else {
            return self.answer(ToolId::EconomicAssetQuote,e,Coverage::Unknown,None);
        };
        let mode=if self.rules.ares_form(){CashMode::Ares}else{CashMode::Stock};
        let mut q=EconomicAssetQuote{subject,mechanisms:mechanisms(type_id,ty),mode,
            startup_condition:match mode {
                CashMode::Stock=>StartupCashCondition::StockOldOwnerPassiveAndNonzeroStartup,
                CashMode::Ares=>StartupCashCondition::AresOldOwnerPassiveAndNewOwnerNonpassive,
            },
            horizon_frames:horizon,
            operational_now:None,live_now:None,passive_owner:None,warped_now:None,streams:Vec::new(),
            missing_upgrade_types:0,conditional_nominal_cash:None};
        let Some(state)=state else {
            return self.answer(ToolId::EconomicAssetQuote,e,Coverage::Partial,Some(q));
        };
        q.operational_now=state.operational;
        q.live_now=Some(state.live);
        q.passive_owner=Some(state.passive_owner);
        q.warped_now=Some(state.warped);
        q.streams.push(cash_stream(0,type_id,ty,state.base_timer,state.binary_frame,mode,horizon));
        if mode==CashMode::Ares {
            for (i,entry) in state.upgrades.into_iter().enumerate() {
                let Some((id,timer))=entry else {continue;};
                if let Some(upgrade)=obs.object_type(self.rules,id) {
                    q.streams.push(cash_stream(i+1,id,upgrade,Some(timer),state.binary_frame,mode,horizon));
                }else{q.missing_upgrade_types+=1;}
            }
        }
        // Ares adds same-frame amounts with signed wrapping. Do not model a
        // combination whose total possible absolute amount can overflow i32.
        let safe_sum=q.streams.iter().map(|s|i64::from(s.raw_amount).abs()).sum::<i64>()<=i64::from(i32::MAX);
        if q.missing_upgrade_types==0 && safe_sum && state.live && state.operational==Some(true)
            && !state.passive_owner && !state.warped {
            q.conditional_nominal_cash=q.streams.iter().try_fold(0i64,|sum,s|
                sum.checked_add(s.nominal_cash_in_horizon?));
        }
        self.answer(ToolId::EconomicAssetQuote,e,Coverage::Partial,Some(q))
    }

    /// An owner-scoped inventory of outstanding native commitments, including
    /// independent waiting demands exactly once. This is a scenario arithmetic
    /// result, not a simulation of future spending priorities or borrowing.
    pub fn economy_forecast(&mut self,scenario:CashScenario,asset_ids:&[u64])->Answer<EconomyForecast> {
        let e=Evidence::Model;
        if scenario.horizon_frames>MAX_HORIZON_FRAMES {
            return self.answer(ToolId::EconomyForecast,e,Coverage::Unknown,None);
        }
        if !self.budget.take(1) {return self.answer(ToolId::EconomyForecast,e,Coverage::BudgetExhausted,None);}
        let obs=self.obs;
        let Some((credits,available_money,spent_credits))=obs.l0_wallet() else {
            return self.answer(ToolId::EconomyForecast,e,Coverage::Unknown,None);
        };
        let mut q=EconomyForecast{scenario,credits,available_money,spent_credits,
            active_unpaid:0,queued_cost_at_current_prices:0,independent_waiting_cost_at_current_prices:0,
            repair_remaining:0,own_holders_inspected:0,queued_entries_inspected:0,demands_inspected:0,
            repairs_inspected:0,unresolved_commitments:0,unresolved_commitment_types:Vec::new(),
            unresolved_repair_actors:Vec::new(),commitment_scan_complete:false,
            assets:Vec::new(),unresolved_assets:0,unresolved_asset_ids:Vec::new(),
            duplicate_asset_ids:Vec::new(),assets_scan_complete:false,
            conditional_periodic_cash:0,funds_after_all_commitments:None};
        macro_rules! pay {($amount:expr)=>{if !self.budget.take($amount) {
            return self.answer(ToolId::EconomyForecast,e,Coverage::BudgetExhausted,Some(q));
        }};}
        for factory in obs.l0_own_factories() {
            pay!(1);
            q.own_holders_inspected+=1;
            if factory.object().is_some() {q.active_unpaid+=i128::from(factory.balance().max(0));}
            for entry in factory.queue() {
                pay!(1);
                q.queued_entries_inspected+=1;
                match obs.object_type(self.rules,entry.type_id) {
                    Some(ty)=>q.queued_cost_at_current_prices+=i128::from(obs.cost_of(self.rules,ty).max(0)),
                    None=>{q.unresolved_commitments+=1;q.unresolved_commitment_types.push(entry.type_id);},
                }
            }
        }
        for demand in obs.l0_own_demands() {
            pay!(1);
            q.demands_inspected+=1;
            match obs.object_type(self.rules,demand.type_id()) {
                Some(ty)=>q.independent_waiting_cost_at_current_prices+=i128::from(obs.cost_of(self.rules,ty).max(0)),
                None=>{q.unresolved_commitments+=1;q.unresolved_commitment_types.push(demand.type_id());},
            }
        }
        for actor in obs.l0_own_repairing_buildings() {
            pay!(1);
            q.repairs_inspected+=1;
            match obs.l0_repair_remaining(self.rules,actor) {
                Some(cost)=>q.repair_remaining+=i128::from(cost.max(0)),
                None=>{q.unresolved_commitments+=1;q.unresolved_repair_actors.push(actor);},
            }
        }
        q.commitment_scan_complete=true;
        let mut seen=BTreeSet::new();
        for &asset in asset_ids {
            pay!(1);
            if !seen.insert(asset) {q.duplicate_asset_ids.push(asset);continue;}
            let result=self.economic_asset_quote(EconomicAssetSubject::OwnBuilding(asset),scenario.horizon_frames);
            if let Some(quote)=result.value {
                if let Some(cash)=quote.conditional_nominal_cash {q.conditional_periodic_cash+=i128::from(cash);}
                else{q.unresolved_assets+=1;q.unresolved_asset_ids.push(asset);}
                q.assets.push(quote);
            }else{q.unresolved_assets+=1;q.unresolved_asset_ids.push(asset);}
            if result.coverage==Coverage::BudgetExhausted {
                return self.answer(ToolId::EconomyForecast,e,Coverage::BudgetExhausted,Some(q));
            }
        }
        q.assets_scan_complete=true;
        q.funds_after_all_commitments=summarize_funds(&q);
        self.answer(ToolId::EconomyForecast,e,Coverage::Partial,Some(q))
    }

    /// Hypothetical set of changes on the same current retained meter. An
    /// unfinished/budget-limited set never returns a full-set reserve.
    pub fn power_forecast(&mut self,changes:&[PowerChange])->Answer<PowerForecast> {
        let e=Evidence::Model;
        if !self.budget.take(1) {return self.answer(ToolId::PowerForecast,e,Coverage::BudgetExhausted,None);}
        let obs=self.obs;
        let Some(current)=obs.l0_power_snapshot() else {return self.answer(ToolId::PowerForecast,e,Coverage::Unknown,None);};
        let mut q=PowerForecast{current,changes:Vec::new(),next:None,additional_drain:0,
            own_rated_output_at_risk:0,future_healthy_new_supply:0,
            reserve_after_changes_without_new_generation:None,reserve_after_healthy_new_generation:None};
        let mut seen=BTreeMap::new();
        let mut partial=false;
        for (i,&change) in changes.iter().enumerate() {
            if !self.budget.take(1) {
                q.next=Some(i);
                return self.answer(ToolId::PowerForecast,e,Coverage::BudgetExhausted,Some(q));
            }
            let mut row=PowerChangeFact{change,status:PowerChangeStatus::Unknown,additional_drain:0,
                own_rated_output_at_risk:0,future_healthy_new_supply:0};
            match change {
                PowerChange::AddType(id)=>{
                    if let Some(ty)=obs.object_type(self.rules,id).filter(|t|t.category==ObjectCategory::Building) {
                        let p=i128::from(ty.power);
                        row.additional_drain=(-p).max(0);
                        row.future_healthy_new_supply=p.max(0);
                        row.status=PowerChangeStatus::Modeled;
                    }
                }
                PowerChange::Acquire(id)|PowerChange::RemoveOwn(id)=>{
                    if let Some(previous)=seen.get(&id) {
                        row.status=if *previous==change {PowerChangeStatus::DuplicateActor}
                            else{PowerChangeStatus::ConflictingActor};
                    }else{
                        seen.insert(id,change);
                        obs.with_l0_advisor_dummy_scope(||{
                            let Some(contact)=obs.current_contact(self.rules,id) else {return;};
                            if !obs.object_type(self.rules,contact.type_id).is_some_and(|t|t.category==ObjectCategory::Building) {return;}
                            match change {
                                PowerChange::Acquire(_) if !contact.own=>{
                                    if let Some(demand)=obs.observed_structure_demand(self.rules,id) {
                                        row.additional_drain=i128::from(demand);
                                        row.status=PowerChangeStatus::Modeled;
                                    }
                                }
                                PowerChange::RemoveOwn(_) if contact.own=>{
                                    row.own_rated_output_at_risk=i128::from(obs.own_structure_output_at_risk(self.rules,id));
                                    row.status=PowerChangeStatus::Modeled;
                                }
                                _=>(),
                            }
                        });
                    }
                }
            }
            // A duplicate is reported, not an extra effect. Conflicting or
            // unknown entries prevent a conclusion for the entire proposed set.
            if matches!(row.status,PowerChangeStatus::Unknown|PowerChangeStatus::ConflictingActor) {partial=true;}
            q.additional_drain+=row.additional_drain;
            q.own_rated_output_at_risk+=row.own_rated_output_at_risk;
            q.future_healthy_new_supply+=row.future_healthy_new_supply;
            q.changes.push(row);
        }
        if !partial {
            let base=i128::from(current.retained_output)-i128::from(current.retained_drain)
                -q.additional_drain-q.own_rated_output_at_risk;
            q.reserve_after_changes_without_new_generation=Some(base);
            q.reserve_after_healthy_new_generation=Some(base+q.future_healthy_new_supply);
        }
        self.answer(ToolId::PowerForecast,e,Coverage::Partial,Some(q))
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use super::super::QueryBudget;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::arena_fixture::{clear_ground_ini,rival_arena};
    use crate::sim::control::observation::Observation;
    use crate::sim::production::Demand;

    fn rules()->RuleSet {
        RuleSet::from_ini(&clear_ground_ini(concat!(
            "[BuildingTypes]\n0=YARDMOD\n1=PLANTMOD\n2=SINKMOD\n3=CASHMOD\n",
            "[YARDMOD]\nStrength=500\nCost=800\nFactory=BuildingType\nFoundation=1x1\n",
            "[PLANTMOD]\nStrength=500\nCost=300\nPower=200\nFoundation=1x1\n",
            "[SINKMOD]\nStrength=500\nCost=400\nPower=-75\nFoundation=1x1\n",
            "[CASHMOD]\nStrength=500\nCost=500\nProduceCashStartup=100\nProduceCashAmount=10\nProduceCashDelay=10\nFoundation=1x1\n",
            "[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n"
        ))).expect("synthetic rules")
    }

    #[test]
    fn l0_06_stock_and_ares_cash_timing_separate_period_and_dead_timer() {
        let timer=CdTimer::started(100,10);
        assert_eq!(cash_timing(CashMode::Stock,timer,102,10,26),Some((Some(7),Some(9),3)));
        assert_eq!(cash_timing(CashMode::Ares,timer,102,10,26),Some((Some(7),Some(10),2)));
        let dead=CdTimer::started(100,0);
        assert_eq!(cash_timing(CashMode::Stock,dead,102,10,21),Some((None,Some(9),0)));
        assert_eq!(cash_timing(CashMode::Ares,dead,102,10,21),Some((Some(11),Some(10),2)));
        assert_eq!(cash_timing(CashMode::Stock,CdTimer::from_raw(-1,1),102,1,40),
            Some((Some(1),None,1)));
        assert_eq!(cash_timing(CashMode::Ares,timer,102,0,26),Some((None,None,0)));
        assert_eq!(cash_timing(CashMode::Ares,timer,102,i32::MAX,26),None);
        assert_eq!(cash_timing(CashMode::Stock,timer,102,10,MAX_HORIZON_FRAMES+1),None);
    }

    #[test]
    fn l0_06_capacity_distinguishes_shared_acceleration_and_independent_lanes() {
        assert_eq!(lane_model(QueueMode::SharedPlayer,2,540,432,540),
            (Some(1),Some(1),Some(540),Some(432)));
        assert_eq!(lane_model(QueueMode::IndependentPlayer,2,540,432,540),
            (Some(2),Some(3),Some(540),Some(540)));
        assert_eq!(lane_model(QueueMode::ComputerNative,2,540,432,540),(None,None,None,None));
        assert_eq!(lane_model(QueueMode::SharedPlayer,0,540,432,540).0,Some(0));
    }

    #[test]
    fn l0_06_capacity_reuses_native_rate_calculator_without_mutation() {
        let rules=rules();
        let mut sim=rival_arena(&rules,0xA605);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.intern("Americans");
        let plant=sim.intern("PLANTMOD");
        sim.spawn_object("YARDMOD","Americans",10,10,0,&rules).unwrap();
        let before=sim.state_hash();
        let dummy=sim.resolved_terrain().expect("arena terrain").shared_cell_dummy();
        let words=dummy.state_words();
        let _guard=dummy.guard_canonical_writes();
        let obs=Observation::new(&sim,owner);
        let (native,plus_one)=obs.extra_factory_duration(&rules,rules.object("PLANTMOD").unwrap());
        let mut q=Query::new(&obs,&rules,QueryBudget::new(128));
        let answer=q.production_capacity(plant);
        assert_eq!(answer.tool,ToolId::ProductionCapacity);
        let quote=answer.value.unwrap();
        assert_eq!(quote.shared_duration_frames,native as u32);
        assert_eq!(quote.shared_plus_one_mfb_duration_frames,plus_one as u32);
        assert!(quote.single_factory_duration_frames>=u32::from(PRODUCTION_STEPS));
        assert_eq!(dummy.state_words(),words);
        assert_eq!(sim.state_hash(),before);
    }

    #[test]
    fn l0_06_production_retained_product_charge_cadence_and_completion() {
        let rules=rules();
        let mut sim=rival_arena(&rules,0xA601);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.intern("Americans");
        let type_id=sim.intern("PLANTMOD");
        let frame=sim.session().binary_frame();
        sim.add_credits(owner,1000);
        {
            let registry=sim.production_mut_for_test().factories_mut_for_test();
            assert!(registry.test_enqueue_kernel(owner,ProductionCategory::Building,type_id,0,300));
            let f=registry.test_factory_mut(owner,ProductionCategory::Building).unwrap();
            f.set_progress_for_test(50);
            f.set_balance_for_test(90);
            f.set_suspended_for_test(false);
            f.set_step_rate_frames_for_test(5);
            f.set_step_timer_for_test(CdTimer::started(frame as i32,2));
        }
        let line=ProductionLine::Shared(ProductionCategory::Building);
        {
            let before=sim.state_hash();
            let obs=Observation::new(&sim,owner);
            let mut q=Query::new(&obs,&rules,QueryBudget::new(128));
            let quote=q.production_forecast(line);
            assert_eq!(quote.tool,ToolId::ProductionForecast);
            let quote=quote.value.unwrap();
            assert_eq!(quote.phase,ProductionPhase::Running);
            assert_eq!(quote.unpaid,Some(90));
            assert_eq!(quote.next_step_charge,Some(30));
            assert_eq!(quote.conditional_completion_frames,Some(17));
            assert_eq!(quote.can_afford_next_step_now,Some(true));
            assert_eq!(sim.state_hash(),before);
        }
        {
            let f=sim.production_mut_for_test().factories_mut_for_test()
                .test_factory_mut(owner,ProductionCategory::Building).unwrap();
            f.set_suspended_for_test(true);
        }
        {
            let obs=Observation::new(&sim,owner);
            let mut q=Query::new(&obs,&rules,QueryBudget::new(128));
            let quote=q.production_forecast(line).value.unwrap();
            assert_eq!(quote.phase,ProductionPhase::Suspended);
            assert_eq!(quote.conditional_completion_frames,None);
            assert_eq!(quote.next_step_charge,None);
        }
        {
            let f=sim.production_mut_for_test().factories_mut_for_test()
                .test_factory_mut(owner,ProductionCategory::Building).unwrap();
            f.set_progress_for_test(PRODUCTION_STEPS);
            f.set_balance_for_test(0);
        }
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(128));
        let quote=q.production_forecast(line).value.unwrap();
        assert_eq!(quote.phase,ProductionPhase::HeldComplete);
        assert_eq!(quote.conditional_completion_frames,Some(0));
        assert_eq!(quote.type_id,Some(type_id));
        assert_eq!(quote.held_entity,None); // synthetic held object, not a delivery
        assert_eq!(quote.next_step_charge,None);
        assert_eq!(q.production_forecast(ProductionLine::Shared(ProductionCategory::Aircraft)).coverage,Coverage::Unknown);
    }

    #[test]
    fn l0_06_economy_counts_all_own_holders_and_waiting_demands_once() {
        let rules=rules();
        let mut sim=rival_arena(&rules,0xA602);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.intern("Americans");
        let other=sim.intern("Russians");
        let plant=sim.intern("PLANTMOD");
        let sink=sim.intern("SINKMOD");
        let unknown=sim.intern("L0_MISSING");
        let yard=sim.spawn_object("YARDMOD","Americans",10,10,0,&rules).unwrap();
        sim.add_credits(owner,2000);
        let category=ProductionCategory::Building;
        let shared=FactoryHolder::House(owner,category);
        let independent=FactoryHolder::PlayerBuilding(yard,category);
        let foreign=FactoryHolder::House(other,category);
        {
            let state=sim.production_mut_for_test();
            let _=state.enqueue_at(shared,owner,category,plant,300,i32::MAX,false,false);
            let _=state.enqueue_at(shared,owner,category,sink,400,i32::MAX,false,false);
            let _=state.enqueue_at(independent,owner,category,plant,300,i32::MAX,false,true);
            let _=state.enqueue_at(foreign,other,category,plant,900,i32::MAX,false,false);
            state.demand_mut().push(Demand::new(owner,category,sink,&[yard],90));
            state.demand_mut().push(Demand::new(other,category,sink,&[],91));
        }
        let scenario=CashScenario{horizon_frames:100,assumed_other_inflow:50,assumed_other_outflow:70};
        {
            let before=sim.state_hash();
            let obs=Observation::new(&sim,owner);
            let cost=obs.cost_of(&rules,rules.object("SINKMOD").unwrap()).max(0);
            let mut q=Query::new(&obs,&rules,QueryBudget::new(128));
            let answer=q.economy_forecast(scenario,&[]);
            assert_eq!(answer.tool,ToolId::EconomyForecast);
            let quote=answer.value.unwrap();
            assert_eq!(quote.own_holders_inspected,2);
            assert_eq!(quote.active_unpaid,600);
            assert_eq!(quote.queued_entries_inspected,1);
            assert_eq!(quote.demands_inspected,1);
            assert_eq!(quote.queued_cost_at_current_prices,i128::from(cost));
            assert_eq!(quote.independent_waiting_cost_at_current_prices,i128::from(cost));
            assert_eq!(quote.funds_after_all_commitments,
                Some(i128::from(quote.available_money)-20-600-2*i128::from(cost)));
            let mut q=Query::new(&obs,&rules,QueryBudget::new(1));
            let answer=q.economy_forecast(scenario,&[]);
            assert_eq!(answer.coverage,Coverage::BudgetExhausted);
            assert!(!answer.value.unwrap().commitment_scan_complete);
            let mut q=Query::new(&obs,&rules,QueryBudget::new(128));
            let quote=q.production_forecast(ProductionLine::Independent{building:yard,category}).value.unwrap();
            assert_eq!(quote.type_id,Some(plant));
            assert_eq!(quote.unpaid,Some(300));
            assert_eq!(sim.state_hash(),before);
        }
        {
            let state=sim.production_mut_for_test();
            state.demand_mut().push(Demand::new(owner,category,unknown,&[],92));
            let f=state.factories_mut_for_test().test_factory_mut(owner,category).unwrap();
            f.set_object_for_test(None); // stale holder balance must not count
        }
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(128));
        let quote=q.economy_forecast(scenario,&[]).value.unwrap();
        assert_eq!(quote.active_unpaid,300);
        assert_eq!(quote.unresolved_commitments,1);
        assert_eq!(quote.funds_after_all_commitments,None);
    }

    #[test]
    fn l0_06_power_forecast_does_not_credit_unbuilt_generation_and_deduplicates() {
        let rules=rules();
        let mut sim=rival_arena(&rules,0xA603);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.intern("Americans");
        let plant=sim.intern("PLANTMOD");
        let sink=sim.intern("SINKMOD");
        let visible=sim.spawn_object("SINKMOD","Russians",12,12,0,&rules).unwrap();
        let hidden=sim.spawn_object("SINKMOD","Russians",24,24,0,&rules).unwrap();
        sim.fog=crate::sim::vision::FogState::new(32,32);
        sim.fog.mark_visible_for_owner(owner,12,12);
        {
            let power=sim.power_states_mut_for_test().entry(owner).or_default();
            power.set_total_output_for_test(500);
            power.set_total_drain_for_test(100);
        }
        let before=sim.state_hash();
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(128));
        let answer=q.power_forecast(&[PowerChange::AddType(plant),PowerChange::AddType(sink),
            PowerChange::Acquire(visible),PowerChange::Acquire(visible)]);
        assert_eq!(answer.tool,ToolId::PowerForecast);
        let forecast=answer.value.unwrap();
        assert_eq!(forecast.additional_drain,150);
        assert_eq!(forecast.future_healthy_new_supply,200);
        assert_eq!(forecast.reserve_after_changes_without_new_generation,Some(250));
        assert_eq!(forecast.reserve_after_healthy_new_generation,Some(450));
        assert_eq!(forecast.changes[3].status,PowerChangeStatus::DuplicateActor);
        let hidden=q.power_forecast(&[PowerChange::Acquire(hidden)]).value.unwrap();
        assert_eq!(hidden.changes[0].status,PowerChangeStatus::Unknown);
        assert_eq!(hidden.reserve_after_changes_without_new_generation,None);
        assert_eq!(sim.state_hash(),before);
    }

    #[test]
    fn l0_06_asset_reads_own_periodic_timer_without_startup_or_foreign_data() {
        let rules=rules();
        let mut sim=rival_arena(&rules,0xA604);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.intern("Americans");
        let asset_type=sim.intern("CASHMOD");
        let asset=sim.spawn_object("CASHMOD","Americans",10,10,0,&rules).unwrap();
        let foreign=sim.spawn_object("CASHMOD","Russians",12,12,0,&rules).unwrap();
        let frame=sim.session().binary_frame();
        sim.substrate.entities.produce_cash_mut(asset).unwrap().arm_for_test(frame,10);
        let before=sim.state_hash();
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(128));
        let typed=q.economic_asset_quote(EconomicAssetSubject::Type(asset_type),27).value.unwrap();
        assert_eq!(typed.mechanisms.produce_cash_startup,100);
        assert_eq!(typed.conditional_nominal_cash,None);
        let quote=q.economic_asset_quote(EconomicAssetSubject::OwnBuilding(asset),27).value.unwrap();
        let expected=if rules.ares_form(){20}else{30};
        assert_eq!(quote.mode,if rules.ares_form(){CashMode::Ares}else{CashMode::Stock});
        assert_eq!(quote.streams[0].first_payment_in_frames,Some(9));
        assert_eq!(quote.streams[0].nominal_cash_in_horizon,Some(expected));
        if quote.conditional_nominal_cash.is_some() {assert_eq!(quote.conditional_nominal_cash,Some(expected));}
        assert!(q.economic_asset_quote(EconomicAssetSubject::OwnBuilding(foreign),27).value.is_none());
        assert_eq!(sim.state_hash(),before);
    }
}
