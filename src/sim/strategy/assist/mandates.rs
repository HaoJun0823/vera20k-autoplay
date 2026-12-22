//! AP031 native L1 adapter. Reads the existing director, census and current
//! observation; publishes actual AP029 mandates before L2's spending phase.
//! Does not place, queue, reserve actors, debit funds or issue orders.
use std::{cmp::Reverse,collections::{BTreeMap,BTreeSet}};
use crate::rules::object_type::{FactoryType,ObjectCategory,ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::control::knowledge_query::{Provider,Query,QueryBudget,PrerequisiteQuote};
use crate::sim::control::observation::{EnemyEntity,Observation};
use crate::sim::production::{CanBuild,ProductionCategory};
use vera20k_skylyn_core::{contracts::{DecisionRef,DemandRef},decision::{self,Area,Asset,AssetKind,Capability as C,Council,Facts,Goal,Need,Product,Proposal,Readiness,Scope},
    knowledge::{economy::{CaptureScenario,MoneyRange,Periodic,project_capture},requirements::{Acquisition,Condition,Recipe,routes},
        time::TickRange,Coverage}};
use super::{AssistBrain,advance::cell_distance,build,census::{Slot,Traits},strategy::{Objective,Signals}};

#[path="mandates_portfolio.rs"]
mod portfolio_adapter;
use portfolio_adapter::apply_portfolio;
#[path="mandates_initiative.rs"]
mod initiative_adapter;
#[path="mandates_support.rs"]
mod support_adapter;

const REVIEW_TICKS:u64=120;
// One ordinary L1 review window; growth/stock loss/authority changes
// always take the raw requirement immediately.
const QUOTA_DOWNSHIFT_TICKS:u64=REVIEW_TICKS;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
struct QuotaDownshift{decision:DecisionRef,started:u64,raw:u32}
fn bounded_stock_downshift(now:u64,prior:Option<QuotaDownshift>,decision:DecisionRef,
    published:u32,raw:u32,eligible:bool)->Option<(QuotaDownshift,bool)>{
    if !eligible||raw==0||raw>=published{return None;}
    let mut hold=prior.filter(|r|r.decision==decision&&now>=r.started)
        .unwrap_or(QuotaDownshift{decision,started:now,raw});
    hold.raw=raw;
    Some((hold,now.saturating_sub(hold.started)<QUOTA_DOWNSHIFT_TICKS))
}
// Coverage is an exact recent allocation observation, never an inferred
// count from pending acquisitions or spare/unallocated actors.
fn stock_downshift_eligible<K>(now:u64,scope:Scope,previous_scope:Scope,
    old:&decision::Record<K>,demand:DemandRef,raw:Need,hint:u32,
    report:Option<decision::SupplyReport>,review_pending:bool)->bool{
    let mut shape=old.need;shape.threshold=raw.threshold;
    scope.forces&&scope==previous_scope&&matches!(raw.goal,Goal::Defense|Goal::Muster)
        &&old.decision==Some(demand.decision)&&old.deadline.is_none()
        &&(old.allowance.is_none()||old.need.max_new==0)
        &&shape==raw&&!review_pending&&hint>=raw.threshold
        &&report.is_some_and(|r|r.current(now,demand,old.need)&&r.progress.usable>=raw.threshold)
}

const MAX_VISIBLE_ASSETS:usize=32;
const MAX_PRODUCTS:usize=12;
const MAX_RISK_CONTACTS:usize=512;

#[derive(Debug,Default)]
pub(super) struct State {
    council:Council<Provider>,
    opponent_forecast:super::opponent_forecast::State,
    quota_downshift:BTreeMap<Goal,QuotaDownshift>,
    // The last L1 incremental Muster target, not a purchase/stock owner.
    capacity_muster:Option<decision::CapacityMuster>,
    last:Option<u64>,
    signal:Option<(Scope,Objective,bool,bool,usize,usize,usize,usize)>,
    seen_public:BTreeSet<u64>,
    income_threats:BTreeSet<(u64,u64)>,
    pressure_contacts:BTreeSet<u64>,
    home_contact_signal:BTreeSet<u64>,
    capture_risk_signal:BTreeSet<(u64,u64,u8)>,
    owned_income_sites:Option<BTreeSet<u64>>,
    // L2 may submit facts about an exact blocked mandate, but cannot supply
    // a new product, priority, purpose, quantity or purchasing authorization.
    reviews:BTreeMap<Goal,decision::Review>,
    // L1's exact alternate-primary decision, not a native queue command.
    producers:BTreeMap<(DecisionRef,Provider),u64>,
    maintenance:Option<MaintenanceGrant>,
    task_blocked:BTreeMap<Goal,u64>,
    task_settled:BTreeMap<Goal,u64>,
    // Actor-only release is not a veto of a healthy cohort. L1 withholds
    // purchases for this goal during a short reassessment of the loss.
    task_actor_pause:BTreeMap<(Goal,u64),(u64,bool)>,
    task_review_dirty:bool,
    selected_purchases:BTreeSet<(Goal,Provider)>,
    plans:BTreeMap<Goal,portfolio_adapter::Plan>,
    tail_hold:u64,
    expansion_worker_bay:Option<u64>,
    capture_preferred:BTreeMap<u64,u64>,
    available_lines:Option<[bool;6]>,
    field_stock_signal:BTreeSet<u64>,
    front:Option<initiative_adapter::Front>,
    exhausted_front:Option<(u64,u64)>,
    support:BTreeMap<u64,super::front_support::Plan>,
    income_guards:BTreeMap<u64,BTreeSet<u64>>,
    pressure_plans:BTreeMap<Goal,PressurePlan>,
    support_purchase_window:Option<(u64,u64)>,
    ferry:Option<vera20k_skylyn_core::knowledge::transport::Plan>,
    ferry_feedback:Option<(vera20k_skylyn_core::knowledge::transport::Plan,vera20k_skylyn_core::knowledge::transport::Stage)>,
    ferry_retry:BTreeMap<u64,u64>,
    ferry_handoff:Option<(u64,u64,u64)>, // site, landed engineer, expiry
    regional_focus:Option<(u64,u64)>, // exact authored observation, bounded L1 window
    opening_shape:Option<vera20k_skylyn_core::knowledge::topology::OpeningShape>,

}

#[derive(Debug,Clone,Copy)]
pub(super) struct PressurePlan{
    pub(super) actor:Option<u64>,
    pub(super) product:Option<Provider>,
    pub(super) quote:vera20k_skylyn_core::knowledge::economic_advantage::Pressure,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(super) struct MaintenanceGrant{
    pub(super) epoch:u64,pub(super) actor:u64,pub(super) max_cost:i32,pub(super) until:u64,pub(super) urgent:bool,
}

impl State {
    /// AP032 receives only this immutable view. The mutable council remains
    /// within the L1 adapter and Director's strategic review path.
    pub(super) fn regional_survey(&self,now:u64)->Option<u64>{
        self.regional_focus.filter(|&(_,until)|now<until).map(|(id,_)|id)
    }
    pub(super) fn ferry(&self)->Option<vera20k_skylyn_core::knowledge::transport::Plan>{self.ferry}
    pub(super) fn ferry_handoff(&self,now:u64)->Option<(u64,u64)>{
        self.ferry_handoff.filter(|&(_,_,until)|now<until).map(|(site,actor,_)|(site,actor))
    }
    pub(super) fn report_ferry(&mut self,plan:vera20k_skylyn_core::knowledge::transport::Plan,
        result:vera20k_skylyn_core::knowledge::transport::Stage){
        use vera20k_skylyn_core::knowledge::transport::Stage;
        if self.ferry==Some(plan)&&matches!(result,Stage::Landed|Stage::Abort)&&self.ferry_feedback.is_none(){
            self.ferry_feedback=Some((plan,result));self.task_review_dirty=true;
        }
    }
    pub(super) fn council(&self)->&Council<Provider>{&self.council}
    /// The published plan may change concrete members without changing
    /// the portable requirement revision. L2 must observe both identities.
    pub(super) fn review_epoch(&self)->Option<u64>{self.last}
    /// Read-only L1 evidence that the excess above raw is a bounded stock
    /// hold, not an acquisition gap. L2 must still report actual progress.
    pub(super) fn stock_downshift_floor(&self,now:u64,goal:Goal,demand:DemandRef)->Option<u32>{
        let hold=self.quota_downshift.get(&goal)?;
        (self.council.scope().forces&&self.council.demand(now,goal)==Some(demand)
            &&hold.decision==demand.decision&&now>=hold.started
            &&now-hold.started<QUOTA_DOWNSHIFT_TICKS).then_some(hold.raw)
    }
    /// Purchase selection is separate from the standing duty. Older live
    /// tranches may finish but cannot begin another speculative purchase.
    pub(super) fn purchase_selected(&self,goal:Goal,product:Provider)->bool{
        self.selected_purchases.contains(&(goal,product))
    }
    /// Actual front qualification is read-only L1 evidence, not an actor
    /// lease. L2 independently validates current compatibility and scope.
    pub(super) fn front_stock(&self,target:u64,actor:u64,product:Provider,health:u16)->bool{
        self.front_member(target,actor,product)&&(self.front_preferred(target,actor)||health>=650)
    }
    pub(super) fn front_member(&self,target:u64,actor:u64,product:Provider)->bool{
        self.front.as_ref().is_some_and(|p|p.qualified(target,actor,product))
    }
    pub(super) fn front_preferred(&self,target:u64,actor:u64)->bool{
        self.front.as_ref().is_some_and(|p|p.target==target&&p.stock.contains(&actor))
    }
    pub(super) fn reserved_front_stock(&self,actor:u64)->bool{
        self.front.as_ref().is_some_and(|p|p.stock.contains(&actor))
    }
    pub(super) fn front_assembly(&self,target:u64,now:u64)->Option<(u64,bool)>{
        self.front.as_ref().filter(|p|p.target==target&&p.window.live(now))
            .map(|p|(p.window.until,p.preparing()))
    }
    pub(super) fn support_plan(&self,front:u64,now:u64)->Option<&super::front_support::Plan>{
        self.support.get(&front).filter(|p|p.live(front,now)
            &&self.council.demand(now,p.parent)==Some(p.parent_demand)
            &&if p.parent==Goal::Attack(front){
                self.front.as_ref().is_some_and(|f|f.target==front&&f.window.live(now)&&f.window.started==p.started)
            }else{true})
    }
    pub(super) fn income_stock(&self,site:u64,actor:u64)->bool{
        self.income_guards.get(&site).is_some_and(|stock|stock.contains(&actor))
    }
    pub(super) fn income_reserved(&self,actor:u64)->bool{
        self.income_guards.values().any(|stock|stock.contains(&actor))
    }
    pub(super) fn pressure_plan(&self,goal:Goal)->Option<PressurePlan>{
        self.pressure_plans.get(&goal).copied()
    }
    pub(super) fn pressure_reserved_elsewhere(&self,goal:Goal,actor:u64)->bool{
        self.pressure_plans.iter().any(|(&other,p)|other!=goal&&p.actor==Some(actor))
    }
    pub(super) fn pressure_reserved(&self,actor:u64)->bool{
        self.pressure_plans.values().any(|p|p.actor==Some(actor))
    }

    /// Exact cross-patrol handoff permitted by the new joint quote. L2
    /// still releases the donor lease before allocating and verifies the
    /// actor is interruptible; this is never general-purpose recall.
    pub(super) fn support_handoff(&self,from:Goal,to:Goal,actor:u64,now:u64)->bool{
        let former=match from{
            Goal::SupportFront(site)=>self.support_plan(site,now).is_some_and(|p|p.stock.contains(&actor)),
            Goal::ProtectIncome(site)=>self.income_stock(site,actor),
            _=>return false
        };
        let next=match to{
            Goal::SupportFront(site)=>self.support_plan(site,now).is_some_and(|p|p.stock.contains(&actor)),
            Goal::ProtectIncome(site)=>self.income_stock(site,actor),
            _=>false
        };
        from!=to&&!former&&next
    }
    pub(super) fn expansion_worker_bay(&self)->Option<u64>{self.expansion_worker_bay}
    pub(super) fn capture_preferred(&self,site:u64,actor:u64)->bool{
        self.capture_preferred.get(&site)==Some(&actor)
    }
    /// The current exact selected chain, never a historical or same-type substitute.
    pub(super) fn capital_selection(&self,goal:Goal,product:Provider,demand:DemandRef)
        ->Option<(Goal,u64,u64,u64)>{
        let mut matching=self.plans.iter().filter(|(_,p)|p.first==(goal,product)&&p.demand==Some(demand)
            &&self.selected_purchases.contains(&p.first));
        let (&root,p)=matching.next()?;
        matching.next().is_none().then_some((root,p.since,p.until,p.tail))
    }
    pub(super) fn approved_producer(&self,demand:DemandRef,product:Provider)->Option<u64>{
        self.producers.get(&(demand.decision,product)).copied()
    }
    pub(super) fn maintenance(&self,now:u64)->Option<MaintenanceGrant>{
        self.maintenance.filter(|g|now<g.until)
    }
    pub(super) fn goal_paused(&self,now:u64,goal:Goal)->bool{
        self.task_blocked.get(&goal).is_some_and(|&t|now<t)
            ||self.task_settled.get(&goal).is_some_and(|&t|now<t)
    }
    pub(super) fn actor_paused(&self,now:u64,goal:Goal,actor:u64)->bool{
        self.task_actor_pause.get(&(goal,actor)).is_some_and(|&(until,_)|now<until)
    }
    pub(super) fn replacement_paused(&self,now:u64,goal:Goal)->bool{
        self.task_actor_pause.iter().any(|(&(g,_),&(until,hold))|g==goal&&hold&&now<until)
    }
    /// L1 accepts an exact task conclusion, not an L3 request for troops.
    /// A local actor failure may release only that member while another
    /// member still executes. A completed objective is not a failure.
    pub(super) fn report_task_result(&mut self,now:u64,n:vera20k_skylyn_core::assignment::ReviewNotice,
        other_live:bool)->Option<vera20k_skylyn_core::assignment::Disposition>{
        use vera20k_skylyn_core::assignment::{Disposition,ReviewPlan,review_plan};
        let goal=n.goal;
        if self.council.demand(now,goal)!=Some(n.lease.demand){return None;}
        self.task_blocked.retain(|_,until|now<*until);
        self.task_settled.retain(|_,until|now<*until);
        self.task_actor_pause.retain(|_,(until,_)|now<*until);
        let d=match review_plan(n,other_live){
            ReviewPlan::Actor{pause,hold_purchases}=>{
                let key=(goal,n.lease.actor);
                if self.task_actor_pause.len()>=128&&!self.task_actor_pause.contains_key(&key){return None;}
                self.task_actor_pause.insert(key,(now.saturating_add(pause),hold_purchases));
                Disposition::ReleaseActor
            }
            ReviewPlan::Objective{pause,settled}=>{
                let pauses=if settled{&mut self.task_settled}else{&mut self.task_blocked};
                if pauses.len()>=32&&!pauses.contains_key(&goal){return None;}
                pauses.entry(goal).or_insert(now.saturating_add(pause));
                Disposition::ReconsiderObjective
            }
            ReviewPlan::Retain=>Disposition::Retain,
        };
        self.task_review_dirty=true;
        Some(d)
    }
    pub(super) fn request_review(&mut self,goal:Goal,request:decision::Review)->bool{
        if !self.council.review_identity(goal,request.expected)
            ||(!self.reviews.contains_key(&goal)&&self.reviews.len()>=16){return false;}
        self.reviews.insert(goal,request);
        self.task_review_dirty=true;
        true
    }
}

fn count(n:usize)->u32{u32::try_from(n).unwrap_or(u32::MAX)}
fn scope(obs:&Observation<'_>)->Scope{Scope{
    production:obs.production_enabled(),forces:obs.forces_enabled(),abilities:obs.abilities_enabled()}}
fn home(brain:&AssistBrain)->Option<(u16,u16)>{brain.census.base_cell.or(brain.census.rally)}
fn near_home(brain:&AssistBrain,cell:(u16,u16))->bool {
    brain.census.home_cells.iter().any(|&at|cell_distance(at,cell)<=18)
}
fn flying(ty:&ObjectType)->bool{ty.category==ObjectCategory::Aircraft||ty.balloon_hover||ty.jumpjet}
fn positive_ground(rules:&RuleSet,ty:&ObjectType)->bool{
    (0..ty.weapon_record_count()).filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .any(|w|!w.never_use&&w.damage>0&&rules.weapon_projectile(w).is_some_and(|p|p.ag))
}
fn positive_air(rules:&RuleSet,ty:&ObjectType)->bool{
    (0..ty.weapon_record_count()).filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .any(|w|!w.never_use&&w.damage>0&&rules.weapon_projectile(w).is_some_and(|p|p.aa))
}
fn basic_combat(ty:&ObjectType,tr:Traits)->bool{
    tr.combat&&tr.armed&&!tr.suicide&&!tr.irreplaceable&&!tr.captures&&!tr.spawned
        &&!tr.carries&&!ty.naval&&!flying(ty)&&!tr.harvester&&!tr.yard_maker
        &&!tr.scout&&matches!(ty.category,ObjectCategory::Infantry|ObjectCategory::Vehicle)
}
pub(super) fn fits(rules:&RuleSet,ty:&ObjectType,tr:Traits,c:C)->bool{
    if super::advantage::parasite_stock(rules,ty,tr)&&matches!(c,
        C::Screen|C::LineCombat|C::Raider|C::Siege|C::Escort|C::CombatSupport|C::AntiAir){
        // Exact raid eligibility is a separate native, target-specific gate.
        return false;
    }
    if super::siege_work::missile_type(rules,ty)&&matches!(c,C::Screen|C::LineCombat|C::Raider|C::Escort|C::AntiAir){return false;}
    match c {
        C::YardMaker=>tr.yard_maker,
        C::PowerPlant=>ty.category==ObjectCategory::Building&&ty.power>0,
        C::Refinery=>tr.refinery,
        C::Harvester=>tr.harvester,
        C::InfantryFactory=>ty.category==ObjectCategory::Building&&ty.factory_type()==Some(FactoryType::InfantryType),
        C::VehicleFactory=>ty.category==ObjectCategory::Building&&ty.factory_type()==Some(FactoryType::UnitType)&&!ty.naval,
        C::Scout=>tr.scout&&!tr.suicide&&!tr.spawned&&!tr.irreplaceable,
        C::Engineer=>tr.engineer,
        C::Occupier=>tr.occupier&&basic_combat(ty,tr)&&super::orders::occupier_range(rules,ty)>0,
        C::AntiAir=>basic_combat(ty,tr)&&positive_air(rules,ty),
        C::CombatSupport=>(basic_combat(ty,tr)&&(positive_ground(rules,ty)||positive_air(rules,ty)))
            ||(tr.scout&&tr.armed&&!tr.suicide&&!tr.irreplaceable&&!tr.spawned&&!tr.carries
                &&positive_ground(rules,ty)),
        C::Escort=>basic_combat(ty,tr)&&positive_ground(rules,ty)
            &&super::siege_counter::ground_reach(rules,ty)<7,
        C::Screen|C::LineCombat|C::Raider=>basic_combat(ty,tr)&&positive_ground(rules,ty),
        C::Siege=>basic_combat(ty,tr)&&super::siege_counter::ground_reach(rules,ty)>=7,
        C::Naval=>tr.combat&&ty.naval&&!tr.spawned&&!tr.suicide,
        C::Transport=>super::orders::ferry_mode(rules,ty).is_some(),
        C::Technology=>false, // exact provider, not a general stock category
    }
}

fn stock_hint(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,need:Need,visible:&[EnemyEntity])->u32{
    if super::ferry_work::is_ferry(need.goal){
        return u32::from(brain.director.l1.ferry().and_then(|p|
            super::ferry_work::actor_for(p,need.goal).map(|id|super::ferry_work::stock(obs,p,need.goal,id))).unwrap_or(false));
    }
    if matches!(need.goal,Goal::Capture(_)|Goal::Breach(_)|Goal::Garrison(_)|Goal::Defense|Goal::AirDefense){
        return count(brain.census.units.iter().filter(|u|{
            // One explicitly leased engineer may not satisfy two capture
            // stock hints at once. The L2 allocator independently enforces
            // the exact lease and target route.
            let assigned=brain.tasking.goal(u.entity_id);
            let live=assigned.and_then(|g|brain.director.l1.council().demand(obs.tick(),g));
            let elsewhere=matches!(need.goal,Goal::Capture(_))
                &&assigned.is_some_and(|goal|matches!(goal,Goal::Capture(_))&&goal!=need.goal)
                &&!brain.tasking.released_for_reassignment(u.entity_id,live);
            !elsewhere&&super::supply::stock_qualified(brain,rules,obs,need,u,visible)
        }).count());
    }
    // Coarse hint for authorizing a tranche only. L2 must qualify reachability,
    // task reservations, delivery and current human scope independently.
    count(brain.census.units.iter().filter(|u|{
        if !obs.owns_object(u.entity_id)||obs.health(u.entity_id).is_none()
            ||obs.observed_object_cell(u.entity_id).is_none(){return false;}
        let live=brain.tasking.goal(u.entity_id).and_then(|g|brain.director.l1.council().demand(obs.tick(),g));
        if brain.director.l1.actor_paused(obs.tick(),need.goal,u.entity_id)
            ||brain.tasking.review_holds_stock(u.entity_id,live)||brain.tasking.rotating(u.entity_id){return false;}
        let Some(ty)=obs.object_type(rules,u.type_id)else{return false;};
        if !(fits(rules,ty,u.traits,need.key.capability)||need.goal==Goal::MobileStandby
            &&super::advantage::parasite_stock(rules,ty,u.traits)){return false;}
        if u.slot==Slot::Building{return true;}
        if !u.controllable()||u.health_permille<400||obs.owned_by_hand(u.entity_id){return false;}
        if brain.tasking.matches(u.entity_id,need.goal){return true;}
        if let Goal::Capture(target)=need.goal {
            if brain.tracked.pending_captures(obs.tick(),target).any(|id|id==u.entity_id){return true;}
        }
        if u.in_service()||brain.tracked.tasks.get(u.entity_id).is_some()
            ||brain.census.exclusive.contains(&u.entity_id){return false;}
        match need.key.area {
            Area::Home if matches!(need.key.capability,C::Screen|C::AntiAir)=>near_home(brain,u.cell),
            Area::Target(target)=>obs.current_contact(rules,target).is_some_and(|e|
                cell_distance(u.cell,e.cell)<=24),
            Area::Delivery=>obs.attack_target(u.entity_id).is_none() && !brain.joint_ops.reserves(u.entity_id),
            Area::Support{..}|Area::Infrastructure{..}=>false,
            _=>true,
        }
    }).count())
}

#[derive(Clone,Copy)]
struct Catalog<'r> {ty:&'r ObjectType,key:Provider,traits:Traits,price:u64,reach:i32}
fn catalog<'r>(rules:&'r RuleSet,obs:&Observation<'_>)->Vec<Catalog<'r>>{
    // Bounded by category so a large mod building registry cannot consume the
    // entire vehicle/infantry sample. No persisted rules pointers.
    let mut rows=Vec::new();
    for category in [ObjectCategory::Building,ObjectCategory::Infantry,ObjectCategory::Vehicle,ObjectCategory::Aircraft]{
        let mut admitted=0;
        for (ty,id) in build::all_class_types(rules,obs,category).take(512){
            if ty.tech_level<0||!build::house_owns(rules,obs,ty)
                &&(obs.can_build(rules,ty,true)!=CanBuild::Yes||obs.current_producer(rules,ty).is_none()){continue;}
            let Ok(price)=u64::try_from(obs.cost_of(rules,ty))else{continue;};
            rows.push(Catalog{ty,key:Provider{category,type_id:id},traits:Traits::of(rules,ty),
                price,reach:super::siege_counter::ground_reach(rules,ty)});
            admitted+=1;if admitted>=192{break;}
        }
    }
    rows
}

fn read_product(key:Provider,score:u64,q:&PrerequisiteQuote)->Product<Provider>{
    let readiness=if q.build.eligibility==CanBuild::Yes&&q.build.producer.is_some()&&q.build.price>=0 {
        Readiness::Ready
    }else if !q.ordinary.witnessed_missing_branches().is_empty()
        &&q.negatives.iter().all(|c|c.observed==Condition::Missing) {
        // Missing is a request for review, not proof that fixing it makes
        // the product legal. Other native restrictions are still authoritative.
        Readiness::Prerequisites
    }else if q.build.eligibility==CanBuild::No{Readiness::Unavailable}
    else{Readiness::Unknown};
    Product{key,price:u64::try_from(q.build.price).unwrap_or(u64::MAX),base_ticks:q.base_build_ticks,
        suitability:score,readiness}
}
/// A real native CanBuild + exact current producer is stronger than an
/// optional explanatory graph. Keep the graph for blocked products. This
/// is L0 evidence only; L1 still chooses, and L2 repeats admission/site checks.
fn native_ready(rules:&RuleSet,obs:&Observation<'_>,key:Provider,score:u64)->Option<Product<Provider>>{
    let ty=super::supply::exact_type(rules,obs,key)?;
    if obs.can_build(rules,ty,true)!=CanBuild::Yes{return None;}
    let producer=obs.current_producer(rules,ty)?;
    if !obs.owns_object(producer)||obs.owned_by_hand(producer)
        ||obs.observed_object_cell(producer).is_none(){return None;}
    let price=u64::try_from(obs.cost_of(rules,ty)).ok()?;
    let time=u64::try_from(obs.base_build_ticks(rules,ty)).ok().filter(|&n|n>0)?;
    Some(Product{key,price,base_ticks:Some(time),suitability:score,readiness:Readiness::Ready})
}
fn bootstrap_trace(obs:&Observation<'_>,need:Need,key:Option<Provider>,stage:&str,reason:&str){
    if !matches!(need.goal,Goal::Foundation(_)|Goal::Infrastructure{..}){
        if obs.tick()%600<REVIEW_TICKS {
            log::info!("auto play: ap069_offer_blocked {}",serde_json::json!({
                "tick":obs.tick(),"house":obs.house().index(),"goal":format!("{:?}",need.goal),
                "product":key.map(|k|k.type_id.index()),"stage":stage,"reason":reason
            }));
        }
        return;
    }
    log::info!("auto play: ap051_bootstrap_quote {}",serde_json::json!({
        "tick":obs.tick(),"house":obs.house().index(),"goal":format!("{:?}",need.goal),
        "product":key.map(|k|k.type_id.index()),"stage":stage,"reason":reason
    }));
}

fn target_for(need:Need,primary:Option<u64>,air:Option<u64>)->Option<u64>{
    match need.goal{
        Goal::Defense=>primary,Goal::AirDefense=>air,
        Goal::Breach(id)|Goal::Raid(id)|Goal::Attack(id)=>Some(id),
        // AP044 control projects are stock-only. Their prize is never a
        // production fire target; the L0/L3 shared defender query owns it.
        _=>None,
    }
}
fn response_profile(rules:&RuleSet,ty:&ObjectType)->(u64,u64,u64){
    let output=|armours:&[&str]|(0..if ty.deploy_fire||ty.can_occupy_fire||ty.gunner{1}else{ty.weapon_record_count()})
        .filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .map(|gun|super::composition::weapon_output(rules,gun,false,armours))
        .max().unwrap_or(0).max(0) as u64;
    (output(&["none","flak","plate"]),output(&["light","medium","heavy"]),
        output(&["wood","steel","concrete"]))
}
/// Rule-projected mobile direct response, rather than a named tank quota.
fn mobile_response(rules:&RuleSet,ty:&ObjectType,soft:u64,hard:u64)->bool{
    ty.category==ObjectCategory::Vehicle&&ty.speed>0&&hard>0
        &&hard.saturating_mul(2)>=soft
        &&!ty.spawns.as_deref().is_some_and(|s|rules.missile_spawn.family_of(s).is_some())
}
use vera20k_skylyn_core::knowledge::continuity::Mix;
fn reserve_actor(brain:&AssistBrain,obs:&Observation<'_>,u:&super::census::Unit)->bool{
    super::regional_advantage::usable(brain,obs,u)&&obs.owns_object(u.entity_id)
        &&obs.observed_object_cell(u.entity_id).is_some()
        &&!brain.director.l1.income_reserved(u.entity_id)&&!brain.director.l1.pressure_reserved(u.entity_id)
        &&!brain.director.l1.front.as_ref().is_some_and(|p|p.stock.contains(&u.entity_id))
        &&!brain.joint_ops.reserves(u.entity_id)&&brain.tracked.tasks.get(u.entity_id).is_none()
        &&obs.attack_target(u.entity_id).is_none()
        &&brain.tasking.goal(u.entity_id).is_none_or(|g|matches!(g,Goal::Muster|Goal::Reserve|Goal::MobileStandby|Goal::Rebuild))
}
fn ordinary_profile(ty:&ObjectType)->bool{
    !ty.open_topped&&!ty.gunner&&!ty.bunker&&ty.spawns.is_none()&&!ty.c4&&!ty.explodes
}
fn add_live_profile(mix:&mut Mix,rules:&RuleSet,obs:&Observation<'_>,u:&super::census::Unit){
    let Some(ty)=obs.object_type(rules,u.type_id)else{return;};
    if !ordinary_profile(ty)||!fits(rules,ty,u.traits,C::LineCombat){return;}
    let output=|armours:&[&str]|(0..if ty.deploy_fire||ty.can_occupy_fire{1}else{ty.weapon_record_count()})
        .filter_map(|slot|obs.observed_actor_weapon(rules,u.entity_id,slot))
        .map(|w|super::composition::weapon_output(rules,w,false,armours)).max().unwrap_or(0).max(0) as u64;
    let (soft,hard)=(output(&["none","flak","plate"]),output(&["light","medium","heavy"]));
    mix.add(soft,hard,u.health_permille,ty.category==ObjectCategory::Infantry,mobile_response(rules,ty,soft,hard));
}
fn reserve_mix(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->Mix{
    let mut mix=Mix::default();
    for u in brain.census.units.iter().filter(|u|reserve_actor(brain,obs,u)){
        add_live_profile(&mut mix,rules,obs,u);
    }
    mix
}
fn mix_pressure(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity])->(u32,u32){
    let(mut infantry,mut armor)=(0u32,0u32);
    for e in visible.iter().take(4096){
        if !obs.visible_enemy_contains(e.entity_id)||!obs.is_hostile(e.entity_id)
            ||obs.visible_enemy_invulnerable(e.entity_id)
            ||!brain.census.home_cells.iter().any(|&at|cell_distance(at,e.cell)<=36){continue;}
        let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
        if ty.naval||flying(ty)||!super::orders::is_combat_unit(rules,ty){continue;}
        match ty.category{ObjectCategory::Infantry=>infantry=(infantry+1).min(3),
            ObjectCategory::Vehicle=>armor=(armor+1).min(3),_=>{}}
        if infantry==3&&armor==3{break;}
    }
    (infantry,armor)
}
// A bounded local coverage sample. It neither leases a defender nor
// assumes that local compatible output will actually be fired.
#[derive(Clone,Copy)]
struct FieldGap{target:EnemyEntity,gap:vera20k_skylyn_core::knowledge::front_supply::Gap}
fn field_gaps(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity])->Vec<FieldGap>{
    use vera20k_skylyn_core::knowledge::front_supply::Gap;
    if !obs.forces_enabled()||brain.census.home_cells.is_empty(){return Vec::new();}
    let stock:Vec<_>=brain.census.units.iter()
        .filter(|u|super::regional_advantage::usable(brain,obs,u)
            &&obs.object_type(rules,u.type_id).is_some_and(|ty|fits(rules,ty,u.traits,C::LineCombat)))
        .filter_map(|u|obs.observed_object_cell(u.entity_id).map(|at|(u.entity_id,at))).collect();
    let mut contacts:Vec<_>=visible.iter().copied().filter(|e|
        obs.visible_enemy_contains(e.entity_id)&&obs.is_hostile(e.entity_id)
        &&!obs.visible_enemy_invulnerable(e.entity_id)
        &&obs.object_type(rules,e.type_id).is_some_and(|ty|
            matches!(ty.category,ObjectCategory::Infantry|ObjectCategory::Vehicle)
            &&!ty.naval&&!flying(ty)&&super::orders::is_combat_unit(rules,ty))
        &&brain.census.home_cells.iter().all(|&at|cell_distance(at,e.cell)>36)
        &&stock.iter().any(|&(_,at)|cell_distance(at,e.cell)<=14)).collect();
    contacts.sort_by_key(|e|e.entity_id);
    contacts.dedup_by_key(|e|e.entity_id);
    contacts.into_iter().take(8).filter_map(|target|{
        let current=obs.current_contact(rules,target.entity_id)?;
        if current.own||current.health<=0||current.cell!=target.cell||current.type_id!=target.type_id{return None;}
        let nearby:Vec<_>=stock.iter().filter(|&&(_,at)|cell_distance(at,target.cell)<=14).collect();
        // A densely occupied or incomplete sample is not evidence of a gap.
        if nearby.len()>24{return None;}
        let output=nearby.into_iter().filter_map(|&(id,at)|{
            let ty=obs.entity_type(rules,id)?;
            let victim=obs.object_type(rules,target.type_id)?;
            let d=cell_distance(at,target.cell);
            if ty.open_topped||ty.gunner||ty.bunker||ty.spawns.is_some()||ty.c4||ty.explodes{return None;}
            use crate::rules::combat_capability::WeaponMatch;
            (0..ty.weapon_record_count()).filter_map(|slot|obs.observed_actor_weapon(rules,id,slot))
                .filter_map(|w|match obs.cached_weapon_match(rules,w,victim,false){
                    WeaponMatch::Direct(f) if d<=f.range_cells().saturating_add(3)
                        &&d>=f.minimum_range_leptons.max(0).saturating_add(255)/256=>Some(f.output90_milli),
                    _=>None
                }).max()
        }).fold(0u64,u64::saturating_add);
        Gap::observed(current.health as u64*1000,output).map(|gap|FieldGap{target,gap})
    }).collect()
}
fn field_bonus(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,gaps:&[FieldGap])->Option<(u64,u64,u64)>{
    use crate::rules::combat_capability::WeaponMatch;
    if ty.gunner||ty.open_topped||ty.bunker||ty.spawns.is_some()||ty.c4||ty.explodes{return None;}
    gaps.iter().filter_map(|row|{
        let target=obs.object_type(rules,row.target.type_id)?;
        let slots=if ty.deploy_fire||ty.can_occupy_fire{1}else{ty.weapon_record_count()};
        let output=(0..slots).filter_map(|i|rules.weapon(ty.weapon_at(i)?))
            .filter_map(|w|match obs.cached_weapon_match(rules,w,target,false){
                WeaponMatch::Direct(f)=>Some(f.output90_milli),_=>None
            }).max().unwrap_or(0);
        let bonus=row.gap.bonus(output);
        (bonus>0).then_some((bonus,row.target.entity_id,row.gap.missing()))
    }).max_by_key(|&(bonus,id,_)|(bonus,Reverse(id)))
}
fn products(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,need:Need,opening:bool,free:i32,
    catalog:&[Catalog<'_>],primary:Option<u64>,air:Option<u64>,gaps:&[FieldGap],mix:Mix,pressure:(u32,u32),measured_working_income:bool)->Vec<Product<Provider>>{
    let target=target_for(need,primary,air);
    let mut rows:Vec<_>=catalog.iter().copied()
        .filter(|r|fits(rules,r.ty,r.traits,need.key.capability)).collect();
    // Limit expensive native queries, not the number of displayed options.
    // Initial sort is role-specific: price for a first line/engineer, range
    // for siege. A cheap incompatible weapon cannot win the target match.
    rows.sort_by_key(|r|(
        if need.key.capability==C::Siege {Reverse(r.reach)}else{Reverse(0)},
        r.price,r.key));
    let foundation=matches!(need.goal,Goal::Foundation(_)|Goal::Infrastructure{..});
    let readiness=matches!(need.goal,Goal::Muster|Goal::Reserve);
    let response_affordable=|price:u64|vera20k_skylyn_core::knowledge::initiative::single_response_affordable(
        free.max(0) as u64,price,measured_working_income,measured_working_income);
    let line=|ty:&ObjectType|crate::sim::production::category_for_object(ty);
    let available=|ty:&ObjectType|super::procurement::line_available(&brain.procurement,obs,line(ty));
    // Preserve distinct available-line candidates before spending the
    // target-specific query budget on several cheap products of one line.
    if !foundation&&!readiness&&matches!(need.key.capability,C::LineCombat|C::Screen|C::AntiAir){
        let ranked:Vec<_>=rows.iter().map(|r|(line(r.ty),available(r.ty)
            &&obs.can_build(rules,r.ty,true)==CanBuild::Yes)).collect();
        let shortlist=vera20k_skylyn_core::knowledge::continuity::line_diverse_indices(&ranked,MAX_PRODUCTS);
        rows=shortlist.into_iter().map(|i|rows[i]).collect();
    }
    let (held_soft,held_hard,foot,mobile)=(mix.soft,mix.hard,mix.foot,mix.mobile);
    let mut query=Query::new(obs,rules,QueryBudget::new(if foundation{512}else{256}));
    let mut result=Vec::new();
    let mut graph_queries=0;
    let mut field_evidence=BTreeMap::new();
    let mut mix_evidence=BTreeMap::new();
    let scan=if foundation||readiness{rows.len()}else{MAX_PRODUCTS};
    for row in rows.into_iter().take(scan){
        if readiness{
            // The L1 reserve compares only native-ready exact products.
            // Avoid expensive graph and weapon analysis for blocked types.
            if row.price>obs.credits().max(0) as u64||!ordinary_profile(row.ty){
                // Standoff launchers require an exact siege mission, not
                // general field-readiness procurement.
                continue;
            }
            let Some(mut product)=native_ready(rules,obs,row.key,1)else{continue;};
            let (soft,hard,structure)=response_profile(rules,row.ty);
            if soft==0&&hard==0{continue;}
            product.suitability=vera20k_skylyn_core::knowledge::continuity::response_value(
                soft,hard,structure,row.ty.strength.max(0) as u64,row.reach.max(0) as u64,
                row.ty.speed.max(0) as u64,held_soft,held_hard);
            let bonus=if ordinary_profile(row.ty)&&available(row.ty){mix.bonus(soft,hard,pressure.0,pressure.1)}else{0};
            product.suitability=product.suitability.min(2200).saturating_add(bonus);
            mix_evidence.insert(row.key,(soft,hard,bonus));
            product.suitability=vera20k_skylyn_core::knowledge::continuity::field_response_value(
                product.suitability,foot,mobile,mobile_response(rules,row.ty,soft,hard));
            if !gaps.is_empty()&&matches!(need.goal,Goal::Muster){
                let evidence=field_bonus(rules,obs,row.ty,gaps)
                    .filter(|_|available(row.ty)&&response_affordable(row.price));
                product.suitability=vera20k_skylyn_core::knowledge::front_supply::quality(
                    product.suitability,evidence.map_or(0,|e|e.0));
                if let Some(e)=evidence{field_evidence.insert(row.key,e);}
            }
            result.push(product);continue;
        }
        let cost=row.price.max(1);
        let mut quality=100_000/cost;
        if matches!(need.key.capability,C::LineCombat|C::Screen|C::Escort|C::Siege|C::Raider|C::AntiAir){
            // With no target, prefer inexpensive ordinary useful ground
            // weapon/strength during opening, not a high-tech anti-tank name.
            quality=quality.saturating_add(if opening {0}else{
                (u64::try_from(row.ty.strength.max(0)).unwrap_or(0)*20/cost)
                    .saturating_add(u64::try_from(row.reach.max(0)).unwrap_or(0))});
            if let Some(target)=target {
                if matches!(need.goal,Goal::Breach(_)){
                    // Geometric standoff and real rule interaction, not a
                    // fabricated direct-fire estimate for spawned missiles.
                    let Some(ring)=super::siege_work::product_ring(rules,obs,row.ty,target)else{continue;};
                    // Quote all bounded eligible producer exits. L2 still
                    // asks L1 before switching a primary or buying a unit.
                    if !obs.eligible_producers(rules,row.ty).into_iter().take(8)
                        .filter(|&producer|obs.owns_object(producer)&&!obs.owned_by_hand(producer))
                        .any(|producer|super::orders::building_perimeter(rules,obs,producer).into_iter()
                            .filter(|&(x,y)|obs.is_cell_visible(x,y)&&obs.is_ground_walkable(x,y)).take(8)
                            .any(|at|super::siege_work::product_post(rules,obs,row.ty,target,at).is_some())){continue;}
                    quality=100_000u64.saturating_mul(ring.outer as u64)/cost;
                }else{
                let fire=query.prospective_fire_for(row.key,target);
                let Some(fire)=fire.value else{continue;};
                if fire.unknown||fire.per90==0{continue;}
                quality=fire.per90.saturating_mul(100)/cost;
                }
            }
        }
        if need.key.capability==C::Scout||need.key.capability==C::Raider {
            quality=quality.saturating_add(u64::try_from(row.ty.speed.max(0)).unwrap_or(0));
        }
        if opening&&target.is_none()&&row.ty.category==ObjectCategory::Infantry
            &&matches!(need.key.capability,C::LineCombat|C::Screen){
            let soft=(0..row.ty.weapon_record_count()).filter_map(|slot|rules.weapon(row.ty.weapon_at(slot)?))
                .map(|w|super::composition::weapon_output(rules,w,false,&["none","flak","plate"])).max().unwrap_or(0);
            if soft<=0{continue;}
            quality=u64::try_from(vera20k_skylyn_core::tempo::infantry_value(
                i32::try_from(row.price).unwrap_or(i32::MAX),obs.base_build_ticks(rules,row.ty),
                soft,row.ty.strength)).unwrap_or(0);
        }
        // A cheap/native-ready candidate is never lost because the
        // explanatory prerequisite query exhausted its separate work budget.
        if foundation{
            if let Some(p)=native_ready(rules,obs,row.key,quality){
                bootstrap_trace(obs,need,Some(row.key),"NativeQuote","Ready");
                result.push(p);continue;
            }
            // Bound expensive graph quotes, but never truncate the cheap
            // native eligibility scan before an affordable ready alternative.
            if graph_queries>=MAX_PRODUCTS{continue;}
            graph_queries+=1;
        }
        let quote=query.prerequisites_for(row.key);
        let Some(q)=quote.value else{
            bootstrap_trace(obs,need,Some(row.key),"GraphQuote",&format!("{:?}",quote.coverage));
            // Continue checking native-ready foundation alternatives after
            // exhaustion; other target-specific products keep the old bound.
            if !foundation&&quote.coverage==Coverage::BudgetExhausted{break;}
            continue;
        };
        let mut p=read_product(row.key,quality,&q);
        if foundation&&p.readiness==Readiness::Ready{
            // Direct native proof failed above (e.g. hand-owned factory).
            p.readiness=Readiness::Unavailable;
        }
        if foundation&&p.base_ticks.is_none(){
            p.base_ticks=u64::try_from(obs.base_build_ticks(rules,row.ty)).ok().filter(|&n|n>0);
        }
        bootstrap_trace(obs,need,Some(row.key),"GraphQuote",&format!(
            "{:?};eligibility={:?};ordinary={:?};providers_complete={};ticks={:?}",
            p.readiness,q.build.eligibility,q.ordinary.condition(),q.ordinary.providers_complete(),p.base_ticks));
        result.push(p);
    }
    if readiness&&foot>=3&&mobile.saturating_mul(2)<foot{
        let is_mobile=|p:&Product<Provider>|catalog.iter().find(|r|r.key==p.key).is_some_and(|r|{
            if !available(r.ty){return false;}
            let (soft,hard,_)=response_profile(rules,r.ty);
            mobile_response(rules,r.ty,soft,hard)
        });
        let mobile_available=result.iter().any(|p|p.price.saturating_mul(3)<=free.max(0) as u64&&is_mobile(p));
        if mobile_available{
            for p in &mut result{
                if !is_mobile(p)&&!field_evidence.contains_key(&p.key){p.suitability=(p.suitability/4).max(1);}
            }
        }
    }
    result.sort_by_key(|p|(if foundation{match p.readiness{
        Readiness::Ready=>0,Readiness::Prerequisites=>1,_=>2}}else{0},
        Reverse(p.suitability),p.price,p.key));
    if readiness{
        // Keep a viable alternative for each available native production
        // line instead of discarding infantry while the vehicle line is busy.
        let ranked:Vec<_>=result.iter().map(|p|catalog.iter().find(|r|r.key==p.key)
            .map_or((ProductionCategory::Infantry,false),|r|(line(r.ty),available(r.ty)
                &&response_affordable(p.price)))).collect();
        let mut picks=vera20k_skylyn_core::knowledge::continuity::line_diverse_indices(&ranked,4);
        // Keep an affordable low-cost quote on any available line as well
        // as the highest capability choice. Replace only a redundant line.
        if let Some(cheap)=(0..result.len()).filter(|&i|ranked[i].1)
            .min_by_key(|&i|(result[i].price,Reverse(result[i].suitability),result[i].key)){
            if !picks.contains(&cheap){
                if let Some(j)=(0..picks.len()).rev().find(|&j|
                    !ranked[picks[j]].1||picks.iter().filter(|&&i|ranked[i].0==ranked[picks[j]].0).count()>1){
                    picks[j]=cheap;
                }
            }
        }
        result=picks.into_iter().map(|i|result[i]).collect();
        for p in &result{
            if let Some(&(bonus,target,missing))=field_evidence.get(&p.key){
                log::info!("auto play: ap087_front_product {}",serde_json::json!({
                    "tick":obs.tick(),"house":obs.house().index(),"goal":format!("{:?}",need.goal),
                    "type_id":p.key.type_id.index(),"target":target,"missing_milli":missing,
                    "line":catalog.iter().find(|r|r.key==p.key).map(|r|format!("{:?}",line(r.ty))),
                    "bonus":bonus,"score":p.suitability
                }));
            }
        }
        log::info!("auto play: ap098_reserve_mix {}",serde_json::json!({
            "tick":obs.tick(),"house":obs.house().index(),"stock":mix.count,"soft":mix.soft,"hard":mix.hard,
            "foot":foot,"mobile":mobile,"infantry_pressure":pressure.0,"armor_pressure":pressure.1,
            "quotes":result.iter().filter_map(|p|mix_evidence.get(&p.key).map(|&(soft,hard,bonus)|
                serde_json::json!({"type":p.key.type_id.index(),"soft":soft,"hard":hard,"bonus":bonus,"score":p.suitability})))
                .collect::<Vec<_>>()
        }));
        log::info!("auto play: ap080_product_lines {}",serde_json::json!({
            "tick":obs.tick(),"house":obs.house().index(),"goal":format!("{:?}",need.goal),
            "foot":foot,"mobile":mobile,"free":free,"candidates":result.iter().map(|p|{
                let ty=catalog.iter().find(|r|r.key==p.key).map(|r|r.ty);
                serde_json::json!({"type":p.key.type_id.index(),"line":ty.map(|ty|format!("{:?}",line(ty))),
                    "line_available":ty.is_some_and(|t|available(t)),"price":p.price,"score":p.suitability})
            }).collect::<Vec<_>>()}));
    }
    // Keep a representative bounded sample of BOTH ready and conditional
    // foundation paths; an expensive ready alternative must never erase
    // the cheaper infrastructure route merely by being ready.
    if foundation{
        let mut ready=0;let mut blocked=0;
        result.retain(|p|if p.readiness==Readiness::Ready{
            ready+=1;ready<=MAX_PRODUCTS
        }else{blocked+=1;blocked<=MAX_PRODUCTS});
    }
    result
}

/// L1 changes authority only here; L3 reports a terminal observation.
fn review_ferry(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity],
    assets:&[Asset],allow:bool){
    use vera20k_skylyn_core::knowledge::transport::Stage;
    let now=obs.tick();
    brain.director.l1.ferry_retry.retain(|_,until|now<*until);
    if brain.director.l1.ferry_handoff(now).is_some_and(|(site,actor)|
        obs.owns_object(site)||!obs.owns_object(actor)||obs.owned_by_hand(actor)){
        brain.director.l1.ferry_handoff=None;
    }
    if let Some(p)=brain.director.l1.ferry{
        let feedback=brain.director.l1.ferry_feedback.take().filter(|(old,_)|*old==p);
        if feedback.is_some()||!allow||!super::ferry_work::live(rules,obs,p){
            let result=feedback.map_or(Stage::Abort,|(_,s)|s);
            brain.director.l1.ferry=None;
            brain.director.l1.ferry_retry.insert(p.target,now.saturating_add(600));
            if result==Stage::Landed&&allow{
                brain.director.l1.ferry_handoff=Some((p.target,p.passenger,now.saturating_add(360)));
            }
            log::info!("auto play: ap061_ferry {}",serde_json::json!({"tick":now,"house":obs.house().index(),
                "event":"retired","started":p.started,"target":p.target,"passenger":p.passenger,"carrier":p.carrier,"result":format!("{:?}",result)}));
            return;
        }
    }
    if !allow||brain.director.l1.ferry.is_some()||brain.director.l1.ferry_handoff(now).is_some(){return;}
    let next=super::ferry_work::quote(brain,rules,obs,assets,visible,|id|
        brain.director.l1.ferry_retry.contains_key(&id)
            ||brain.director.l1.council.demand(now,Goal::Capture(id)).is_some());
    if let Some(p)=next{
        brain.director.l1.ferry=Some(p);
        log::info!("auto play: ap061_ferry {}",serde_json::json!({"tick":now,"house":obs.house().index(),
            "event":"approved","started":p.started,"target":p.target,"passenger":p.passenger,"carrier":p.carrier,
            "pickup":p.pickup,"landing":p.landing,"stock_only":true}));
    }
}

fn assets(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],catalog:&[Catalog<'_>],recovery:bool,
    region_field:&super::regional_advantage::Field)->(Vec<super::asset_intel::Sighting>,Vec<Asset>,Vec<super::regional_knowledge::RegionalSite>){
    let engineer=catalog.iter().filter(|r|r.traits.engineer).min_by_key(|r|(r.price,r.key));
    let sources=super::regional_knowledge::origins(brain,rules,obs,engineer.map(|r|r.ty));
    let Some(base)=home(brain).or_else(||sources.first().map(|o|o.at))else{return (Vec::new(),Vec::new(),Vec::new());};
    let engineer_cost=engineer.map(|r|r.price).or_else(||sources.iter()
        .filter_map(|o|u64::try_from(obs.cost_of(rules,o.ty)).ok()).min());
    // Optional public services are alternatives for real surplus stock,
    // not reasons to buy extra engineers or capture foreign combat capital.
    let owned:Vec<_>=brain.census.units.iter().filter(|u|u.slot==Slot::Building
        &&obs.owns_object(u.entity_id)).filter_map(|u|obs.object_type(rules,u.type_id)).collect();
    let has_engineer=brain.census.units.iter().any(|u|u.traits.engineer&&u.controllable()
        &&obs.owns_object(u.entity_id)&&!obs.owned_by_hand(u.entity_id));
    let novel_service=|ty:&ObjectType|has_engineer&&(
        ty.hospital&&!owned.iter().any(|t|t.hospital)
        ||ty.unit_repair&&!owned.iter().any(|t|t.unit_repair)
        ||ty.radar&&!owned.iter().any(|t|t.radar)
        ||ty.spy_sat&&!owned.iter().any(|t|t.spy_sat)
        ||ty.secret_lab().enabled()&&!owned.iter().any(|t|t.secret_lab().enabled())
        ||ty.ore_purifier&&!owned.iter().any(|t|t.ore_purifier)
        ||ty.factory_plant&&!owned.iter().any(|t|t.factory_plant));
    // Use the very same visible non-repair site list as L3. A mere
    // Capturable rule tag is not a currently legal engineering objective.
    let mut sites:Vec<_>=obs.engineering_sites(rules).filter_map(|(e,repair)|(!repair).then_some(e)).filter_map(|e|{
        let contact=obs.current_contact(rules,e.entity_id)?;
        if contact.own{return None;}
        let ty=obs.object_type(rules,e.type_id)?;
        if !ty.capturable||(!obs.visible_passive_structure(e.entity_id)&&!obs.is_hostile(e.entity_id)){return None;}
        let kind=if recovery&&((ty.resource_destination&&brain.census.refineries==0)
            ||(ty.build_const_eligible()&&brain.census.yards==0)){AssetKind::Recovery}
            else if ty.produce_cash_amount>0||ty.produce_cash_startup>0{AssetKind::Income}
            else if super::asset_ops::immediate_public(rules,ty){AssetKind::ImmediateCapability}
            else if (ty.hospital||ty.unit_repair)&&super::asset_ops::worthwhile_public(rules,obs,ty){
                // Need actual damaged relevant units; do not monetize a
                // hospital merely because the map has one.
                if brain.census.units.iter().any(|u|u.slot==Slot::Building&&obs.owns_object(u.entity_id)
                    &&obs.object_type(rules,u.type_id).is_some_and(|service|
                        (ty.hospital&&service.hospital)||(ty.unit_repair&&service.unit_repair)))
                    ||!brain.census.units.iter().any(|u|u.controllable()&&u.health_permille<750
                    &&((ty.hospital&&u.slot==Slot::Infantry)||(ty.unit_repair&&u.slot==Slot::Vehicle))){return None;}
                AssetKind::NeededService
            }else if obs.visible_passive_structure(e.entity_id)&&novel_service(ty){AssetKind::ReserveService}
            else{return None;};
        Some((e,kind,ty))
    }).take(256).collect();
    sites.sort_by_key(|(e,kind,ty)|(
        Reverse(matches!(kind,AssetKind::Recovery)),Reverse(ty.produce_cash_startup.max(0)),
        Reverse(ty.produce_cash_amount.max(0)),cell_distance(base,e.cell),e.entity_id));
    let mut query=Query::new(obs,rules,QueryBudget::new(192));
    let mut result=Vec::new();
    let mut detour_queries=4usize;
    let mut control_quotes=4usize;
    for (e,kind,_) in sites.into_iter().take(MAX_VISIBLE_ASSETS){
        let distance=cell_distance(base,e.cell).max(0) as u32;
        let perimeter=super::orders::building_perimeter(rules,obs,e.entity_id);
        let entry=sources.iter().copied().any(|o|super::regional_knowledge::live_entry(obs,o,&perimeter));
        // Site pressure is a fact, not a universal veto on the strategic goal.
        // If contested, L1 asks for control/escort before new engineers.
        let risk_complete=visible.len()<=MAX_RISK_CONTACTS;
        let safe=risk_complete&&super::site_risk::capture_site_safe(&brain.census,rules,obs,e.entity_id,visible);
        let pressure=visible.iter().take(MAX_RISK_CONTACTS).any(|v|cell_distance(v.cell,e.cell)<=16
            &&obs.object_type(rules,v.type_id).is_some_and(|t|super::orders::is_combat_unit(rules,t)));
        let direct_risk=risk_complete&&sources.iter().copied().any(|o|
            super::regional_knowledge::live_entry(obs,o,&perimeter)
                &&super::site_risk::engineer_route_risk(rules,obs,o.ty,visible,o.at,e.cell)<=2);
        let mut detour=false;
        if safe&&!direct_risk&&detour_queries>0{
            for u in brain.census.units.iter().filter(|u|u.traits.engineer&&u.controllable()).take(2){
                if detour_queries==0{break;}
                detour_queries-=1;
                if super::action_tools::capture_detour(&brain.safety,rules,obs,u,&perimeter,visible,None).is_some(){detour=true;break;}
            }
        }
        let route_risk=direct_risk||detour;
        // AP034 authority comes from present L0 route and danger evidence,
        // not the old independent coalition phase. L1 owns blocked cooldown.
        let mut own_net=None;let mut denial=None;
        if let (Some(cost),Some(q))=(engineer_cost,query.capture_income(e.entity_id).value){
            let rival=visible.iter().take(MAX_RISK_CONTACTS).any(|v|cell_distance(v.cell,e.cell)<=12
                &&obs.object_type(rules,v.type_id).is_some_and(|t|t.engineer));
            // A near rival engineer permits a counterfactual range, never
            // a guaranteed extra 1000 credits in the spendable wallet.
            if rival&&q.passive {
                denial=MoneyRange::new(0,q.base_terms.startup.unwrap_or(0).max(0));
            }
            if let Ok(cost)=i64::try_from(cost){
                // Explicit planning scenario, not a native travel ETA:
                // distance-scaled range plus conservative procurement/entry
                // margin, using native simulation ticks.
                let d=u64::from(distance);
                let arrival=TickRange::new(d.saturating_mul(8),d.saturating_mul(20).saturating_add(180)).unwrap();
                let mut terms=q.base_terms;
                if terms.periodic==Periodic::Unknown{terms.periodic=q.if_operating;}
                own_net=project_capture(terms,CaptureScenario{horizon:1800,arrival,
                    hold:TickRange::exact(1800),costs:MoneyRange::exact(cost),denied:denial}).own_net;
            }
        }
        let contestable=!(safe&&route_risk)&&risk_complete&&(pressure
            ||super::economic_control::contest_defender(brain,rules,obs,e.entity_id,visible).is_some());
        let control_stock=if contestable&&risk_complete&&control_quotes>0{
            control_quotes-=1;
            super::economic_control::contest_stock(brain,rules,obs,e.entity_id,visible,region_field)
        }else{0};
        result.push(super::asset_intel::Sighting{asset:Asset{target:e.entity_id,kind,own_net,denial,distance,
            entry_candidate:entry,risk_known_acceptable:safe&&route_risk,
            contestable,control_stock,remembered:false,authored:false},cell:e.cell,posts:perimeter,seen_at:obs.tick()});
    }
    let mut priors=Vec::new();
    let mut regional=Vec::new();
    if let Some(map)=obs.initial_map_intel(){
        let mut candidates:Vec<_>=map.buildings.iter().filter_map(|row|{
            let e=brain.asset_intel.prior(obs,row.site.entity_id)?;
            let ty=obs.object_type(rules,e.type_id)?;
            let repairable=if rules.ares(){ty.building_type_ext().engineer_repairable(ty.repairable)}else{ty.repairable};
            if !ty.capturable||ty.can_be_occupied||ty.bridge_repair_hut||ty.is_1x1_with_undeploy()||!repairable{return None;}
            let kind=if ty.produce_cash_amount>0||ty.produce_cash_startup>0{AssetKind::Income}
                else if super::asset_ops::immediate_public(rules,ty){AssetKind::ImmediateCapability}
                else if novel_service(ty){AssetKind::ReserveService}
                else{return None;};
            Some((e,ty,kind))
        }).collect();
        candidates.sort_by_key(|(e,t,_)|(Reverse(t.produce_cash_startup.max(0)),
            Reverse(t.produce_cash_amount.max(0)),cell_distance(base,e.cell),e.entity_id));
        let mut quote=Query::new(obs,rules,QueryBudget::new(128));
        for (e,_,kind) in candidates.into_iter().take(MAX_VISIBLE_ASSETS){
            let method=super::regional_knowledge::approach_method(rules,obs,&sources,e);
            let mut entry=false;let mut safe=false;
            for o in sources.iter().copied(){
                let (connected,acceptable)=super::regional_knowledge::authored_entry(rules,obs,o,e,visible);
                entry|=connected;safe|=acceptable;
                if safe{break;}
            }
            let Some(q)=quote.authored_capture_income(e.entity_id).value else{continue;};
            let distance=cell_distance(base,e.cell).max(0) as u32;
            let d=u64::from(distance);
            let cost=engineer_cost.and_then(|c|i64::try_from(c).ok());
            let mut terms=q.base_terms;
            if terms.periodic==Periodic::Unknown{terms.periodic=q.if_operating;}
            let net=cost.and_then(|cost|project_capture(terms,CaptureScenario{horizon:1800,
                arrival:TickRange::new(d*8,d*20+180).unwrap(),hold:TickRange::exact(1800),
                costs:MoneyRange::exact(cost),denied:None}).own_net);
            regional.push(super::regional_knowledge::RegionalSite{target:e.entity_id,cell:e.cell,method,
                value:if kind==AssetKind::Income{net.map_or(0,|m|m.low())}else if kind==AssetKind::ReserveService{0}else{1}});
            priors.push(Asset{target:e.entity_id,kind,own_net:net,denial:None,distance,
                entry_candidate:entry,risk_known_acceptable:safe,contestable:false,control_stock:0,
                remembered:false,authored:true});
        }
    }
    (result,priors,regional)
}

/// AP030 route tool provides a bounded conditional technology proposal for
/// a chosen siege product. Only an immediately producible support step is
/// selected; a native No on the final product is never treated as admission.
/// Unknown nested, override or negative conditions leave the product blocked.
struct Chain { first:Proposal<Provider>, parent:Goal, root:Product<Provider>, cost:u64, ticks:u64 }
fn support(rules:&RuleSet,obs:&Observation<'_>,p:&Proposal<Provider>,funds:u64)->Option<Chain>{
    let foundation=matches!(p.need.goal,Goal::Foundation(_));
    if !matches!(p.need.goal,Goal::Breach(_)|Goal::Foundation(_)|Goal::Capture(_)|Goal::SurveyAsset(_)|Goal::Survey|Goal::Defense|Goal::AirDefense|Goal::Expansion)
        ||p.need.max_new==0||p.stock_hint>=p.need.threshold
        ||!foundation&&p.products.iter().any(|x|x.readiness==Readiness::Ready){return None;}
    let max_roots=if foundation{MAX_PRODUCTS}else{2};
    let mut best:Option<Chain>=None;
    for root in p.products.iter().filter(|x|x.readiness==Readiness::Prerequisites).take(max_roots){
        // Independent budgets per root prevent a failed, unrelated type
        // from starving a valid foundation. Cache repeated provider facts
        // inside this observation only.
        let mut q=Query::new(obs,rules,QueryBudget::new(if foundation{512}else{128}));
        let Some(report)=q.prerequisites_for(root.key).value else{
            bootstrap_trace(obs,p.need,Some(root.key),"Chain","GraphUnavailable");continue;
        };
        if report.negatives.iter().any(|c|c.observed!=Condition::Missing)
            ||!foundation&&!report.ordinary.providers_complete(){
            bootstrap_trace(obs,p.need,Some(root.key),"Chain","UnresolvedOrNegativePrerequisite");continue;
        }
        let alternatives=report.ordinary.witnessed_missing_branches();
        if foundation&&obs.tick()%600<REVIEW_TICKS{
            log::info!("auto play: ap069_foundation_route {}",serde_json::json!({
                "tick":obs.tick(),"house":obs.house().index(),"goal":format!("{:?}",p.need.goal),
                "root":root.key.type_id.index(),"branches":alternatives.iter().map(|b|b.iter().map(|c|c.iter().map(|k|{
                    let ty=super::supply::exact_type(rules,obs,*k);
                    serde_json::json!({"type":k.type_id.index(),"name":ty.map(|t|t.id.as_str()),
                        "native":ty.map(|t|format!("{:?}",obs.can_build(rules,t,true))),
                        "producer":ty.and_then(|t|obs.current_producer(rules,t))})
                }).collect::<Vec<_>>()).collect::<Vec<_>>()).collect::<Vec<_>>()
            }));
        }
        if alternatives.is_empty(){
            bootstrap_trace(obs,p.need,Some(root.key),"Chain","NoWitnessedMissingBranch");continue;
        }
        let Some(serial_ticks)=root.base_ticks else{
            bootstrap_trace(obs,p.need,Some(root.key),"Chain","UnknownRootTime");continue;
        };
        let mut paths:Vec<(u64,u64,Provider,Product<Provider>)>=Vec::new();
        // Direct, wholly explained one-step alternatives are real
        // conditional paths, even if broader graph enumeration is limited.
        if foundation{
            let steps:BTreeSet<Provider>=alternatives.iter().flat_map(|branch|
                vera20k_skylyn_core::knowledge::bootstrap::common_provider(branch)).collect();
            for step in steps.into_iter().filter(|&step|step!=root.key){
                let Some(product)=native_ready(rules,obs,step,1)else{continue;};
                let (Some(cost),Some(ticks))=(root.price.checked_add(product.price),
                    product.base_ticks.and_then(|t|serial_ticks.checked_add(t)))else{continue;};
                if cost<=funds&&p.need.window.is_none_or(|w|ticks<w){paths.push((cost,ticks,step,product));}
            }
        }
        let recipe=Recipe{alternatives,price:root.price,serial_ticks};
        let mut budget=QueryBudget::new(if foundation{512}else{128});
        let mut cache:BTreeMap<Provider,Acquisition<Provider>>=BTreeMap::new();
        let search=routes(&[root.key],&mut budget,if foundation{8}else{4},|key|{
            if key==root.key{return Acquisition::Modeled(recipe.clone());}
            if let Some(held)=cache.get(&key){return held.clone();}
            let acquisition=(||{
                // Foreign or overridden alternatives can be unknown in the
                // current tech state. They do not invalidate another path.
                let ty=super::supply::exact_type(rules,obs,key)?;
                if let Some(product)=native_ready(rules,obs,key,1){
                    return Some(Acquisition::Modeled(Recipe{alternatives:vec![vec![]],
                        price:product.price,serial_ticks:product.base_ticks?}));
                }
                if !build::house_owns(rules,obs,ty){return None;}
                let candidate=q.prerequisites_for(key).value?;
                if candidate.negatives.iter().any(|c|c.observed!=Condition::Missing)
                    ||!foundation&&!candidate.ordinary.providers_complete(){return None;}
                let price=u64::try_from(candidate.build.price).ok()?;
                let serial_ticks=candidate.base_build_ticks?;
                let alternatives=candidate.ordinary.witnessed_missing_branches();
                if alternatives.is_empty(){return None;}
                Some(Acquisition::Modeled(Recipe{alternatives,price,serial_ticks}))
            })().unwrap_or(Acquisition::Unknown);
            cache.insert(key,acquisition.clone());acquisition
        });
        // Whole-search coverage measures exploration, not the validity of
        // a completed witness. Re-quote every proposed first step against
        // the unchanged native observation, with its actual producer.
        for path in search.affordable_witnesses(root.key,funds,p.need.window)
            .filter(|_|foundation||search.coverage==Coverage::Complete){
            let step=path.steps[0];
            let Some(product)=native_ready(rules,obs,step,1)else{continue;};
            paths.push((path.quoted_cost,path.serial_ticks,step,product));
        }
        bootstrap_trace(obs,p.need,Some(root.key),"Chain",&format!(
            "{:?};witnesses={};unknown={};cycles={}",search.coverage,paths.len(),search.unknown,search.cycles));
        let Some((cost,ticks,step,product))=paths.into_iter().min_by_key(|(cost,ticks,step,_)|(*cost,*ticks,*step))else{
            bootstrap_trace(obs,p.need,Some(root.key),"Chain","NoCompleteAffordableRoute");continue;
        };
        let Some(need)=decision::technology_step(p.need,super::supply::provider_step(step))
            .or_else(||decision::infrastructure_step(p.need,super::supply::provider_step(step)))else{continue;};
        let chain=Chain{first:Proposal{need,stock_hint:0,products:vec![product]},parent:p.need.goal,root:*root,cost,ticks};
        bootstrap_trace(obs,p.need,Some(step),"Chain","WitnessedFirstStep");
        if !foundation{return Some(chain);}
        if best.as_ref().is_none_or(|old|(chain.cost,chain.ticks,chain.root.key)<(old.cost,old.ticks,old.root.key)){
            best=Some(chain);
        }
    }
    best
}

/// AP099: exact local defense offer on the existing L1 portfolio, never
/// a second spending controller. One fresh offer per review.
fn branch_proposal(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,facts:&Facts,
    visible:&[EnemyEntity],catalog:&[Catalog<'_>],funds:u64)->Option<Proposal<Provider>>{
    if !facts.scope.production||!facts.economy_stable||facts.recovery||facts.power_short
        ||obs.power_blackout_active()||funds<1800
        ||!super::procurement::line_available(&brain.procurement,obs,ProductionCategory::Defense){return None;}
    // AP118: uncovered quiet property is not a demand for a new gun.
    for (asset,anchor,air,threat) in super::branch_defense::sites(brain,rules,obs,visible){
        let Some(goal)=super::branch_defense::goal(asset,air)else{continue;};
        if facts.emergency&&!threat{continue;}
        let mut candidates:Vec<_>=catalog.iter().filter(|r|r.ty.category==ObjectCategory::Building
            &&crate::sim::production::category_for_object(r.ty)==ProductionCategory::Defense
            &&super::branch_defense::range(rules,r.ty,air)>0&&r.price>0
            &&r.price.saturating_add(1200)<=funds
            &&build::available_structure(brain,rules,obs,r.ty,r.key.type_id)).collect();
        candidates.sort_by_key(|r|(r.price,Reverse(super::branch_defense::range(rules,r.ty,air)),r.key));
        let mut products=Vec::new();
        for r in candidates.into_iter().take(3){
            if build::branch_plot(brain,rules,obs,r.ty,r.key.type_id,anchor,air,visible).is_none(){continue;}
            if let Some(p)=native_ready(rules,obs,r.key,if threat{1800}else{1050}){products.push(p);}
        }
        if products.is_empty(){continue;}
        let capability=if air{C::AntiAir}else{C::Screen};
        let need=Need{goal,key:decision::NeedKey{capability,area:Area::Target(asset)},purpose:vera20k_skylyn_core::demand::Purpose::Defense,
            threshold:1,max_new:1,priority:if threat{110}else{88},window:None,requires_forces:false};
        log::info!("auto play: ap099_branch_offer {}",serde_json::json!({
            "tick":obs.tick(),"house":obs.house().index(),"asset":asset,"anchor":anchor,"air":air,
            "threat":threat,"free":funds,"quotes":products.iter().map(|p|p.key.type_id.index()).collect::<Vec<_>>()
        }));
        return Some(Proposal{need,stock_hint:0,products});
    }
    None
}

/// AP082: consume only the exact factory increments witnessed by the
/// live read-only workload meter. Never turn a nominal capacity number
/// into speculative buildings or accept a stale alternate plant quote.
fn capacity_proposals(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,facts:&Facts,
    visible:&[EnemyEntity])->Vec<Proposal<Provider>>{
    use vera20k_skylyn_core::{demand::Purpose,knowledge::economic_advantage::capacity_threshold};
    if !facts.scope.production||!facts.economy_stable||facts.emergency||facts.recovery
        ||facts.field_only||facts.power_short||obs.power_blackout_active()||rules.general.per_factory_queues{
        return Vec::new();
    }
    let survey=brain.census.investment;
    [(C::InfantryFactory,survey.barracks_quote,survey.barracks_observed),
        (C::VehicleFactory,survey.weapons_quote,survey.weapons_observed)]
        .into_iter().filter_map(|(capability,id,observed)|{
            let id=id?;
            let ty=obs.object_type(rules,id)?;
            if !fits(rules,ty,Traits::of(rules,ty),capability)
                ||!build::available_structure(brain,rules,obs,ty,id)
                ||obs.power_balance().saturating_add(ty.power)<0{return None;}
            let key=Provider{category:ty.category,type_id:id};
            let product=native_ready(rules,obs,key,1)?;
            let mut need=Need{goal:Goal::Foundation(capability),key:decision::NeedKey{capability,area:Area::Home},
                purpose:Purpose::Economy,threshold:1,max_new:1,priority:83,window:None,requires_forces:false};
            let have=stock_hint(brain,rules,obs,need,visible);
            need.threshold=capacity_threshold(have,have==observed,true)?;
            log::info!("auto play: ap082_capacity_offer {}",serde_json::json!({
                "tick":obs.tick(),"house":obs.house().index(),"goal":format!("{:?}",need.goal),
                "product":id.index(),"have":have,"threshold":need.threshold,"price":product.price
            }));
            Some(Proposal{need,stock_hint:have,products:vec![product]})
        }).collect()
}

/// Optional technology has an exact purchase root, independently of the
/// current infantry/vehicle line. Only a complete, single missing building
/// witness is allowed; multi-step uncertain routes remain unselected.
/// AP118: price the missing refinery/worker and travel before authorizing
/// a maker. The native site probe uses only witnessed ore and reachable land.
fn expansion_investment(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,catalog:&[Catalog<'_>],
    free:i32,ordinary:Option<u64>)->Option<(Provider,(u64,u64,u64,u64))>{
    let free=u64::try_from(free).ok()?;
    let ordinary=ordinary.or_else(||{
        let mut prices:Vec<_>=catalog.iter().filter(|r|r.price>0&&ordinary_profile(r.ty)
            &&fits(rules,r.ty,r.traits,C::LineCombat)&&obs.can_build(rules,r.ty,true)==CanBuild::Yes)
            .map(|r|r.price).collect();
        prices.sort_unstable();prices.get(prices.len()/2).copied()
    })?;
    let (maker,id)=super::expand::yard_maker(rules,obs)?;
    let key=Provider{category:maker.category,type_id:id};
    let row=catalog.iter().find(|r|r.key==key)?;
    if obs.in_production(rules,id)||free<row.price.saturating_add(ordinary.saturating_mul(3)){return None;}
    let yard=maker.deploys_into.as_deref().and_then(|name|rules.object(name))?;
    let factory=obs.current_producer(rules,maker).or_else(||obs.conditional_producer(rules,maker))?;
    if obs.owned_by_hand(factory){return None;}
    let origin=obs.observed_object_cell(factory)?;
    let from=super::census::rally_near(obs,origin,&brain.census.home_cells)?;
    let site=super::expand::expansion_site(brain,rules,obs,yard,None)?;
    if !obs.can_reach(maker.movement_zone,from,site){return None;}
    let travel=super::action_tools::travel_time(maker,from,site)?.latest();
    let (follow_cost,follow_ticks)=catalog.iter().filter(|r|r.traits.refinery&&r.ty.category==ObjectCategory::Building
        &&obs.power_balance().saturating_add(r.ty.power)>=0)
        .filter_map(|r|{
            let product=native_ready(rules,obs,r.key,1)?;
            let (worker_cost,worker_ticks)=portfolio_adapter::worker_follows(rules,obs,catalog,r)?;
            Some((product.price.checked_add(worker_cost)?,product.base_ticks?.checked_add(worker_ticks)?))
        }).min_by_key(|(cost,ticks)|cost.saturating_add(*ticks/4))?;
    // Native route estimate + conservative deployment/first collection
    // allowance; the observed receipt, not this estimate, is future income.
    let follow_ticks=follow_ticks.checked_add(travel)?.checked_add(180)?;
    let mut query=Query::new(obs,rules,QueryBudget::new(24));
    let q=query.prerequisites_for(key).value?;
    let root=read_product(key,1,&q);
    if !matches!(root.readiness,Readiness::Ready|Readiness::Prerequisites){return None;}
    if root.readiness==Readiness::Prerequisites&&(!q.ordinary.providers_complete()
        ||q.negatives.iter().any(|c|c.observed!=Condition::Missing)){return None;}
    let maker_ticks=root.base_ticks?;
    if !vera20k_skylyn_core::knowledge::economic_advantage::expansion_time_affordable(
        free,row.price.checked_add(follow_cost)?,maker_ticks.checked_add(follow_ticks)?,ordinary){return None;}
    log::info!("auto play: ap118_expansion_time {}",serde_json::json!({
        "tick":obs.tick(),"house":obs.house().index(),"maker":id.index(),"site":site,
        "travel":travel,"follow_cost":follow_cost,"follow_ticks":follow_ticks,"maker_ticks":maker_ticks,
        "cash":free,"ordinary_reserve":ordinary.saturating_mul(3),"conditional":true
    }));
    Some((key,(follow_cost,follow_ticks,ordinary,free)))
}

fn development(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,facts:&Facts,signals:Signals,
    catalog:&[Catalog<'_>],funds:u64,total:u32)->Option<Chain>{
    use vera20k_skylyn_core::{demand::Purpose,knowledge::economic_advantage::{timed_development,DevelopmentTime}};
    if !facts.scope.production||!facts.economy_stable||facts.emergency||facts.recovery
        ||facts.field_only||facts.power_short||obs.power_blackout_active()||rules.general.per_factory_queues
        ||facts.home_raiders>0||total<3||!facts.vehicle_factory
        ||!initiative_adapter::cash_backed_income(brain,rules,obs,signals){return None;}
    let quality=|r:&Catalog<'_>|{
        let (soft,hard,structure)=response_profile(rules,r.ty);
        vera20k_skylyn_core::knowledge::continuity::response_value(soft,hard,structure,
            r.ty.strength.max(0) as u64,r.reach.max(0) as u64,r.ty.speed.max(0) as u64,0,0)
    };
    let usable=|r:&&Catalog<'_>|r.ty.category==ObjectCategory::Vehicle&&r.price>0
        &&fits(rules,r.ty,r.traits,C::LineCombat)
        &&!r.ty.spawns.as_deref().is_some_and(|name|rules.missile_spawn.family_of(name).is_some());
    let (mut reference,mut candidates)=(None,Vec::new());
    for r in catalog.iter().filter(usable){
        let score=quality(r);
        if let Some(product)=native_ready(rules,obs,r.key,score){
            if let Some(ticks)=product.base_ticks.filter(|&t|t>0){
                let row=(score,Reverse(r.price),Reverse(ticks),Reverse(r.key));
                if reference.is_none_or(|old|row>old){reference=Some(row);}
            }
        }else{candidates.push((r,score));}
    }
    let (base,Reverse(ordinary),Reverse(ordinary_ticks),_)=reference?;
    if funds<ordinary.saturating_mul(5){return None;}
    candidates.retain(|(_,score)|*score>base);
    candidates.sort_by_key(|(r,score)|(Reverse(*score),r.price,r.key));
    let mut best:Option<(DevelopmentTime,Provider,Chain)>=None;
    for (r,score) in candidates.into_iter().take(4){
        let mut query=Query::new(obs,rules,QueryBudget::new(128));
        let Some(q)=query.prerequisites_for(r.key).value else{continue;};
        if q.negatives.iter().any(|c|c.observed!=Condition::Missing)
            ||!q.ordinary.providers_complete(){continue;}
        let root=read_product(r.key,score,&q);
        if root.readiness!=Readiness::Prerequisites||root.price!=r.price{continue;}
        let Some(root_ticks)=root.base_ticks.filter(|&n|n>0)else{continue;};
        let alternatives=q.ordinary.witnessed_missing_branches();
        if alternatives.is_empty(){continue;}
        let mut paths=Vec::new();
        // A directly witnessed complete branch remains valid even if some
        // unrelated alternative is unknown. Never relax native readiness.
        let steps:BTreeSet<_>=alternatives.iter()
            .flat_map(|branch|vera20k_skylyn_core::knowledge::bootstrap::common_provider(branch)).collect();
        for step in steps{
            if let Some(p)=native_ready(rules,obs,step,1){
                if let (Some(cost),Some(ticks))=(p.price.checked_add(root.price),
                    p.base_ticks.and_then(|t|t.checked_add(root_ticks))){
                    paths.push((cost,ticks,vec![step,root.key],p));
                }
            }
        }
        // Bounded exact multistep graph. Future buildings are conditional;
        // only the first currently legal, placeable structure is published.
        let recipe=Recipe{alternatives,price:root.price,serial_ticks:root_ticks};
        let mut budget=QueryBudget::new(128);
        let mut cache:BTreeMap<Provider,Acquisition<Provider>>=BTreeMap::new();
        let search=routes(&[root.key],&mut budget,4,|key|{
            if key==root.key{return Acquisition::Modeled(recipe.clone());}
            if let Some(old)=cache.get(&key){return old.clone();}
            let candidate=(||{
                let ty=super::supply::exact_type(rules,obs,key)?;
                if ty.category!=ObjectCategory::Building||!build::house_owns(rules,obs,ty)
                    ||obs.own_entities().any(|e|e.health>0&&e.type_id==key.type_id){return None;}
                if let Some(p)=native_ready(rules,obs,key,1){
                    return Some(Acquisition::Modeled(Recipe{alternatives:vec![vec![]],
                        price:p.price,serial_ticks:p.base_ticks?}));
                }
                let q=query.prerequisites_for(key).value?;
                if q.negatives.iter().any(|c|c.observed!=Condition::Missing)
                    ||!q.ordinary.providers_complete(){return None;}
                let alternatives=q.ordinary.witnessed_missing_branches();
                if alternatives.is_empty(){return None;}
                Some(Acquisition::Modeled(Recipe{alternatives,price:u64::try_from(q.build.price).ok()?,
                    serial_ticks:q.base_build_ticks?}))
            })().unwrap_or(Acquisition::Unknown);
            cache.insert(key,candidate.clone());candidate
        });
        for path in search.affordable_witnesses(root.key,funds,None).filter(|_|search.coverage==Coverage::Complete){
            let Some(&step)=path.steps.first()else{continue;};
            if step==root.key{continue;}
            if let Some(p)=native_ready(rules,obs,step,1){
                paths.push((path.quoted_cost,path.serial_ticks,path.steps.clone(),p));
            }
        }
        for (mut cost,mut ticks,steps,mut product) in paths{
            let step=product.key;
            let Some(ty)=super::supply::exact_type(rules,obs,step)else{continue;};
            if ty.category!=ObjectCategory::Building
                ||obs.own_entities().any(|e|e.health>0&&e.type_id==step.type_id)
                ||!build::available_structure(brain,rules,obs,ty,step.type_id){continue;}
            let mut power=obs.power_balance();
            let mut lowest=power;
            let safe=steps.iter().filter(|&&k|k!=root.key).all(|&k|{
                let Some(t)=super::supply::exact_type(rules,obs,k)else{return false;};
                if t.category!=ObjectCategory::Building{return false;}
                power=power.saturating_add(t.power);lowest=lowest.min(power);true
            });
            if !safe{continue;}
            if lowest<0{
                // Power is a real prerequisite resource even when it is not
                // in Prerequisite=. A legal generator becomes the first
                // exact action, never a speculative powered lab purchase.
                let Some(generator)=catalog.iter().filter(|r|
                    r.ty.category==ObjectCategory::Building&&r.ty.power>=lowest.saturating_neg()
                    &&!steps.contains(&r.key)&&build::available_structure(brain,rules,obs,r.ty,r.key.type_id))
                    .filter_map(|r|native_ready(rules,obs,r.key,1))
                    .filter(|p|p.base_ticks.is_some_and(|t|t>0))
                    .min_by_key(|p|(p.price.saturating_add(p.base_ticks.unwrap_or(0)/4),p.key))else{continue;};
                let (Some(c),Some(t))=(cost.checked_add(generator.price),generator.base_ticks.and_then(|t|ticks.checked_add(t)))else{continue;};
                cost=c;ticks=t;product=generator;
            }
            let step=product.key;
            let (Some(step_cost),Some(step_ticks))=(cost.checked_sub(root.price),ticks.checked_sub(root_ticks))else{continue;};
            let Some(quote)=timed_development(funds,step_cost,root.price,ordinary,base,score,
                step_ticks,root_ticks,ordinary_ticks)else{continue;};
            let step_id=super::supply::provider_step(step);
            let goal=Goal::Infrastructure{capability:C::LineCombat,step:step_id};
            let need=Need{goal,key:decision::NeedKey{capability:C::Technology,
                area:Area::Infrastructure{capability:C::LineCombat,step:step_id}},
                purpose:Purpose::Economy,threshold:1,max_new:1,priority:84,window:None,requires_forces:false};
            let chain=Chain{first:Proposal{need,stock_hint:0,products:vec![product]},
                parent:goal,root:Product{suitability:quote.value,..root},cost,ticks};
            if best.as_ref().is_none_or(|(old,k,_)|(quote.density,quote.value,Reverse(step))>
                (old.density,old.value,Reverse(*k))){best=Some((quote,step,chain));}
        }
    }
    let (quote,step,chain)=best?;
    log::info!("auto play: ap082_development_offer {}",serde_json::json!({
        "tick":obs.tick(),"house":obs.house().index(),"step":step.type_id.index(),
        "root":chain.root.key.type_id.index(),"current_quality":base,"gain":quote.value,
        "chain_cost":chain.cost,"ticks":chain.ticks,"free":funds,"conditional":true
    }));
    log::info!("auto play: ap118_time_investment {}",serde_json::json!({
        "tick":obs.tick(),"house":obs.house().index(),"step":step.type_id.index(),
        "root":chain.root.key.type_id.index(),"current_quality":base,"value":quote.value,
        "chain_cost":chain.cost,"ticks":chain.ticks,"first_effect":quote.first_effect,
        "horizon":quote.horizon,"conditional_cycles":quote.cycles,"free":funds,"conditional":true
    }));
    Some(chain)
}

// Maintenance has its own exact L1 permission: one potentially costly
// native wrench per review epoch, never a phantom purchased actor. Actual
// remaining repair debt is included by native plan::budget next think.
fn maintenance_grant(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    scope:Scope,emergency:bool,stable:bool,free:i32)->Option<MaintenanceGrant>{
    if !scope.production||(!emergency&&!stable)||free<=0{return None;}
    let now=obs.tick();
    let ceiling=if emergency{free.min(900)}else{free.min(350)};
    let mut candidates=Vec::new();
    for e in obs.own_entities(){
        let id=e.entity_id;
        if obs.owned_by_hand(id)||brain.repairing.get(&id).is_some_and(|&until|now<until){continue;}
        let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
        if ty.category!=ObjectCategory::Building||!ty.repairable||ty.can_be_occupied{continue;}
        let core=ty.build_const_eligible()||ty.factory_type().is_some()||ty.resource_destination||ty.power>0;
        if !core||ty.strength<=0{continue;}
        let hp=i64::from(e.health.max(0))*1000/i64::from(ty.strength);
        let targeted=brain.board.core_targeted(id);
        let threshold=if emergency&&targeted{950}else{850};
        if hp>=threshold{continue;}
        if emergency&&!targeted{continue;}
        let Some((false,cost))=obs.own_repair_quote(rules,id)else{continue;};
        if cost<0||cost>ceiling{continue;}
        candidates.push((!targeted,!ty.build_const_eligible(),hp,id,cost));
    }
    let (_,_,_,actor,max_cost)=candidates.into_iter().min()?;
    let grant=MaintenanceGrant{epoch:now,actor,max_cost,until:now.saturating_add(REVIEW_TICKS),urgent:emergency&&brain.board.core_targeted(actor)};
    log::info!("auto play: ap032_l1_maintenance tick={now} actor={actor} max_cost={max_cost}");
    Some(grant)
}

pub(super) fn observe(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    signals:Signals,visible:&[EnemyEntity],free:i32){
    let now=obs.tick();
    let scope=scope(obs);
    let objective=brain.director.objective();
    let anchor=home(brain);
    let (forecast,forecast_changed)=brain.director.l1.opponent_forecast.sample(rules,obs,visible,anchor,scope.forces||scope.production);
    // Capture-capable intruders threaten asset ownership even without a
    // conventional weapon. Rank them as home security demands, not only
    // discretionary interception opportunities.
    let harmful={
        visible.iter().filter(|e|obs.is_hostile(e.entity_id)&&(near_home(brain,e.cell)||super::convergence::near_income(&brain.census,e.cell)
                ||super::tasking::capture_risk(brain,rules,obs,**e).is_some())
            &&obs.object_type(rules,e.type_id).is_some_and(|ty|{
                let armed=super::advance::weapon_range_cells(rules,ty,obs.is_deployed(e.entity_id))>0
                    ||super::tactics::mind_control_reach(rules,ty).is_some()||ty.c4||ty.agent||ty.explodes||ty.engineer;
                armed&&(ty.category!=ObjectCategory::Building||obs.visible_enemy_building_operational(rules,e.entity_id))
            })).count()
    };
    let emergency=signals.core_at_risk;
    let recovery=!signals.field_without_builder&&(brain.director.recovering_income()||objective==Objective::RecoverYard
        ||brain.director.rebuilding_force());
    if brain.director.l1.council.scope()!=scope {brain.director.l1.quota_downshift.clear();brain.director.l1.capacity_muster=None;brain.director.l1.plans.clear();brain.director.l1.expansion_worker_bay=None;brain.director.l1.capture_preferred.clear();brain.director.l1.tail_hold=0;brain.director.l1.income_threats.clear();brain.director.l1.pressure_contacts.clear();brain.director.l1.home_contact_signal.clear();brain.director.l1.capture_risk_signal.clear();brain.director.l1.field_stock_signal.clear();brain.director.l1.owned_income_sites=None;
        brain.director.l1.front=None;brain.director.l1.exhausted_front=None;
        brain.director.l1.support.clear();brain.director.l1.income_guards.clear();brain.director.l1.pressure_plans.clear();brain.director.l1.support_purchase_window=None;}
    let lines=[ProductionCategory::Building,ProductionCategory::Defense,ProductionCategory::Infantry,
        ProductionCategory::Vehicle,ProductionCategory::Aircraft,ProductionCategory::Ship]
        .map(|line|super::procurement::line_available(&brain.procurement,obs,line));
    let line_released=now%15==0&&brain.director.l1.available_lines.is_some_and(|old|
        old.iter().zip(lines).any(|(&was,available)|!was&&available));
    if now%15==0{brain.director.l1.available_lines=Some(lines);}
    // Wake on an actually delivered, usable field actor, not merely a
    // factory completion or an authorization. This removes a full review
    // period of avoidable idle time after the native handoff.
    let field_stock_gained=if scope.forces&&(now%15==0||brain.director.l1.last.is_none()){
        let current:BTreeSet<_>=brain.census.units.iter().filter(|u|
            super::regional_advantage::usable(brain,obs,u)&&u.health_permille>=650
            &&obs.own_factory_handoff(rules,u.entity_id).is_none()
            &&obs.observed_object_cell(u.entity_id).is_some()
            &&obs.object_type(rules,u.type_id).is_some_and(|ty|
                [C::LineCombat,C::CombatSupport,C::Engineer,C::Scout].into_iter()
                    .any(|c|fits(rules,ty,u.traits,c))))
            .map(|u|u.entity_id).collect();
        let gained=current.difference(&brain.director.l1.field_stock_signal).copied().collect::<Vec<_>>();
        brain.director.l1.field_stock_signal=current;
        if !gained.is_empty(){
            log::info!("auto play: ap071_stock_ready {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actors":&gained}));
        }
        !gained.is_empty()
    }else{false};
    // Changing local threat count must wake L1 even while the strategic
    // objective and factory census stay unchanged.
    let stamp=(scope,objective,emergency,recovery,brain.census.counts[0],signals.refineries,signals.harvesters,harmful);
    // A brief dog sighting or a completed foundation should wake L1 without
    // requiring the next full periodic strategic review. Disappearing
    // visibility does NOT create a new mandate by itself.
    let new_asset=if scope.forces&&(now%15==0||brain.director.l1.last.is_none()){
        let seen:BTreeSet<_>=obs.visible_map_structures().filter(|e|
            !obs.owns_object(e.entity_id)&&obs.object_type(rules,e.type_id).is_some_and(|t|
                t.capturable&&(t.produce_cash_startup>0||t.produce_cash_amount>0
                    ||super::asset_ops::immediate_public(rules,t))))
            .map(|e|e.entity_id).take(256).collect();
        let changed=seen.iter().any(|id|!brain.director.l1.seen_public.contains(id));
        brain.director.l1.seen_public=seen;changed
    }else{false};
    let income_threat_changed=if scope.forces&&(now%30==0||brain.director.l1.last.is_none()){
        let signal=super::economic_control::threat_signal(rules,obs,visible);
        let changed=signal!=brain.director.l1.income_threats;
        brain.director.l1.income_threats=signal;changed
    }else{false};
    let pressure_changed=if scope.forces&&(now%15==0||brain.director.l1.last.is_none()){
        let signal=super::economic_control::pressure_signal(brain,rules,obs,visible);
        let changed=signal.iter().any(|id|!brain.director.l1.pressure_contacts.contains(id));
        brain.director.l1.pressure_contacts=signal;changed
    }else{false};
    // Different intruders with an unchanged total count still require a
    // fresh L1 defensive review. Do not wake for each moving cell.
    let home_contact_changed=if scope.forces&&(now%15==0||brain.director.l1.last.is_none()){
        let signal:BTreeSet<_>=visible.iter().copied().filter(|e|super::tasking::home_threat(brain,rules,obs,*e))
            .map(|e|e.entity_id).take(128).collect();
        let risks:BTreeSet<_>=visible.iter().take(512).filter_map(|&e|
            super::tasking::capture_risk(brain,rules,obs,e).map(|r|(e.entity_id,r.asset,r.urgency))).collect();
        let changed=signal!=brain.director.l1.home_contact_signal||risks!=brain.director.l1.capture_risk_signal;
        if risks!=brain.director.l1.capture_risk_signal{
            let lost:BTreeSet<_>=brain.director.l1.capture_risk_signal.iter()
                .filter_map(|&(_,asset,_)|(!obs.owns_object(asset)).then_some(asset)).collect();
            log::info!("auto play: ap089_asset_risk {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"risks":risks,"ownership_lost":lost
            }));
            let infiltrators:Vec<_>=risks.iter().copied().filter(|(id,_,_)|visible.iter()
                .find(|e|e.entity_id==*id).and_then(|e|obs.object_type(rules,e.type_id))
                .is_some_and(|t|t.agent&&t.infiltrate)).collect();
            if !infiltrators.is_empty(){
                log::info!("auto play: ap094_visible_infiltration {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"risks":infiltrators}));
            }
        }
        brain.director.l1.capture_risk_signal=risks;
        if changed{log::info!("auto play: ap081_home_contacts {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"contacts":signal}));}
        brain.director.l1.home_contact_signal=signal;changed
    }else{false};
    let asset_satisfied=brain.director.l1.council.records().any(|r|match r.need.goal{
        Goal::Capture(id)|Goal::Contest(id)|Goal::SurveyAsset(id)=>obs.owns_object(id),
        Goal::ProtectIncome(id)=>!obs.owns_object(id)||obs.observed_object_cell(id).is_none(),_=>false});
    // Observe the current target even between full strategic reviews.
    // Missing contact is not death. After a short absence release the
    // exact objective (also when no physical actors have arrived yet).
    let mut front_changed=None;
    if let Some(p)=brain.director.l1.front.as_mut(){
        if obs.owns_object(p.target)||obs.current_contact(rules,p.target).is_some()&&!obs.is_hostile(p.target){
            front_changed=Some("OwnershipChanged");
        }else if obs.visible_enemy_contains(p.target)&&obs.is_hostile(p.target){
            p.last_seen=now;
        }else if now.saturating_sub(p.last_seen)>=120{
            front_changed=Some("ContactUnconfirmed");
        }
    }
    let front_expired=brain.director.l1.front.as_ref().is_some_and(|p|!p.window.live(now));
    let region_due=brain.director.l1.regional_focus.is_some_and(|(id,until)|now>=until
        ||obs.initial_map_intel().is_some_and(|m|m.buildings.iter().any(|b|b.site.entity_id==id
            &&obs.is_cell_visible(b.site.cell.0,b.site.cell.1))));
    // A review triggered mid-window must not slide the quota expiry
    // past its original bound. Wake exactly at the first due observation.
    let quota_due=brain.director.l1.quota_downshift.values().any(|r|{
        let until=r.started.saturating_add(QUOTA_DOWNSHIFT_TICKS);
        now>=until&&brain.director.l1.last.is_none_or(|last|last<until)
    });
    if !forecast_changed&&!quota_due&&!region_due&&!front_expired&&front_changed.is_none()&&!new_asset&&!income_threat_changed&&!pressure_changed&&!home_contact_changed&&!asset_satisfied&&!line_released&&!field_stock_gained&&!brain.director.l1.task_review_dirty&&brain.director.l1.signal==Some(stamp)&&brain.director.l1.last
        .is_some_and(|at|now>=at&&now-at<REVIEW_TICKS){return;}
    brain.director.l1.last=Some(now);brain.director.l1.signal=Some(stamp);brain.director.l1.task_review_dirty=false;
    let complete:Vec<_>=brain.director.l1.council.records().filter_map(|r|{
        let id=match r.need.goal{Goal::Capture(id)|Goal::Contest(id)|Goal::SurveyAsset(id)=>id,_=>return None};
        obs.owns_object(id).then_some(r.need.goal)
    }).collect();
    // Actual ownership transitions are evidence, unlike a capture click or
    // a rule-defined income forecast. The first observation is a baseline.
    if scope.forces||scope.production{
        let sites:BTreeSet<_>=obs.own_entities().filter(|e|e.health>0
            &&obs.object_type(rules,e.type_id).is_some_and(|t|t.category==ObjectCategory::Building
                &&(t.produce_cash_startup>0||t.produce_cash_amount>0)))
            .map(|e|e.entity_id).collect();
        let previous=brain.director.l1.owned_income_sites.replace(sites.clone());
        let gained:Vec<_>=previous.as_ref().map_or_else(Vec::new,|old|sites.difference(old).copied().collect());
        let lost:Vec<_>=previous.as_ref().map_or_else(Vec::new,|old|old.difference(&sites).copied()
            .filter(|&id|!obs.owns_object(id)).collect());
        let observed_capture:Vec<_>=complete.iter().filter_map(|g|match *g{
            Goal::Capture(id) if sites.contains(&id)=>Some(id),_=>None}).collect();
        if previous.is_none()||!gained.is_empty()||!lost.is_empty()||!observed_capture.is_empty()||now%600<REVIEW_TICKS{
            log::info!("auto play: ap044_income_snapshot {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"baseline":previous.is_none(),
                "owned":sites,"gained":gained,"lost":lost,"capture_goal_owned":observed_capture,
                "miners":signals.harvesters,"refineries":signals.refineries,
                "cash":obs.credits(),"spent":obs.spent_credits()}));
        }
    }
    let catalog=if scope.production||scope.forces{catalog(rules,obs)}else{Vec::new()};
    let mut primary=None;let mut primary_rank=None;let mut air=None;let mut air_count=0u32;
    let base=home(brain);
    for e in visible {
        let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
        let d=base.map_or(i32::MAX,|at|cell_distance(at,e.cell));
        if super::tasking::home_threat(brain,rules,obs,*e)&&(ty.engineer||ty.agent&&ty.infiltrate||super::orders::is_combat_unit(rules,ty)){
            if flying(ty){
                air_count=air_count.saturating_add(1);
                if air.is_none_or(|old:(i32,u64)|(d,e.entity_id)<old){air=Some((d,e.entity_id));}
            }else{
                let risk=super::tasking::capture_risk(brain,rules,obs,*e);
                let rank=(Reverse(risk.map_or(0,|r|r.urgency)),risk.map_or(u32::MAX,|r|r.distance),d,e.entity_id);
                if primary_rank.is_none_or(|old|rank<old){primary_rank=Some(rank);primary=Some((d,e.entity_id));}
            }
        }
    }
    // Only a current target can qualify an exact native fire quote. A
    // remembered aircraft supports generic readiness, not a hidden target.
    if air.is_none(){
        air=forecast.air_target.filter(|&id|visible.iter().any(|e|e.entity_id==id)
            &&obs.visible_enemy_house(id).is_some()).map(|id|(i32::MAX,id));
    }
    // L1 chooses an actual exchange, a bounded mixed acquisition,
    // or a previously committed exact objective. Cash/time and present
    // combat stock are different evidence, not a phase script.
    let region_field=brain.regional_frame.get(rules,obs,visible);
    if let Some(reason)=front_changed{
        if let Some(old)=brain.director.l1.front.take(){
            log::info!("auto play: ap047_front_release {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"target":old.target,
                "reason":reason,"last_seen":old.last_seen,"stock":old.stock.len()
            }));
        }
    }
    if front_expired{
        if let Some(old)=brain.director.l1.front.take(){
            if old.preparing(){
                brain.director.l1.exhausted_front=Some((old.target,now.saturating_add(360)));
            }
            log::info!("auto play: ap046_front_expired {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"target":old.target,"phase":format!("{:?}",old.phase),
                "started":old.window.started,"until":old.window.until
            }));
        }
    }
    // Structural readiness and a demonstrated working revenue channel
    // are different facts: the former permits quoting a plan, the latter
    // controls funding in the single portfolio. Do not turn a census
    // count into measured receipts or suppress bounded startup projects.
    let economy_stable=signals.yards>0&&(signals.alternate_income||(signals.refineries>0&&signals.harvesters>0))
        &&!brain.director.recovering_income()&&!emergency;
    let (forecast_air,forecast_ground)=forecast.quotas(economy_stable&&!recovery);
    let measured_working_income=signals.income_per_minute.is_some_and(|v|v>0)
        &&initiative_adapter::witnessed_income(brain,rules,obs,signals);
    let breach_commitment=brain.director.l1.council.records().any(|r|
        matches!(r.need.goal,Goal::Breach(_))&&brain.director.l1.council.demand(now,r.need.goal)
            .is_some_and(|d|brain.procurement.has_commitment(d,r.need.key,obs)));
    let stock_allowed=scope.forces&&!emergency
        &&(signals.field_without_builder||objective!=Objective::RecoverYard&&!brain.director.rebuilding_force());
    // Nearby pressure may change portfolio priority, not prohibit every
    // safe reinforcement for the rest of a match. Actual core emergency,
    // recovery, current qualified route and the common wallet still govern.
    let purchase_allowed=stock_allowed&&scope.production&&economy_stable&&!recovery&&!signals.field_without_builder
        &&!breach_commitment;
    let income_guards=if scope.forces&&!emergency{
        super::economic_control::protection_joint(brain,rules,obs,visible,|goal|
            brain.director.l1.goal_paused(now,goal))
    }else{BTreeMap::new()};
    brain.director.l1.income_guards=income_guards;
    // Compare exact pressure alternatives and the front together before
    // publishing any new need. Guard stock has already been selected.
    use vera20k_skylyn_core::knowledge::economic_advantage::{self as economic, Lane, Offer};
    let protected:BTreeSet<_>=brain.director.l1.income_guards.values()
        .flat_map(|s|s.iter().copied()).collect();
    let blocked_now=|goal|brain.director.l1.goal_paused(now,goal);
    let mut pressure_options=Vec::new();
    if scope.forces&&!emergency{
        let paid_raid=purchase_allowed&&harmful==0&&initiative_adapter::witnessed_income(brain,rules,obs,signals);
        pressure_options.extend(super::economic_control::pressure_options(brain,rules,obs,visible,free,
            false,true,&protected,blocked_now).into_iter().map(|p|(Lane::Intercept,p)));
        pressure_options.extend(super::economic_control::pressure_options(brain,rules,obs,visible,free,
            paid_raid,false,&protected,blocked_now).into_iter().map(|p|(Lane::Raid,p)));
    }
    let mut front=initiative_adapter::review(brain,rules,obs,signals,visible,&catalog,&region_field,
        free,stock_allowed,purchase_allowed);
    let abandoned=brain.director.l1.front.as_ref().filter(|old|old.preparing()
        &&old.unquoted_since.is_some_and(|t|now.saturating_sub(t)>=360)
        &&front.as_ref().is_none_or(|p|p.target!=old.target)).map(|old|old.target);
    if let Some(target)=abandoned{
        brain.director.l1.exhausted_front=Some((target,now.saturating_add(360)));
        log::info!("auto play: ap069_assembly_replan {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"target":target,"reason":"NoFreshCompositionQuote"}));
    }
    let front_key=pressure_options.len();
    let mut offers:Vec<_>=pressure_options.iter().enumerate().map(|(key,(lane,p))|Offer{
        key,lane:*lane,target:p.target,actors:p.actor.into_iter().collect(),
        score:p.quote.score().unwrap_or(0),committed:p.committed,
        new_investment:p.product.is_some()&&!p.committed}).collect();
    if let Some(f)=&front{
        let committed=initiative_adapter::committed(brain,obs,f.target);
        offers.push(Offer{key:front_key,lane:Lane::Front,target:f.target,actors:f.stock.clone(),
            score:f.score,committed,new_investment:f.buy()&&!committed});
    }
    let selected:BTreeSet<_>=economic::select(&offers,&protected).into_iter().collect();
    let front_yielded=front.is_some()&&!selected.contains(&front_key);
    if front_yielded{front=None;}
    let raid=pressure_options.iter().enumerate().find(|(i,(lane,_))|
        *lane==Lane::Raid&&selected.contains(i)).map(|(_,(_,p))|*p);
    let intercept=pressure_options.iter().enumerate().find(|(i,(lane,_))|
        *lane==Lane::Intercept&&selected.contains(i)).map(|(_,(_,p))|*p);
    brain.director.l1.pressure_plans.clear();
    for (lane,p) in [(Lane::Raid,raid),(Lane::Intercept,intercept)]{
        if let Some(p)=p{
            let goal=if lane==Lane::Raid{Goal::Raid(p.target)}else{Goal::Intercept(p.target)};
            brain.director.l1.pressure_plans.insert(goal,PressurePlan{actor:p.actor,
                product:p.product.map(|(t,id)|Provider{category:t.category,type_id:id}),quote:p.quote});
        }
    }
    if !offers.is_empty(){log::info!("auto play: ap066_strategy_choice {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"protected":protected,
        "selected":selected,"front_yielded":front_yielded,
        "working_income":initiative_adapter::witnessed_income(brain,rules,obs,signals),
        "offers":offers.iter().map(|o|serde_json::json!({"key":o.key,"lane":format!("{:?}",o.lane),
            "target":o.target,"actors":o.actors,"score":o.score,"committed":o.committed,
            "new_investment":o.new_investment})).collect::<Vec<_>>()
    }));}
    // Preserve historical per-target diagnostic format, without pretending
    // the independently highest candidate was the final joint selection.
    for (lane,chosen) in [(Lane::Raid,raid),(Lane::Intercept,intercept)]{
        let mut targets=BTreeMap::new();
        for (_,p) in pressure_options.iter().filter(|(l,_)|*l==lane){
            if targets.get(&p.target).is_none_or(|old:&super::economic_control::Raid<'_>|
                (p.committed,p.quote.score())>(old.committed,old.quote.score())){
                targets.insert(p.target,*p);
            }
        }
        if let Some(p)=chosen{targets.insert(p.target,p);}
        if !targets.is_empty(){log::info!("auto play: ap044_pressure_review {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"intercept":lane==Lane::Intercept,
            "selected":chosen.map(|p|p.target),"options":targets.values().map(|p|serde_json::json!({
                "target":p.target,"value":p.quote.utility(),"contested":p.quote.contested,
                "cost":p.quote.cost,"qualified":p.quote.qualified,"committed":p.committed,
                "score":p.quote.score(),"arrival":p.quote.arrival})).collect::<Vec<_>>()
        }));}
    }
    let valid_breach=|id:u64|obs.visible_enemy_contains(id)&&obs.is_hostile(id)
        &&!obs.visible_enemy_invulnerable(id)&&obs.entity_type(rules,id)
            .is_some_and(|ty|ty.category==ObjectCategory::Building)
        &&!brain.director.l1.goal_paused(now,Goal::Breach(id));
    let breach=if scope.forces&&economy_stable&&front.is_none()&&!front_yielded&&!recovery {
        brain.tasking.stalemate(now).filter(|&id|valid_breach(id))
            .or_else(||super::advance::ordinary::strategic_stalemate(&brain.ordinary,rules,obs).filter(|&id|valid_breach(id)))
            .or_else(||brain.campaign.preparation().map(|p|p.target).filter(|&id|valid_breach(id)))
            .or_else(||super::siege_counter::local_obstruction(brain,rules,obs).map(|(e,_)|e.entity_id).filter(|&id|valid_breach(id)))
    }else{None};
    brain.director.l1.front=front;
    let offensive=brain.director.l1.front.as_ref().map(|p|p.target);
    if brain.director.l1.support_purchase_window.is_some_and(|(id,start)|
        brain.director.l1.front.as_ref().is_none_or(|p|p.target!=id||p.window.started!=start)){
        brain.director.l1.support_purchase_window=None;
    }
    let power_plants=count(brain.census.units.iter().filter(|u|u.slot==Slot::Building&&obs.owns_object(u.entity_id)
        &&obs.health(u.entity_id).is_some()&&obs.observed_object_cell(u.entity_id).is_some()&&obs.object_type(rules,u.type_id).is_some_and(|t|t.power>0)).count());
    let factory=|kind|brain.census.units.iter().any(|u|u.slot==Slot::Building&&obs.owns_object(u.entity_id)
        &&obs.health(u.entity_id).is_some()&&obs.observed_object_cell(u.entity_id).is_some()&&obs.object_type(rules,u.type_id).is_some_and(|t|t.factory_type()==Some(kind)&&!t.naval));
    let protect_income=brain.director.l1.income_guards.iter().next()
        .map(|(&site,stock)|(site,count(stock.len())));
    let raid_target=raid.map(|r|r.target);
    let raid_stock=raid.map_or(0,|r|r.stock);
    let raid_product=raid.and_then(|r|r.product);
    let raid_stock_only=raid.is_some_and(|r|r.stock_only);
    let intercept_target=intercept.map(|r|r.target);
    let preferred_asset=brain.director.l1.council.records().find_map(|r|match r.need.goal{
        Goal::Capture(id)|Goal::Contest(id)|Goal::SurveyAsset(id) if r.decision.is_some()=>Some(id),_=>None});
    let committed_captures:Vec<_>=brain.director.l1.council.records().filter_map(|r|{
        let Goal::Capture(id)=r.need.goal else{return None;};
        let demand=brain.director.l1.council.demand(now,r.need.goal)?;
        brain.procurement.has_commitment(demand,r.need.key,obs).then_some((id,r.need.max_new))
    }).collect();
    let committed_capture=committed_captures.first().copied();
    let committed_contest=brain.director.l1.council.records().find_map(|r|{
        let Goal::Contest(id)=r.need.goal else{return None;};
        let demand=brain.director.l1.council.demand(now,r.need.goal)?;
        brain.procurement.stock_leases().any(|l|l.demand==demand&&obs.owns_object(l.actor)
            &&!obs.owned_by_hand(l.actor)&&obs.observed_object_cell(l.actor).is_some())
            .then_some((id,r.need.threshold))
    });
    brain.director.l1.task_blocked.retain(|_,until|now<*until);
    brain.director.l1.task_settled.retain(|_,until|now<*until);
    brain.director.l1.task_actor_pause.retain(|_,(until,_)|now<*until);
    let blocked_tasks:BTreeSet<_>=brain.director.l1.task_blocked.keys()
        .chain(brain.director.l1.task_settled.keys()).copied().collect();
    let blocked=|goal|blocked_tasks.contains(&goal);
    let existing_engineers=count(brain.census.units.iter().filter(|u|u.traits.engineer&&u.controllable()
        &&obs.owns_object(u.entity_id)&&!obs.owned_by_hand(u.entity_id)
        &&obs.inside_transport(u.entity_id).is_none()
        &&!brain.census.factory_handoffs.contains_key(&u.entity_id)
        &&obs.observed_object_cell(u.entity_id).is_some()).count());
    let existing_scouts=count(brain.census.units.iter().filter(|u|u.traits.scout&&u.controllable()
        &&obs.observed_object_cell(u.entity_id).is_some()).count());
    // Repair only a seen damaged hut linked to an actual blocked combat
    // or assigned mining route. Preserve a legal live repair appointment.
    let bridge_target=if scope.forces&&!emergency&&existing_engineers>0{
        brain.tracked.tasks.entries().find_map(|(_,job)|(job.kind==super::tasks::JobKind::Bridge)
            .then_some(job.target).flatten().filter(|&id|obs.visible_bridge_needs_repair(rules,id)==Some(true)))
            .or_else(||obs.visible_damaged_bridges(rules).take(32).filter_map(|site|
                super::advantage::bridge_score(brain,rules,obs,site.cell).map(|score|(score,site.building_id)))
                .max_by_key(|&(score,id)|(score,Reverse(id))).map(|(_,id)|id))
            .filter(|&id|!blocked(Goal::BridgeRepair(id)))
    }else{None};
    let line_stock=|u:&&super::census::Unit|super::regional_advantage::usable(brain,obs,u)
        &&obs.object_type(rules,u.type_id).is_some_and(|ty|fits(rules,ty,u.traits,C::LineCombat));
    let existing_total=count(brain.census.units.iter().filter(line_stock).count());
    let mix=reserve_mix(brain,rules,obs);
    let pressure=mix_pressure(brain,rules,obs,visible);
    let existing_line=mix.count;
    let existing_support=count(brain.census.units.iter().filter(|u|u.controllable()
        &&obs.owns_object(u.entity_id)&&!obs.owned_by_hand(u.entity_id)
        &&obs.observed_object_cell(u.entity_id).is_some()
        &&!brain.census.factory_handoffs.contains_key(&u.entity_id)
        &&obs.object_type(rules,u.type_id).is_some_and(|ty|fits(rules,ty,u.traits,C::CombatSupport)
            ||super::advantage::parasite_stock(rules,ty,u.traits))).count());
    let reserve_allowed=scope.production&&economy_stable&&!recovery&&!emergency
        &&!brain.director.rebuilding_force()&&!signals.field_without_builder;
    // The exact assault quote owns its remaining investment. A different
    // idle ordinary line may fill an independent regional response gap
    // from the remainder; do not make the front compete against itself.
    let preparing=brain.director.l1.front.as_ref().filter(|p|p.preparing());
    let parallel=preparing.and_then(|p|{
        let quote=p.quote?;
        let key=p.provider?;
        let ty=super::supply::exact_type(rules,obs,key)?;
        if !p.buy()||p.paid==0{return None;}
        let line=crate::sim::production::category_for_object(ty);
        if super::procurement::line_available(&brain.procurement,obs,line){return None;}
        let remainder=free.saturating_sub(i32::try_from(quote.new_cost).unwrap_or(i32::MAX));
        let other=catalog.iter().any(|r|fits(rules,r.ty,r.traits,C::LineCombat)
            &&crate::sim::production::category_for_object(r.ty)!=line
            &&super::procurement::line_available(&brain.procurement,obs,crate::sim::production::category_for_object(r.ty))
            &&r.price.saturating_mul(3)<=remainder.max(0) as u64
            &&native_ready(rules,obs,r.key,1).is_some());
        other.then_some((line,remainder))
    });
    let gaps=if reserve_allowed{field_gaps(brain,rules,obs,visible)}else{Vec::new()};
    let readiness_evidence=if reserve_allowed
        &&(preparing.is_none()||parallel.is_some())&&raid.is_none_or(|p|p.product.is_none()){
        initiative_adapter::readiness_evidence(brain,rules,obs,signals,visible,&catalog,
            parallel.map_or(free,|(_,remainder)|remainder),existing_line,
            vera20k_skylyn_core::knowledge::front_supply::extra_pressure(existing_line,count(gaps.len())),mix)
    }else{None};
    let readiness_size=readiness_evidence.and_then(vera20k_skylyn_core::knowledge::initiative::readiness);
    // A quote cannot replace its own real outstanding native product.
    // Migrate no receipt or lease: retain only the current one-unit gap
    // as stock-only until the ledger sees delivery/settlement.
    let muster_record=brain.director.l1.council.records().find(|r|r.need.goal==Goal::Muster);
    let muster_report=muster_record.and_then(|r|brain.director.l1.council.demand(now,Goal::Muster)
        .and_then(|d|brain.procurement.supply_report(Goal::Muster).filter(|s|s.current(now,d,r.need))));
    let delivery_pending=brain.procurement.muster_delivery_pending(obs);
    let pending=delivery_pending||muster_report.is_some_and(|r|r.progress.pending>0||r.external>0);
    let existing_spare=muster_report.is_some_and(|r|r.progress.unallocated>0);
    let mut capacity_products=BTreeSet::new();
    let previous_capacity=brain.director.l1.capacity_muster;
    let capacity_muster=if reserve_allowed&&scope.forces{
        let paid_hold=previous_capacity.map(|p|p.threshold).filter(|&n|delivery_pending
            &&existing_line.checked_add(1)==Some(n)&&muster_record.is_some_and(|r|
                r.need.threshold==n&&brain.director.l1.council.demand(now,Goal::Muster).is_some()));
        if let Some(threshold)=paid_hold{
            Some(decision::CapacityMuster{threshold,purchase:false})
        }else if readiness_size.is_none()&&(preparing.is_none()||parallel.is_some())&&raid.is_none_or(|r|r.product.is_none())
            &&!pending&&!existing_spare&&!brain.director.l1.goal_paused(now,Goal::Muster)
            &&!brain.director.l1.replacement_paused(now,Goal::Muster){
            if let Some(evidence)=readiness_evidence{
                let (target,products)=initiative_adapter::capacity_products(brain,rules,obs,&catalog,evidence,pending);
                capacity_products=products;
                target.map(|threshold|decision::CapacityMuster{threshold,purchase:true})
            }else{None}
        }else{None}
    }else{None};
    brain.director.l1.capacity_muster=capacity_muster;
    // Transition-only diagnostics rather than another per-review log stream.
    if capacity_muster!=previous_capacity{
        log::info!("auto play: ap109_capacity_muster {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"free":free,"income":signals.income_per_minute,
            "existing":existing_line,"threshold":capacity_muster.map(|p|p.threshold),
            "purchase_quote":capacity_muster.is_some_and(|p|p.purchase),
            "pending":pending,"products":capacity_products.iter().map(|p|p.type_id.index()).collect::<Vec<_>>()
        }));
    }
    // Preserve the common product ranking, but do not let a non-idle or
    // unaffordable line overwrite the evidence for an optional increment.
    let growth_catalog:Vec<_>=if capacity_products.is_empty(){Vec::new()}else{
        catalog.iter().copied().filter(|r|capacity_products.contains(&r.key)).collect()
    };
    let garrison_quote=if scope.forces&&!emergency&&!recovery{
        super::field_service::opportunity(brain,rules,obs,visible,
            scope.production&&economy_stable&&initiative_adapter::witnessed_income(brain,rules,obs,signals))
            .filter(|(id,_,_)|!blocked(Goal::Garrison(*id)))
    }else{None};
    let garrison=garrison_quote.map(|(id,n,_)|(id,n));
    let garrison_purchase=garrison_quote.is_some_and(|(_,_,purchase)|purchase);
    let mut facts=Facts{scope,field_only:signals.field_without_builder,opening:vera20k_skylyn_core::tempo::opening(now,brain.opening_enemy_developed)
            &&harmful==0&&signals.fighters<4&&visible.iter().filter(|e|obs.object_type(rules,e.type_id)
                .is_some_and(|t|super::orders::is_combat_unit(rules,t))).take(6).count()<6,emergency,recovery,
        alternate_income:signals.alternate_income,yard:signals.yards>0,yard_maker:signals.yard_makers>0,
        power_short:obs.power_balance()<0&&!obs.power_blackout_active(),power_plants,refineries:count(signals.refineries),
        active_miners:count(signals.harvesters),mining_capacity:brain.census.ore_targets.map(|t|count(t.harvesters)),
        refinery_capacity:brain.census.ore_targets.map(|t|count(t.refineries)),
        mining_stalled:super::advantage::mining_stalled(brain),
        miner_growth_ready:super::advantage::optional_miner_allowed(brain),
        income_strained:super::advantage::income_priority(brain,rules,obs),
        refinery_pressure:super::advantage::refinery_pressure(brain,now),
        observed_opponents:count(visible.iter().filter_map(|e|obs.visible_enemy_house(e.entity_id)).collect::<BTreeSet<_>>().len()),
        infantry_factory:factory(FactoryType::InfantryType),vehicle_factory:factory(FactoryType::UnitType),
        home_raiders:count(harmful),air_threats:air_count,forecast_air,forecast_ground,economy_stable,
        survey_needed:scope.forces&&harmful==0&&(visible.is_empty()||brain.asset_ops.recon_request(obs).is_some()),
        expand:false,expansion_followup:None,expansion_bay:false,expansion_worker:false,rebuild_force:brain.director.rebuilding_force(),
        offensive_target:offensive.filter(|&id|!blocked(Goal::Attack(id))),
        offensive_size:brain.director.l1.front.as_ref().map_or_else(||count(brain.campaign.wanted()),|p|p.required),
        offensive_preparation:brain.director.l1.front.as_ref().is_some_and(|p|p.preparing()),
        offensive_window:brain.director.l1.front.as_ref().map(|p|p.window.until.saturating_sub(p.window.started).max(1)),
        readiness_size,capacity_muster,
        existing_engineers,existing_scouts,mobile_control:0,bridge_target,existing_line,existing_support,garrison,garrison_purchase,preferred_asset,
        committed_capture:committed_capture.filter(|(id,_)|!blocked(Goal::Capture(*id))),
        intercept_target:intercept_target.filter(|&id|!blocked(Goal::Intercept(id))),
        breach_target:breach.filter(|&id|!blocked(Goal::Breach(id))),
        raid_target:raid_target.filter(|&id|!blocked(Goal::Raid(id))),
        raid_stock_only,protect_income,ferry_target:None,regional_survey:None,committed_contest:committed_contest.filter(|(id,_)|!blocked(Goal::Contest(*id)))};
    // AP118: the second base is an independent investment, not forbidden
    // by an active front. Existing paid/physical makers are not bought twice.
    let existing_expansion=brain.director.l1.council.demand(now,Goal::Expansion).is_some();
    facts.expansion_bay=super::expand::unserved_yard(brain,rules,obs).is_some();
    let worker_bay=if scope.production&&scope.forces&&economy_stable&&!emergency&&!recovery&&!facts.alternate_income
        &&harmful==0&&!facts.power_short{
        super::expand::unserved_worker_bay(brain,rules,obs)
    }else{None};
    let worker_bay=worker_bay.filter(|&bay|catalog.iter().filter(|r|r.traits.harvester&&obs.can_build(rules,r.ty,true)==CanBuild::Yes)
        .take(8).any(|r|obs.current_producer(rules,r.ty).is_some_and(|producer|
            super::expand::worker_service_route(brain,rules,obs,r.ty,bay,producer,visible).is_some())));
    brain.director.l1.expansion_worker_bay=worker_bay;
    facts.expansion_worker=worker_bay.is_some();
    let expansion_quote=if !facts.expansion_bay&&!facts.expansion_worker&&scope.production&&scope.forces&&economy_stable&&!emergency&&!recovery
        &&harmful==0&&!facts.power_short&&!obs.power_blackout_active()
        &&signals.can_expand()&&signals.yard_makers==0
        &&initiative_adapter::cash_backed_income(brain,rules,obs,signals){
        expansion_investment(brain,rules,obs,&catalog,free,readiness_evidence.map(|r|r.unit_cost))
    }else{None};
    if let Some((_,followup))=expansion_quote{facts.expansion_followup=Some(followup);}
    facts.expand=expansion_quote.is_some()||signals.yard_makers>0&&(existing_expansion||objective==Objective::ExpandOre);
    // Maintain L0 evidence even during a home defense. Only L1 decides
    // whether it can act on it, never the memory itself.
    brain.asset_intel.refresh_map(obs);
    let (fresh,priors,regional)=if scope.forces{assets(brain,rules,obs,visible,&catalog,recovery,&region_field)}
        else{(Vec::new(),Vec::new(),Vec::new())};
    let mut assets=brain.asset_intel.update(obs,fresh);
    assets.extend(priors);
    // AP055: geographically independent income/capability races create
    // mobile-control work even before the first engineer or dog is produced.
    let mut sectors:Vec<(u16,u16)>=Vec::new();
    for asset in assets.iter().filter(|a|a.entry_candidate&&a.risk_known_acceptable
        &&matches!(a.kind,AssetKind::Income|AssetKind::ImmediateCapability)){
        let cell=obs.current_contact(rules,asset.target).map(|c|c.cell)
            .or_else(||brain.asset_intel.prior(obs,asset.target).map(|e|e.cell));
        if let Some(cell)=cell{
            if sectors.iter().all(|&old|cell_distance(old,cell)>=12){sectors.push(cell);}
        }
    }
    let infantry_contacts=count(visible.iter().filter(|e|obs.object_type(rules,e.type_id)
        .is_some_and(|t|t.category==ObjectCategory::Infantry)).take(12).count());
    facts.mobile_control=vera20k_skylyn_core::knowledge::continuity::mobile_control_need(
        facts.opening,facts.survey_needed,count(sectors.len()),infantry_contacts,existing_scouts);

    if !scope.forces||emergency{assets.clear();}
    let remembered=assets.iter().filter(|a|a.remembered).count();
    // A failed entry does not forbid scouting or securing the same oil
    // site. Suppress only the failed method, not all value of the asset.
    assets.retain_mut(|a|{
        if blocked(Goal::Capture(a.target)){
            a.entry_candidate=false;a.risk_known_acceptable=false;a.remembered=false;
        }
        if blocked(Goal::Contest(a.target)){a.contestable=false;a.control_stock=0;}
        !blocked(Goal::SurveyAsset(a.target))
            ||a.entry_candidate&&a.risk_known_acceptable||a.remembered||a.contestable
    });
    // Initial-layout advice does not create a front or authorize naval
    // construction. Existing current combat/production evidence owns that.
    if facts.opening&&brain.director.l1.opening_shape.is_none(){
        if let Some(shape)=super::regional_knowledge::opening_layout(brain,obs){
            brain.director.l1.opening_shape=Some(shape);
            log::info!("auto play: ap062_opening_shape {}",serde_json::json!({"tick":now,"house":obs.house().index(),
                "direct_possible_slots":shape.direct,"separated_possible_slots":shape.separated,
                "unknown_possible_slots":shape.unknown,"nearest_direct_cell_distance":shape.nearest_direct,
                "all_known_slots_need_crossing":shape.crossing_for_all_known(),"actual_opponents_inferred":false}));
        }
    }
    let old_focus=brain.director.l1.regional_focus;
    let expired=old_focus.filter(|&(_,until)|now>=until).map(|(id,_)|id);
    if let Some(id)=expired{
        brain.director.l1.task_blocked.insert(Goal::SurveyAsset(id),now.saturating_add(360));
    }
    let next_focus=if scope.forces&&!emergency&&!recovery{
        super::regional_knowledge::regional_survey(brain,rules,obs,&regional,&assets,visible,facts.opening,
            brain.director.l1.regional_survey(now),|id|blocked(Goal::SurveyAsset(id))||expired==Some(id))
    }else{None};
    brain.director.l1.regional_focus=next_focus.map(|id|
        old_focus.filter(|&(old,until)|old==id&&now<until).unwrap_or((id,now.saturating_add(600))));
    facts.regional_survey=next_focus;
    if old_focus!=brain.director.l1.regional_focus||now%600<REVIEW_TICKS{
        log::info!("auto play: ap062_regions {}",serde_json::json!({"tick":now,"house":obs.house().index(),
            "focus":next_focus,"expired":expired,"authored":true,
            "sites":regional.iter().map(|r|serde_json::json!({"id":r.target,"cell":r.cell,"method":format!("{:?}",r.method),"priority_value":r.value})).collect::<Vec<_>>()}));
    }
    review_ferry(brain,rules,obs,visible,&assets,scope.forces&&!emergency&&!recovery);
    let ferry=brain.director.l1.ferry();
    facts.ferry_target=ferry.map(|p|p.target);
    if let Some(p)=ferry{
        // A delivery is not a simultaneous independent walking purchase.
        assets.retain(|a|a.target!=p.target);
        if brain.census.unit(p.passenger).is_some_and(|u|u.traits.engineer&&u.controllable()
            &&obs.inside_transport(p.passenger).is_none()){
            facts.existing_engineers=facts.existing_engineers.saturating_sub(1);
        }
    }
    let mut active_captures:Vec<_>=committed_captures.into_iter()
        .filter(|(id,_)|!blocked(Goal::Capture(*id))&&ferry.is_none_or(|p|p.target!=*id)).collect();
    if let Some((site,_))=brain.director.l1.ferry_handoff(now){
        if assets.iter().any(|a|a.target==site&&a.entry_candidate&&a.risk_known_acceptable)
            &&!blocked(Goal::Capture(site)){
            if !active_captures.iter().any(|(id,_)|*id==site){active_captures.push((site,0));}
            facts.committed_capture=Some((site,0));
        }
    }
    let mut goals=decision::choose_with_commitments(facts,&assets,&active_captures);
    let mut siege_products=Vec::new();
    let mut no_siege_method=false;
    for need in goals.iter_mut().filter(|n|matches!(n.goal,Goal::Breach(_))){
        let stock=stock_hint(brain,rules,obs,*need,visible);
        if stock>0{
            // Every separately qualified existing gun may work immediately.
            // Three is a bounded work budget, not a release threshold.
            need.threshold=stock.min(3);
            need.max_new=0;
        }else if need.max_new>0{
            siege_products=products(brain,rules,obs,*need,facts.opening,free,&catalog,primary.map(|t|t.1),air.map(|t|t.1),&gaps,mix,pressure,measured_working_income);
        }
        // No actual stock, safe producer geometry, or existing commitment:
        // do not monopolize strategic initiative with an impossible siege.
        no_siege_method=stock==0&&siege_products.is_empty()
            &&!brain.director.l1.council.demand(now,need.goal).is_some_and(|d|
                brain.procurement.has_commitment(d,need.key,obs));
        log::info!("auto play: ap049_siege_review {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"goal":format!("{:?}",need.goal),
            "stock":stock,"threshold":need.threshold,"max_new":need.max_new,
            "products":siege_products.len(),"no_method":no_siege_method
        }));
    }
    if no_siege_method{
        facts.breach_target=None;
        goals=decision::choose_with_commitments(facts,&assets,&active_captures);
    }

    if stock_allowed&&!recovery&&!goals.iter().any(|n|matches!(n.goal,Goal::Breach(_))){
        if let Some(need)=super::siege_work::stock_breach(brain,rules,obs,visible){
            if let Goal::Breach(target)=need.goal{
                facts.breach_target=Some(target);
                siege_products.clear();
                log::info!("auto play: ap095_stock_breach {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"target":target,
                    "threshold":need.threshold,"max_new":need.max_new
                }));
                goals.push(need);
            }
        }
    }

    let capture_plan=super::capture_plan::plan(brain,rules,obs,visible,&facts,&assets,&mut goals,&blocked_tasks);
    if brain.director.l1.capture_preferred!=capture_plan.preferred||now%600<REVIEW_TICKS{
        log::info!("auto play: ap120_capture_plan {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"opening":facts.opening,
            "assignments":capture_plan.preferred.iter().map(|(&site,&actor)|serde_json::json!({
                "site":site,"actor":actor,"authored":brain.asset_intel.prior(obs,site).is_some(),
                "cell":super::capture_plan::site_cell(brain,rules,obs,site),
                "qualified":capture_plan.hints.get(&site)==Some(&1)
            })).collect::<Vec<_>>(),"incoming":capture_plan.incoming,
            "projects":goals.iter().filter_map(|n|match n.goal{
                Goal::Capture(site)=>Some(serde_json::json!({"site":site,"stock_hint":capture_plan.hints.get(&site).copied().unwrap_or(0),
                    "max_new":n.max_new,"authored":brain.asset_intel.prior(obs,site).is_some()})),_=>None
            }).collect::<Vec<_>>()
        }));
    }
    brain.director.l1.capture_preferred=capture_plan.preferred.clone();

    // A final base policy refusal must not retain a speculative stock
    // reservation. Existing active leases remain the ledger's concern.
    brain.director.l1.pressure_plans.retain(|goal,_|goals.iter().any(|n|n.goal==*goal));

    // The portable base chooser retains the original single-site contract.
    // Add every other exact joint protection obligation, no new purchases.
    for (&site,stock) in &brain.director.l1.income_guards{
        if !goals.iter().any(|n|n.goal==Goal::ProtectIncome(site)){
            goals.push(decision::protect_income_need(site,count(stock.len())));
        }
    }
    let income_reserved=brain.director.l1.income_guards.values()
        .flat_map(|s|s.iter().copied()).chain(brain.director.l1.pressure_plans.values()
            .filter_map(|p|p.actor)).collect::<BTreeSet<_>>();
    let supports=if stock_allowed{
        support_adapter::review_all(brain,rules,obs,visible,&catalog,&region_field,free,
            purchase_allowed,&goals,&assets,&income_reserved)
    }else{BTreeMap::new()};
    for old in brain.director.l1.support.values().filter(|old|
        supports.get(&old.front).is_none_or(|p|p.parent_demand!=old.parent_demand||p.started!=old.started)){
        log::info!("auto play: ap048_support_release {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"front":old.front,"started":old.started,
            "stock":old.stock,"paid":old.paid,"reason":if goals.iter().any(|n|n.goal==old.parent){"NoCurrentSupportQuote"}else{"PrimaryChanged"}
        }));
    }
    brain.director.l1.support=supports;
    for p in brain.director.l1.support.values(){
        goals.push(support_adapter::need(p,p.product.is_some()&&!p.paid));
    }
    let front_review=brain.director.l1.front.as_ref().map(|p|serde_json::json!({
        "target":p.target,"phase":format!("{:?}",p.phase),"required":p.required,
        "physical":p.stock.len(),"actors":p.stock,"paid":p.paid,
        "provider":p.provider.map(|k|k.type_id.index()),"purchase":p.buy(),
        "new_cost":p.quote.map(|q|q.new_cost),"missing":p.quote.map(|q|q.missing),
        "ticks_low":p.quote.map(|q|q.time.earliest()),"ticks_high":p.quote.map(|q|q.time.latest()),
        "saving":p.quote.map(|q|q.saving),"tail_hold":p.quote.map(|q|q.tail_hold),
        "score":p.score,"useful_value":p.value.useful(),"started":p.window.started,"until":p.window.until
    }));
    if let Some(p)=brain.director.l1.front.as_ref(){
        let mut composition=BTreeMap::new();
        for &actor in &p.stock{
            if let Some(u)=brain.census.unit(actor){
                *composition.entry(u.type_id.index()).or_insert(0u32)+=1;
            }
        }
        log::info!("auto play: ap047_composition {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"target":p.target,"required":p.required,
            "physical":p.stock.len(),"types":composition,"paid":p.paid,
            "provider":p.provider.map(|k|k.type_id.index()),"missing":p.quote.map(|q|q.missing),
            "new_cost":p.quote.map(|q|q.new_cost),"until":p.window.until,
            "purchase":p.buy()
        }));
    }
    log::info!("auto play: ap046_initiative {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"free":free,"income":signals.income_per_minute,
        "working_income":initiative_adapter::witnessed_income(brain,rules,obs,signals),
        "emergency":emergency,"recovery":recovery,"harmful":harmful,"front":front_review,
        "breach":facts.breach_target,"existing_line":existing_line,"readiness_size":readiness_size,
        "capacity_muster":capacity_muster.map(|p|(p.threshold,p.purchase)),
        "mobile_control":facts.mobile_control,"existing_scouts":existing_scouts,
        "mandates":goals.iter().filter(|n|matches!(n.goal,Goal::Attack(_)|Goal::Breach(_)|Goal::Muster|Goal::Reserve))
            .map(|n|serde_json::json!({"goal":format!("{:?}",n.goal),"threshold":n.threshold,"max_new":n.max_new})).collect::<Vec<_>>()
    }));
    if now%600<REVIEW_TICKS || new_asset || committed_capture.is_some(){
        let options:Vec<_>=assets.iter().map(|a|serde_json::json!({
            "id":a.target,"kind":format!("{:?}",a.kind),"remembered":a.remembered,"authored":a.authored,"access":if !a.entry_candidate{"no_confirmed_ground_entry"}else if a.authored{"conditional_ground"}else{"observed_ground"},
            "entry":a.entry_candidate,"safe":a.risk_known_acceptable,"contestable":a.contestable,"control_stock":a.control_stock,
            "net_low":a.own_net.map(|m|m.low()),"net_high":a.own_net.map(|m|m.high()),
            "rule":obs.current_contact(rules,a.target).map(|e|e.type_id)
                .or_else(||brain.asset_intel.prior(obs,a.target).map(|e|e.type_id))
                .and_then(|id|obs.object_type(rules,id))
                .map(|t|serde_json::json!({"type":&t.id,"startup":t.produce_cash_startup,"periodic":t.produce_cash_amount}))
        })).collect();
        log::info!("auto play: ap035_asset_review {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"remembered":remembered,"committed":committed_capture,"committed_contest":facts.committed_contest,
            "emergency":emergency,"options":options,
            "selected":goals.iter().filter(|n|matches!(n.goal,Goal::Capture(_)|Goal::Contest(_)|Goal::SurveyAsset(_)))
                .map(|n|format!("{:?}",n.goal)).collect::<Vec<_>>()
        }));
        log::info!("auto play: ap035_opening_review {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"opening":facts.opening,
            "barracks":facts.infantry_factory,"vehicle_factory":facts.vehicle_factory,
            "refineries":facts.refineries,"miners":facts.active_miners,"stalled":facts.mining_stalled,
            "miner_growth_ready":facts.miner_growth_ready,"refinery_pressure":facts.refinery_pressure,
            "foundations":goals.iter().filter(|n|matches!(n.goal,Goal::Foundation(_)))
                .map(|n|serde_json::json!({"goal":format!("{:?}",n.goal),"threshold":n.threshold,
                    "max_new":n.max_new,"priority":n.priority})).collect::<Vec<_>>()
        }));
    }
    let mut proposals=Vec::new();
    let mut support_steps=Vec::new();
    let funds=u64::try_from(free.max(0)).unwrap_or(0);
    for need in goals{
        let mut p=if let Goal::Attack(id)=need.goal{
            let plan=brain.director.l1.front.as_ref().filter(|p|p.target==id);
            Proposal{need,stock_hint:plan.map_or(0,|p|count(p.stock.len())),
                products:if need.max_new>0{plan.and_then(|p|p.product).into_iter().collect()}else{Vec::new()}}
        }else if matches!(need.goal,Goal::Breach(_)){
            Proposal{need,stock_hint:stock_hint(brain,rules,obs,need,visible),
                products:std::mem::take(&mut siege_products)}
        }else if let Goal::SupportFront(id)=need.goal{
            let plan=brain.director.l1.support_plan(id,now);
            Proposal{need,stock_hint:plan.map_or(0,|p|count(p.stock.len())),
                products:plan.and_then(|p|p.product).into_iter().collect()}
        }else if let Goal::Intercept(id)=need.goal{
            Proposal{need,stock_hint:count(intercept.filter(|r|r.target==id).map_or(0,|r|r.stock)),products:Vec::new()}
        }else if matches!(need.goal,Goal::Raid(_)){
            // Parasite is a specialist capability with no direct-fire DPS.
            // Only the existing exact-target native-compatible purchase
            // predicate can qualify this substitute; do not invent damage.
            let mut products=Vec::new();
            if let Some((ty,id))=raid_product{
                let key=Provider{category:ty.category,type_id:id};
                let mut query=Query::new(obs,rules,QueryBudget::new(32));
                if let Some(q)=query.prerequisites_for(key).value{
                    products.push(read_product(key,1,&q));
                }
            }
            Proposal{need,stock_hint:count(raid_stock),products}
        }else if let Goal::Garrison(site)=need.goal{
            let stock_hint=stock_hint(brain,rules,obs,need,visible);
            let mut products=Vec::new();
            if scope.production&&need.max_new>0&&stock_hint<need.threshold
                &&initiative_adapter::witnessed_income(brain,rules,obs,signals){
                if let Some(at)=obs.observed_object_cell(site){
                    for r in catalog.iter().filter(|r|fits(rules,r.ty,r.traits,C::Occupier)&&r.price<=funds){
                        let Some(q)=super::field_service::purchase_cover(brain,rules,obs,r.ty,site,at,visible)else{continue;};
                        if let Some(p)=native_ready(rules,obs,r.key,q.score().max(1)){
                            products.push(p);
                        }
                    }
                    products.sort_by_key(|p|(Reverse(p.suitability),p.price,p.key));
                    products.truncate(MAX_PRODUCTS);
                }
            }
            Proposal{need,stock_hint,products}
        }else if let Goal::ProtectIncome(site)=need.goal{
            Proposal{need,stock_hint:brain.director.l1.income_guards.get(&site).map_or(0,|s|count(s.len())),products:Vec::new()}
        }else if let Goal::Contest(site)=need.goal{
            Proposal{need,stock_hint:assets.iter().find(|a|a.target==site).map_or(0,|a|a.control_stock),products:Vec::new()}
        }else{
            let hint=if let Goal::Capture(site)=need.goal{
                capture_plan.hints.get(&site).copied().unwrap_or(0)
            }else{stock_hint(brain,rules,obs,need,visible)};
            Proposal{need,stock_hint:hint,products:if scope.production&&need.max_new>0{
                products(brain,rules,obs,need,facts.opening,free,
                    if need.goal==Goal::Muster&&capacity_muster.is_some_and(|p|p.purchase){&growth_catalog}else{&catalog},
                    primary.map(|t|t.1),air.map(|t|t.1),&gaps,mix,pressure,measured_working_income)}
                else{Vec::new()}}
        };
        // If an observed aircraft is still on the producer's footprint,
        // current geometry may not yet quote air fire. Generic proven AA
        // role is allowed for readiness, never as an exact engagement.
        if p.need.goal==Goal::AirDefense&&facts.forecast_only(p.need.goal)&&scope.production
            &&p.need.max_new>0&&air.is_some()&&!p.products.iter().any(|r|r.readiness==Readiness::Ready){
            p.products=products(brain,rules,obs,p.need,facts.opening,free,&catalog,None,None,&gaps,mix,pressure,measured_working_income);
        }
        if p.need.goal==Goal::Foundation(C::Harvester){
            if let Some(bay)=worker_bay{
                p.products.retain_mut(|p|{
                    let Some(ty)=super::supply::exact_type(rules,obs,p.key)else{return false;};
                    let Some(producer)=obs.current_producer(rules,ty)else{return false;};
                    let Some(travel)=super::expand::worker_service_route(brain,rules,obs,ty,bay,producer,visible)else{return false;};
                    // Capital horizon includes first route, but native queue
                    // deadlines still quote the actual base build duration.
                    p.base_ticks=p.base_ticks.map(|t|t.saturating_add(travel));
                    true
                });
            }
        }
        if p.need.goal==Goal::Expansion{
            p.products.retain(|p|expansion_quote.is_some_and(|(key,_)|p.key==key));
        }
        if p.need.goal==Goal::Muster{
            p.stock_hint=facts.existing_line;
            if let Some((front_line,remainder))=parallel{
                p.products.retain(|q|super::supply::exact_type(rules,obs,q.key).is_some_and(|ty|
                    crate::sim::production::category_for_object(ty)!=front_line
                    &&super::procurement::line_available(&brain.procurement,obs,crate::sim::production::category_for_object(ty))
                    &&q.price.saturating_mul(3)<=remainder.max(0) as u64));
                if p.need.max_new>0&&!p.products.is_empty(){
                    log::info!("auto play: ap082_parallel_ready {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"front_line":format!("{front_line:?}"),
                        "after_front":remainder,"threshold":p.need.threshold,"stock":p.stock_hint,
                        "candidates":p.products.iter().map(|c|c.key.type_id.index()).collect::<Vec<_>>() }));
                }
            }
        }
        if matches!(p.need.goal,Goal::Defense|Goal::AirDefense|Goal::Muster|Goal::Rebuild|Goal::Reserve){
            if let Some(report)=brain.director.l1.council.demand(now,p.need.goal)
                .and_then(|d|brain.procurement.supply_report(p.need.goal)
                    .filter(|r|r.current(now,d,p.need))){
                p.stock_hint=report.covered();
            }
        }
        // Hold only a live stock-only open quota on a brief decrease that
        // is already covered by actual allocated usable stock. This cannot
        // authorize a purchase, preserve a removed goal, delay escalation,
        // or replace a changed key/priority/window/authorization.
        // Do not use covered(): pending/free/recovery are not usable stock.
        let raw=p.need.threshold;
        let goal=p.need.goal;
        let old=brain.director.l1.council.records().find(|r|r.need.goal==goal);
        let candidate=old.and_then(|r|{
            let d=brain.director.l1.council.demand(now,goal)?;
            let eligible=stock_downshift_eligible(now,scope,brain.director.l1.council.scope(),
                r,d,p.need,p.stock_hint,brain.procurement.supply_report(goal),
                brain.director.l1.reviews.contains_key(&goal));
            let prior=brain.director.l1.quota_downshift.get(&goal).copied();
            bounded_stock_downshift(now,prior,d.decision,r.need.threshold,raw,eligible)
                .map(|(hold,active)|(hold,active,r.need.threshold,prior))
        });
        if let Some((hold,_,_,_))=candidate{
            // Retain the exhausted window until the actual decision changes
            // or the input ceases to be a decrease. Failed publication must
            // not silently start a second window for the same revision.
            brain.director.l1.quota_downshift.insert(goal,hold);
        }else{
            brain.director.l1.quota_downshift.remove(&goal);
        }
        let held_downshift=candidate.is_some_and(|(_,active,_,_)|active);
        if let Some((hold,true,threshold,prior))=candidate{
            p.need.threshold=threshold;
            // Preserve the existing mandate, but give the portfolio no
            // product candidates for the excess held solely for continuity.
            p.products.clear();
            if prior.is_none_or(|old|old.decision!=hold.decision||old.started!=hold.started)||now%REVIEW_TICKS==0{
                log::info!("auto play: ap102_quota_hold {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"goal":format!("{goal:?}"),
                    "decision":[hold.decision.id.0,hold.decision.revision],
                    "raw":raw,"held":threshold,"started":hold.started,
                    "until":hold.started.saturating_add(QUOTA_DOWNSHIFT_TICKS),
                    "new_purchase":false
                }));
            }
        }
        if scope.production {
            if !held_downshift&&p.need.max_new>0&&p.products.is_empty(){
                bootstrap_trace(obs,p.need,None,"Catalog","NoProductQuote");
            }
            // A building-only or ground-motion prior cannot launch a new
            // speculative technology chain. Direct observed air capability
            // can quote the existing prerequisite path when actually needed.
            if !held_downshift&&(!facts.forecast_only(p.need.goal)
                ||p.need.goal==Goal::AirDefense&&forecast.air>0){
                if let Some(tech)=support(rules,obs,&p,funds){support_steps.push(tech);}
            }
        }
        proposals.push(p);
    }
    if let Some(branch)=branch_proposal(brain,rules,obs,&facts,visible,&catalog,funds){proposals.push(branch);}
    for capacity in capacity_proposals(brain,rules,obs,&facts,visible){
        if !proposals.iter().any(|p|p.need.goal==capacity.need.goal){
            proposals.push(capacity);
        }
    }
    // Keep the exact paid prerequisite visible while its native product
    // occupies the building line. No new approval and no duplicate lab.
    let mut expanding_technology=false;
    for (&goal,plan) in &brain.director.l1.plans{
        let technology=matches!(goal,Goal::Infrastructure{capability:C::LineCombat,..});
        let branch=super::branch_defense::goal_target(goal).is_some();
        let expansion=matches!(goal,Goal::Expansion|Goal::Infrastructure{capability:C::YardMaker,..});
        if !scope.production||(!technology&&!branch&&!expansion&&!matches!(goal,Goal::Foundation(C::InfantryFactory|C::VehicleFactory))){continue;}
        let (flight,delivered)=plan.demand.map_or((false,false),|d|
            brain.procurement.purchase_progress(d,plan.first.1,plan.since,obs));
        if !flight||delivered{continue;}
        expanding_technology|=technology;
        if proposals.iter().any(|p|p.need.goal==goal){continue;}
        if let Some(r)=brain.director.l1.council.records().find(|r|r.need.goal==goal){
            let products=r.candidates.iter().map(|p|Product{readiness:Readiness::Unavailable,..*p}).collect();
            let have=if let Some((id,air))=super::branch_defense::target(r.need){
                let Some(at)=super::branch_defense::subject(brain,rules,obs,id)else{continue;};
                u32::from(super::branch_defense::has_cover(rules,obs,at,air))
            }else if technology{0}else{stock_hint(brain,rules,obs,r.need,visible)};
            proposals.push(Proposal{need:r.need,stock_hint:have,products});
        }
    }
    if !expanding_technology{
        if let Some(chain)=development(brain,rules,obs,&facts,signals,&catalog,funds,existing_total){
            support_steps.push(chain);
        }
    }
    // A prerequisite already demanded as foundation infrastructure is not
    // a second purchase project. Deduplicate exact steps across objectives
    // before allocating budget / AP029 exclusive stock.
    support_steps.sort_by_key(|p|(Reverse(p.first.need.priority),p.first.need.goal));
    // Preserve the root goal and full modeled cost/time of every conditional
    // chain. If the same immediate structure already has a direct proposal,
    // reuse its exact authority rather than purchasing it twice.
    let mut chains=Vec::new();
    for chain in support_steps {
        let step=chain.first.clone();
        let Some(product)=step.products.first().map(|c|c.key)else{continue;};
        if obs.in_production(rules,product.type_id)||obs.own_entities().any(|e|
            e.type_id==product.type_id&&e.health>0&&obs.object_type(rules,e.type_id)
                .is_some_and(|ty|ty.category==product.category)){continue;}
        let standalone=chain.parent==step.need.goal;
        let first=if let Some(p)=proposals.iter().find(|p|!standalone&&p.stock_hint<p.need.threshold&&p.need.max_new>0
            &&p.products.iter().any(|c|c.key==product&&c.readiness==Readiness::Ready)){
            p.need.goal
        }else{
            let goal=step.need.goal;
            if !proposals.iter().any(|p|p.need.goal==goal){proposals.push(step);}
            goal
        };
        chains.push((first,product,chain.parent,chain.root,chain.cost,chain.ticks));
    }
    // Normal current producer or explicit alternate approved by L1. A
    // native-ready product on the wrong island is not a ready delivery.
    let mut producer_rows=BTreeMap::new();
    for proposal in &mut proposals{
        for product in &mut proposal.products{
            if product.readiness!=Readiness::Ready{continue;}
            if let Some(actor)=super::supply::strategic_producer(brain,rules,obs,proposal.need,product.key,visible){
                producer_rows.insert((proposal.need.goal,product.key),actor);
            }else{
                bootstrap_trace(obs,proposal.need,Some(product.key),"Producer","NoAppropriateProducer");
                product.readiness=Readiness::Unavailable;
            }
        }
    }
    apply_portfolio(brain,rules,obs,&facts,&assets,signals,&catalog,funds,&chains,&mut proposals);
    if forecast_air>0||forecast_ground>0||air_count>0{
        let defensive=proposals.iter().filter(|p|matches!(p.need.goal,Goal::Defense|Goal::AirDefense))
            .map(|p|serde_json::json!({"goal":format!("{:?}",p.need.goal),"threshold":p.need.threshold,
                "stock_hint":p.stock_hint,"max_new":p.need.max_new,
                "ready_products":p.products.iter().filter(|r|r.readiness==Readiness::Ready).count(),
                "selected":brain.director.l1.selected_purchases.iter().filter(|(goal,_)|*goal==p.need.goal).count()}))
            .collect::<Vec<_>>();
        log::info!("auto play: ap103_forecast_plan {}",serde_json::json!({"tick":now,"house":obs.house().index(),
            "actual_home_raiders":harmful,"actual_air":air_count,"emergency":emergency,
            "forecast_air":forecast_air,"forecast_ground":forecast_ground,"observed_air":forecast.air,
            "visible_air_target":forecast.air_target,"free":free,"portfolio_funds":funds,"lines":lines,
            "own_miners":signals.harvesters,"own_refineries":signals.refineries,"own_measured_income":signals.income_per_minute,
            "defensive":defensive}));
    }
    // Mark a selected support authorization even before a native receipt.
    // No second purchase tranche in this exact primary window; a rejected
    // ticket is a research result, not permission to spam another.
    for p in brain.director.l1.support.values_mut(){
        if let Some(product)=p.product.filter(|_|!p.paid){
            if brain.director.l1.selected_purchases.contains(&(Goal::SupportFront(p.front),product.key)){
                brain.director.l1.support_purchase_window=Some((p.front,p.started));
                log::info!("auto play: ap048_support_authority {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"front":p.front,"started":p.started,
                    "until":p.until,"product":product.key.type_id.index(),"cost":product.price,
                    "arrival":p.arrival,"target":p.purchase_target,"quantity":1
                }));
            }else{
                // A portfolio rejection must not leave a fictitious gap.
                p.product=None;p.arrival=None;p.purchase_target=None;p.required=count(p.stock.len());
                for proposal in proposals.iter_mut().filter(|r|r.need.goal==Goal::SupportFront(p.front)){
                    proposal.need.threshold=p.required;proposal.need.max_new=0;proposal.products.clear();
                }
            }
        }
    }
    proposals.retain(|p|p.need.threshold>0&&!brain.director.l1.goal_paused(now,p.need.goal));
    brain.director.l1.quota_downshift.retain(|goal,_|scope.forces
        &&proposals.iter().any(|p|p.need.goal==*goal));
    brain.director.l1.support.retain(|_,p|p.required>0);
    let usage=brain.procurement.authorization_usage();
    let chosen_products:BTreeMap<Goal,Provider>=brain.director.l1.selected_purchases.iter().copied().collect();
    let chosen_goals:BTreeSet<Goal>=chosen_products.keys().copied().collect();
    if now%600<REVIEW_TICKS||!brain.director.l1.reviews.is_empty(){
        for p in &proposals{
            if p.need.max_new==0||p.stock_hint>=p.need.threshold{continue;}
            log::info!("auto play: ap069_l1_need {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"goal":format!("{:?}",p.need.goal),
                "threshold":p.need.threshold,"stock_hint":p.stock_hint,"policy_max_new":p.need.max_new,
                "selected":chosen_goals.contains(&p.need.goal),"candidates":p.products.iter().map(|c|
                    serde_json::json!({"type":c.key.type_id.index(),"readiness":format!("{:?}",c.readiness),
                        "cost":c.price,"producer":producer_rows.get(&(p.need.goal,c.key))})).collect::<Vec<_>>()
            }));
        }
    }
    let reports=brain.procurement.supply_reports();
    let purchase_history_from=brain.director.l1.council.mandates().history().sequence();
    let mut changes=brain.director.l1.council.reconcile_portfolio(now,scope,&proposals,funds,&complete,&usage,&chosen_products,reports);
    // Quote/portfolio deferral may suspend a live purchase ceiling without
    // changing the stock decision; record only transitions, not every poll.
    for entry in brain.director.l1.council.mandates().history().entries().rev()
        .take_while(|e|e.sequence>purchase_history_from){
        if let vera20k_skylyn_core::demand::DecisionEvent::PurchaseAvailability{demand,enabled}=&entry.event{
            log::info!("auto play: ap108_purchase_availability {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"decision":[demand.decision.id.0,u64::from(demand.decision.revision),u64::from(demand.slot)],
                "enabled":enabled
            }));
        }
    }
    // Discard state of any superseded decision, including a failed hold on
    // an explicit revision. Never leave a timer on a different mandate.
    let council=&brain.director.l1.council;
    brain.director.l1.quota_downshift.retain(|goal,hold|
        council.demand(now,*goal).is_some_and(|d|d.decision==hold.decision));
    let mut requests=std::mem::take(&mut brain.director.l1.reviews);
    let mut priorities:Vec<_>=proposals.iter().collect();
    priorities.sort_by_key(|p|(Reverse(p.need.priority),p.need.goal));
    for p in priorities{
        let Some(request)=requests.remove(&p.need.goal)else{continue;};
        // Revisions are never silently rebased. A changed mandate is
        // immediately observed by L2; the new post-allocation report can
        // reopen a still-live acquisition on its own exact authority.
        if !brain.director.l1.council.review_identity(p.need.goal,request.expected){
            log::info!("auto play: ap069_review {}",
                serde_json::json!({"tick":now,"house":obs.house().index(),"goal":format!("{:?}",p.need.goal),
                    "reason":format!("{:?}",request.reason),"outcome":"ReobserveCurrent",
                    "expected":[request.expected.id.0,request.expected.revision]}));
            continue;
        }
        // Ordinary exhaustion/blocked requests already woke the fresh L1
        // portfolio and supplied current L2 coverage. Never mint a second
        // allowance by replaying the same escalation after reconciliation.
        if request.reason!=decision::ReviewReason::Deadline{
            log::info!("auto play: ap069_review {}",serde_json::json!({"tick":now,"house":obs.house().index(),
                "goal":format!("{:?}",p.need.goal),"reason":format!("{:?}",request.reason),
                "outcome":if chosen_goals.contains(&p.need.goal){"ReconsideredSelected"}else{"ReconsideredDeferred"}}));
            continue;
        }
        let other=brain.director.l1.council.records().filter(|r|r.need.goal!=p.need.goal
            &&chosen_goals.contains(&r.need.goal)&&r.stock_hint<r.need.threshold
            &&r.decision.is_some_and(|decision|brain.director.l1.council.mandates().requirement(now,
                DemandRef{decision,slot:0}).is_some_and(|row|row.production.is_some())))
            .fold(0u64,|sum,r|sum.saturating_add(decision::remaining_ceiling(r,&usage)));
        let renewed=if request.unallocated>0||request.pending>0||p.need.max_new==0||!chosen_goals.contains(&p.need.goal){
            brain.director.l1.council.renew_duty(now,scope,p,request)
        }else{
            brain.director.l1.council.authorize_review(now,scope,p,request,funds.saturating_sub(other))
        };
        match renewed{
            Ok(change)=>changes.push(change),
            Err(reason)=>log::info!("auto play: ap031_l1_review tick={now} goal={:?} request={:?} rejected={reason:?}",p.need.goal,request.reason),
        }
    }
    for (goal,request) in requests {
        log::info!("auto play: ap031_l1_review tick={now} goal={goal:?} request={:?} rejected=no_live_objective",request.reason);
    }
    // Support quotes were freshly made against the then-current physical
    // parent BEFORE the council publishes the resulting revisions. L1 may
    // explicitly bind that quote to a direct compatible evidence revision
    // in this same review only. This is not a lease or a copied allowance.
    // L2/L3 independently require the retained actual parent members.
    let rebindings:Vec<_>=brain.director.l1.support.iter().filter_map(|(&front,p)|{
        let next=brain.director.l1.council.demand(now,p.parent);
        (next!=Some(p.parent_demand)).then_some((front,p.parent_demand,next.filter(|&next|
            brain.director.l1.council.mandates().stock_continues(now,p.parent_demand,next))))
    }).collect();
    for (front,previous,next) in rebindings{
        if let Some(next)=next{
            if let Some(p)=brain.director.l1.support.get_mut(&front){p.parent_demand=next;}
            log::info!("auto play: ap075_support_dependency {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"front":front,"status":"CompatibleCurrent",
                "previous":[previous.decision.id.0,previous.decision.revision,previous.slot],
                "next":[next.decision.id.0,next.decision.revision,next.slot]
            }));
        }else{
            // Leave the unavailable exact child fail-closed, then request
            // another ordinary L1 review after L2 reconciles the parent.
            brain.director.l1.task_review_dirty=true;
            log::info!("auto play: ap075_support_dependency {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"front":front,"status":"ParentUnavailable",
                "previous":[previous.decision.id.0,previous.decision.revision,previous.slot]
            }));
        }
    }
    // Bind selected sequences to the actual resulting L1 revision, after
    // all review requests have been processed. Never attribute a new order
    // to a merely selected or historical capability.
    let bindings:Vec<_>=brain.director.l1.plans.iter().filter(|(_,p)|
        brain.director.l1.selected_purchases.contains(&p.first))
        .map(|(&root,p)|(root,brain.director.l1.council.demand(now,p.first.0))).collect();
    for (root,demand) in bindings{
        if let Some(p)=brain.director.l1.plans.get_mut(&root){p.demand=demand;}
    }
    // Approval is tied to the resulting exact revision and allowed product.
    // A changed/cleared route is not itself a new purchase authorization.
    let mut approvals=BTreeMap::new();
    for r in brain.director.l1.council.records(){
        let Some(id)=r.decision else{continue;};
        for p in &r.substitutes{
            if !brain.director.l1.council.allows_product(now,DemandRef{decision:id,slot:0},p.product,p.max_price){continue;}
            if let Some(&actor)=producer_rows.get(&(r.need.goal,p.product)){
                approvals.insert((id,p.product),actor);
            }
        }
    }
    for (&(id,p),&producer) in &approvals{
        if brain.director.l1.producers.get(&(id,p))!=Some(&producer){
            log::info!("auto play: ap032_l1_producer tick={now} decision={}:{} product={:?} producer={producer}",id.id.0,id.revision,p);
        }
    }
    brain.director.l1.producers=approvals;
    // Maintenance cannot consume the unused tail of a selected capital
    // sequence. Emergency maintenance still has its own explicit authority.
    brain.director.l1.maintenance=if (!brain.director.l1.selected_purchases.is_empty()||brain.director.l1.tail_hold>0)&&!emergency{None}
        else{maintenance_grant(brain,rules,obs,scope,emergency,economy_stable,free)};
    for change in changes {
        let record=brain.director.l1.council.records().find(|r|r.need.goal==change.goal&&r.decision==change.current);
        let detail=record.map(|r|serde_json::json!({
            "need":format!("{:?}",r.need.key),"threshold":r.need.threshold,"purpose":format!("{:?}",r.need.purpose),
            "priority":r.need.priority,"deadline":r.deadline,"stock_hint":r.stock_hint,"max_new":r.need.max_new,
            "allowance":r.allowance.map(|a|serde_json::json!({"quantity":a.quantity,"total_cost":a.total_cost})),
            "substitutes":r.substitutes.iter().map(|s|serde_json::json!({
                "type_id":s.product.type_id.index(),"category":format!("{:?}",s.product.category),
                "max_price":s.max_price})).collect::<Vec<_>>()
        }));
        log::info!("auto play: ap031_l1_decision {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"goal":format!("{:?}",change.goal),
            "previous":change.previous.map(|d|(d.id.0,d.revision)),
            "current":change.current.map(|d|(d.id.0,d.revision)),
            "cause":format!("{:?}",change.cause),"detail":detail
        }));
    }
    if now%600<REVIEW_TICKS {
        let council=brain.director.l1.council();
        log::info!("auto play: ap031_l1_epoch tick={now} scope={scope:?} objective={objective:?} free={funds} goals={} assets={} breach={breach:?} stalled={} procurement_authority=true",
            council.records().count(),assets.len(),facts.mining_stalled);
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini,rival_arena};
    #[test]
    fn ap111_ready_stock_can_be_leased_and_bound_only_to_the_selected_native_gun(){
        use super::super::{procurement,supply,tasking};
        use crate::sim::{control::brain::Outbox,pathfinding::{PathGrid,zone_map::ZoneGrid}};
        use vera20k_skylyn_core::{budget::Budget,knowledge::initiative::{Value,Window}};
        let (mut sim,rules,arty,tank,target)=supply::ap111_tests::scene();
        let owner=sim.interner.intern("Americans");
        let other=sim.spawn_object("ARTY","Americans",10,19,255,&rules).unwrap();
        let mut grid=PathGrid::new(40,40);
        for y in 0..40{grid.set_blocked(15,y,true);}
        *sim.zone_grid_mut_for_test()=Some(ZoneGrid::following_path_grid(&grid));
        let obs=Observation::new(&sim,owner);
        let mut brain=AssistBrain::new(0xA436);
        brain.rebuild_census(&rules,&obs);
        let n=supply::ap111_tests::need(target);
        let now=obs.tick();
        // Install a one-seat L1 decision in the actual L1 owner. This
        // reproduces the AP106 selected/usable mismatch at the interface;
        // the native geometry and L2 book/assignment are not mocked.
        brain.director.l1.front=Some(initiative_adapter::Front{
            target,phase:initiative_adapter::Phase::Exploit,required:1,
            stock:BTreeSet::from([arty]),provider:None,product:None,quote:None,
            window:Window::new(now,2700),value:Value::default(),score:1,paid:0,
            last_seen:now,unquoted_since:None,
        });
        let scope=Scope{production:obs.production_enabled(),forces:obs.forces_enabled(),
            abilities:obs.abilities_enabled()};
        brain.director.l1.council.reconcile(now,scope,&[Proposal{need:n,stock_hint:1,products:vec![]}],0);
        let demand=brain.director.l1.council.demand(now,n.goal).unwrap();
        let visible:Vec<_>=obs.visible_enemy_entities().collect();
        let selected=brain.census.unit(arty).unwrap();
        let ty=obs.object_type(&rules,selected.type_id).unwrap();
        assert!(fits(&rules,ty,selected.traits,C::LineCombat));
        assert!(!supply::route_from(&brain,&rules,&obs,ty,n,selected.cell));
        assert!(supply::stock_qualified(&brain,&rules,&obs,n,selected,&visible));
        assert!(!supply::stock_qualified(&brain,&rules,&obs,n,brain.census.unit(other).unwrap(),&visible));
        let mut out=Outbox::default();
        let _=procurement::run(&mut brain,&rules,&obs,&visible,
            Budget{free:1000,committed:0,income:None},&mut out);
        let lease=brain.procurement.stock_lease(arty).expect("ready stock has an exact L2 lease");
        assert_eq!(lease.demand,demand);
        assert!(brain.procurement.stock_lease(tank).is_none());
        assert!(brain.procurement.stock_lease(other).is_none());
        tasking::sync(&mut brain,&rules,&obs);
        assert!(brain.tasking.matches_lease(lease));
        assert_eq!(brain.tasking.goal(arty),Some(n.goal));
    }

    #[test]
    fn ap107_native_managed_mine_unlocks_factory_quote_only_after_deposit_evidence(){
        use crate::sim::slave_manager_state::{ManagerState,SlaveManager,SlaveNode,SlaveState,SlaveLink};
        use crate::sim::miner::miner_state::{CargoBale,ResourceType};
        use crate::sim::timer::CdTimer;
        use vera20k_skylyn_core::knowledge::portfolio::{self,Intent,Project,Reject,Situation};
        let rules=RuleSet::from_ini(&clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n[BuildingTypes]\n0=MINE\n[InfantryTypes]\n0=WORK\n\
            [MINE]\nStrength=1000\nFoundation=1x1\nOwner=Americans\nTechLevel=1\nResourceDestination=yes\nEnslaves=WORK\nSlavesNumber=1\nSlaveReloadRate=25\n\
            [WORK]\nStrength=100\nSpeed=4\nSlaved=yes\nStorage=4\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n"
        )).expect("managed mining rules");
        let mut sim=rival_arena(&rules,0xA107);
        sim.intern_rule_type_ids(&rules);sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let rival=sim.interner.intern("Russians");
        let master=sim.spawn_object("MINE","Americans",10,10,255,&rules).expect("master");
        let worker=sim.spawn_object("WORK","Americans",13,10,255,&rules).expect("worker");
        let worker_type=sim.interner.intern("WORK");
        let mut manager=SlaveManager::new(worker_type,[Some(worker)],500,25,0);
        manager.set_for_test(ManagerState::Working,0,
            vec![SlaveNode::for_test(Some(worker),SlaveState::Harvesting,CdTimer::started(0,0))],
            CdTimer::started(0,10));
        sim.substrate.install_slave_manager_record(master,manager);
        sim.entity_mut_for_test(worker).unwrap().set_slave_for_test(SlaveLink::for_test(Some(master),vec![]));
        let mut brain=AssistBrain::new(0xA107);
        // Match the measured AP106 symptom (stock and income, but no
        // ordinary miner receipt). This is a Host fixture, not a replay.
        let signals=Signals{yards:1,refineries:1,harvesters:1,income_per_minute:Some(500),..Signals::default()};
        let quote=Project{first:1u32,first_cost:500,total_cost:500,
            time:TickRange::new(100,200).unwrap(),intent:Intent::EnableProduction,
            utility:400,net_receipts:None,renewable:false,conditional:false};
        let situation=|working_income|Situation{free:10250,working_income,core_danger:false,measured_rate:Some((500,900))};
        {
            let obs=Observation::new(&sim,owner);
            assert_eq!(obs.own_managed_miners(&rules).len(),1);
            assert!(Observation::new(&sim,rival).own_managed_miners(&rules).is_empty());
            super::super::advantage::observe(&mut brain,&rules,&obs);
            let working=initiative_adapter::witnessed_income(&brain,&rules,&obs,signals);
            assert!(!working);
            assert_eq!(portfolio::select(situation(working),&[quote]).evaluations[0].rejection,Some(Reject::IncomeDeadlock));
        }
        let bale=CargoBale{tiberium_type:crate::rules::tiberium_type::TiberiumTypeId(0),resource_type:ResourceType::Ore,value:25};
        sim.entity_mut_for_test(worker).unwrap().set_slave_for_test(SlaveLink::for_test(Some(master),vec![bale;4]));
        sim.session_mut_for_test().set_tick_for_test(15);
        {
            let obs=Observation::new(&sim,owner);
            super::super::advantage::observe(&mut brain,&rules,&obs);
            assert!(super::super::advantage::managed_startup_progress(&brain,&rules,&obs));
            assert!(!initiative_adapter::witnessed_income(&brain,&rules,&obs,signals));
        }
        // Fixture the same native node after a deposit and corroborating
        // actual gross receipt (not a queued production or assumed revenue).
        sim.entity_mut_for_test(worker).unwrap().set_slave_for_test(SlaveLink::for_test(Some(master),vec![]));
        sim.slave_manager_record_mut_for_test(master).unwrap().store_node(0,
            SlaveNode::for_test(Some(worker),SlaveState::Reloading,CdTimer::started(30,25)));
        sim.houses_mut_for_test().get_mut(&owner).unwrap().economy_mut_for_test().add_credits(500);
        sim.session_mut_for_test().set_tick_for_test(30);
        {
            let obs=Observation::new(&sim,owner);
            super::super::advantage::observe(&mut brain,&rules,&obs);
            let working=initiative_adapter::witnessed_income(&brain,&rules,&obs,signals);
            assert!(working);
            assert_eq!(portfolio::select(situation(working),&[quote]).selected,Some(1));
            assert!(!initiative_adapter::witnessed_income(&brain,&rules,&obs,Signals{income_per_minute:Some(0),..signals}));
        }
        // Packing invalidates the cached witness before the next sample.
        sim.slave_manager_record_mut_for_test(master).unwrap().enter(ManagerState::PackingUp,31);
        sim.session_mut_for_test().set_tick_for_test(31);
        let obs=Observation::new(&sim,owner);
        assert!(obs.own_managed_miners(&rules).is_empty());
        assert!(!initiative_adapter::witnessed_income(&brain,&rules,&obs,signals));
    }

    #[test]
    fn ap102_stock_quota_downshift_is_bounded_and_never_delays_growth(){
        use vera20k_skylyn_core::contracts::DecisionId;
        let d=DecisionRef{id:DecisionId(9),revision:2};
        let (first,active)=bounded_stock_downshift(100,None,d,10,8,true).unwrap();
        assert!(active);
        // Further reductions or bouncing below the published count do not
        // renew the window. At 120 ticks L1 must use the raw count.
        for (now,raw) in [(101,6),(160,8),(219,4)]{
            assert_eq!(bounded_stock_downshift(now,Some(first),d,10,raw,true),Some((QuotaDownshift{raw,..first},true)));
        }
        assert_eq!(bounded_stock_downshift(220,Some(first),d,10,8,true),Some((first,false)));
        assert_eq!(bounded_stock_downshift(250,Some(first),d,10,8,true),Some((first,false)));
        for raw in [0,10,12]{
            assert!(bounded_stock_downshift(101,Some(first),d,10,raw,true).is_none());
        }
        // Insufficient fresh usable coverage, live purchase grant, or scope
        // change sets eligible=false in the caller; no stale quota survives.
        assert!(bounded_stock_downshift(101,Some(first),d,10,8,false).is_none());
        let revised=DecisionRef{revision:3,..d};
        let (new,active)=bounded_stock_downshift(101,Some(first),revised,10,8,true).unwrap();
        assert_eq!(new.started,101);assert!(active);
    }

    #[test]
    fn ap102_only_usable_exact_current_stock_can_hold_a_quota(){
        use vera20k_skylyn_core::{decision::NeedKey,demand::Purpose,demand::Progress};
        let scope=Scope{production:true,forces:true,abilities:false};
        let need=Need{goal:Goal::Defense,key:NeedKey{capability:C::Screen,area:Area::Home},
            purpose:Purpose::Defense,threshold:10,max_new:3,priority:119,window:None,requires_forces:true};
        let mut council=Council::<u32>::default();
        let p=Proposal{need,stock_hint:8,products:Vec::new()};
        council.reconcile(0,scope,&[p],0);
        let old=council.records().next().unwrap();
        let demand=council.demand(0,need.goal).unwrap();
        let raw=Need{threshold:8,..need};
        let report=decision::SupplyReport{demand,key:need.key,observed_at:10,
            progress:Progress{threshold:10,usable:8,unallocated:0,pending:0},external:0};
        assert!(stock_downshift_eligible(20,scope,scope,old,demand,raw,8,Some(report),false));
        let pending=decision::SupplyReport{progress:Progress{usable:7,pending:3,
            unallocated:1,..report.progress},external:1,..report};
        assert!(!stock_downshift_eligible(20,scope,scope,old,demand,raw,8,Some(pending),false));
        assert!(!stock_downshift_eligible(131,scope,scope,old,demand,raw,8,Some(report),false));
        assert!(!stock_downshift_eligible(20,scope,scope,old,demand,raw,7,Some(report),false));
        assert!(!stock_downshift_eligible(20,scope,scope,old,demand,raw,8,None,false));
        assert!(!stock_downshift_eligible(20,scope,scope,old,demand,raw,8,Some(report),true));
        let changed=Scope{production:false,..scope};
        assert!(!stock_downshift_eligible(20,changed,scope,old,demand,raw,8,Some(report),false));
        let mut funded=(*old).clone();
        funded.allowance=Some(vera20k_skylyn_core::demand::PurchaseAllowance{quantity:1,total_cost:100});
        assert!(!stock_downshift_eligible(20,scope,scope,&funded,demand,raw,8,Some(report),false));
    }

    #[test]
    fn ap109_native_capacity_quote_uses_current_legal_product_and_single_gap(){
        use vera20k_skylyn_core::{budget::Budget,knowledge::initiative::{Funding,Readiness as MarketReadiness}};
        let rules=RuleSet::from_ini(&clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=FACTORY\n\
            [FACTORY]\nStrength=1000\nWeaponsFactory=yes\nFactory=UnitType\nFoundation=3x3\nOwner=Americans\nTechLevel=1\n\
            [TANK]\nCost=700\nStrength=300\nSpeed=5\nTechLevel=1\nOwner=Americans\nPrimary=Gun\nArmor=heavy\n\
            Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
            [Gun]\nDamage=50\nROF=30\nRange=5\nWarhead=AP\nProjectile=Bullet\n\
            [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
            [Bullet]\nAG=yes\nAA=no\nInviso=yes\n"
        )).expect("ordinary ground production rules");
        let mut sim=crate::sim::arena_fixture::rival_arena_known(&rules,0xA109);
        sim.intern_rule_type_ids(&rules);sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        sim.houses_mut_for_test().get_mut(&owner).unwrap().set_country_for_test(Some(owner));
        sim.houses_mut_for_test().get_mut(&owner).unwrap().economy_mut_for_test().add_credits(26309);
        sim.spawn_object("FACTORY","Americans",10,10,255,&rules).expect("factory");
        let type_id=sim.interner.intern("TANK");
        let key=Provider{category:ObjectCategory::Vehicle,type_id};
        let mut brain=AssistBrain::new(0xA109);
        let evidence=MarketReadiness{sites:2,threats:3,existing:27,unit_cost:700,working_income:true,
            measured_income:true,mobility_gap:false,funding:Funding{free:26309,income_per_900:Some(2760)}};
        let budget=Budget{free:26309,committed:0,income:Some(2760)};
        let ty=rules.object("TANK").unwrap();
        let catalog=[Catalog{ty,key,traits:Traits::of(&rules,ty),price:700,reach:5}];
        {
            let obs=Observation::new(&sim,owner).with_work_scope(true,true,true);
            assert!(native_ready(&rules,&obs,key,1).is_some());
            assert!(fits(&rules,ty,catalog[0].traits,C::LineCombat));
            brain.rebuild_census(&rules,&obs);
            assert_eq!(initiative_adapter::capacity_products(&brain,&rules,&obs,&catalog,evidence,false).0,None);
        }
        for at in (0..=600).step_by(30){
            sim.session_mut_for_test().set_tick_for_test(at);
            let obs=Observation::new(&sim,owner).with_work_scope(true,true,true);
            super::super::investment::observe(&mut brain,&rules,&obs,&budget);
        }
        let obs=Observation::new(&sim,owner).with_work_scope(true,true,true);
        let (threshold,products)=initiative_adapter::capacity_products(&brain,&rules,&obs,&catalog,evidence,false);
        assert_eq!(threshold,Some(28));
        assert_eq!(products,BTreeSet::from([key]));
        assert_eq!(initiative_adapter::capacity_products(&brain,&rules,&obs,&catalog,evidence,true).0,None);
        let off=Observation::new(&sim,owner).with_work_scope(false,true,true);
        assert_eq!(initiative_adapter::capacity_products(&brain,&rules,&off,&catalog,evidence,false).0,None);
    }

    #[test]
    fn ap108_paused_ceiling_does_not_disable_ap102_stock_only_quota_hold(){
        use vera20k_skylyn_core::{decision::NeedKey,demand::{Purpose,Progress}};
        let scope=Scope{production:true,forces:true,abilities:false};
        let need=Need{goal:Goal::Muster,key:NeedKey{capability:C::LineCombat,area:Area::Field},
            purpose:Purpose::ImmediateTask,threshold:10,max_new:1,priority:87,window:None,requires_forces:true};
        let product=Product{key:1u32,price:100,base_ticks:Some(10),suitability:100,readiness:Readiness::Ready};
        let mut council=Council::default();
        let selected=BTreeMap::from([(need.goal,1u32)]);
        council.reconcile_portfolio(0,scope,&[Proposal{need,stock_hint:8,products:vec![product]}],1000,
            &[],&BTreeMap::new(),&selected,&BTreeMap::new());
        let demand=council.demand(0,need.goal).unwrap();
        let stock_only=Need{max_new:0,..need};
        assert!(council.reconcile_portfolio(10,scope,&[Proposal{need:stock_only,stock_hint:8,products:Vec::new()}],
            1000,&[],&BTreeMap::new(),&BTreeMap::new(),&BTreeMap::new()).is_empty());
        let old=council.records().next().unwrap();
        assert!(old.allowance.is_some());
        assert!(council.mandates().requirement(10,demand).unwrap().production.is_none());
        let raw=Need{threshold:8,..stock_only};
        let report=decision::SupplyReport{demand,key:need.key,observed_at:10,
            progress:Progress{threshold:10,usable:8,pending:0,unallocated:0},external:0};
        assert!(stock_downshift_eligible(20,scope,scope,old,demand,raw,8,Some(report),false));
        assert!(!stock_downshift_eligible(20,scope,scope,old,demand,Need{max_new:1,..raw},8,Some(report),false));
    }

    #[test]
    fn ap031_native_director_publishes_and_scope_change_retires_without_waiting() {
        let rules=RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nSpeed=5\n"
        )).expect("synthetic rules");
        let mut sim=rival_arena(&rules,0xA31);
        sim.intern_rule_type_ids(&rules);sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let obs=Observation::new(&sim,owner).with_work_scope(true,true,true);
        let mut brain=AssistBrain::new(0xA31);
        let signals=Signals::default();
        observe(&mut brain,&rules,&obs,signals,&[],1000);
        let goal=Goal::Foundation(C::YardMaker);
        let old=brain.director.l1.council().demand(obs.tick(),goal).expect("recover yard mandate");
        let request=decision::Review{expected:old.decision,reason:decision::ReviewReason::Blocked,
            actual_gap:1,pending:0,unallocated:0};
        assert!(brain.director.l1.request_review(goal,request));
        // Same tick: authority change must not wait for the 120-tick review.
        let off=Observation::new(&sim,owner).with_work_scope(false,false,false);
        observe(&mut brain,&rules,&off,signals,&[],1000);
        assert!(brain.director.l1.council().mandates().requirement(off.tick(),old).is_none());
        assert!(!brain.director.l1.request_review(goal,request));
        assert_eq!(brain.director.l1.council().records().count(),0);
    }

    #[test]
    fn ap051_retail_first_yard_has_a_funded_income_route_without_a_brownout(){
        let Some(rules)=crate::rules::retail_ini_fixture::retail_unlayered_rules()
            else{return;};
        // Exercise both retail producer sides and their shared Power OR
        // group without an already-built plant. No faction-specific policy.
        for (country,yard) in [("Americans","GACNST"),("Russians","NACNST")]{
            let mut sim=rival_arena(&rules,0xA51);
            sim.intern_rule_type_ids(&rules);sim.resolve_type_handles(&rules);
            let owner=sim.interner.intern(country);
            sim.houses_mut_for_test().get_mut(&owner).expect("house").set_country_for_test(Some(owner));
            sim.spawn_object(yard,country,10,10,255,&rules).expect("yard");
            let obs=Observation::new(&sim,owner).with_work_scope(true,true,true);
            let facts=Facts{scope:Scope{production:true,forces:true,abilities:true},
                yard:true,recovery:true,opening:true,..Facts::default()};
            let goals=decision::choose(facts,&[]);
            assert!(!goals.iter().any(|n|n.goal==Goal::Foundation(C::PowerPlant)));
            let need=goals.into_iter().find(|n|n.goal==Goal::Foundation(C::Refinery))
                .expect("first refinery need");
            let catalog=catalog(&rules,&obs);
            let p=Proposal{need,stock_hint:0,
                products:products(&AssistBrain::new(0xA51),&rules,&obs,need,true,10000,&catalog,None,None,&[],Mix::default(),(0,0),false)};
            let chain=support(&rules,&obs,&p,10000).expect("funded conditional refinery route");
            assert_eq!(chain.parent,need.goal);
            assert!(chain.cost<=10000&&chain.ticks>0);
            let first=chain.first.products[0];
            let ty=super::super::supply::exact_type(&rules,&obs,first.key).expect("first product");
            assert_eq!(obs.can_build(&rules,ty,true),CanBuild::Yes);
            assert!(obs.current_producer(&rules,ty).is_some());
            assert!(chain.cost>=first.price+chain.root.price);
            assert!(support(&rules,&obs,&p,first.price.saturating_sub(1)).is_none());
        }
    }

    #[test]
    fn ap031_contest_never_treats_its_own_prize_as_fire_target() {
        let f=Facts{scope:Scope{production:true,forces:true,abilities:true},yard:true,
            refineries:1,active_miners:2,economy_stable:true,..Facts::default()};
        let a=Asset{target:9,kind:AssetKind::Income,own_net:Some(MoneyRange::exact(1000)),
            denial:None,distance:10,entry_candidate:true,risk_known_acceptable:false,contestable:true,control_stock:3,remembered:false,authored:false};
        let n=decision::choose(f,&[a]).into_iter().find(|n|n.goal==Goal::Contest(9)).unwrap();
        assert_eq!(target_for(n,Some(11),Some(12)),None);
        assert_eq!(n.max_new,0);
        assert_eq!(n.key.capability,C::Screen);
    }
}
