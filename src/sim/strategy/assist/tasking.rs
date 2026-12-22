//! AP033 live adapter: L2 lease -> L3 duty -> native step. TaskLedger is the
//! specialist execution journal; the portable Book owns the obligation, not
//! pathfinding, native missions, purchase approval or the player's controls.
use std::collections::{BTreeMap,BTreeSet};
use crate::{rules::ruleset::RuleSet,sim::{control::{Goal,brain::{Outbox,ProposalOwner},
    observation::{EnemyEntity,Engage,Observation}},intern::InternedId}};
use vera20k_skylyn_core::{assignment::{Action,Book,Change,Cohort,Local,Method,Phase,Receipt,Request,Spec,ReviewScope},
    autonomy::{Risk,Step},contracts::{DemandRef,EndReason,TaskId},decision::{Capability,Goal as Strategic},
    execution::{AdvancePolicy,AttackHandoff,HandoffStatus,ApproachWatch,FrontEvidence,FrontMethod,FrontPolicy,FrontWatch,Motion,Progress},
    knowledge::{time::TickRange,region::{HealthTrend,Verdict},initiative::{Assembly,AssemblyWatch},formation,
        cohort as continuity_group,deployment::{self,Leg,Status as FieldStatus},effects::{Activity,Assessment,Policy,Sample,Watch}}};
use super::{AssistBrain,advance::cell_distance,census::{Slot,Unit},orders,safety,
    tasks::{JobEnd,JobKind},tracked::TrackedKind};
type Cell=(u16,u16);
type WorkStep=Step<Action,Method,Local>;
const PERIOD:u64=15;
const LIMIT:usize=128;

/// One physical leg per delegated field actor; another factory receipt does
/// not start, reset or complete it.
#[derive(Debug,Clone,Copy)]
struct FieldLeg{task:TaskId,post:Cell,started:u64,initial_distance:u32,progress:Leg,
    contact:Option<u64>,support:Option<FrontLink>,maneuver:bool,interrupted:bool}
/// An observation of an actual fighting peer, not a new lease or squad owner.
#[derive(Debug,Clone,Copy)]
struct FrontLink{leader:u64,leader_task:TaskId,target:u64,anchor:Cell,target_cell:Cell,
    protective:bool,ready:usize}
// A watch is a local method of an existing duty, not a new task owner.
#[derive(Debug,Clone,Copy)]
struct WatchPost{task:TaskId,asset:u64,cell:Cell,motion:Option<Motion>}
// Diagnostic only; records exact organization work not reconstructed.
#[derive(Debug,Default)]
struct SyncWork{frames:u64,unchanged_frames:u64,rebuild_frames:u64,unchanged_specs:u64,rebuild_specs:u64}
impl SyncWork{
    fn observe(&mut self,obs:&Observation<'_>,unchanged:bool,specs:usize){
        if !obs.decision_profile_enabled(){return;}
        self.frames=self.frames.saturating_add(1);
        if unchanged{
            self.unchanged_frames=self.unchanged_frames.saturating_add(1);
            self.unchanged_specs=self.unchanged_specs.saturating_add(specs as u64);
        }else{
            self.rebuild_frames=self.rebuild_frames.saturating_add(1);
            self.rebuild_specs=self.rebuild_specs.saturating_add(specs as u64);
        }
        if obs.tick()%600==0{
            log::info!("auto play: ap115_organization_work {}",serde_json::json!({
                "tick":obs.tick(),"house":obs.house().index(),"kind":"DutySync","frames":self.frames,
                "unchanged_frames":self.unchanged_frames,"rebuild_frames":self.rebuild_frames,
                "unchanged_specs":self.unchanged_specs,"rebuild_specs":self.rebuild_specs}));
            *self=Self::default();
        }
    }
}
#[derive(Debug,Default)]
pub(super) struct State{
    book:Book,house:Option<InternedId>,sync_work:SyncWork,
    ferry:Option<vera20k_skylyn_core::knowledge::transport::Journey>,
    planned:BTreeMap<u64,(u64,Goal,WorkStep)>,
    pending:BTreeMap<u64,(Goal,Request)>,
    groups:BTreeMap<DemandRef,Cohort>,
    assembly_posts:BTreeMap<DemandRef,Cell>,
    active_pods:BTreeMap<DemandRef,(u64,formation::Pod)>,
    rotations:BTreeMap<u64,(TaskId,continuity_group::Rotation)>,
    pressure:BTreeMap<(DemandRef,u64),Watch>,
    fire_samples:BTreeMap<(DemandRef,u64,u64),Sample>,
    stalemate:Option<(u64,u64)>,
    ineffective:BTreeMap<(u64,u64),u64>,
    // A consumed or revoked objective may leave a living specialist.
    // Scope release is excluded: do not return a human-owned actor.
    returning:BTreeMap<u64,u64>,
    // Temporary availability after L1 retires an assault; never a target or lease.
    field_hold:BTreeMap<u64,(u64,u64)>,
    // Physical outstanding attack from a retired duty. Not an active task,
    // lease, target preference or a grant of authority.
    retired_attacks:BTreeMap<u64,AttackHandoff>,
    coordinated:bool,
    moves:BTreeMap<u64,vera20k_skylyn_core::execution::Motion>,
    recovery:BTreeMap<u64,vera20k_skylyn_core::execution::Recovery>,
    survey_failure_at:BTreeMap<u64,(TaskId,u64)>,
    raid_recovery:BTreeMap<u64,vera20k_skylyn_core::execution::RetryWindow>,
    excluded_post:BTreeMap<u64,Cell>,
    fronts:BTreeMap<DemandRef,FrontWatch>,
    assemblies:BTreeMap<u64,AssemblyWatch>,
    front_moves:BTreeMap<u64,Motion>,
    siege_effect:BTreeMap<u64,(TaskId,u64,Watch,Sample,u64)>,
    front_excluded:BTreeMap<u64,Cell>,
    trends:BTreeMap<u64,HealthTrend>,
    front_veto:BTreeMap<(u64,u64),(TaskId,u64)>,
    local_veto:BTreeMap<(u64,u64),(TaskId,u64)>,
    approaches:BTreeMap<u64,ApproachWatch>,
    approach_retry:BTreeMap<(u64,u64),(TaskId,u64)>,
    capture_retry:BTreeMap<(u64,u64),u64>,
    field_legs:BTreeMap<u64,FieldLeg>,
    field_recent:BTreeMap<u64,(Cell,u64)>,field_retry:BTreeMap<u64,u64>,
    patrol_history:BTreeMap<u64,Vec<(Cell,u64)>>,
    watch_posts:BTreeMap<u64,WatchPost>,watch_excluded:BTreeMap<u64,(Cell,u64)>,
    shelter_stops:BTreeMap<u64,u64>,shelter_moves:BTreeMap<u64,(Cell,u64)>,
}
impl State{
    pub(super) fn matches(&self,actor:u64,goal:Strategic)->bool{
        self.book.get(actor).is_some_and(|d|d.spec.goal==goal)
    }
    pub(super) fn duty_snapshot(&self,actor:u64)->Option<(TaskId,Spec,Phase)>{
        self.book.get(actor).map(|d|(d.id,d.spec,d.phase))
    }
    pub(super) fn mission_id(&self,actor:u64)->Option<u64>{
        self.book.get(actor).map(|d|d.mission.0)
    }
    pub(super) fn matches_lease(&self,lease:vera20k_skylyn_core::demand::StockLease)->bool{
        self.book.get(lease.actor).is_some_and(|d|d.spec.lease==lease)
    }
    /// Diagnostic only; not a second lease or a command receipt.
    pub(super) fn field_post(&self,actor:u64)->Option<Cell>{
        self.field_legs.get(&actor).filter(|l|self.book.get(actor).is_some_and(|d|
            d.id==l.task&&field_objective(d.spec.goal).is_some()&&d.phase!=Phase::AwaitReview)).map(|l|l.post)
            .or_else(||self.watch_posts.get(&actor).filter(|p|self.book.get(actor)
                .is_some_and(|d|d.id==p.task&&d.phase!=Phase::AwaitReview)).map(|p|p.cell))
    }
    /// Diagnostic candidate only: the current native cell and watch sample
    /// determine actual arrival, not the presence of a planned post.
    pub(super) fn watch_asset(&self,actor:u64)->Option<(u64,Cell)>{
        self.watch_posts.get(&actor).filter(|p|self.book.get(actor)
            .is_some_and(|d|d.id==p.task&&d.phase!=Phase::AwaitReview)).map(|p|(p.asset,p.cell))
    }
    pub(super) fn goal(&self,actor:u64)->Option<Strategic>{
        self.book.get(actor).map(|d|d.spec.goal)
    }
    pub(super) fn owns(&self,actor:u64)->bool{self.book.get(actor).is_some()}
    pub(super) fn observed_recovery(&self,target:u64,now:u64)->Option<u64>{
        self.trends.get(&target).and_then(|t|t.recovery90(now))
    }
    pub(super) fn stalemate(&self,now:u64)->Option<u64>{
        self.stalemate.filter(|&(_,until)|now<until).map(|(target,_)|target)
    }
    pub(super) fn rotating(&self,actor:u64)->bool{
        self.rotations.get(&actor).is_some_and(|(task,_)|self.book.get(actor).is_some_and(|d|d.id==*task))
    }
    pub(super) fn active_pod(&self,demand:DemandRef,target:u64)->Option<&formation::Pod>{
        self.active_pods.get(&demand).filter(|(t,_)|*t==target).map(|(_,p)|p)
    }
    pub(super) fn route_waypoint(&self,actor:u64,cell:Cell)->bool{
        self.moves.get(&actor).is_some_and(|m|m.waypoint==cell&&
            self.book.get(actor).is_some_and(|d|d.id==m.task))
    }
    pub(super) fn coordinated(&self)->bool{self.coordinated}
    pub(super) fn count(&self)->usize{self.book.iter().count()}
    pub(super) fn survey_actors(&self)->Vec<u64>{
        self.book.iter().filter(|d|d.contract.objective==Local::Survey)
            .map(|d|d.spec.lease.actor).collect()
    }
    pub(super) fn survey(&self,actor:u64)->bool{
        self.recon_target(actor)==Some(None)
    }
    pub(super) fn release_authorized(&self,lease:vera20k_skylyn_core::demand::StockLease)->bool{
        self.book.release_authorized(lease)
    }
    pub(super) fn released_for_reassignment(&self,actor:u64,live:Option<DemandRef>)->bool{
        self.book.get(actor).is_some_and(|d|live!=Some(d.spec.lease.demand)
            ||self.book.release_authorized(d.spec.lease))
    }
    /// Old identity retained only until L2/L3 synchronize. A host can
    /// defer a duplicate purchase without claiming ready inventory.
    pub(super) fn settling_duty(&self,actor:u64,live:Option<DemandRef>)->Option<(Strategic,TaskId)>{
        let d=self.book.get(actor)?;
        self.released_for_reassignment(actor,live).then_some((d.spec.goal,d.id))
    }
    pub(super) fn review_holds_stock(&self,actor:u64,live:Option<DemandRef>)->bool{
        self.book.get(actor).is_some_and(|d|d.phase==Phase::AwaitReview
            &&live==Some(d.spec.lease.demand)&&!self.book.release_authorized(d.spec.lease))
    }
    /// General survey or the exact L1-requested observation target.
    pub(super) fn recon_target(&self,actor:u64)->Option<Option<u64>>{
        let duty=self.book.get(actor)?;
        if duty.phase==Phase::AwaitReview{return None;}
        match Some(duty.spec.goal){
            Some(Strategic::Survey)=>Some(None),
            Some(Strategic::SurveyAsset(target))=>Some(Some(target)),
            _=>None,
        }
    }
    fn trace_change(&self,now:u64,c:Change){
        let (spec,id,event,reason,previous)=match c{
            Change::Assigned{spec,id}=>(spec,id,"assigned",None,None),
            Change::Retired{spec,id,reason}=>(spec,id,"retired",Some(format!("{reason:?}")),None),
            Change::Rebound{previous,spec,id}=>(spec,id,"rebound",None,Some(previous)),
        };
        log::info!("auto play: ap033_duty {}",serde_json::json!({
            "tick":now,"house":self.house.map(|x|x.index()),"event":event,
            "actor":spec.lease.actor,"lease":spec.lease.id,"task":id.0,
            "decision":[spec.lease.demand.decision.id.0,u64::from(spec.lease.demand.decision.revision),u64::from(spec.lease.demand.slot)],
            "goal":format!("{:?}",spec.goal),"reason":reason,
            "previous_lease":previous.map(|p|p.lease.id),
            "previous_threshold":previous.map(|p|p.threshold),"threshold":spec.threshold,
            "previous_decision":previous.map(|p|[p.lease.demand.decision.id.0,
                u64::from(p.lease.demand.decision.revision),u64::from(p.lease.demand.slot)])}));
    }
    fn retire_fire_evidence(&mut self,actor:u64){
        let affected:BTreeSet<_>=self.fire_samples.keys().filter_map(|&(d,a,t)|
            (a==actor).then_some((d,t))).collect();
        self.fire_samples.retain(|&(_,a,_),_|a!=actor);
        self.pressure.retain(|key,_|!affected.contains(key));
    }
    pub(super) fn release(&mut self,now:u64,actor:u64,reason:EndReason){
        if let Some(c)=self.book.retire(actor,reason){self.trace_change(now,c);}
        self.retire_fire_evidence(actor);self.rotations.remove(&actor);
        self.planned.remove(&actor);self.pending.remove(&actor);self.returning.remove(&actor);self.field_hold.remove(&actor);
        if let Some(h)=self.retired_attacks.remove(&actor){
            log::info!("auto play: ap077_attack_handoff {}",serde_json::json!({
                "tick":now,"house":self.house.map(|x|x.index()),"actor":actor,"old_task":h.retired.0,
                "target":h.target,"status":"ScopeReleased"}));
        }
        self.moves.remove(&actor);self.recovery.remove(&actor);self.raid_recovery.remove(&actor);self.survey_failure_at.remove(&actor);self.excluded_post.remove(&actor);
        self.siege_effect.remove(&actor);self.front_moves.remove(&actor);self.front_excluded.remove(&actor);self.approaches.remove(&actor);
        self.capture_retry.retain(|&(a,_),_|a!=actor);
        self.field_legs.remove(&actor);self.field_recent.remove(&actor);self.field_retry.remove(&actor);self.patrol_history.remove(&actor);
        self.shelter_stops.remove(&actor);self.shelter_moves.remove(&actor);
        self.watch_posts.remove(&actor);self.watch_excluded.remove(&actor);
    }
    pub(super) fn scope_changed(&mut self,now:u64){
        for c in self.book.sync(now,[],false){self.trace_change(now,c);}
        self.planned.clear();self.pending.clear();self.groups.clear();self.assembly_posts.clear();self.active_pods.clear();self.rotations.clear();
        self.pressure.clear();self.fire_samples.clear();self.stalemate=None;self.ineffective.clear();
        self.returning.clear();self.field_hold.clear();self.coordinated=false;
        for (actor,h) in std::mem::take(&mut self.retired_attacks){
            log::info!("auto play: ap077_attack_handoff {}",serde_json::json!({
                "tick":now,"house":self.house.map(|x|x.index()),"actor":actor,"old_task":h.retired.0,
                "target":h.target,"status":"ScopeReleased"}));
        }
        self.moves.clear();self.recovery.clear();self.raid_recovery.clear();self.survey_failure_at.clear();self.excluded_post.clear();
        self.fronts.clear();self.assemblies.clear();self.siege_effect.clear();self.front_moves.clear();self.front_excluded.clear();self.trends.clear();self.front_veto.clear();self.local_veto.clear();self.approaches.clear();self.approach_retry.clear();self.capture_retry.clear();
        self.watch_posts.clear();self.watch_excluded.clear();
        self.field_legs.clear();self.field_recent.clear();self.field_retry.clear();self.patrol_history.clear();self.shelter_stops.clear();self.shelter_moves.clear();
    }
    pub(super) fn receipts(&mut self,now:u64,rows:&[(u64,Goal)],kind:Receipt){
        for &(actor,goal) in rows{
            let Some(&(expected,request))=self.pending.get(&actor)else{continue;};
            if goal!=expected||request.tick!=now{continue;}
            self.pending.remove(&actor);
            if self.book.receipt(now,request,kind){
                log::info!("auto play: ap033_step {}",serde_json::json!({
                    "tick":now,"house":self.house.map(|x|x.index()),"actor":actor,"task":request.task.0,
                    "lease":request.lease,"serial":request.serial,"event":"receipt","result":format!("{kind:?}")}));
            }
        }
    }
    /// Exact raid method suspension, not authority to select another victim.
    /// Deduplicate a job end and a safety observation inside the same wait.
    fn pause_raid(&mut self,now:u64,actor:u64,task:TaskId,reason:EndReason)->bool{
        if !self.book.get(actor).is_some_and(|d|d.id==task&&d.phase!=Phase::AwaitReview
            &&matches!(d.spec.goal,Strategic::Raid(_)|Strategic::Intercept(_))){return false;}
        let window=self.raid_recovery.entry(actor).or_insert_with(||
            vera20k_skylyn_core::execution::RetryWindow::new(task,now));
        if window.task()!=task{*window=vera20k_skylyn_core::execution::RetryWindow::new(task,now);}
        let new_wait=!window.waiting(now);
        if !window.pause(now,120){return false;}
        let until=window.until();
        if !self.book.suspend(now,actor,task){return false;}
        if new_wait{log::info!("auto play: ap076_raid_suspend tick={now} actor={actor} task={} until={until} reason={reason:?}",task.0);}
        true
    }
    /// Pure access failures share the existing bounded L3 recovery owner.
    /// Repeated final reviews of the same native click do not consume
    /// another attempt or extend the original recovery window.
    pub(super) fn pause_capture_access(&mut self,now:u64,actor:u64,target:u64){
        let Some(task)=self.book.get(actor).filter(|d|d.spec.goal==Strategic::Capture(target)
            &&d.phase!=Phase::AwaitReview&&now>=d.retry_at).map(|d|d.id)else{return;};
        let r=self.recovery.entry(actor).or_insert_with(||
            vera20k_skylyn_core::execution::Recovery::new(task,now));
        if r.task!=task{*r=vera20k_skylyn_core::execution::Recovery::new(task,now);}
        if r.exhausted(now){
            self.book.conclude(now,actor,task,EndReason::Unconfirmed,ReviewScope::Actor);
            // L1 may retain this exact duty. Only after its retry_at does
            // a new bounded observation window begin.
            self.recovery.remove(&actor);
        }else{
            self.book.suspend(now,actor,task);
        }
    }

    pub(super) fn outcome(&mut self,now:u64,end:JobEnd){
        let Some(id)=end.job.duty else{return;};
        if let Some(d)=self.book.get(end.actor).filter(|d|d.id==id){
            let continuation=d.continuation(now,end.reason,true,Some(d.spec.lease.demand));
            log::debug!("auto play: ap033_continuation tick={now} actor={} task={} next={continuation:?}",end.actor,id.0);
        }
        if matches!(end.reason,EndReason::NoProgress|EndReason::SafetyBlocked|EndReason::Unconfirmed)
            &&self.book.get(end.actor).is_some_and(|d|d.id==id&&matches!(d.spec.goal,Strategic::Capture(_))){
            if let Some(Strategic::Capture(target))=self.goal(end.actor){
                let until=vera20k_skylyn_core::knowledge::continuity::retry_at(now);
                if let std::collections::btree_map::Entry::Vacant(entry)=self.capture_retry.entry((end.actor,target)){
                    entry.insert(until);
                    log::info!("auto play: ap052_capture_backoff tick={now} actor={} target={target} until={until}",end.actor);
                }
            }
            let retry=self.recovery.entry(end.actor).or_insert_with(||vera20k_skylyn_core::execution::Recovery::new(id,now));
            if retry.task!=id{*retry=vera20k_skylyn_core::execution::Recovery::new(id,now);}
            retry.retry();
            if !retry.exhausted(now)&&self.book.suspend(now,end.actor,id){
                if let Some(m)=self.moves.remove(&end.actor){self.excluded_post.insert(end.actor,m.waypoint);}
                log::info!("auto play: ap041_method_suspend tick={now} actor={} task={} reason={:?}",end.actor,id.0,end.reason);
                return;
            }
        }
        if end.job.kind==JobKind::EconomicRaid&&now.saturating_sub(end.job.assigned_at)<900
            &&matches!(end.reason,EndReason::NoProgress|EndReason::SafetyBlocked|EndReason::Unconfirmed)
            &&self.pause_raid(now,end.actor,id,end.reason){return;}
        if self.book.outcome(now,end.actor,id,end.reason){
            log::info!("auto play: ap033_subtask_end tick={now} actor={} task={} native_job={} reason={:?}",
                end.actor,id.0,end.job.id.0,end.reason);
        }
    }
}

fn spec_for(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->Vec<Spec>{
    let council=brain.director.l1.council();let now=obs.tick();
    let by_demand:BTreeMap<_,_>=council.records().filter_map(|r|
        council.demand(now,r.need.goal).map(|d|(d,r))).collect();
    brain.procurement.stock_leases().filter_map(|lease|{
        let r=by_demand.get(&lease.demand)?;
        if brain.tasking.release_authorized(lease)
            ||!brain.procurement.allows_duty(brain,rules,obs,lease,r.need.goal){return None;}
        let spec=Spec{lease,goal:r.need.goal,deadline:r.deadline,threshold:r.need.threshold};
        let objective=spec.objective()?;
        if !obs.forces_enabled()&&!(obs.production_enabled()&&objective==Local::Deploy){return None;}
        let u=brain.census.unit(lease.actor)?;
        (u.slot!=Slot::Building&&u.controllable()&&obs.owns_object(lease.actor)
            &&!obs.owned_by_hand(lease.actor)&&obs.observed_object_cell(lease.actor).is_some()).then_some(spec)
    }).collect()
}

// No positive permission/receipt is transferred. Exact old task, actor,
// fresh observed target and unexpired constraint are all required.
fn rebind_local_veto(rows:&mut BTreeMap<(u64,u64),(TaskId,u64)>,
    actor:u64,old:TaskId,new:TaskId,now:u64,observed:impl Fn(u64)->bool)->usize{
    let mut count=0;
    for (&(a,target),(task,until)) in rows.range_mut((actor,0)..=(actor,u64::MAX)){
        if a==actor&&*task==old&&now<*until&&observed(target){
            *task=new;count+=1;
        }
    }
    count
}

/// Called after L2 allocation, before individual passes. Stale native task
/// context is removed without reviving an obsolete decision or resetting a
/// paid/held unit. A matching native specialist subtask can be adopted.
pub(super) fn sync(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    let now=obs.tick();let desired=spec_for(brain,rules,obs);
    let mut state=std::mem::take(&mut brain.tasking);
    if state.house.is_some_and(|h|h!=obs.house()){state=State::default();}
    state.house=Some(obs.house());state.planned.clear();
    state.coordinated=obs.forces_enabled()&&brain.director.l1.council().records().any(|r|
        matches!(r.need.goal,Strategic::Muster|Strategic::Attack(_)|Strategic::Breach(_)|Strategic::Contest(_)));
    state.pending.retain(|_,(_,r)|r.tick>=now);state.book.expire_requests(now);
    // spec_for still reads current scope, exact leases, native actor validity
    // and deadline each frame. An unchanged snapshot avoids reconstructing
    // the same Book and looking up the same actors for potential transfers;
    // all expiry, observation and local-state cleanup below still runs.
    let scoped=obs.forces_enabled()||obs.production_enabled();
    let unchanged=state.book.matches_current_snapshot(now,&desired,scoped);
    state.sync_work.observe(obs,unchanged,desired.len());
    let mut continuation=BTreeMap::new();
    let mut stock_continuity=BTreeSet::new();
    let mut quota_resizing=BTreeSet::new();
    let mut stock_before=BTreeMap::new();
    let mandates=brain.director.l1.council().mandates();
    let mut carry:BTreeMap<DemandRef,(DemandRef,u32,BTreeSet<u64>)>=BTreeMap::new();
    if !unchanged{
        for next in &desired{
            if let Some(old)=state.book.get(next.lease.actor).filter(|d|
                d.spec.goal==next.goal&&d.spec!=*next&&d.phase!=Phase::AwaitReview){
                if vera20k_skylyn_core::assignment::stock_mission_continues(next.goal){
                    let actor=next.lease.actor;
                    if !obs.forces_enabled()||!obs.owns_object(actor)||obs.owned_by_hand(actor)
                        ||brain.procurement.stock_lease(actor)!=Some(next.lease)
                        ||old.spec.deadline!=next.deadline
                        ||!mandates.stock_continues(now,old.spec.lease.demand,next.lease.demand){
                        // Equal goal alone is not a continuity contract.
                        continue;
                    }
                    stock_continuity.insert(actor);
                    if mandates.quota_work(now,old.spec.lease.demand,next.lease.demand)
                        .is_some_and(|w|w.previous==old.spec.threshold&&w.next==next.threshold){
                        quota_resizing.insert(actor);
                    }
                    stock_before.insert(actor,(old.mission,old.id,old.spec.lease.id,old.phase,old.retry_at));
                }
                continuation.insert(next.lease.actor,next.goal);
                if old.spec.lease.demand!=next.lease.demand{
                    let entry=carry.entry(next.lease.demand).or_insert_with(||
                        (old.spec.lease.demand,next.threshold,BTreeSet::new()));
                    if entry.0==old.spec.lease.demand{entry.2.insert(next.lease.actor);}
                }
            }
        }
    }
    // Preserve a watch across exact mandate revisions for the same L1
    // window. Revoked targets do not retain an independent L3 task.
    state.assemblies.retain(|&target,w|brain.director.l1.front_assembly(target,now)
        .is_some_and(|(until,_)|until==w.until));
    let continuing:Vec<_>=continuation.keys().filter_map(|&actor|{
        let d=state.book.get(actor)?;
        Some((actor,d.id,state.rotations.get(&actor).copied(),state.moves.get(&actor).copied(),
            state.front_moves.get(&actor).copied(),state.recovery.get(&actor).copied(),
            state.excluded_post.get(&actor).copied(),state.front_excluded.get(&actor).copied(),state.watch_posts.get(&actor).copied(),
            state.watch_excluded.get(&actor).copied(),d.mission))
    }).collect();
    let changes=if unchanged{Vec::new()}else{
        state.book.sync_budgeted(now,desired,scoped,&stock_continuity,&quota_resizing)
    };
    for (actor,(mission,old,old_lease,phase,retry_at)) in stock_before{
        if let Some(next)=state.book.get(actor).filter(|d|d.mission==mission&&d.id!=old){
            log::info!("auto play: ap073_mission_continuity {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":actor,"mission":mission.0,
                "goal":format!("{:?}",next.spec.goal),"previous_task":old.0,"next_task":next.id.0,"previous_lease":old_lease,"next_lease":next.spec.lease.id,
                "previous_phase":format!("{phase:?}"),"next_phase":format!("{:?}",next.phase),
                "previous_retry_at":retry_at,"next_retry_at":next.retry_at
            }));
        }
    }
    for (next,(old,threshold,actors)) in carry{
        if state.book.iter().any(|d|d.spec.lease.demand==next
            &&matches!(d.spec.goal,Strategic::Defense|Strategic::AirDefense)){
            if let Some(at)=state.assembly_posts.get(&old).copied(){state.assembly_posts.insert(next,at);}
        }
        if let Some(cohort)=state.groups.get(&old){
            let mut inherited=Cohort::default();
            inherited.inherit(cohort,&actors,threshold);
            if !inherited.released().is_empty(){
                log::info!("auto play: ap034_cohort_transfer tick={now} from={old:?} to={next:?} members={}",inherited.released().len());
                state.groups.insert(next,inherited);
                if let Some(watch)=state.fronts.get(&old).copied(){state.fronts.insert(next,watch);}
                if let Some(at)=state.assembly_posts.get(&old).copied(){state.assembly_posts.insert(next,at);}
                if let Some((target,mut pod))=state.active_pods.get(&old).cloned(){
                    pod.members.retain(|id|actors.contains(id));
                    if pod.members.len()>=2{state.active_pods.insert(next,(target,pod));}
                }
            }
        }
    }
    for c in changes{
        state.trace_change(now,c);
        match c{
            Change::Rebound{previous,spec,id}=>{
                // No retire/reassign cleanup: retained physical work is
                // sampled normally below and at the next L3 execution.
                // Old request/lease authority cannot cross this boundary.
                state.pending.remove(&spec.lease.actor);
                brain.tracked.tasks.clear_duty_context(spec.lease.actor);
                log::debug!("auto play: ap117_delta tick={now} actor={} task={} previous={} next={}",
                    spec.lease.actor,id.0,previous.threshold,spec.threshold);
            }
            Change::Retired{spec,id,reason}=>{
                let actor=spec.lease.actor;
                if let Some(next)=state.book.get(actor){
                    let old=spec.lease.demand;
                    let new=next.spec.lease.demand;
                    log::info!("auto play: ap072_duty_replace {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":actor,
                        "previous_task":id.0,"next_task":next.id.0,
                        "previous_lease":spec.lease.id,"next_lease":next.spec.lease.id,
                        "previous_decision":[old.decision.id.0,u64::from(old.decision.revision),u64::from(old.slot)],
                        "next_decision":[new.decision.id.0,u64::from(new.decision.revision),u64::from(new.slot)],
                        "previous_goal":format!("{:?}",spec.goal),"next_goal":format!("{:?}",next.spec.goal),
                        "previous_threshold":spec.threshold,"next_threshold":next.spec.threshold,
                        "previous_deadline":spec.deadline,"next_deadline":next.spec.deadline,
                        "retirement_reason":format!("{reason:?}"),
                        "continuation_candidate":continuation.contains_key(&actor)
                    }));
                }
                state.pending.remove(&actor);
                state.watch_posts.remove(&actor);state.watch_excluded.remove(&actor);
                state.moves.remove(&actor);state.recovery.remove(&actor);state.raid_recovery.remove(&actor);state.survey_failure_at.remove(&actor);state.excluded_post.remove(&actor);
                state.siege_effect.remove(&actor);state.front_moves.remove(&actor);state.front_excluded.remove(&actor);state.approaches.remove(&actor);
                state.retire_fire_evidence(actor);state.rotations.remove(&actor);
                brain.tracked.tasks.clear_duty_context(actor);
                if continuation.contains_key(&actor){
                    // Only the new exact duty may admit a new request. The
                    // observed native trip and matching Job may be adopted.
                    log::info!("auto play: ap034_duty_transfer tick={now} actor={actor} goal={:?}",spec.goal);
                    continue;
                }
                state.field_legs.remove(&actor);state.field_recent.remove(&actor);state.field_retry.remove(&actor);state.patrol_history.remove(&actor);
                // Forgetting a software primary does not cancel the host's
                // accepted native Attack. Record only a witnessed matching
                // old exact target or primary, never a guessed hidden order.
                if obs.forces_enabled()&&obs.owns_object(actor)&&!obs.owned_by_hand(actor){
                    if let Some(target)=obs.attack_target(actor){
                        let exact=matches!(spec.goal,Strategic::Attack(t)|Strategic::Breach(t)|Strategic::Raid(t)|Strategic::Intercept(t) if t==target);
                        if (exact||brain.tracked.primary_goal(actor)==Some(Goal::Attack{target}))
                            &&state.retired_attacks.get(&actor).is_none_or(|h|h.target!=target){
                            if let Some(old)=state.retired_attacks.insert(actor,AttackHandoff{retired:id,target}){
                                log::info!("auto play: ap077_attack_handoff {}",serde_json::json!({
                                    "tick":now,"house":obs.house().index(),"actor":actor,"old_task":old.retired.0,
                                    "target":old.target,"status":"NativeChanged"}));
                            }
                            log::info!("auto play: ap077_attack_handoff {}",serde_json::json!({
                                "tick":now,"house":obs.house().index(),"actor":actor,"old_task":id.0,"target":target,"status":"Pending"}));
                        }
                    }
                }
                brain.tracked.forget_primary(actor);
                if matches!(spec.objective(),Some(Local::Survey)){
                    brain.recon.retire_duty(actor,&mut brain.tracked,now);
                    brain.crate_claims.remove(&actor);
                    brain.crate_returns.remove(&actor);
                }
                if let Some(job)=brain.tracked.tasks.get(actor).filter(|j|j.duty==Some(id)){
                    // Never falsely report the capture as ours merely because
                    // it is now owned. Native conversion has its own witness.
                    if job.kind!=JobKind::Yard||!brain.tracked.tasks.yard_result_pending(now,actor,Some(job.last_requested)){
                        brain.tracked.tasks.release_with_reason(actor,reason);
                        brain.tracked.retire_ended_job(actor,job);
                        if job.kind==JobKind::Engineer {
                            if let Some(site)=job.target{brain.asset_ops.aborted(now,actor,site);}
                            brain.specialist_waypoints.remove(&actor);
                        }
                    }
                }
                if obs.forces_enabled()&&obs.owns_object(actor)&&!obs.owned_by_hand(actor)
                    &&(matches!(spec.objective(),Some(Local::Capture(_)|Local::Raid(_)|Local::Assault(_)|Local::Contest(_)|Local::Garrison(_)|Local::ProtectIncome(_)|Local::SupportFront(_)))
                        ||matches!(spec.objective(),Some(Local::Survey))
                        ||field_objective(spec.goal).is_some()
                        ||matches!(spec.objective(),Some(Local::FerryPassenger(_)))&&obs.inside_transport(actor).is_none()
                        ||matches!(spec.objective(),Some(Local::FerryCarrier(_)))&&obs.passengers(actor)==0){
                    state.returning.insert(actor,now.saturating_add(360));
                    if let Some(Local::Assault(target)|Local::SupportFront(target)|Local::Capture(target)
                        |Local::Raid(target)|Local::Contest(target)|Local::Garrison(target)|Local::ProtectIncome(target))=spec.objective(){
                        state.field_hold.insert(actor,(now.saturating_add(300),target));
                    }else if let Strategic::SurveyAsset(target)=spec.goal{
                        state.field_hold.insert(actor,(now.saturating_add(300),target));
                    }
                }
            }
            Change::Assigned{spec,id:_}=>{
                let actor=spec.lease.actor;
                state.returning.remove(&actor);
                state.shelter_stops.remove(&actor);
                if !matches!(spec.goal,Strategic::MobileStandby|Strategic::EngineerStandby|Strategic::Survey|Strategic::SurveyAsset(_)){state.field_hold.remove(&actor);}
                // Old strategic fronts must not also pursue a different target.
                if matches!(spec.objective(),Some(Local::Assault(_)|Local::Contest(_)|Local::Rally|Local::Defense|Local::Raid(_)|Local::Screen(_)|Local::ProtectIncome(_)|Local::SupportFront(_))){
                    super::advance::ordinary::forget_actor(brain,actor);
                }
            }
        }
    }
    // Changes above removed old task-owned journals. Rebind only actual
    // still-continuing physical observations, not command receipts or veto
    // authority. An actor reassigned to a different goal never enters here.
    for (actor,old,rotation,motion,front,recovery,excluded,front_excluded,watch,watch_excluded,mission) in continuing{
        let Some(task)=state.book.get(actor).filter(|d|d.id!=old&&d.phase!=Phase::AwaitReview).map(|d|d.id)else{continue;};
        if !obs.owns_object(actor)||obs.owned_by_hand(actor){continue;}
        if let Some((id,w))=rotation.filter(|(id,_)|*id==old){
            state.rotations.insert(actor,(task,w));
            log::info!("auto play: ap068_handoff {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":actor,"from":id.0,"to":task.0,
                "rotation_started":w.started,"same_goal":true}));
        }
        if let Some(m)=motion.filter(|m|m.task==old&&obs.destination(actor)==Some(m.waypoint)){
            state.moves.insert(actor,m.rebind(task));
        }
        if let Some(m)=front.filter(|m|m.task==old&&obs.destination(actor)==Some(m.waypoint)){
            state.front_moves.insert(actor,m.rebind(task));
        }
        if let Some(r)=recovery.filter(|r|r.task==old){state.recovery.insert(actor,r.rebind(task));}
        if let Some(at)=excluded{state.excluded_post.insert(actor,at);}
        if let Some(at)=front_excluded{state.front_excluded.insert(actor,at);}
        if let Some(leg)=state.field_legs.get_mut(&actor).filter(|leg|leg.task==old){
            leg.task=task;
        }
        // AP092: a watch is physical work, not authority from an obsolete lease.
        // Only the Book-confirmed open mission may inherit it; asset_watch
        // rechecks the current plot, route, safety and new lease on execution.
        // The Book alone confirms a compatible open mission under a fresh
        // lease/contract. Preserve unexpired negative local timing evidence;
        // a new binding cannot erase a live veto or extend its duration.
        if state.book.get(actor).is_some_and(|d|d.mission==mission&&
            vera20k_skylyn_core::assignment::stock_mission_continues(d.spec.goal)){
            let count=rebind_local_veto(&mut state.local_veto,actor,old,task,now,
                |target|obs.visible_enemy_contains(target));
            if count>0{
                log::info!("auto play: ap102_veto_transfer {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":actor,
                    "mission":mission.0,"previous_task":old.0,"task":task.0,"count":count
                }));
            }
        }
        if state.book.get(actor).is_some_and(|d|d.mission==mission&&
            matches!(d.spec.goal,Strategic::Defense|Strategic::MobileStandby|Strategic::Muster)){
            if let Some(mut p)=watch.filter(|p|p.task==old&&obs.owns_object(p.asset)
                &&obs.observed_object_cell(p.asset).is_some()){
                p.task=task;
                p.motion=p.motion.filter(|m|m.task==old&&obs.destination(actor)==Some(m.waypoint))
                    .map(|m|m.rebind(task));
                state.watch_posts.insert(actor,p);
                log::info!("auto play: ap092_watch_transfer {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":actor,"old_task":old.0,
                    "task":task.0,"asset":p.asset,"post":p.cell,"native_match":obs.destination(actor)==Some(p.cell)}));
            }
            if let Some((at,until))=watch_excluded.filter(|(_,until)|now<*until){
                state.watch_excluded.insert(actor,(at,until));
            }
        }
    }
    let current:BTreeSet<_>=state.book.iter().map(|d|d.spec.lease.demand).collect();
    state.groups.retain(|d,_|current.contains(d));
    state.assembly_posts.retain(|d,_|current.contains(d));
    state.active_pods.retain(|d,_|current.contains(d));
    let book=&state.book;
    state.watch_posts.retain(|&actor,p|book.get(actor).is_some_and(|d|d.id==p.task
        &&d.phase!=Phase::AwaitReview&&matches!(d.spec.goal,Strategic::Defense|Strategic::MobileStandby|Strategic::Muster))
        &&obs.owns_object(actor)&&!obs.owned_by_hand(actor)&&obs.owns_object(p.asset)
        &&obs.observed_object_cell(p.asset).is_some());
    state.watch_excluded.retain(|&actor,(_,until)|now<*until&&book.get(actor).is_some());
    state.field_legs.retain(|&actor,leg|book.get(actor).is_some_and(|d|
        d.id==leg.task&&field_objective(d.spec.goal).is_some()&&d.phase!=Phase::AwaitReview)
        &&obs.owns_object(actor)&&!obs.owned_by_hand(actor));
    state.field_recent.retain(|&actor,(_,until)|now<*until&&book.get(actor)
        .is_some_and(|d|field_objective(d.spec.goal).is_some()));
    state.patrol_history.retain(|&actor,history|{
        history.retain(|&(_,until)|now<until);
        !history.is_empty()&&book.get(actor).is_some_and(|d|field_objective(d.spec.goal).is_some())
            &&obs.owns_object(actor)&&!obs.owned_by_hand(actor)
    });
    state.field_retry.retain(|&actor,until|now<*until&&book.get(actor)
        .is_some_and(|d|field_objective(d.spec.goal).is_some()));
    state.shelter_moves.retain(|id,(_,until)|now<*until&&obs.owns_object(*id));
    state.shelter_stops.retain(|id,until|now<*until&&obs.owns_object(*id));
    state.fronts.retain(|d,_|current.contains(d));
    state.trends.retain(|&target,t|obs.visible_enemy_contains(target)&&now.saturating_sub(t.last)<=45);
    let book=&state.book;
    state.rotations.retain(|&actor,(task,_)|book.get(actor).is_some_and(|d|d.id==*task&&d.phase!=Phase::AwaitReview)
        &&obs.owns_object(actor)&&!obs.owned_by_hand(actor));
    state.front_veto.retain(|&(actor,_),(task,until)|now<*until&&book.get(actor).is_some_and(|d|d.id==*task));
    state.local_veto.retain(|&(actor,_),(task,until)|now<*until&&book.get(actor).is_some_and(|d|d.id==*task));
    state.approach_retry.retain(|&(actor,_),(task,until)|now<*until&&book.get(actor).is_some_and(|d|d.id==*task));
    // Keep a physical failure's cooldown across mandate revisions. Manual
    // control, death, satisfaction and expiry remove it.
    state.capture_retry.retain(|&(actor,target),until|now<*until&&obs.owns_object(actor)
        &&!obs.owned_by_hand(actor)&&!obs.owns_object(target));
    state.fire_samples.retain(|(d,actor,target),_|current.contains(d)&&obs.owns_object(*actor)&&!obs.owned_by_hand(*actor)
        &&obs.attack_target(*actor)==Some(*target)&&obs.visible_enemy_contains(*target));
    let observed:BTreeSet<_>=state.fire_samples.keys().map(|(d,_,target)|(*d,*target)).collect();
    state.pressure.retain(|key,_|observed.contains(key));
    state.ineffective.retain(|(actor,_),until|now<*until&&obs.owns_object(*actor));
    state.retired_attacks.retain(|&actor,handoff|{
        let scoped=obs.forces_enabled()&&obs.owns_object(actor)&&!obs.owned_by_hand(actor);
        let target=handoff.target;
        let reauthorized=scoped&&book.get(actor).is_some_and(|d|d.phase!=Phase::AwaitReview
            &&matches!(d.spec.goal,Strategic::Attack(t)|Strategic::Breach(t)|Strategic::Raid(t)|Strategic::Intercept(t) if t==target)
            &&brain.procurement.allows_duty(brain,rules,obs,d.spec.lease,d.spec.goal));
        let status=handoff.observe(scoped,obs.attack_target(actor),reauthorized);
        if status!=HandoffStatus::Pending{
            log::info!("auto play: ap077_attack_handoff {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":actor,"old_task":handoff.retired.0,"target":target,
                "status":format!("{status:?}")}));
        }
        status==HandoffStatus::Pending
    });
    state.returning.retain(|&id,until|now<*until&&obs.owns_object(id)&&!obs.owned_by_hand(id));
    state.field_hold.retain(|&id,(until,_)|now<*until&&obs.owns_object(id)&&!obs.owned_by_hand(id));
    let stale:Vec<_>=brain.tracked.tasks.entries().filter(|(actor,job)|
        job.kind==JobKind::Engineer&&job.target.is_some_and(|id|!obs.owns_object(id))
            &&!state.matches(*actor,Strategic::Capture(job.target.unwrap()))
            &&!obs.owned_by_hand(*actor)).collect();
    for (actor,job) in stale{
        brain.tracked.tasks.release_with_reason(actor,EndReason::Superseded);
        brain.tracked.retire_ended_job(actor,job);
        if let Some(site)=job.target{brain.asset_ops.aborted(now,actor,site);}
        if obs.forces_enabled(){state.returning.insert(actor,now.saturating_add(360));}
    }
    let context=state.book.iter().filter(|d|d.phase!=Phase::AwaitReview).map(|d|(d.spec.lease.actor,(d.spec,d.id))).collect();
    brain.tracked.tasks.set_duty_context(now,context);
    for d in state.book.iter().filter(|d|d.phase!=Phase::AwaitReview){
        brain.procurement.trace_field_binding(rules,obs,d.spec.lease,d.id,d.spec.goal);
    }
    brain.tasking=state;
}
fn step(action:Action,local_goal:Local,method:Method)->WorkStep{
    Step{action,local_goal,method,extra_cost:0,risk:Risk::Low}
}
fn propose(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    actor:u64,kind:TrackedKind,target:Option<u64>,cell:Option<Cell>,goal:Goal,work:WorkStep)->bool{
    let now=obs.tick();
    let allowed=brain.tasking.book.get(actor).zip(brain.procurement.stock_lease(actor))
        .is_some_and(|(d,l)|d.allows(now,l,obs.forces_enabled()||obs.production_enabled(),work)
            &&(now>=d.retry_at||work.method==Method::Safety));
    if !allowed{return false;}
    let asked=orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,actor,kind,target,cell,goal);
    if asked||(work.method==Method::Safety&&goal==Goal::Stop
        &&orders::admits(rules,obs,actor,&goal)&&out.want(actor,0,goal)){
        if let Some(d)=brain.tasking.book.get(actor){
            if out.claim_winner(actor,goal,ProposalOwner::Duty(d.id.0)){
                brain.tracked.tag_pending_owner(now,actor,goal,ProposalOwner::Duty(d.id.0));
                brain.tasking.planned.insert(actor,(now,goal,work));return true;
            }
        }
        false
    }else{false}
}
fn home(brain:&AssistBrain)->Option<Cell>{brain.census.rally.or(brain.census.base_cell)}
// Fragile natural infantry must not pursue a native crusher even if a
// mod gives it a nominal compatible weapon. Other actors keep current rules.
fn fragile_scout(rules:&RuleSet,obs:&Observation<'_>,actor:u64)->bool{
    obs.owns_object(actor)&&obs.entity_type(rules,actor).is_some_and(|t|
        t.category==crate::rules::object_type::ObjectCategory::Infantry&&t.natural&&t.not_human)
}
fn local_fire(rules:&RuleSet,obs:&Observation<'_>,actor:u64,target:u64)->bool{
    if super::siege_work::missile_launcher(rules,obs,actor){
        return super::siege_work::value(rules,obs,target).is_some()&&obs.can_hurt(rules,actor,target)
            &&obs.engage(rules,actor,target)==Engage::Ready;
    }
    obs.visible_enemy_contains(target)&&obs.is_hostile(target)&&obs.can_contribute_attack(rules,actor,target)
        &&!(fragile_scout(rules,obs,actor)&&obs.crushes(rules,target,actor))
        &&obs.engage(rules,actor,target)==Engage::Ready
}
fn safe_post(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,anchor:Cell,
    visible:&[EnemyEntity])->Option<Cell>{
    // Spread actual rally positions; no shared magic cell and no direct
    // click inside a building footprint. Stable identity breaks ties.
    let offsets=[(0,0),(2,0),(0,2),(-2,0),(0,-2),(3,3),(-3,3),(3,-3),(-3,-3)];
    let first=u.entity_id as usize%offsets.len();
    (0..offsets.len()).filter_map(|n|{
        let (dx,dy)=offsets[(n+first)%offsets.len()];
        let x=u16::try_from(i32::from(anchor.0)+dx).ok()?;
        let y=u16::try_from(i32::from(anchor.1)+dy).ok()?;
        let at=(x,y);
        (obs.is_ground_walkable(x,y)&&orders::reachable(rules,obs,u.entity_id,at)
            &&safety::safe_attack_leg(rules,obs,u,at,visible)).then_some(at)
    }).next().or_else(||home(brain).filter(|&at|orders::reachable(rules,obs,u.entity_id,at)
        &&safety::safe_attack_leg(rules,obs,u,at,visible)))
}
fn shelter(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,u:&Unit,
    visible:&[EnemyEntity],bound:bool){
    let id=u.entity_id;
    if !u.controllable()||obs.owned_by_hand(id)||out.ordered_this_frame(id)
        ||brain.census.factory_handoffs.contains_key(&id)||obs.inside_transport(id).is_some(){return;}
    // A still-valid withdrawal is already doing the required work.
    // Do not restart a moving retreat each time another owner samples it.
    if obs.destination(id).is_some_and(|at|cell_distance(u.cell,at)>1
        &&safety::withdrawal_leg_safe(rules,obs,u,at,visible))
        &&brain.tasking.shelter_moves.get(&id).is_some_and(|&(at,until)|
            obs.tick()<until&&obs.destination(id)==Some(at)){return;}
    let rear=home(brain).unwrap_or(u.cell);
    let exposed=!safety::safe_attack_leg(rules,obs,u,u.cell,visible);
    let post=if exposed{safety::local_reset_post(rules,obs,u,visible,rear)}
        else if cell_distance(u.cell,rear)>8{safe_post(brain,rules,obs,u,rear,visible)}else{None};
    let goal=post.filter(|&p|cell_distance(u.cell,p)>1).map_or_else(||{
        if u.in_service()||obs.attack_target(id).is_some()||obs.own_destination_object(id).is_some()
            ||obs.destination(id).is_some_and(|p|cell_distance(u.cell,p)>1){
            Some(Goal::Stop)
        }else{None}
    },|cell|Some(Goal::Move{cell}));
    let Some(goal)=goal else{return;};
    if matches!(goal,Goal::Move{cell} if obs.destination(id)==Some(cell)){return;}
    if goal==Goal::Stop&&brain.tasking.shelter_stops.get(&id).is_some_and(|&until|obs.tick()<until){return;}
    // An old capture/attack/retreat primary must not silently resume after
    // returning to base. A tactical escape is still reviewed by native safety.
    if matches!(goal,Goal::Stop|Goal::Move{..}){brain.tracked.forget_primary(id);}
    let (kind,cell,action)=match goal{
        Goal::Move{cell}=>(if exposed{TrackedKind::Avoid}else{TrackedKind::Move},Some(cell),Action::Move),
        _=>(TrackedKind::Guard,None,Action::Stop),
    };
    if bound{
        if propose(brain,rules,obs,out,id,kind,None,cell,goal,step(action,Local::Shelter,Method::Safety)){
            if goal==Goal::Stop{brain.tasking.shelter_stops.insert(id,obs.tick().saturating_add(90));}
            if let Goal::Move{cell}=goal{brain.tasking.shelter_moves.insert(id,(cell,obs.tick().saturating_add(120)));}
        }
    }else{
        // Only standard recovery of an actual retired/unallocated actor, not
        // a substitute economic objective or new expenditure.
        let _=orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,kind,None,cell,goal);
    }
}
/// Retired or blocked forces may preserve a *currently safe* local position
/// for the next L1 review rather than automatically march all the way home.
/// No new combat objective, local preview of future routes, or spending.
pub(super) fn safe_standby_position(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    u:&Unit,visible:&[EnemyEntity])->bool{
    obs.forces_enabled()&&u.health_permille>=650&&super::regional_advantage::usable(brain,obs,u)
        &&obs.is_cell_visible(u.cell.0,u.cell.1)
        &&if u.traits.engineer{
            !brain.safety.specialist_returning(u.entity_id)
                &&safety::engineer_leg_safe(brain,rules,obs,u.entity_id,u.cell,u.cell,visible)
        }else{safety::safe_attack_leg(rules,obs,u,u.cell,visible)}
}
fn safe_field_hold(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    u:&Unit,visible:&[EnemyEntity],bound:bool,obsolete:Option<u64>)->bool{
    let id=u.entity_id;
    // Capture itself counts as a service, but an explicitly retired
    // capture may need a local Stop. Never interrupt another service.
    let safe_retired_capture=u.traits.engineer&&safety::native_capture_target(obs,u).is_some()
        &&obs.forces_enabled()&&u.controllable()&&!obs.owned_by_hand(id)&&u.health_permille>=650
        &&!brain.census.factory_handoffs.contains_key(&id)&&obs.inside_transport(id).is_none()
        &&!brain.tasking.rotating(id)&&!brain.safety.specialist_returning(id)
        &&obs.is_cell_visible(u.cell.0,u.cell.1)
        &&safety::engineer_leg_safe(brain,rules,obs,id,u.cell,u.cell,visible);
    if !safe_retired_capture&&!safe_standby_position(brain,rules,obs,u,visible){return false;}
    if out.ordered_this_frame(id){return true;}
    if obs.attack_target(id).is_some_and(|t|Some(t)!=obsolete&&local_fire(rules,obs,id,t)
        &&obs.can_hurt(rules,t,id)&&obs.engage(rules,t,id)==Engage::Ready){return true;}
    if obs.attack_target(id).is_some()||obs.own_destination_object(id).is_some()||obs.destination(id).is_some_and(|at|cell_distance(u.cell,at)>1){
        if brain.tasking.shelter_stops.get(&id).is_some_and(|&until|obs.tick()<until){return true;}
        brain.tracked.forget_primary(id);
        let sent=if bound{
            propose(brain,rules,obs,out,id,TrackedKind::Guard,None,None,Goal::Stop,
                step(Action::Stop,Local::Shelter,Method::Safety))
        }else{
            orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                TrackedKind::Guard,None,None,Goal::Stop)
        };
        // The order remains a proposal, not observed completion.
        // A refused local Stop grants no authority for a homeward move.
        if !sent{return u.traits.engineer;}
        brain.tasking.shelter_stops.insert(id,obs.tick().saturating_add(90));
    }
    if obs.tick()%60==0{
        log::info!("auto play: ap047_field_hold {}",serde_json::json!({
            "tick":obs.tick(),"house":obs.house().index(),"actor":id,"cell":u.cell,"bound":bound
        }));
    }
    true
}
fn front_review_hold(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    u:&Unit,visible:&[EnemyEntity]){
    let obsolete=brain.tasking.goal(u.entity_id).and_then(|g|match g{
        Strategic::Attack(id)|Strategic::Breach(id)|Strategic::SupportFront(id)=>Some(id),_=>None});
    if !safe_field_hold(brain,rules,obs,out,u,visible,true,obsolete){
        shelter(brain,rules,obs,out,u,visible,true);
    }
}
/// Send every pending terminal outcome before the next L1 strategy pass.
/// Only a successful exact acknowledgement clears it. No generic fallback
/// rewrites the first reason into Unconfirmed.
pub(super) fn flush_reviews(brain:&mut AssistBrain,obs:&Observation<'_>){
    let now=obs.tick();
    if !obs.forces_enabled()&&!obs.production_enabled(){return;}
    let notices:Vec<_>=brain.tasking.book.pending_reviews().take(LIMIT).collect();
    for n in notices{
        let deploy=matches!(n.goal,Strategic::Expansion|Strategic::Foundation(Capability::YardMaker));
        if obs.owned_by_hand(n.lease.actor)||!obs.forces_enabled()&&!(obs.production_enabled()&&deploy){
            continue;
        }
        let other_live=brain.tasking.book.iter().any(|d|d.spec.lease.demand==n.lease.demand
            &&d.spec.lease.actor!=n.lease.actor&&d.phase!=Phase::AwaitReview
            &&brain.procurement.stock_lease(d.spec.lease.actor)==Some(d.spec.lease)
            &&obs.owns_object(d.spec.lease.actor)&&!obs.owned_by_hand(d.spec.lease.actor)
            &&obs.observed_object_cell(d.spec.lease.actor).is_some()
            &&brain.census.unit(d.spec.lease.actor).is_some_and(|u|u.controllable()&&u.health_permille>=400
                &&!brain.tasking.rotating(u.entity_id)
                &&(!matches!(n.goal,Strategic::Attack(_)|Strategic::Breach(_)|Strategic::Muster|Strategic::Rebuild
                    |Strategic::Defense|Strategic::AirDefense)||u.health_permille>=550&&!u.in_service())));
        let disposition=super::procurement::review_task(brain,now,n,other_live);
        let acknowledged=disposition.is_some_and(|d|brain.tasking.book.acknowledge_review(n,d));
        if acknowledged||now%60==0{
            log::info!("auto play: ap064_duty_review {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":n.lease.actor,
                "task":n.task.0,"lease":n.lease.id,
                "decision":[n.lease.demand.decision.id.0,u64::from(n.lease.demand.decision.revision),u64::from(n.lease.demand.slot)],
                "goal":format!("{:?}",n.goal),"reason":format!("{:?}",n.reason),
                "scope":format!("{:?}",n.scope),"observed_at":n.observed_at,
                "other_live":other_live,"acknowledged":acknowledged,
                "disposition":disposition.map(|d|format!("{d:?}"))
            }));
            log::info!("auto play: ap033_task_review tick={now} actor={} task={} goal={:?} reason={:?} l1={acknowledged}",
                n.lease.actor,n.task.0,n.goal,n.reason);
        }
    }
}
fn blocked(brain:&mut AssistBrain,now:u64,actor:u64,reason:EndReason){
    let Some((id,spec))=brain.tasking.book.get(actor).map(|d|(d.id,d.spec))else{return;};
    let scope=if matches!(reason,EndReason::TargetChanged|EndReason::EffectObserved){
        ReviewScope::Objective
    }else{ReviewScope::Actor};
    if matches!(spec.goal,Strategic::Capture(_)|Strategic::BridgeRepair(_)|Strategic::Raid(_)
        |Strategic::Intercept(_)|Strategic::Attack(_)|Strategic::Breach(_)|Strategic::Contest(_)
        |Strategic::Garrison(_)|Strategic::ProtectIncome(_)|Strategic::SupportFront(_)|Strategic::SurveyAsset(_)){
        brain.tasking.book.conclude(now,actor,id,reason,scope);
    }else{
        brain.tasking.book.outcome(now,actor,id,reason);
    }
}
/// A failed chosen observation method or a completed bounded candidate
/// search is evidence of a method problem, not proof that the site cannot
/// be observed. General survey never terminates on a single local failure.
pub(super) fn survey_method_failed(brain:&mut AssistBrain,now:u64,actor:u64){
    let Some(task)=brain.tasking.book.get(actor).filter(|d|d.phase!=Phase::AwaitReview
        &&matches!(d.spec.goal,Strategic::SurveyAsset(_))).map(|d|d.id)else{return;};
    if brain.tasking.survey_failure_at.get(&actor)==Some(&(task,now)){return;}
    brain.tasking.survey_failure_at.insert(actor,(task,now));
    let recovery=brain.tasking.recovery.entry(actor).or_insert_with(||
        vera20k_skylyn_core::execution::Recovery::new(task,now));
    if recovery.task!=task{*recovery=vera20k_skylyn_core::execution::Recovery::new(task,now);}
    recovery.retry();
    if recovery.exhausted(now){blocked(brain,now,actor,EndReason::Unconfirmed);}
}
/// Exact objective postconditions are observations, not native order
/// receipts. An owned site may have been captured by another engineer.
pub(super) fn observe_conclusions(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    if !obs.forces_enabled(){return;}
    let now=obs.tick();
    let done:Vec<_>=brain.tasking.book.iter().filter(|d|d.phase!=Phase::AwaitReview
        &&!obs.owned_by_hand(d.spec.lease.actor)&&obs.owns_object(d.spec.lease.actor))
        .filter_map(|d|{
            let reason=match d.spec.goal{
                Strategic::Capture(target)|Strategic::Contest(target) if obs.owns_object(target)=>EndReason::TargetChanged,
                Strategic::BridgeRepair(target) if obs.visible_bridge_needs_repair(rules,target)==Some(false)=>EndReason::TargetChanged,
                Strategic::SurveyAsset(target) if obs.current_contact(rules,target).is_some()
                    ||obs.owns_object(target)||obs.initial_map_intel().is_some_and(|map|map.buildings.iter().any(|b|
                        b.site.entity_id==target&&obs.is_cell_visible(b.site.cell.0,b.site.cell.1)))=>EndReason::EffectObserved,
                Strategic::Raid(target) if obs.visible_enemy_contains(target)&&obs.is_hostile(target)
                    &&obs.has_parasite(target)=>if obs.visible_parasite_source(target)==Some(d.spec.lease.actor){
                        EndReason::EffectObserved
                    }else{EndReason::TargetChanged},
                Strategic::Attack(target)|Strategic::Breach(target)|Strategic::Intercept(target)
                    |Strategic::Raid(target) if obs.owns_object(target)
                        ||obs.current_contact(rules,target).is_some()&&!obs.is_hostile(target)=>EndReason::TargetChanged,
                Strategic::ProtectIncome(target) if !obs.owns_object(target)=>EndReason::TargetChanged,
                _=>return None,
            };
            Some((d.spec.lease.actor,d.id,reason))
        }).take(LIMIT).collect();
    for (actor,task,reason) in done{
        brain.tasking.book.conclude(now,actor,task,reason,ReviewScope::Objective);
    }
}
/// Recover a temporary method failure without rewriting the economic
/// objective. Only actual effect or a bounded unresolved failure ends it.
fn capture_wait(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    u:&Unit,visible:&[EnemyEntity],reason:EndReason){
    let id=u.entity_id;let now=obs.tick();
    let Some(task)=brain.tasking.book.get(id).map(|d|d.id)else{return;};
    let r=brain.tasking.recovery.entry(id).or_insert_with(||vera20k_skylyn_core::execution::Recovery::new(task,now));
    if r.task!=task{*r=vera20k_skylyn_core::execution::Recovery::new(task,now);}
    if r.exhausted(now){blocked(brain,now,id,reason);}else{
        brain.tasking.book.suspend(now,id,task);
        if now%60==0{log::info!("auto play: ap041_method_wait tick={now} actor={id} task={} reason={reason:?}",task.0);}
    }
    capture_wait_position(brain,rules,obs,out,u,visible);
}

fn capture_wait_position(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    u:&Unit,visible:&[EnemyEntity]){
    let id=u.entity_id;let now=obs.tick();
    if u.in_service()&&safety::native_capture_target(obs,u).is_none(){return;}
    if brain.safety.specialist_returning(id)||!safety::engineer_leg_safe(brain,rules,obs,id,u.cell,u.cell,visible){
        shelter(brain,rules,obs,out,u,visible,true);
    }else if obs.destination(id).is_some_and(|at|cell_distance(u.cell,at)>1)
        ||safety::native_capture_target(obs,u).is_some(){
        // A native destination equal to current position is not evidence of
        // moving. Avoid issuing Stop every 15 ticks at an arrived waypoint.
        if !out.ordered_this_frame(id)&&brain.tasking.shelter_stops.get(&id).is_none_or(|&until|now>=until){
            if propose(brain,rules,obs,out,id,TrackedKind::Guard,None,None,Goal::Stop,
                step(Action::Stop,Local::Shelter,Method::Safety)){
                brain.tasking.shelter_stops.insert(id,now.saturating_add(90));
            }
        }
    }
}

/// Shared L4 movement sampling. Only the native current destination can
/// renew a travel method; a proposal or a different trip cannot.
fn observe_motion(obs:&Observation<'_>,u:&Unit,motion:&mut Motion,paused:bool)->Progress{
    let now=obs.tick();let actor=u.entity_id;
    let matching=obs.destination(actor)==Some(motion.waypoint);
    let progress=motion.observe_native(now,u.cell,matching,paused);
    if progress==Progress::Stalled{
        log::info!("auto play: ap076_motion {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"actor":actor,"task":motion.task.0,
            "waypoint":motion.waypoint,"cell":u.cell,"native_match":matching,"status":"Stalled"}));
    }
    progress
}

fn capture_detour(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    u:&Unit,target:u64,site:Cell,visible:&[EnemyEntity])->bool{
    use vera20k_skylyn_core::{execution::{Motion,Progress,Recovery},knowledge::time::TickRange};
    let id=u.entity_id;let now=obs.tick();
    let Some(task)=brain.tasking.book.get(id).map(|d|d.id)else{return false;};
    if let Some(mut motion)=brain.tasking.moves.remove(&id).filter(|m|m.task==task){
        let post=motion.waypoint;
        let current_safe=safety::engineer_leg_safe(brain,rules,obs,id,u.cell,post,visible);
        match observe_motion(obs,u,&mut motion,false){
            Progress::Reached=>{brain.tasking.excluded_post.remove(&id);}
            Progress::Stalled=>{
                brain.tasking.excluded_post.insert(id,post);
                let r=brain.tasking.recovery.entry(id).or_insert_with(||Recovery::new(task,now));r.retry();
                brain.tracked.void(id,TrackedKind::Move);
                log::info!("auto play: ap041_route_stall tick={now} actor={id} task={} target={target} waypoint={post:?}",task.0);
            }
            _ if current_safe=>{
                brain.tasking.moves.insert(id,motion);
                if obs.destination(id)!=Some(post)&&!out.ordered_this_frame(id)&&!u.in_service(){
                    let _=propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(post),
                        Goal::Move{cell:post},step(Action::Move,Local::Capture(target),Method::Local));
                }
                return true;
            }
            _=>{brain.tasking.excluded_post.insert(id,post);}
        }
    }
    if brain.tasking.recovery.get(&id).is_some_and(|r|r.exhausted(now)){return false;}
    if out.ordered_this_frame(id)||u.in_service(){return true;}
    let posts=orders::building_perimeter(rules,obs,target);
    let Some((post,path_cost))=super::action_tools::capture_detour(&brain.safety,rules,obs,u,&posts,visible,
        brain.tasking.excluded_post.get(&id).copied())else{return false;};
    if !safety::engineer_leg_safe(brain,rules,obs,id,u.cell,post,visible){return false;}
    let goal=Goal::Move{cell:post};
    // Need not rely on an old still-pending Capture order.
    if propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(post),goal,
        step(Action::Move,Local::Capture(target),Method::Local)){
        let eta=obs.object_type(rules,u.type_id).and_then(|t|super::action_tools::travel_time(t,u.cell,post))
            .unwrap_or(TickRange::exact(240));
        brain.tasking.moves.insert(id,Motion::new(task,now,u.cell,post,eta));
        brain.tracked.tasks.claim_requested(now,id,JobKind::Engineer,Some(target),Some(site),u.cell,goal);
        log::info!("auto play: ap041_route_step tick={now} actor={id} task={} target={target} waypoint={post:?} known_cost={path_cost}",task.0);
        return true;
    }
    false
}

/// An authored/remembered location is a navigation hypothesis. A standing
/// native Move without observed progress cannot keep this method alive.
fn authored_approach(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    u:&Unit,target:u64,kind:JobKind,visible:&[EnemyEntity])->bool{
    let id=u.entity_id;let now=obs.tick();
    let Some(task)=brain.tasking.book.get(id).map(|d|d.id)else{return false;};
    if brain.safety.specialist_returning(id){return false;}
    if let Some(mut m)=brain.tasking.moves.remove(&id).filter(|m|m.task==task){
        let valid=brain.asset_intel.hypothesis(rules,obs,target).is_some()
            &&orders::reachable(rules,obs,id,m.waypoint)
            &&safety::engineer_leg_safe(brain,rules,obs,id,u.cell,m.waypoint,visible);
        match observe_motion(obs,u,&mut m,brain.tracked.held(now,id)||u.in_service()){
            Progress::Reached if valid&&super::asset_intel::is_staging_post(
                &brain.asset_intel,rules,obs,u,target,m.waypoint)=>{
                // A reached, strictly advancing waypoint is progress, not
                // one of the three failure attempts. Keep the same duty.
                brain.tracked.void(id,TrackedKind::Move);
                brain.tasking.recovery.remove(&id);
                brain.tasking.excluded_post.remove(&id);
                log::info!("auto play: ap120_capture_approach {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"site":target,
                    "event":"stage_reached","post":m.waypoint,"authored":true
                }));
            }
            Progress::Reached|Progress::Stalled=>{
                brain.tasking.excluded_post.insert(id,m.waypoint);
                brain.tracked.void(id,TrackedKind::Move);
                brain.tasking.recovery.entry(id).or_insert_with(||
                    vera20k_skylyn_core::execution::Recovery::new(task,now)).retry();
            }
            _ if valid=>{
                let at=m.waypoint;
                brain.tasking.moves.insert(id,m);
                if obs.destination(id)!=Some(at)&&!out.ordered_this_frame(id)&&!u.in_service(){
                    let _=propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(at),
                        Goal::Move{cell:at},step(Action::Move,Local::Capture(target),Method::Native));
                }
                return true;
            }
            _=>{brain.tasking.excluded_post.insert(id,m.waypoint);}
        }
    }
    if brain.tasking.recovery.get(&id).is_some_and(|r|r.exhausted(now)){return false;}
    let Some(post)=super::asset_intel::approach_except(&brain.asset_intel,rules,obs,u,target,visible,
        brain.tasking.excluded_post.get(&id).copied())else{return false;};
    if !safety::engineer_leg_safe(brain,rules,obs,id,u.cell,post,visible)||cell_distance(u.cell,post)==0{return false;}
    if out.ordered_this_frame(id)||u.in_service(){return true;}
    let goal=Goal::Move{cell:post};
    if obs.destination(id)==Some(post)||propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(post),
        goal,step(Action::Move,Local::Capture(target),Method::Native)){
        let eta=obs.object_type(rules,u.type_id).and_then(|ty|super::action_tools::travel_time(ty,u.cell,post))
            .unwrap_or(TickRange::exact(240));
        brain.tasking.moves.insert(id,Motion::new(task,now,u.cell,post,eta));
        let remembered=brain.asset_intel.hypothesis(rules,obs,target).map(|(cell,_)|cell);
        if obs.destination(id)!=Some(post){
            brain.tracked.tasks.claim_requested(now,id,kind,Some(target),remembered,u.cell,goal);
        }
        log::info!("auto play: ap035_asset_approach tick={now} actor={id} target={target} post={post:?}");
        log::info!("auto play: ap120_capture_approach {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"actor":id,"site":target,"event":"coordinate_move",
            "post":post,"authored":brain.asset_intel.prior(obs,target).is_some(),
            "staging":super::asset_intel::is_staging_post(&brain.asset_intel,rules,obs,u,target,post)
        }));
        return true;
    }
    false
}

fn capture(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,u:&Unit,target:u64,visible:&[EnemyEntity]){
    let id=u.entity_id;let now=obs.tick();
    let bridge=brain.tasking.matches(id,Strategic::BridgeRepair(target));
    let job_kind=if bridge{JobKind::Bridge}else{JobKind::Engineer};
    if let Some(old)=safety::native_capture_target(obs,u).filter(|&old|old!=target){
        brain.tracked.retire_primary(id,Goal::Capture{target:old});
        if let Some(job)=brain.tracked.tasks.get(id).filter(|j|matches!(j.kind,JobKind::Engineer|JobKind::Bridge)&&j.target==Some(old)){
            brain.tracked.tasks.release_with_reason(id,EndReason::Superseded);
            brain.tracked.retire_ended_job(id,job);
        }
        let _=propose(brain,rules,obs,out,id,TrackedKind::Guard,None,None,Goal::Stop,
            step(Action::Stop,Local::Shelter,Method::Safety));
        return;
    }
    if (!bridge&&obs.owns_object(target))||(bridge&&obs.visible_bridge_needs_repair(rules,target)==Some(false)){
        // Site satisfied, with unknown actor attribution. No more captures.
        blocked(brain,now,id,EndReason::TargetChanged);
        shelter(brain,rules,obs,out,u,visible,true);return;
    }
    if !bridge&&brain.tasking.capture_retry.get(&(id,target)).is_some_and(|&until|now<until){
        // A newly visible target is not by itself permission to reverse a
        // retreat. Keep the bounded method wait and leave safety in charge.
        capture_wait(brain,rules,obs,out,u,visible,EndReason::SafetyBlocked);
        return;
    }
    let site=if bridge{
        obs.visible_damaged_bridges(rules).find(|e|e.building_id==target).map(|e|e.cell)
    }else{
        obs.engineering_site(rules,target).filter(|(_,repair)|!*repair
            &&obs.current_contact(rules,target).is_some_and(|c|!c.own)).map(|(e,_)|e.cell)
    };
    let Some(site)=site else{
        if !bridge&&!obs.owns_object(target){
            // Native Capture already has the target and its exact job has
            // a previously observed footprint. A brief loss of sight is not
            // a new Capture proposal or proof of failure.
            let ongoing=safety::native_capture_target(obs,u)==Some(target)
                &&brain.tracked.tasks.get(id).filter(|j|j.kind==job_kind&&j.target==Some(target))
                    .and_then(|j|j.cell).is_some_and(|at|!obs.is_cell_visible(at.0,at.1)
                        &&safety::engineer_leg_safe(brain,rules,obs,id,u.cell,at,visible));
            if ongoing&&!brain.safety.specialist_returning(id){return;}
            if authored_approach(brain,rules,obs,out,u,target,job_kind,visible){return;}
        }
        log::info!("auto play: ap035_capture_review tick={now} actor={id} target={target} reason=no_current_legal_site observed={} remembered={} native={:?}",
            obs.current_contact(rules,target).is_some(),brain.asset_intel.remembered(obs,target).is_some(),safety::native_capture_target(obs,u));
        if bridge{blocked(brain,now,id,EndReason::Unconfirmed);shelter(brain,rules,obs,out,u,visible,true);}
        else{capture_wait(brain,rules,obs,out,u,visible,EndReason::Unconfirmed);}
        return;
    };
    // Re-evaluate current individual exposure, legal entry and actual
    // perimeter route. No blanket permanent dangerous-district veto.
    // Keep the original short-circuit order. None means not evaluated,
    // not safe and not unsafe. The final safety pass has its own witness.
    let native_legal=obs.can_take_building(rules,id,target);
    let site_safe=native_legal.then(||super::site_risk::capture_site_safe(&brain.census,rules,obs,target,visible));
    let approach_check=(site_safe==Some(true)).then(||safety::engineer_current_check(brain,rules,obs,id,target,visible));
    let approach_safe=approach_check.map(|check|check.allowed());
    // This branch never admits a Capture and never orders an unavailable
    // route. The next L3 observation must independently prove access.
    if !bridge&&!brain.safety.specialist_returning(id)
        &&approach_check.is_some_and(|check|check.access_wait()){
        // AP110: both L3 and the final review use the same exact native
        // progress witness. L3 emits no Stop/new click; final safety still
        // independently vetoes the actual path and current exposure.
        if approach_check.and_then(|check|
            safety::native_capture_access_age(brain,rules,obs,u,target,check)).is_some(){
            return;
        }
        if brain.tasking.moves.remove(&id).is_some(){brain.tracked.void(id,TrackedKind::Move);}
        if now%60==0{
            log::info!("auto play: ap101_capture_access_wait tick={now} house={} actor={id} target={target} check={approach_check:?}",
                obs.house().index());
        }
        brain.tasking.pause_capture_access(now,id,target);
        capture_wait_position(brain,rules,obs,out,u,visible);
        return;
    }
    let leg_safe=(approach_safe==Some(true)).then(||true); // shared approach already checked the direct leg
    let safe=leg_safe==Some(true);
    if !safe||brain.safety.specialist_returning(id){
        // A bad direct leg is NOT proof that no safe route exists. Only
        // current legal entry and real site safety permit an alternate path.
        if !bridge&&!brain.safety.specialist_returning(id)
            &&native_legal&&site_safe==Some(true)
            &&capture_detour(brain,rules,obs,out,u,target,site,visible){return;}
        let duty=brain.tasking.duty_snapshot(id);
        log::info!("auto play: ap072_capture_preflight {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"actor":id,"target":target,
            "task":duty.map(|(t,_,_)|t.0),"lease":duty.map(|(_,s,_)|s.lease.id),
            "native_legal":native_legal,"site_safe":site_safe,
            "approach_safe":approach_safe,"leg_safe":leg_safe,"shared_approach":true,
            "returning":brain.safety.specialist_returning(id),"bridge":bridge
        }));
        log::info!("auto play: ap035_capture_review tick={now} actor={id} target={target} reason=preflight_safe_failure native_legal={} site_safe={} route_safe={} returning={}",
            native_legal,site_safe==Some(true),
            approach_safe==Some(true),
            brain.safety.specialist_returning(id));
        brain.tasking.moves.remove(&id);
        if !bridge{
            let until=vera20k_skylyn_core::knowledge::continuity::retry_at(now);
            brain.tasking.capture_retry.insert((id,target),until);
            log::info!("auto play: ap052_capture_backoff tick={now} actor={id} target={target} until={until}");
            capture_wait(brain,rules,obs,out,u,visible,EndReason::SafetyBlocked);
            return;
        }
        blocked(brain,now,id,EndReason::SafetyBlocked);
        if let Some(job)=brain.tracked.tasks.get(id).filter(|j|j.kind==job_kind){
            brain.tracked.tasks.release_with_reason(id,EndReason::SafetyBlocked);
            brain.tracked.retire_ended_job(id,job);
            if !bridge{brain.asset_ops.aborted(now,id,target);}
        }
        shelter(brain,rules,obs,out,u,visible,true);return;
    }
    // Once the direct method is actually safe again, remove the obsolete
    // waypoint. The task remains the same identity across method switches.
    if brain.tasking.moves.remove(&id).is_some(){brain.tracked.void(id,TrackedKind::Move);}
    brain.tasking.excluded_post.remove(&id);
    if safety::native_capture_target(obs,u)==Some(target){
        brain.tasking.recovery.remove(&id);
        if brain.tracked.tasks.get(id).is_none(){
            brain.tracked.tasks.claim(now,id,job_kind,Some(target),Some(site),u.cell);
        }
        return;
    }
    if out.ordered_this_frame(id)||u.in_service()||brain.tracked.held(now,id)
        ||brain.tracked.tasks.reserved(job_kind,target,id){return;}
    let goal=Goal::Capture{target};
    if propose(brain,rules,obs,out,id,TrackedKind::Capture,Some(target),Some(site),goal,
        step(Action::Capture,Local::Capture(target),Method::Native)){
        brain.tracked.tasks.claim_requested(now,id,job_kind,Some(target),Some(site),u.cell,goal);
        if !bridge{
            brain.capturable_last.insert(target,site);
            brain.asset_ops.submitted(now,id,target);
            log::info!("auto play: ap120_capture_approach {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"site":target,
                "event":"native_capture_proposed","visible":obs.current_contact(rules,target).is_some(),
                "native_legal":native_legal,"site_safe":site_safe,"approach_safe":approach_safe
            }));
        }
    }
}
fn raid(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,u:&Unit,target:u64,visible:&[EnemyEntity]){
    let id=u.entity_id;let now=obs.tick();
    let Some(task)=brain.tasking.book.get(id).map(|d|d.id)else{return;};
    let eligible=super::advantage::raid_actor_eligible(brain,rules,obs,u,target);
    // A genuine native progress sample after the retry, not an accepted
    // command or another actor's damage, can close the recovery episode.
    if let Some(window)=brain.tasking.raid_recovery.get(&id).copied(){
        if window.task()==task&&eligible&&!window.waiting(now)&&obs.attack_target(id)==Some(target)
            &&brain.tracked.tasks.get(id).is_some_and(|j|j.duty==Some(task)&&j.target==Some(target)
                &&j.last_progress>j.assigned_at&&j.last_progress>=window.until()){
            brain.tasking.raid_recovery.remove(&id);
            log::info!("auto play: ap076_raid_resume tick={now} actor={id} task={} target={target}",task.0);
        }
    }
    let waiting=brain.tasking.raid_recovery.get(&id).is_some_and(|w|w.task()==task&&w.waiting(now));
    // Native parasite application has its own effect witness. Only ordinary
    // direct-fire attacks use the approach distance monitor.
    if eligible&&!waiting&&obs.attack_target(id)==Some(target)
        &&obs.object_type(rules,u.type_id).is_some_and(|ty|!super::advantage::parasite_stock(rules,ty,u.traits)){
        if let Some(e)=visible.iter().find(|e|e.entity_id==target).copied(){
            let _=observe_approaches(brain,rules,obs,std::slice::from_ref(u),e,false);
        }
    }
    let stalled=brain.tasking.approach_retry.get(&(id,target)).is_some_and(|&(t,until)|t==task&&now<until);
    if !eligible||waiting||stalled{
        let reason=if stalled{EndReason::NoProgress}else if !obs.visible_enemy_contains(target){EndReason::Unconfirmed}else{EndReason::SafetyBlocked};
        if !waiting&&!brain.tasking.pause_raid(now,id,task,reason){
            blocked(brain,now,id,reason);
            log::info!("auto play: ap076_raid_review tick={now} actor={id} task={} target={target} reason={reason:?}",task.0);
        }
        // Retire only the interrupted native job so its goal gate does not
        // reject withdrawal; the exact L3 duty and stock remain live.
        if let Some(job)=brain.tracked.tasks.get(id).filter(|j|j.kind==JobKind::EconomicRaid&&j.duty==Some(task)&&j.target==Some(target)){
            brain.tracked.tasks.release_with_reason(id,reason);
            brain.tracked.retire_ended_job(id,job);
        }
        brain.tasking.approaches.remove(&id);
        if !safe_field_hold(brain,rules,obs,out,u,visible,true,Some(target)){
            shelter(brain,rules,obs,out,u,visible,true);
        }
        return;
    }
    if u.traits.scout{
        // Exact Intercept uses the same safe coordinate tool as Survey.
        // A previous native Attack must not continue once range is lost.
        if obs.engage(rules,id,target)!=Engage::Ready{
            let contact=visible.iter().copied().find(|e|e.entity_id==target);
            let mut excluded=brain.tasking.excluded_post.get(&id).copied();
            if let Some(mut motion)=brain.tasking.moves.remove(&id).filter(|m|m.task==task){
                let valid=contact.is_some_and(|e|super::recon::interception_valid(rules,obs,u,e,motion.waypoint,visible));
                let status=observe_motion(obs,u,&mut motion,false);
                if valid&&status==Progress::Stalled{
                    excluded=Some(motion.waypoint);brain.tasking.excluded_post.insert(id,motion.waypoint);
                }else if valid&&obs.destination(id)==Some(motion.waypoint)&&obs.attack_target(id).is_none()
                    &&status!=Progress::Reached{
                    let at=motion.waypoint;
                    brain.tasking.moves.insert(id,motion);
                    if now%60==0{log::info!("auto play: ap083_exact_intercept {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,"target":target,
                        "post":at,"native_match":true,"ready":false}));}
                    return;
                }
            }
            if out.ordered_this_frame(id){return;}
            if let Some(at)=contact.and_then(|e|super::recon::interception_post(rules,obs,u,e,visible,|at|Some(at)!=excluded)){
                if let Some(job)=brain.tracked.tasks.get(id).filter(|j|j.kind==JobKind::EconomicRaid&&j.target==Some(target)){
                    brain.tracked.tasks.release_with_reason(id,EndReason::Superseded);
                    brain.tracked.retire_ended_job(id,job);
                }
                if propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(at),Goal::Move{cell:at},
                    step(Action::Move,Local::Raid(target),Method::Local)){
                    if let Some(eta)=obs.object_type(rules,u.type_id).and_then(|ty|super::action_tools::travel_time(ty,u.cell,at)){
                        brain.tasking.moves.insert(id,Motion::new(task,now,u.cell,at,eta));
                    }
                    log::info!("auto play: ap083_exact_intercept {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,"target":target,
                        "post":at,"native_match":false,"ready":false}));
                    return;
                }
            }
            if !brain.tasking.pause_raid(now,id,task,EndReason::SafetyBlocked){
                blocked(brain,now,id,EndReason::SafetyBlocked);
            }
            if let Some(job)=brain.tracked.tasks.get(id).filter(|j|j.kind==JobKind::EconomicRaid&&j.target==Some(target)){
                brain.tracked.tasks.release_with_reason(id,EndReason::SafetyBlocked);
                brain.tracked.retire_ended_job(id,job);
            }
            if !safe_field_hold(brain,rules,obs,out,u,visible,true,Some(target)){
                shelter(brain,rules,obs,out,u,visible,true);
            }
            return;
        }
        brain.tasking.moves.remove(&id);
        brain.tasking.excluded_post.remove(&id);
        if now%60==0{log::info!("auto play: ap083_exact_intercept {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,"target":target,
            "native_match":obs.attack_target(id)==Some(target),"ready":true}));}
    }
    if obs.attack_target(id)==Some(target)||out.ordered_this_frame(id){return;}
    let cell=obs.observed_object_cell(target);
    let goal=Goal::Attack{target};
    if propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(target),cell,goal,
        step(Action::Attack,Local::Raid(target),Method::Native)){
        brain.tracked.tasks.claim_requested(now,id,JobKind::EconomicRaid,Some(target),cell,u.cell,goal);
    }
}
fn rally(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,u:&Unit,anchor:Cell,visible:&[EnemyEntity]){
    if out.ordered_this_frame(u.entity_id){return;}
    if let Some(target)=obs.attack_target(u.entity_id){
        if local_fire(rules,obs,u.entity_id,target)
            &&!locally_vetoed(brain,obs.tick(),u.entity_id,target){return;}
        if cell_distance(u.cell,anchor)<=5{
            brain.tracked.retire_primary(u.entity_id,Goal::Attack{target});
            let _=propose(brain,rules,obs,out,u.entity_id,TrackedKind::Guard,None,None,Goal::Stop,
                step(Action::Stop,Local::Rally,Method::Native));
            return;
        }
    }
    let Some(at)=safe_post(brain,rules,obs,u,anchor,visible)else{return;};
    if obs.destination(u.entity_id)==Some(at)||cell_distance(u.cell,at)<=1{return;}
    let _=propose(brain,rules,obs,out,u.entity_id,TrackedKind::Move,None,Some(at),
        Goal::Move{cell:at},step(Action::Move,Local::Rally,Method::Native));
}
fn attack_ok(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity)->bool{
    (!super::siege_work::missile_launcher(rules,obs,u.entity_id)||super::siege_work::value(rules,obs,e.entity_id).is_some())
        &&obs.is_hostile(e.entity_id)&&!(fragile_scout(rules,obs,u.entity_id)&&obs.crushes(rules,e.entity_id,u.entity_id))
        &&!orders::active_capture_prize(brain,rules,obs,e)
        &&!obs.visible_enemy_invulnerable(e.entity_id)
        &&super::advance::ordinary::route_ok(brain,rules,obs,u,e)
}
use vera20k_skylyn_core::knowledge::engagement::{self,Opportunity,LocalShot,Method as ExchangeMethod};

/// A standing open-stock duty may relinquish an obsolete, non-ready
/// native attack. A live shot, exact operation and manual actor are never
/// made interruptible by this query. L2 still owns the actual recall.
pub(super) fn open_attack_interruptible(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,actor:u64)->bool{
    let Some(target)=obs.attack_target(actor)else{return true;};
    !obs.owned_by_hand(actor)&&brain.tasking.goal(actor).is_some_and(|g|
        matches!(g,Strategic::Muster|Strategic::Rebuild|Strategic::MobileStandby|Strategic::Reserve))
        &&!local_fire(rules,obs,actor,target)
        &&!brain.census.unit(actor).is_some_and(|u|super::siege_work::waiting_at_post(rules,obs,u,target))
}
fn immediate_threat(rules:&RuleSet,obs:&Observation<'_>,target:u64,actor:u64)->bool{
    obs.can_hurt(rules,target,actor)&&obs.engage(rules,target,actor)==Engage::Ready
}
/// Current engineer or exposed infiltrator exposure to an eligible own structure.
/// Geometry is a warning, not a prediction of enemy intent or path.
pub(super) fn capture_risk(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,e:EnemyEntity)
    ->Option<vera20k_skylyn_core::knowledge::security::CaptureRisk>{
    use vera20k_skylyn_core::knowledge::security;
    if !obs.visible_enemy_contains(e.entity_id)||!obs.is_hostile(e.entity_id){return None;}
    let intruder=obs.object_type(rules,e.type_id)?;
    let infiltrator=intruder.agent&&intruder.infiltrate;
    if !intruder.engineer&&!infiltrator{return None;}
    brain.census.units.iter().filter(|u|u.slot==Slot::Building&&cell_distance(u.cell,e.cell)<=22)
        .filter_map(|u|{
            if !obs.owns_object(u.entity_id)||obs.health(u.entity_id).is_none(){return None;}
            let at=obs.observed_object_cell(u.entity_id)?;
            let ty=obs.object_type(rules,u.type_id)?;
            if ty.bridge_repair_hut||!(intruder.engineer&&ty.capturable||infiltrator&&ty.spyable){return None;}
            let (w,h)=ty.foundation.dimensions();
            // A warning around the actual footprint, not a native entry claim.
            let distance=cell_distance(at,e.cell).saturating_sub(i32::from(w.max(h)).saturating_sub(1).clamp(0,4)).max(0);
            security::capture_risk(u.entity_id,distance as u32,ty.construction_yard
                ||ty.factory_type().is_some()||ty.resource_destination||ty.produce_cash_amount>0
                ||infiltrator&&(ty.power>0||ty.tech_level>=7))
        }).max_by_key(|r|(r.urgency,std::cmp::Reverse(r.distance),std::cmp::Reverse(r.asset)))
}
pub(super) fn home_threat(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,e:EnemyEntity)->bool{
    let near=super::convergence::near_income(&brain.census,e.cell)
        ||brain.census.home_cells.iter().any(|&at|cell_distance(at,e.cell)<=18);
    obs.visible_enemy_contains(e.entity_id)&&obs.is_hostile(e.entity_id)
        &&(capture_risk(brain,rules,obs,e).is_some()||near&&(super::convergence::mobile_threat(rules,obs,&e)
        ||obs.attack_target(e.entity_id).is_some_and(|id|
            obs.owns_object(id)&&immediate_threat(rules,obs,e.entity_id,id))))
}
fn local_opportunity(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity,
    pressure:Option<vera20k_skylyn_core::combat_value::Fire>,safe:bool,assigned:bool,protective:bool)->Option<Opportunity>{
    let id=u.entity_id;let target=e.entity_id;
    let ty=obs.object_type(rules,e.type_id)?;
    let value=obs.cost_of(rules,ty).max(100) as u64;
    let economic=ty.resource_gatherer||ty.resource_destination||ty.produce_cash_amount>0
        ||ty.engineer||ty.factory_type().is_some();
    let mut outgoing=super::combat_value::ready_fire(rules,obs,id,target);
    if outgoing.per90==0{outgoing.unknown=true;}
    Some(Opportunity{actor_hp:obs.health(id)?.max(0) as u64*1000,
        replacement:obs.object_type(rules,u.type_id).map_or(0,|t|obs.cost_of(rules,t).max(0) as u64),
        target_hp:obs.health(target)?.max(0) as u64*1000,
        target_value:if economic{value.saturating_add(value/2)}else{value},
        outgoing,pressure,recovery:brain.tasking.observed_recovery(target,obs.tick()),
        peer_rate:0,safe_position:safe,protective,immediate:immediate_threat(rules,obs,target,id),
        assigned,current:obs.attack_target(id)==Some(target)})
}
fn locally_vetoed(brain:&AssistBrain,now:u64,actor:u64,target:u64)->bool{
    brain.tasking.local_veto.get(&(actor,target)).is_some_and(|&(task,until)|
        now<until&&brain.tasking.book.get(actor).is_some_and(|d|d.id==task))
}
fn log_exchange(obs:&Observation<'_>,actor:u64,target:u64,o:Opportunity,q:engagement::Assessment,selected:bool){
    log::info!("auto play: ap065_local_choice {}",serde_json::json!({
        "tick":obs.tick(),"house":obs.house().index(),"actor":actor,"target":target,
        "method":format!("{:?}",q.method),"score":q.score,"selected":selected,
        "pressure90":o.pressure.map(|p|p.per90),"volley":o.pressure.map(|p|p.volley),
        "unknown":o.pressure.is_none_or(|p|p.unknown),"outgoing_unknown":o.outgoing.unknown,
        "hp":o.actor_hp,"target_hp":o.target_hp,
        "recovery90":o.recovery,"peer90":o.peer_rate,"effect":q.effect,"finish":q.finish,
        "protective":o.protective||o.immediate,"loss_permille":q.loss_permille}));
}
/// Assess current legal shots using the same regional model as the group.
fn best_local_fire(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    candidates:impl Iterator<Item=EnemyEntity>,assigned:Option<u64>,protected:bool,
    field:&super::regional_advantage::Field,visible:&[EnemyEntity])->Option<EnemyEntity>{
    let now=obs.tick();let id=u.entity_id;
    let mut contacts:Vec<_>=candidates.filter(|e|local_fire(rules,obs,id,e.entity_id)
        &&!locally_vetoed(brain,now,id,e.entity_id)
        &&brain.tasking.ineffective.get(&(id,e.entity_id)).is_none_or(|&until|now>=until)).collect();
    if contacts.is_empty(){return None;}
    let risk:BTreeMap<_,_>=if protected{contacts.iter().filter_map(|&e|capture_risk(brain,rules,obs,e)
        .map(|r|(e.entity_id,r.urgency))).collect()}else{BTreeMap::new()};
    contacts.sort_by_key(|e|(std::cmp::Reverse(risk.get(&e.entity_id).copied().unwrap_or(0)),assigned!=Some(e.entity_id),obs.attack_target(id)!=Some(e.entity_id),
        cell_distance(u.cell,e.cell),e.entity_id));
    let pressure=field.pressure(rules,obs,id,u.cell);
    let safe=safety::safe_attack_leg(rules,obs,u,u.cell,visible);
    let mut best=None;
    for e in contacts.into_iter().take(12){
        if !attack_ok(brain,rules,obs,u,e){continue;}
        let Some(o)=local_opportunity(brain,rules,obs,u,e,pressure,safe,assigned==Some(e.entity_id),
            protected&&home_threat(brain,rules,obs,e))else{continue;};
        let q=engagement::assess(o);
        if !q.admitted(){
            if now%60==0&&obs.attack_target(id)==Some(e.entity_id){log_exchange(obs,id,e.entity_id,o,q,false);}
            continue;
        }
        let key=(risk.get(&e.entity_id).copied().unwrap_or(0),q.score,o.current,std::cmp::Reverse(cell_distance(u.cell,e.cell)),std::cmp::Reverse(e.entity_id));
        if best.as_ref().is_none_or(|(k,_,_,_)|key>*k){best=Some((key,e,o,q));}
    }
    let (_,e,o,q)=best?;
    if obs.attack_target(id)!=Some(e.entity_id){log_exchange(obs,id,e.entity_id,o,q,true);}
    Some(e)
}
#[derive(Default)]
struct GroupFirePlan{chosen:BTreeMap<u64,u64>,withdraw:BTreeSet<u64>}
/// Quote actual local weapons; confirm selected nearby pressure exceeds
/// observed recovery, not hypothetical pressure of the whole candidate list.
fn group_fire(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&Outbox,
    units:&[Unit],visible:&[EnemyEntity],primary:Option<u64>,released:&BTreeSet<u64>,
    defense:bool,open_field:bool,field:&super::regional_advantage::Field)->GroupFirePlan{
    let now=obs.tick();let mut rows=Vec::new();let mut denied=Vec::new();
    let risks:BTreeMap<_,_>=if defense||open_field{visible.iter().take(512).filter_map(|&e|
        capture_risk(brain,rules,obs,e).map(|r|(e.entity_id,r.urgency))).collect()}else{BTreeMap::new()};
    for u in units.iter().filter(|u|super::regional_advantage::usable(brain,obs,u)
        &&!brain.tasking.rotating(u.entity_id)&&!out.ordered_this_frame(u.entity_id)).take(24){
        let id=u.entity_id;
        if brain.tasking.book.get(id).is_none_or(|d|d.phase==Phase::AwaitReview){continue;}
        let mut contacts:Vec<_>=visible.iter().take(4096).copied().filter(|e|
            local_fire(rules,obs,id,e.entity_id)
            &&brain.tasking.ineffective.get(&(id,e.entity_id)).is_none_or(|&until|now>=until)).collect();
        if contacts.is_empty(){continue;}
        contacts.sort_by_key(|e|(std::cmp::Reverse(risks.get(&e.entity_id).copied().unwrap_or(0)),primary!=Some(e.entity_id),obs.attack_target(id)!=Some(e.entity_id),
            cell_distance(u.cell,e.cell),e.entity_id));
        let pressure=field.pressure(rules,obs,id,u.cell);
        let safe=safety::safe_attack_leg(rules,obs,u,u.cell,visible);
        for e in contacts.into_iter().take(12){
            let target=e.entity_id;
            let main=primary==Some(target)&&released.contains(&id);
            let threat=units.iter().take(24).any(|v|cell_distance(u.cell,v.cell)<=10
                &&(super::regional_advantage::usable(brain,obs,v)||brain.tasking.rotating(v.entity_id)
                    &&v.controllable()&&obs.owns_object(v.entity_id)&&!obs.owned_by_hand(v.entity_id))
                &&immediate_threat(rules,obs,target,v.entity_id));
            let home=(defense||open_field)&&home_threat(brain,rules,obs,e);
            let field_opportunity=primary.is_none()&&!defense&&released.contains(&id)
                &&(open_field||obs.object_type(rules,e.type_id).is_some_and(|t|t.resource_gatherer||t.resource_destination
                    ||t.produce_cash_amount>0||t.factory_type().is_some()||t.engineer));
            if !main&&!threat&&!home&&!field_opportunity{continue;}
            if !attack_ok(brain,rules,obs,u,e){
                if main||obs.attack_target(id)==Some(target){denied.push((id,target));}
                continue;
            }
            let Some(o)=local_opportunity(brain,rules,obs,u,e,pressure,safe,main,threat||home)else{continue;};
            rows.push((id,u.cell,e,o));
        }
    }
    let mut evaluated=Vec::new();let mut shots=Vec::new();
    let mut rates:BTreeMap<u64,Vec<(u64,Cell,u64)>>=BTreeMap::new();
    for &(actor,cell,e,o) in &rows{
        if engagement::assess(Opportunity{recovery:None,..o}).method==ExchangeMethod::Engage{
            if let Some(rate)=engagement::sustained(o.outgoing){rates.entry(e.entity_id).or_default().push((actor,cell,rate));}
        }
    }
    for &(actor,cell,e,mut o) in &rows{
        o.peer_rate=rates.get(&e.entity_id).into_iter().flatten()
            .filter(|(other,at,_)|*other!=actor&&cell_distance(cell,*at)<=10)
            .fold(0u64,|sum,(_,_,rate)|sum.saturating_add(*rate));
        let q=engagement::assess(o);
        if q.admitted(){
            let mut score=q.score;
            if !o.assigned&&o.target_hp>0{
                if let (Some(front),Some(u))=(primary,brain.census.unit(actor)){
                    let covered=super::front_support::standing_response(brain,rules,obs,front,u,e);
                    if covered>=o.target_hp{score=(score/4).max(1);}
                    else if covered>=o.target_hp/2{score=(score/2).max(1);}
                }
            }
            // Asset exposure only biases already admitted ready fire.
            score=score.saturating_mul(1+u64::from(risks.get(&e.entity_id).copied().unwrap_or(0)));
            shots.push(LocalShot{shot:formation::Shot{actor,target:e.entity_id,score,effect:q.effect,
                target_hp:q.load,current:o.current},cell,recovery:o.recovery.unwrap_or(0),
                protective:o.protective||o.immediate});
        }
        evaluated.push((actor,e.entity_id,o,q));
    }
    for (actor,target) in denied{
        if let Some(task)=brain.tasking.book.get(actor).map(|d|d.id){
            brain.tasking.local_veto.insert((actor,target),(task,now.saturating_add(30)));
        }
    }
    let selected=engagement::allocate(&shots);
    let mut plan=GroupFirePlan{chosen:selected.iter().map(|a|(a.actor,a.target)).collect(),..Default::default()};
    for (actor,target,o,q) in evaluated{
        let chosen=plan.chosen.get(&actor)==Some(&target);
        let only_collective=o.recovery.unwrap_or(0)>0&&!o.protective&&!o.immediate
            &&q.effect.unwrap_or(0)<=o.recovery.unwrap_or(0);
        let block=!q.admitted()||only_collective&&!chosen;
        if block{
            if let Some(task)=brain.tasking.book.get(actor).map(|d|d.id){
                brain.tasking.local_veto.insert((actor,target),(task,now.saturating_add(30)));
            }
            if q.method==ExchangeMethod::Withdraw&&!plan.chosen.contains_key(&actor){plan.withdraw.insert(actor);}
        }else{brain.tasking.local_veto.remove(&(actor,target));}
        if (chosen&&!o.current)||now%60==0&&(block||chosen){log_exchange(obs,actor,target,o,q,chosen);}
        if block&&(o.current||now%60==0){
            log::info!("auto play: ap065_local_veto {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":actor,"target":target,
                "task":brain.tasking.book.get(actor).map(|d|d.id.0),
                "method":format!("{:?}",q.method),"collective_unselected":only_collective&&!chosen,
                "current":o.current}));
        }
    }
    if now%60==0&&!selected.is_empty(){
        log::info!("auto play: ap065_fire_allocation {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"primary":primary,"choices":
            selected.iter().filter_map(|a|shots.iter().find(|s|
                s.shot.actor==a.actor&&s.shot.target==a.target).map(|s|serde_json::json!({
                    "actor":a.actor,"target":a.target,"effect":a.effect,"cell":s.cell,
                    "recovery90":s.recovery,"protective":s.protective}))).collect::<Vec<_>>() }));
        log::info!("auto play: ap047_local_fire {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"primary":primary,"options":shots.len(),
            "choices":selected.iter().map(|a|serde_json::json!({"actor":a.actor,"target":a.target,
                "effect":a.effect})).collect::<Vec<_>>() }));
    }
    plan
}

fn fire_sample(rules:&RuleSet,obs:&Observation<'_>,actor:u64,target:u64)->Sample{
    let activity=if super::siege_work::missile_launcher(rules,obs,actor){
        obs.own_missile_activity(actor,target)
    }else{
        Activity::Direct{rearm:obs.own_rearm_start(actor),ammo:obs.own_ammo(actor)}
    };
    Sample{tick:obs.tick(),activity}
}

fn pressure(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,spec:Spec,
    target:EnemyEntity,units:&[Unit])->bool{
    let now=obs.tick();
    let Some(hp)=obs.health(target.entity_id)else{return false;};
    if hp<=0{return false;}
    sample_trend(brain,now,target.entity_id,hp);
    let mut cycles=0u32;let mut ready=0;
    for u in units{
        let id=u.entity_id;
        let matching=obs.attack_target(id)==Some(target.entity_id)
            &&local_fire(rules,obs,id,target.entity_id);
        let key=(spec.lease.demand,id,target.entity_id);
        if matching{
            let sample=fire_sample(rules,obs,id,target.entity_id);
            ready+=1;
            if let Some(old)=brain.tasking.fire_samples.get(&key){
                cycles=cycles.saturating_add(sample.cycles_since(old));
            }
            brain.tasking.fire_samples.insert(key,sample);
        }else{brain.tasking.fire_samples.remove(&key);}
    }
    let key=(spec.lease.demand,target.entity_id);
    if ready==0{
        brain.tasking.pressure.remove(&key);
        return false;
    }
    let watch=brain.tasking.pressure.entry(key).or_insert_with(||Watch::new(now,hp));
    let assessment=watch.observe(now,hp,cycles,Policy::DIRECT);
    if assessment==Assessment::NoNetEffect{
        // A static guard's failed local shot does not veto the entire front.
        if matches!(spec.goal,Strategic::Attack(_)|Strategic::Breach(_)){
            brain.tasking.stalemate=Some((target.entity_id,now.saturating_add(1800)));
        }
        for u in units{
            if obs.attack_target(u.entity_id)==Some(target.entity_id)
                &&local_fire(rules,obs,u.entity_id,target.entity_id){
                brain.tasking.ineffective.insert((u.entity_id,target.entity_id),now.saturating_add(300));
            }
        }
        log::info!("auto play: ap033_ineffective_group tick={now} target={} goal={:?} hp={hp} firing={ready}",target.entity_id,spec.goal);
        return true;
    }
    false
}

fn sample_trend(brain:&mut AssistBrain,now:u64,target:u64,hp:i32){
    if hp<=0{return;}
    let hp=hp as u64*1000;
    if brain.tasking.trends.len()>=128&&!brain.tasking.trends.contains_key(&target){return;}
    brain.tasking.trends.entry(target).or_insert_with(||HealthTrend::new(now,hp)).observe(now,hp);
}

/// Progress belongs to the exact duty's real position, not to a repeated
/// native Move. A stalled post is excluded from the next local attempt.
fn front_progress(brain:&mut AssistBrain,obs:&Observation<'_>,units:&[Unit])->bool{
    let now=obs.tick();let mut progressed=false;
    for u in units{
        let id=u.entity_id;
        let Some(mut motion)=brain.tasking.front_moves.remove(&id)else{continue;};
        if !brain.tasking.book.get(id).is_some_and(|d|d.id==motion.task){continue;}
        let paused=u.in_service()||brain.tracked.held(now,id);
        match observe_motion(obs,u,&mut motion,paused){
            Progress::Reached=>{progressed=true;brain.tasking.front_excluded.remove(&id);},
            Progress::Moving=>{progressed=true;brain.tasking.front_moves.insert(id,motion);},
            Progress::Waiting=>{brain.tasking.front_moves.insert(id,motion);},
            Progress::Stalled=>{
                brain.tasking.front_excluded.insert(id,motion.waypoint);
                brain.tracked.void(id,TrackedKind::Move);
                log::info!("auto play: ap043_stage_stall tick={now} actor={id} task={} waypoint={:?}",motion.task.0,motion.waypoint);
            }
        }
    }
    progressed
}

/// An already matching native remote attack has to close distance. Do not
/// continually issue the same unproductive approach because its quote is good.
fn observe_approaches(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,units:&[Unit],target:EnemyEntity,native_only:bool)->BTreeSet<u64>{
    let now=obs.tick();let mut progressed=BTreeSet::new();
    for u in units{
        let id=u.entity_id;
        let Some(task)=brain.tasking.book.get(id).map(|d|d.id)else{continue;};
        if obs.attack_target(id)!=Some(target.entity_id)
            ||native_only&&u.mission.known()!=Some(crate::sim::mission::MissionType::Attack)
            ||local_fire(rules,obs,id,target.entity_id){
            brain.tasking.approaches.remove(&id);continue;
        }
        let d=cell_distance(u.cell,target.cell).max(0) as u32;
        let watch=brain.tasking.approaches.entry(id).or_insert_with(||ApproachWatch::new(task,target.entity_id,now,u.cell,d));
        if watch.task!=task||watch.target!=target.entity_id{
            *watch=ApproachWatch::new(task,target.entity_id,now,u.cell,d);
        }
        let paused=u.in_service()||brain.tracked.held(now,id);
        let progress=if native_only{watch.observe_native(now,u.cell,target.cell,false,paused)}
            else{watch.observe(now,u.cell,d,false,paused)};
        match progress{
            Progress::Moving=>{progressed.insert(id);}
            Progress::Stalled=>{
                brain.tasking.approaches.remove(&id);
                brain.tasking.approach_retry.insert((id,target.entity_id),(task,now.saturating_add(120)));
                log::info!("auto play: ap043_approach_stall tick={now} actor={id} target={} task={} distance={d}",target.entity_id,task.0);
            }
            _=>{},
        }
    }
    progressed
}

fn cancel_front_attack(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,u:&Unit){
    let id=u.entity_id;
    if obs.attack_target(id).is_none()&&obs.destination(id).is_none(){return;}
    brain.tracked.forget_primary(id);
    let _=propose(brain,rules,obs,out,id,TrackedKind::Guard,None,None,Goal::Stop,
        step(Action::Stop,Local::Shelter,Method::Safety));
}

/// Maintain the original duty while changing only its execution method.
fn hold_front(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,u:&Unit,
    anchor:Cell,visible:&[EnemyEntity],excluded:Option<u64>,danger:bool,field:&super::regional_advantage::Field){
    if danger||!safety::safe_attack_leg(rules,obs,u,u.cell,visible){
        shelter(brain,rules,obs,out,u,visible,true);return;
    }
    if let Some(e)=best_local_fire(brain,rules,obs,u,visible.iter().copied()
        .filter(|e|Some(e.entity_id)!=excluded),None,false,field,visible){
        if obs.attack_target(u.entity_id)!=Some(e.entity_id){
            let _=propose(brain,rules,obs,out,u.entity_id,TrackedKind::Attack,Some(e.entity_id),Some(e.cell),
                Goal::Attack{target:e.entity_id},step(Action::Attack,Local::LocalFire,Method::Local));
        }
        return;
    }
    // A standing remote or ineffectual local order otherwise survives a
    // decision to hold. Move back if possible, or explicitly cancel it.
    if cell_distance(u.cell,anchor)>5{
        if let Some(at)=safe_post(brain,rules,obs,u,anchor,visible){
            if obs.destination(u.entity_id)==Some(at){return;}
            if propose(brain,rules,obs,out,u.entity_id,TrackedKind::Move,None,Some(at),
                Goal::Move{cell:at},step(Action::Move,Local::Rally,Method::Local)){return;}
        }
    }
    cancel_front_attack(brain,rules,obs,out,u);
}

fn stage_front(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,u:&Unit,
    local:Local,target:EnemyEntity,anchor:Cell,visible:&[EnemyEntity])->bool{
    use vera20k_skylyn_core::knowledge::time::TickRange;
    let id=u.entity_id;let now=obs.tick();
    let Some(task)=brain.tasking.book.get(id).map(|d|d.id)else{return false;};
    let prior=brain.tasking.front_moves.get(&id).copied().filter(|m|m.task==task);
    let post=prior.map(|m|m.waypoint).filter(|&at|safety::safe_attack_leg(rules,obs,u,at,visible)
        &&cell_distance(at,anchor)<=12).or_else(||
        safe_post(brain,rules,obs,u,anchor,visible).filter(|&at|
            Some(at)!=brain.tasking.front_excluded.get(&id).copied()
                &&cell_distance(at,target.cell)<cell_distance(u.cell,target.cell)
                &&cell_distance(at,anchor)<=5));
    let Some(post)=post else{brain.tasking.front_moves.remove(&id);return false;};
    if obs.destination(id)==Some(post)&&prior.is_some_and(|m|m.waypoint==post){return true;}
    if post==u.cell{return true;}
    if propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(post),
        Goal::Move{cell:post},step(Action::Move,local,Method::Local)){
        // Resubmission of the same post keeps the original motion clock.
        if prior.is_none_or(|m|m.waypoint!=post){
            let eta=obs.object_type(rules,u.type_id).and_then(|t|super::action_tools::travel_time(t,u.cell,post))
                .unwrap_or(TickRange::exact(240));
            brain.tasking.front_moves.insert(id,Motion::new(task,now,u.cell,post,eta));
        }
        log::info!("auto play: ap043_stage_step tick={now} actor={id} task={} target={} waypoint={post:?}",task.0,target.entity_id);
        return true;
    }
    false
}

const FRONT_POLICY:FrontPolicy=FrontPolicy{confirmation:30,idle_limit:180,recovery_limit:600,lost_limit:120};
// At least the existing native approach grace (up to 300 ticks) and
// direct-fire observation window (450). Do not shorten an active front's
// firing window just because it momentarily leaves range.
const ADVANCE_POLICY:AdvancePolicy=AdvancePolicy{idle_limit:450,ready_limit:600,sample_gap:60};

/// Keep the original objective; MobileStandby never gets a Rally lease.
fn field_objective(goal:Strategic)->Option<Local>{
    match goal{
        Strategic::Muster=>Some(Local::Rally),
        Strategic::MobileStandby=>Some(Local::Standby),
        _=>None,
    }
}

/// Conventional open-stock actors alone participate in the local fire
/// board. Specialist/capture/transport and already deployed stock keep
/// their own exact methods.
fn mobile_field_unit(rules:&RuleSet,obs:&Observation<'_>,u:&Unit)->bool{
    (u.traits.combat||u.traits.scout)&&u.traits.armed
        &&!u.traits.irreplaceable&&!u.traits.suicide&&!u.traits.harvester
        &&!u.traits.engineer&&!u.traits.carries&&!obs.is_deployed(u.entity_id)
        &&super::census::ground_combatant(rules,obs,u)
        &&!super::siege_work::missile_launcher(rules,obs,u.entity_id)
        &&obs.object_type(rules,u.type_id).is_some_and(|ty|
            !super::advantage::parasite_stock(rules,ty,u.traits))
}

/// AP084: rank observed local contacts without reserving a target. Only
/// conventional direct fire is admissible to this additional method.
fn pressure_kind(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity)
    ->Option<vera20k_skylyn_core::knowledge::pressure::Contact>{
    use vera20k_skylyn_core::knowledge::pressure;
    let id=u.entity_id;
    if cell_distance(u.cell,e.cell)>16||!obs.is_hostile(e.entity_id)
        ||obs.visible_enemy_invulnerable(e.entity_id)||obs.engage(rules,id,e.entity_id)!=Engage::OutOfRange{return None;}
    let gun=obs.selected_direct_fire(rules,id,e.entity_id)?;
    if gun.output90_milli==0{return None;}
    let ty=obs.object_type(rules,e.type_id)?;
    let protect=home_threat(brain,rules,obs,e);
    let assist=obs.attack_target(e.entity_id).is_some_and(|ally|obs.owns_object(ally)
        &&obs.observed_object_cell(ally).is_some_and(|at|cell_distance(u.cell,at)<=10)
        &&immediate_threat(rules,obs,e.entity_id,ally))
        ||brain.census.units.iter().filter(|v|v.entity_id!=id&&cell_distance(u.cell,v.cell)<=10
            &&super::regional_advantage::usable(brain,obs,v)).take(12).any(|v|
                obs.attack_target(v.entity_id)==Some(e.entity_id)&&local_fire(rules,obs,v.entity_id,e.entity_id));
    let economy=ty.resource_gatherer||ty.resource_destination||ty.engineer
        ||ty.produce_cash_amount>0||ty.factory_type().is_some()||ty.construction_yard;
    let ordinary=!u.traits.scout&&ty.category!=crate::rules::object_type::ObjectCategory::Building
        &&super::orders::is_combat_unit(rules,ty);
    let kind=pressure::contact(protect,assist,economy,ordinary)?;
    (cell_distance(u.cell,e.cell)<=i32::from(pressure::contact_radius(kind))
        &&attack_ok(brain,rules,obs,u,e)&&!locally_vetoed(brain,obs.tick(),id,e.entity_id)
        &&brain.tasking.ineffective.get(&(id,e.entity_id)).is_none_or(|&until|obs.tick()>=until))
        .then_some(kind)
}

/// Choose a bounded, already visible coordinate; test the exact candidate
/// before ranking instead of discarding the best post after a length check.
fn pressure_post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity,
    excluded:Option<Cell>,safe:impl Fn(Cell)->bool)->Option<Cell>{
    use vera20k_skylyn_core::knowledge::pressure::step_rank;
    let gun=obs.selected_direct_fire(rules,u.entity_id,e.entity_id)?;
    let reach=(gun.range_leptons.max(0)/256).min(i32::from(u16::MAX)) as u16;
    let minimum=(gun.minimum_range_leptons.max(0).saturating_add(255)/256).min(i32::from(u16::MAX)) as u16;
    let base=cell_distance(u.cell,e.cell);
    [3,6,9,10].into_iter().flat_map(|advance|{
        let center=safety::approach_post(u.cell,e.cell,base.saturating_sub(advance).max(1));
        [(0,0),(1,0),(-1,0),(0,1),(0,-1),(2,2),(-2,2),(2,-2),(-2,-2)]
            .into_iter().filter_map(move |(dx,dy)|Some((
                u16::try_from(i32::from(center.0)+dx).ok()?,
                u16::try_from(i32::from(center.1)+dy).ok()?)))
    }).filter_map(|at|step_rank(u.cell,at,e.cell,reach,minimum))
        .filter(|&(_,_,_,at)|Some(at)!=excluded&&obs.is_cell_visible(at.0,at.1)&&safe(at))
        .min().map(|(_,_,_,at)|at)
}

fn front_source(goal:Strategic)->bool{
    field_objective(goal).is_some()||matches!(goal,Strategic::Attack(_)|Strategic::Defense|Strategic::ProtectIncome(_)|Strategic::Contest(_))
}

/// Exact currently witnessed friendly source. No hidden contact, predicted
/// damage, new ownership or use of an incoming body as a ready gun.
fn front_link_valid(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,link:FrontLink)->bool{
    brain.tasking.book.get(link.leader).is_some_and(|d|d.id==link.leader_task
        &&d.phase!=Phase::AwaitReview&&front_source(d.spec.goal))
        &&brain.census.unit(link.leader).is_some_and(|v|!v.traits.scout
            &&mobile_field_unit(rules,obs,v)&&super::regional_advantage::usable(brain,obs,v)
            &&v.health_permille>=650&&cell_distance(v.cell,link.anchor)<=6)
        &&obs.attack_target(link.leader)==Some(link.target)
        &&local_fire(rules,obs,link.leader,link.target)
        &&!locally_vetoed(brain,obs.tick(),link.leader,link.target)
}

/// One observation board per actor pass. Compact close sources sharing an
/// actual target; a remote group does not consume the near front's slot.
fn front_links(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity],
    out:&Outbox,fire:&GroupFirePlan)->Vec<FrontLink>{
    if visible.len()>512{return Vec::new();}
    let mut sources=Vec::new();
    for d in brain.tasking.book.iter(){
        let id=d.spec.lease.actor;
        if d.phase==Phase::AwaitReview||!front_source(d.spec.goal)||fire.withdraw.contains(&id)
            ||out.ordered_this_frame(id){continue;}
        let Some(u)=brain.census.unit(id)else{continue;};
        if u.traits.scout||!mobile_field_unit(rules,obs,u)||!super::regional_advantage::usable(brain,obs,u)
            ||u.health_permille<650{continue;}
        let Some(target)=obs.attack_target(id)else{continue;};
        let Some(e)=visible.iter().copied().find(|e|e.entity_id==target)else{continue;};
        if !local_fire(rules,obs,id,target)||!attack_ok(brain,rules,obs,u,e)
            ||locally_vetoed(brain,obs.tick(),id,target){continue;}
        sources.push(FrontLink{leader:id,leader_task:d.id,target,anchor:u.cell,target_cell:e.cell,
            protective:home_threat(brain,rules,obs,e),ready:1});
        if sources.len()>=96{break;}
    }
    sources.sort_by_key(|l|(!l.protective,l.leader));
    let mut result:Vec<FrontLink>=Vec::new();
    let mut represented:Vec<FrontLink>=Vec::new();
    for mut l in sources.iter().copied(){
        if represented.iter().any(|old|old.target==l.target&&cell_distance(old.anchor,l.anchor)<=10){continue;}
        represented.push(l);
        l.ready=sources.iter().filter(|other|other.target==l.target
            &&cell_distance(other.anchor,l.anchor)<=10).count();
        if vera20k_skylyn_core::knowledge::reinforcement::needs_peer(l.ready,0){
            result.push(l);
        }
        if result.len()>=24{break;}
    }
    result
}

fn reinforcement_post(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    links:&[FrontLink],excluded:Option<Cell>,safe:impl Fn(Cell)->bool)->Option<(FrontLink,Cell)>{
    use vera20k_skylyn_core::knowledge::reinforcement::{needs_peer,activation_radius,stage_rank_with_activation};
    if u.traits.scout||!mobile_field_unit(rules,obs,u){return None;}
    let fresh=brain.procurement.recent_field_activation(u.entity_id,obs);
    let mut rows:Vec<_>=links.iter().copied().filter(|l|l.leader!=u.entity_id
        &&(8..=i32::from(activation_radius(fresh))).contains(&cell_distance(u.cell,l.anchor))
        &&front_link_valid(brain,rules,obs,*l)
        &&obs.selected_direct_fire(rules,u.entity_id,l.target).is_some_and(|f|f.output90_milli>0)
        &&needs_peer(l.ready,brain.tasking.field_legs.iter().filter(|(id,leg)|**id!=u.entity_id
            &&(leg.support.is_some_and(|s|s.target==l.target&&cell_distance(s.anchor,l.anchor)<=10)
                ||leg.contact==Some(l.target)&&cell_distance(leg.post,l.anchor)<=10)
            &&brain.tasking.book.get(**id).is_some_and(|d|d.id==leg.task&&d.phase!=Phase::AwaitReview)).count()))
        .collect();
    rows.sort_by_key(|l|(!l.protective,l.ready,cell_distance(u.cell,l.anchor),l.leader));
    for l in rows.into_iter().take(6){
        let distance=cell_distance(u.cell,l.anchor);
        let result=[6,10,14].into_iter().flat_map(|step|{
            let center=safety::approach_post(u.cell,l.anchor,distance.saturating_sub(step).max(5));
            [(0,0),(2,0),(-2,0),(0,2),(0,-2),(2,2),(-2,2),(2,-2),(-2,-2)]
                .into_iter().filter_map(move |(dx,dy)|Some((
                    u16::try_from(i32::from(center.0)+dx).ok()?,
                    u16::try_from(i32::from(center.1)+dy).ok()?)))
        }).filter_map(|at|stage_rank_with_activation(u.cell,at,l.anchor,l.target_cell,fresh))
            .filter(|&(_,_,_,at)|Some(at)!=excluded&&obs.is_cell_visible(at.0,at.1)&&safe(at)
                &&!brain.tasking.field_legs.iter().any(|(&other,leg)|other!=u.entity_id
                    &&cell_distance(leg.post,at)<=2))
            .min().map(|(_,_,_,at)|at);
        if let Some(at)=result{return Some((l,at));}
    }
    None
}

/// A deliberately narrow conditional entry quote. All non-target envelopes
/// and known controllers remain hard; only one fully modeled mobile
/// conventional contact may contribute to the bounded exposure budget.
fn maneuver_quote(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity,
    at:Cell,visible:&[EnemyEntity],field:&super::regional_advantage::Field)->Option<u64>{
    use vera20k_skylyn_core::{combat_value::Fire,knowledge::maneuver};
    use crate::rules::object_type::ObjectCategory;
    let id=u.entity_id;
    if visible.len()>512||u.traits.scout||u.health_permille<750
        ||!mobile_field_unit(rules,obs,u)||!super::regional_advantage::usable(brain,obs,u)
        ||!obs.is_hostile(e.entity_id)||obs.engage(rules,id,e.entity_id)!=Engage::OutOfRange
        ||!attack_ok(brain,rules,obs,u,e)||locally_vetoed(brain,obs.tick(),id,e.entity_id)
        ||brain.tasking.ineffective.get(&(id,e.entity_id)).is_some_and(|&until|obs.tick()<until)
        ||!obs.is_cell_visible(at.0,at.1)||!obs.is_ground_walkable(at.0,at.1)
        ||!orders::reachable(rules,obs,id,at)||!brain.safety.known_control_leg(rules,obs,id,u.cell,at,false){
        return None;
    }
    let victim=obs.object_type(rules,e.type_id)?;
    if !matches!(victim.category,ObjectCategory::Vehicle|ObjectCategory::Infantry)
        ||victim.open_topped||victim.bunker||victim.spawns.is_some()||victim.explodes
        ||victim.c4||victim.naval||victim.agent||obs.is_deployed(e.entity_id)
        ||super::tactics::anti_infantry_standoff(rules,victim)
        ||obs.crushes(rules,e.entity_id,id)||super::tactics::actor_control_reach(rules,obs,e.entity_id).is_some(){
        return None;
    }
    let gun=obs.selected_direct_fire(rules,id,e.entity_id)?;
    if !maneuver::firing_step(u.cell,at,e.cell,gun.range_leptons,gun.minimum_range_leptons){return None;}
    let reply=obs.fire_estimate(rules,e.entity_id,id);
    if reply.uncertain||reply.special_reach_cells>0||reply.output90_milli==0{return None;}
    let others:Vec<_>=visible.iter().copied().filter(|o|o.entity_id!=e.entity_id).collect();
    let guns=safety::envelopes(rules,obs,id,&others,true);
    if !safety::safe_leg(&guns,u.cell,at,false){return None;}
    // Do not permit a native route prefix around another hazard merely
    // because its straight coordinate approximation was admissible.
    if obs.destination(id)==Some(at){
        let mut from=u.cell;let mut travelled=0i32;
        let allowance=i32::from(u.cell.0.abs_diff(at.0))+i32::from(u.cell.1.abs_diff(at.1));
        for next in obs.own_route_prefix(id){
            travelled=travelled.saturating_add(cell_distance(from,next));
            if travelled>allowance||next==e.cell||!safety::safe_leg(&guns,from,next,false)
                ||!brain.safety.known_control_leg(rules,obs,id,from,next,false){return None;}
            from=next;
        }
    }
    let here=field.pressure(rules,obs,id,u.cell)?;
    let there=field.pressure(rules,obs,id,at)?;
    let incoming=Fire{volley:reply.volley_milli.max(here.volley).max(there.volley),
        per90:reply.output90_milli.max(here.per90).max(there.per90),
        unknown:here.unknown||there.unknown};
    let outgoing=Fire{volley:gun.volley_milli,per90:gun.output90_milli,unknown:false};
    let travel=super::action_tools::travel_time(obs.object_type(rules,u.type_id)?,u.cell,at)?.latest();
    let hp=obs.health(id)?.max(0) as u64*1000;
    let target_hp=obs.health(e.entity_id)?.max(0) as u64*1000;
    maneuver::entry_loss(hp,target_hp,outgoing,incoming,brain.tasking.observed_recovery(e.entity_id,obs.tick()),travel)
}

fn short_maneuver(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    visible:&[EnemyEntity],field:&super::regional_advantage::Field,
    excluded:Option<Cell>,strict:impl Fn(Cell)->bool)->Option<(EnemyEntity,Cell,u64)>{
    let mut contacts:Vec<_>=visible.iter().copied().filter_map(|e|{
        let kind=pressure_kind(brain,rules,obs,u,e)?;
        (cell_distance(u.cell,e.cell)<=12).then_some((kind,cell_distance(u.cell,e.cell),e.entity_id,e))
    }).collect();
    contacts.sort_by_key(|&(kind,d,id,_)|(kind,d,id));
    for (_,_,_,e) in contacts.into_iter().take(4){
        if pressure_post(rules,obs,u,e,excluded,|at|strict(at)).is_some(){return None;}
        let Some(gun)=obs.selected_direct_fire(rules,u.entity_id,e.entity_id)else{continue;};
        let mut best=None;
        for ring in [1i32,2,3,4]{
            for (dx,dy) in [(ring,0),(-ring,0),(0,ring),(0,-ring),(ring,ring),(-ring,ring),(ring,-ring),(-ring,-ring)]{
                let (Ok(x),Ok(y))=(u16::try_from(i32::from(u.cell.0)+dx),u16::try_from(i32::from(u.cell.1)+dy))else{continue;};
                let at=(x,y);
                if Some(at)==excluded||!vera20k_skylyn_core::knowledge::maneuver::firing_step(
                    u.cell,at,e.cell,gun.range_leptons,gun.minimum_range_leptons)
                    ||strict(at)||brain.tasking.field_legs.iter().any(|(&other,l)|other!=u.entity_id
                    &&l.contact==Some(e.entity_id)&&cell_distance(l.post,at)<=2){continue;}
                if let Some(loss)=maneuver_quote(brain,rules,obs,u,e,at,visible,field){
                    let rank=(loss,ring,at);
                    if best.is_none_or(|old|rank<old){best=Some(rank);}
                }
            }
        }
        if let Some((loss,_,at))=best{return Some((e,at,loss));}
    }
    None
}

/// A field post is a bounded native move, not an attack or capture
/// authorization. The immutable ore prior and visible contacts supply value;
/// the actor's current zone and observed risk supply admission.
fn field_actor(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    u:&Unit,visible:&[EnemyEntity],field:&super::regional_advantage::Field,fire_plan:&GroupFirePlan,
    links:&[FrontLink]){
    let id=u.entity_id;let now=obs.tick();
    if out.ordered_this_frame(id){return;}
    let Some((task,local))=brain.tasking.book.get(id).and_then(|d|
        field_objective(d.spec.goal).map(|local|(d.id,local)))else{return;};
    let conventional=!u.traits.scout&&mobile_field_unit(rules,obs,u);
    let was_rotating=brain.tasking.rotating(id);
    if conventional&&u.health_permille<650{
        begin_rotation(brain,obs,u,continuity_group::Cause::Wounded);
        if !was_rotating&&brain.tasking.rotating(id){
            log::info!("auto play: ap086_field_rotation {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                "started":now,"event":"wounded","hp":u.health_permille}));
        }
    }
    let rotation_started=brain.tasking.rotations.get(&id).map(|(_,w)|w.started);
    if conventional||was_rotating{sample_rotation(brain,rules,obs,u,visible,field);}
    if brain.tasking.book.get(id).is_some_and(|d|d.phase==Phase::AwaitReview){
        if let Some(started)=rotation_started{
            log::info!("auto play: ap086_field_rotation {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                "started":started,"event":"review","hp":u.health_permille}));
        }
        shelter(brain,rules,obs,out,u,visible,true);return;
    }
    if brain.tasking.rotating(id){
        brain.tasking.field_legs.remove(&id);
        rotation_step(brain,rules,obs,out,u,visible,field);return;
    }
    if was_rotating{
        brain.tasking.field_retry.remove(&id);
        log::info!("auto play: ap086_field_rotation {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
            "started":rotation_started,"event":"ready","hp":u.health_permille}));
    }
    if u.in_service(){return;}
    let Some(ty)=obs.object_type(rules,u.type_id)else{return;};
    if !super::regional_advantage::usable(brain,obs,u)||u.health_permille<650
        ||obs.is_deployed(id)||super::siege_work::missile_launcher(rules,obs,id)
        ||visible.len()>512{
        brain.tasking.field_legs.remove(&id);
        shelter(brain,rules,obs,out,u,visible,true);return;
    }
    // Favorable local shots can exploit a miner immediately, even if this
    // is the only available combat actor. Never start a remote native chase.
    // Same-frame recommendations use real nearby ready guns, with no
    // ownership or attack transfer. The field actor may still independently
    // answer an immediate contact if no coordinated shot was selected.
    let coordinated=fire_plan.chosen.get(&id).and_then(|&target|visible.iter().copied().find(|e|
        e.entity_id==target&&local_fire(rules,obs,id,target)&&attack_ok(brain,rules,obs,u,*e)
        &&!locally_vetoed(brain,now,id,target)));
    if fire_plan.withdraw.contains(&id)&&coordinated.is_none(){
        if conventional{
            begin_rotation(brain,obs,u,continuity_group::Cause::Exposure);
            log::info!("auto play: ap086_field_rotation {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                "started":now,"event":"exposure","hp":u.health_permille}));
            rotation_step(brain,rules,obs,out,u,visible,field);
        }else{brain.tasking.field_legs.remove(&id);shelter(brain,rules,obs,out,u,visible,true);}
        return;
    }
    if let Some(e)=coordinated.or_else(||best_local_fire(brain,rules,obs,u,visible.iter().copied(),None,true,field,visible)){
        if let Some(p)=brain.tasking.watch_posts.get_mut(&id){p.motion=None;}
        if coordinated.is_some()&&now%60==0{
            log::info!("auto play: ap079_field_support {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"target":e.entity_id,
                "native_match":obs.attack_target(id)==Some(e.entity_id)}));
        }
        // Ready local fire interrupts the method, not the enclosing field
        // assignment. Resume a still-safe post after contact ends.
        if let Some(leg)=brain.tasking.field_legs.get_mut(&id).filter(|leg|leg.task==task){
            leg.interrupted|=obs.attack_target(id)==Some(e.entity_id);
            if let Some(link)=leg.support.filter(|link|link.target==e.entity_id){
                if now%30==id%2*PERIOD{
                    log::info!("auto play: ap085_reinforce {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                        "leader":link.leader,"leader_task":link.leader_task.0,"target":link.target,
                        "post":leg.post,"started":leg.started,"event":"ready",
                        "native_match":obs.attack_target(id)==Some(e.entity_id),
                        "ready":local_fire(rules,obs,id,e.entity_id)}));
                }
            }
            if leg.maneuver&&leg.contact==Some(e.entity_id)&&now%30==id%2*PERIOD{
                log::info!("auto play: ap086_maneuver {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                    "target":e.entity_id,"post":leg.post,"started":leg.started,"event":"ready",
                    "native_match":obs.attack_target(id)==Some(e.entity_id),"ready":true}));
            }
            if leg.contact==Some(e.entity_id)&&now%30==id%2*PERIOD{
                log::info!("auto play: ap084_pressure {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                    "target":e.entity_id,"post":leg.post,"started":leg.started,
                    "event":"ready","native_match":obs.attack_target(id)==Some(e.entity_id),
                    "ready":local_fire(rules,obs,id,e.entity_id)}));
            }
        }
        if obs.attack_target(id)!=Some(e.entity_id){
            let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(e.entity_id),Some(e.cell),
                Goal::Attack{target:e.entity_id},step(Action::Attack,Local::LocalFire,Method::Local));
        }
        if now%60==0{log::info!("auto play: ap071_field {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,"status":"LocalFire",
            "target":e.entity_id,"observed":obs.attack_target(id)==Some(e.entity_id)}));}
        return;
    }
    let guns=safety::envelopes(rules,obs,id,visible,true);
    let safe=|at:Cell|obs.has_zone_grid()&&obs.is_cell_in_playfield(at.0,at.1)
        &&obs.is_ground_walkable(at.0,at.1)&&obs.can_reach(ty.movement_zone,u.cell,at)
        &&safety::safe_leg(&guns,u.cell,at,false);
    let exposed=!safety::safe_leg(&guns,u.cell,u.cell,false);
    if let Some(mut leg)=brain.tasking.field_legs.get(&id).copied().filter(|l|l.task==task&&l.maneuver){
        let distance=cell_distance(u.cell,leg.post).max(0) as u32;
        let native_match=obs.destination(id)==Some(leg.post);
        let quote=leg.contact.and_then(|target|visible.iter().copied().find(|e|e.entity_id==target))
            .and_then(|e|maneuver_quote(brain,rules,obs,u,e,leg.post,visible,field));
        let valid=quote.is_some()&&now.saturating_sub(leg.started)<90&&distance>0;
        let mut status=leg.progress.observe_native(now,distance,valid,native_match);
        // General field posts use one-cell arrival tolerance; this short
        // firing step requires the exact post or a real Ready shot instead.
        if valid&&distance==1&&native_match&&status==FieldStatus::Hold{status=FieldStatus::Travel;}
        if now%30==id%2*PERIOD||status!=FieldStatus::Travel{
            log::info!("auto play: ap086_maneuver {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                "target":leg.contact,"post":leg.post,"started":leg.started,"event":"observed",
                "distance":distance,"initial_distance":leg.initial_distance,"native_match":native_match,
                "valid":valid,"status":format!("{status:?}"),"loss":quote}));
        }
        if valid&&status==FieldStatus::Travel{
            brain.tasking.field_legs.insert(id,leg);
            if !native_match||obs.attack_target(id).is_some(){
                let _=propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(leg.post),
                    Goal::Move{cell:leg.post},Step{risk:Risk::Moderate,..step(Action::Move,local,Method::Local)});
            }
            return;
        }
        brain.tasking.field_legs.remove(&id);
        brain.tasking.field_recent.insert(id,(leg.post,now.saturating_add(600)));
        brain.tasking.field_retry.insert(id,now.saturating_add(90));
    }
    let may_maneuver=conventional&&u.health_permille>=750&&(exposed||now%30==id%2*PERIOD)
        &&brain.tasking.field_retry.get(&id).is_none_or(|&until|now>=until)
        &&brain.tasking.field_legs.get(&id).is_none_or(|l|cell_distance(u.cell,l.post)<=1);
    if may_maneuver{
        let excluded=brain.tasking.field_recent.get(&id).map(|&(at,_)|at);
        if let Some((e,at,loss))=short_maneuver(brain,rules,obs,u,visible,field,excluded,|at|safe(at)){
            if propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(at),
                Goal::Move{cell:at},Step{risk:Risk::Moderate,..step(Action::Move,local,Method::Local)}){
                let distance=cell_distance(u.cell,at).max(0) as u32;
                brain.tasking.field_legs.insert(id,FieldLeg{task,post:at,started:now,
                    initial_distance:distance,progress:Leg::new(now,distance),
                    contact:Some(e.entity_id),support:None,maneuver:true,interrupted:false});
                brain.tasking.field_retry.insert(id,now.saturating_add(90));
                log::info!("auto play: ap086_maneuver {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                    "target":e.entity_id,"post":at,"started":now,"event":"proposed","loss":loss}));
                return;
            }
        }
    }
    if exposed{
        if let Some(p)=brain.tasking.watch_posts.get_mut(&id){p.motion=None;}
        if conventional{
            begin_rotation(brain,obs,u,continuity_group::Cause::Exposure);
            log::info!("auto play: ap086_field_rotation {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                "started":now,"event":"exposure","hp":u.health_permille}));
            rotation_step(brain,rules,obs,out,u,visible,field);
        }else{brain.tasking.field_legs.remove(&id);shelter(brain,rules,obs,out,u,visible,true);}
        return;
    }
    // A short visible economic window is an actionable local choice, not
    // a new strategic Raid. Only a bounded safe waypoint is proposed; a
    // subsequent Attack still needs actual ready fire. Do this before a
    // routine field leg/hold consumes the entire actor decision.
    let recent=brain.tasking.field_recent.get(&id).map(|&(at,_)|at);
    use vera20k_skylyn_core::knowledge::pressure::{self,Contact};
    let anchors=super::map_value::control_anchors(brain,rules,obs,u.cell);
    // Reconsider urgent contacts on the next staggered actor update, even
    // during routine patrol cooldown. Only observed protection can preempt
    // a non-protective contact leg; a live ready shot already returned above.
    let existing=brain.tasking.field_legs.get(&id).and_then(|l|l.contact);
    let protecting=existing.is_some_and(|target|visible.iter().any(|e|
        e.entity_id==target&&home_threat(brain,rules,obs,*e)));
    if now%30==(id%2)*PERIOD&&!protecting{
        let routine_ready=existing.is_none()&&brain.tasking.field_retry.get(&id).is_none_or(|&until|now>=until);
        let mut contacts:Vec<_>=visible.iter().copied().filter_map(|e|{
            if existing==Some(e.entity_id){return None;}
            let kind=pressure_kind(brain,rules,obs,u,e)?;
            let fleeting=existing.is_none()&&matches!(kind,Contact::Assist|Contact::Economy)
                &&brain.tasking.field_legs.get(&id).is_none_or(|l|l.support.is_none()&&!l.maneuver)
                &&obs.destination(id).is_none();
            if !routine_ready&&kind!=Contact::Protect&&!fleeting{return None;}
            let assigned=brain.tasking.field_legs.iter().filter(|(other,l)|**other!=id
                &&l.contact==Some(e.entity_id)&&brain.tasking.book.get(**other)
                    .is_some_and(|d|d.id==l.task&&d.phase!=Phase::AwaitReview)).count();
            // Cover distinct opportunities before duplicating a pressure leg.
            let work=if kind==Contact::Protect{
                // Emergency response is never priced out by a patrol.
                cell_distance(u.cell,e.cell).max(0) as u64
            }else{
                vera20k_skylyn_core::operation::optional_trip(u.cell,e.cell,
                    i32::from(ty.speed),obs.destination(id)).0
            };
            (assigned<2).then_some((kind,assigned,work,e.entity_id,e))
        }).collect();
        contacts.sort_by_key(|&(kind,assigned,work,id,_)|(kind,assigned,work,id));
        let selected=contacts.into_iter().take(6).find_map(|(kind,assigned,_,_,e)|
            pressure_post(rules,obs,u,e,recent,|at|safe(at)
                &&!brain.tasking.field_legs.iter().any(|(&other,l)|other!=id
                    &&l.contact==Some(e.entity_id)&&cell_distance(l.post,at)<=2
                    &&brain.tasking.book.get(other).is_some_and(|d|d.id==l.task&&d.phase!=Phase::AwaitReview)))
                .map(|at|(kind,assigned,e,at)));
        if let Some((kind,assigned,e,at))=selected{
            if propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(at),
                Goal::Move{cell:at},step(Action::Move,local,Method::Local)){
                let distance=cell_distance(u.cell,at).max(0) as u32;
                if !routine_ready&&matches!(kind,Contact::Assist|Contact::Economy){
                    log::info!("auto play: ap118_pressure_window {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":id,"target":e.entity_id,
                        "kind":format!("{kind:?}"),"post":at}));
                }
                if let Some(p)=brain.tasking.watch_posts.get_mut(&id){p.motion=None;}
                brain.tasking.field_legs.insert(id,FieldLeg{task,post:at,started:now,
                    initial_distance:distance,progress:Leg::new(now,distance),
                    contact:Some(e.entity_id),support:None,maneuver:false,interrupted:false});
                brain.tasking.field_retry.insert(id,now.saturating_add(90));
                log::info!("auto play: ap074_field_contact {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                    "target":e.entity_id,"post":at,"distance":distance}));
                log::info!("auto play: ap084_pressure {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                    "target":e.entity_id,"kind":format!("{kind:?}"),"post":at,
                    "started":now,"assigned":assigned,"preempted":existing,"event":"proposed"}));
                return;
            }
        }
    }
    if u.traits.scout&&fragile_scout(rules,obs,id)
        &&brain.tasking.field_legs.get(&id).is_none_or(|l|l.contact.is_none()&&l.support.is_none())
        &&asset_watch(brain,rules,obs,out,u,visible,local){
        brain.tasking.field_legs.remove(&id);
        return;
    }
    if let Some(mut leg)=brain.tasking.field_legs.remove(&id).filter(|l|l.task==task){
        let distance=cell_distance(u.cell,leg.post).max(0) as u32;
        if leg.interrupted{
            // A genuine local interruption must not be mistaken for a
            // blocked travel leg. Re-sample the remaining trip.
            leg.progress.resume(now,distance);
            leg.interrupted=false;
        }
        let contact_valid=leg.contact.is_none_or(|target|visible.iter().any(|e|
            e.entity_id==target&&obs.is_hostile(target)&&(1..=12).contains(&cell_distance(e.cell,leg.post))
                &&attack_ok(brain,rules,obs,u,*e)&&obs.can_contribute_attack(rules,id,target)
                &&!locally_vetoed(brain,now,id,target)
                &&brain.tasking.ineffective.get(&(id,target)).is_none_or(|&until|now>=until)));
        let support_valid=leg.support.is_none_or(|link|front_link_valid(brain,rules,obs,link)
            &&obs.is_cell_visible(leg.post.0,leg.post.1)
            &&obs.selected_direct_fire(rules,id,link.target).is_some_and(|f|f.output90_milli>0));
        let native_match=obs.destination(id)==Some(leg.post);
        let mut status=leg.progress.observe_native(now,distance,safe(leg.post)&&contact_valid&&support_valid,native_match);
        if let Some(link)=leg.support{
            if status==FieldStatus::Hold&&distance<=1{status=FieldStatus::Complete;}
            if now%60==0||matches!(status,FieldStatus::Complete|FieldStatus::Blocked){
                log::info!("auto play: ap085_reinforce {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                    "leader":link.leader,"leader_task":link.leader_task.0,"target":link.target,
                    "post":leg.post,"started":leg.started,"event":"observed",
                    "distance":distance,"initial_distance":leg.initial_distance,
                    "native_match":native_match,"valid":support_valid,
                    "joined":support_valid&&distance<=1&&brain.census.unit(link.leader)
                        .is_some_and(|v|cell_distance(v.cell,u.cell)<=7),
                    "status":format!("{status:?}")}));
            }
        }
        // An arrived contact leg with another safe, meaningful stage need
        // not wait out a quiet-post dwell timer. Retire only the movement
        // method, preserve the duty, and reconsider on the next actor pass.
        let continuation=distance<=1&&contact_valid&&status==FieldStatus::Hold
            &&now%30!=(id%2)*PERIOD
            &&brain.tasking.field_retry.get(&id).is_none_or(|&until|now>=until)
            &&leg.contact.is_some_and(|target|visible.iter().copied().find(|e|e.entity_id==target)
                .is_some_and(|e|pressure_kind(brain,rules,obs,u,e).is_some()
                    &&pressure_post(rules,obs,u,e,Some(leg.post),|at|safe(at)).is_some()));
        if continuation{status=FieldStatus::Complete;}
        if let Some(target)=leg.contact{
            if now%60==0||matches!(status,FieldStatus::Complete|FieldStatus::Blocked){
                log::info!("auto play: ap084_pressure {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                    "target":target,"post":leg.post,"started":leg.started,
                    "event":"observed","native_match":native_match,"distance":distance,
                    "initial_distance":leg.initial_distance,"valid":contact_valid,
                    "status":format!("{status:?}"),"continuation":continuation}));
            }
        }
        // A valuable occupied post is work, not a reason to wander when a
        // timer expires. Reconsider it when resources change or a newly
        // observed economic target creates a better immediate window.
        if status==FieldStatus::Complete&&leg.contact.is_none()&&leg.support.is_none(){
            let valuable=home(brain).is_none_or(|at|cell_distance(at,leg.post)>12)
                &&(super::map_value::mineral_cover_at(brain,rules,obs,leg.post,5).meaningful()
                    ||pressure::asset_value(leg.post,&anchors)>0);
            let incumbent=brain.tasking.field_legs.iter().any(|(&other,l)|other<id
                &&cell_distance(l.post,leg.post)<=6&&l.contact.is_none()&&l.support.is_none()
                &&brain.tasking.book.get(other).is_some_and(|d|d.id==l.task&&d.phase!=Phase::AwaitReview)
                &&brain.census.unit(other).is_some_and(|v|cell_distance(v.cell,l.post)<=1
                    &&super::regional_advantage::usable(brain,obs,v)&&v.health_permille>=650));
            // Actual ready fire or an admissible pressure step already
            // returned above. A nearby but unsafe contact cannot evict
            // a controller from its still-useful safe post.
            let opportunity=false;
            if deployment::retain_control(valuable,incumbent,opportunity){
                status=FieldStatus::Hold;
            }
            if now%60==0||status==FieldStatus::Complete{
                log::info!("auto play: ap081_control_review {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                    "post":leg.post,"distance":distance,"valuable":valuable,
                    "other_incumbent":incumbent,"opportunity":opportunity,
                    "retained":status==FieldStatus::Hold}));
                log::info!("auto play: ap084_control {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                    "post":leg.post,"started":leg.started,"distance":distance,
                    "asset_value":pressure::asset_value(leg.post,&anchors),
                    "retained":status==FieldStatus::Hold,"other_incumbent":incumbent}));
            }
        }
        if now%60==0||matches!(status,FieldStatus::Complete|FieldStatus::Blocked){
            log::info!("auto play: ap071_field {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,"status":format!("{status:?}"),
                "post":leg.post,"distance":distance,"started":leg.started,"initial_distance":leg.initial_distance,"observed":true,"native_match":native_match}));
        }
        match status{
            FieldStatus::Travel=>{
                let post=leg.post;
                brain.tasking.field_legs.insert(id,leg);
                if obs.destination(id)!=Some(post)||obs.attack_target(id).is_some(){
                    let _=propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(post),
                        Goal::Move{cell:post},step(Action::Move,local,Method::Local));
                }
                return;
            }
            FieldStatus::Hold=>{
                brain.tasking.field_legs.insert(id,leg);
                if !safe_field_hold(brain,rules,obs,out,u,visible,true,obs.attack_target(id)){
                    shelter(brain,rules,obs,out,u,visible,true);
                }
                return;
            }
            FieldStatus::Complete|FieldStatus::Blocked=>{
                if leg.support.is_some()&&status==FieldStatus::Complete{
                    // A transit is not a quiet garrison. Reconsider current
                    // contact or another bounded transit next actor pass.
                    brain.tasking.field_retry.remove(&id);
                    return;
                }
                brain.tasking.field_recent.insert(id,(leg.post,now.saturating_add(600)));
                if leg.contact.is_none()&&leg.support.is_none()&&distance<=1{
                    let history=brain.tasking.patrol_history.entry(id).or_default();
                    history.retain(|&(at,until)|now<until&&cell_distance(at,leg.post)>4);
                    history.push((leg.post,now.saturating_add(900)));
                    if history.len()>4{history.remove(0);}
                }
                if continuation{return;}
            }
        }
    }
    if brain.tasking.field_retry.get(&id).is_some_and(|&until|now<until){
        if !safe_field_hold(brain,rules,obs,out,u,visible,true,obs.attack_target(id)){
            shelter(brain,rules,obs,out,u,visible,true);
        }
        return;
    }
    brain.tasking.field_retry.insert(id,now.saturating_add(90));
    let recent=brain.tasking.field_recent.get(&id).map(|&(at,_)|at);
    if let Some((link,at))=reinforcement_post(brain,rules,obs,u,links,recent,|at|safe(at)){
        if propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(at),
            Goal::Move{cell:at},step(Action::Move,local,Method::Local)){
            let distance=cell_distance(u.cell,at).max(0) as u32;
            brain.tasking.field_legs.insert(id,FieldLeg{task,post:at,started:now,
                initial_distance:distance,progress:Leg::new(now,distance),
                contact:None,support:Some(link),maneuver:false,interrupted:false});
            log::info!("auto play: ap085_reinforce {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
                "leader":link.leader,"leader_task":link.leader_task.0,"target":link.target,
                "anchor":link.anchor,"post":at,"started":now,"event":"proposed",
                "protective":link.protective,"ready_peers":link.ready}));
            return;
        }
    }
    let home=home(brain);
    let mut guides=super::map_value::field_guides(brain,rules,obs,u,visible);
    for &at in anchors.iter().take(4){
        if !guides.contains(&at){guides.push(at);}
    }
    let worth=|e:&EnemyEntity|obs.object_type(rules,e.type_id).is_some_and(|t|
        t.resource_gatherer||t.resource_destination||t.produce_cash_amount>0||t.engineer||t.factory_type().is_some());
    let mut contacts:Vec<_>=visible.iter().copied().filter(|e|worth(e)&&attack_ok(brain,rules,obs,u,*e)
        &&obs.can_contribute_attack(rules,id,e.entity_id)&&cell_distance(u.cell,e.cell)<=24).collect();
    contacts.sort_by_key(|e|(cell_distance(u.cell,e.cell),e.entity_id));contacts.truncate(4);
    let nodes:BTreeMap<_,_>=super::map_value::field_nodes(brain,rules,obs,u.cell,ty.movement_zone)
        .into_iter().collect();
    let mut options:BTreeSet<Cell>=nodes.keys().copied().collect();
    for e in &contacts{
        if let Some(at)=super::regional_advantage::staging_post(rules,obs,u,*e,visible,recent){options.insert(at);}
        if let Some(f)=obs.selected_direct_fire(rules,id,e.entity_id){
            let at=safety::approach_post(u.cell,e.cell,f.range_cells().max(1));
            options.insert(at);
        }
    }
    // Authored public sites and present mineral fields are not hidden enemy
    // positions. No target command is issued to a remembered site.
    if let Some((_,at))=super::asset_ops::initial_public_post(rules,obs,u.cell,ty.movement_zone,14,
        |_,at|safe(at)&&recent.is_none_or(|p|cell_distance(at,p)>4)){options.insert(at);}
    for r in [6i32,10,14]{
        for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)]{
            if let (Ok(x),Ok(y))=(u16::try_from(i32::from(u.cell.0)+dx),u16::try_from(i32::from(u.cell.1)+dy)){
                options.insert((x,y));
            }
        }
    }
    // A useful distant observation/control site may need several safe legs
    // across already revealed ground. No native object-target order follows.
    for &goal in &guides{
        let d=cell_distance(u.cell,goal);
        for length in [6,10,14]{
            if d>length{
                options.insert(safety::approach_post(u.cell,goal,d-length));
            }
        }
    }
    let history=brain.tasking.patrol_history.get(&id).map_or(&[][..],|h|h.as_slice());
    let mut ranked=Vec::new();
    for at in options{
        let distance=cell_distance(u.cell,at);
        if !(3..=16).contains(&distance)||!obs.is_cell_in_playfield(at.0,at.1)
            ||!obs.is_ground_walkable(at.0,at.1)||anchors.contains(&at)
            ||recent.is_some_and(|p|cell_distance(at,p)<=4){continue;}
        // A post should close a visible economic window, not just be nearby.
        let economic=contacts.iter().any(|e|cell_distance(at,e.cell)<cell_distance(u.cell,e.cell)
            &&cell_distance(at,e.cell)<=12);
        let mineral=if home.is_some_and(|p|cell_distance(p,at)<=12){0}else{
            super::map_value::mineral_cover_at(brain,rules,obs,at,5).control_value(0)
                .max(nodes.get(&at).copied().unwrap_or(0))
                .saturating_add(pressure::asset_value(at,&anchors))
        };
        let frontier=!obs.is_cell_revealed(at.0,at.1);
        let forward=home.map_or(0,|p|(cell_distance(p,at)-cell_distance(p,u.cell)).max(0) as u32);
        let covered=brain.tasking.field_legs.iter().filter(|(other,l)|**other!=id&&cell_distance(l.post,at)<=4).count() as u32;
        // A revealed empty cell is useful only if it advances a real lead;
        // a random walk is not exploration or pressure.
        let advance=guides.iter().map(|&goal|
            cell_distance(u.cell,goal).saturating_sub(cell_distance(at,goal)).max(0) as u32)
            .max().unwrap_or(0);
        if !economic&&mineral==0&&!frontier&&advance==0{continue;}
        let value=deployment::value(economic,mineral,frontier,forward,distance as u32,covered)
            .saturating_add(deployment::transit_value(advance,covered));
        let revisited=!economic&&vera20k_skylyn_core::knowledge::scouting::recently_visited(at,now,history);
        if value>0{ranked.push((revisited,std::cmp::Reverse(value),at));}
    }
    ranked.sort_unstable();
    let selected=ranked.iter().copied().filter(|(revisited,_,_)|!*revisited).take(24)
        .find(|&(_,_,at)|safe(at)).or_else(||ranked.into_iter().filter(|(revisited,_,_)|*revisited)
            .take(8).find(|&(_,_,at)|safe(at)));
    let history_len=history.len();
    if let Some((revisited,score,at))=selected{
        if propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(at),
            Goal::Move{cell:at},step(Action::Move,local,Method::Local)){
            let distance=cell_distance(u.cell,at).max(0) as u32;
            brain.tasking.field_legs.insert(id,FieldLeg{task,post:at,started:now,initial_distance:distance,
                progress:Leg::new(now,distance),contact:None,support:None,maneuver:false,interrupted:false});
            log::info!("auto play: ap071_field {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,"status":"Proposed",
                "post":at,"score":score.0,"started":now,"initial_distance":distance,"distance":distance,"observed":false,"objective":format!("{local:?}"),"guide_count":guides.len()}));
            log::info!("auto play: ap083_patrol_choice {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,"post":at,
                "history":history_len,"revisited":revisited,"started":now}));
            return;
        }
    }
    if now%90==0{log::info!("auto play: ap071_field {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,"status":if selected.is_some(){"ProposalDeferred"}else{"NoQualifiedPost"}}));}
    if !safe_field_hold(brain,rules,obs,out,u,visible,true,obs.attack_target(id)){
        shelter(brain,rules,obs,out,u,visible,true);
    }
}

/// A rotating body retains its exact lease, but contributes neither guns
/// nor cohesion. Safety remains a native operation; recovery never buys a
/// replacement or fabricates a repair receipt.
fn begin_rotation(brain:&mut AssistBrain,obs:&Observation<'_>,u:&Unit,cause:continuity_group::Cause){
    let id=u.entity_id;let now=obs.tick();
    let Some(task)=brain.tasking.book.get(id).filter(|d|d.phase!=Phase::AwaitReview).map(|d|d.id)else{return;};
    if brain.tasking.rotating(id){return;}
    brain.tasking.rotations.insert(id,(task,continuity_group::Rotation::new(now,cause)));
    if let Some(leg)=brain.tasking.field_legs.remove(&id).filter(|l|l.task==task){
        // Don't immediately reselect the very leg which we just abandoned.
        brain.tasking.field_recent.insert(id,(leg.post,now.saturating_add(600)));
    }
    brain.tasking.front_moves.remove(&id);brain.tasking.approaches.remove(&id);
    log::info!("auto play: ap067_rotation {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,"event":"Begin",
        "cause":format!("{cause:?}"),"hp":u.health_permille}));
}

fn rotation_clear(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,visible:&[EnemyEntity],
    field:&super::regional_advantage::Field)->bool{
    safety::safe_attack_leg(rules,obs,u,u.cell,visible)
        &&continuity_group::reentry_clear(obs.health(u.entity_id).unwrap_or(0).max(0) as u64*1000,
            field.pressure(rules,obs,u.entity_id,u.cell))
}
fn sample_rotation(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,visible:&[EnemyEntity],
    field:&super::regional_advantage::Field){
    use continuity_group::{Cause,RotationStep,WOUNDED};
    let id=u.entity_id;let now=obs.tick();
    if u.health_permille<WOUNDED{begin_rotation(brain,obs,u,Cause::Wounded);}
    if !brain.tasking.rotating(id){return;}
    let safe=rotation_clear(rules,obs,u,visible,field);
    let Some((task,watch))=brain.tasking.rotations.get_mut(&id)else{return;};
    let stage=watch.observe(now,u.health_permille,safe,u.in_service());
    let task=*task;let cause=watch.cause;
    if now%60==0||matches!(stage,RotationStep::Ready|RotationStep::Review){
        log::info!("auto play: ap067_rotation {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
            "event":format!("{stage:?}"),"cause":format!("{cause:?}"),"hp":u.health_permille,"safe":safe,"service":u.in_service()}));
    }
    match stage{
        RotationStep::Ready=>{brain.tasking.rotations.remove(&id);}
        RotationStep::Review=>{
            brain.tasking.rotations.remove(&id);
            brain.tasking.book.conclude(now,id,task,EndReason::SafetyBlocked,ReviewScope::Actor);
        }
        _=>{}
    }
}

fn rotation_step(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,u:&Unit,
    visible:&[EnemyEntity],field:&super::regional_advantage::Field){
    let id=u.entity_id;
    // Wounded units may need native rear service; merely waiting at a
    // front position cannot heal them. A healthy exposed actor instead
    // preserves a safe local post rather than marching all the way home.
    if u.in_service(){return;}
    let wounded=brain.tasking.rotations.get(&id).is_some_and(|(_,w)|w.cause==continuity_group::Cause::Wounded);
    if wounded||!rotation_clear(rules,obs,u,visible,field){
        shelter(brain,rules,obs,out,u,visible,true);
    }else if !brain.tasking.shelter_moves.get(&id).is_some_and(|&(at,until)|
        obs.tick()<until&&obs.destination(id)==Some(at)&&cell_distance(u.cell,at)>1
            &&safety::withdrawal_leg_safe(rules,obs,u,at,visible)){
        cancel_front_attack(brain,rules,obs,out,u);
    }
}

/// A detached healthy member closes only a bounded, safe leg to a live
/// cohort. No attack permission comes from this move or its receipt.
fn regroup(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,u:&Unit,
    anchor:Cell,members:&BTreeSet<u64>,visible:&[EnemyEntity])->bool{
    use super::front_support as host;
    let id=u.entity_id;let now=obs.tick();
    if members.is_empty()||cell_distance(u.cell,anchor)<=5||!safety::safe_attack_leg(rules,obs,u,u.cell,visible){return false;}
    let Some(task)=brain.tasking.book.get(id).map(|d|d.id)else{return false;};
    // Reuse a still-relevant, independently safe leg. No reset of the
    // observed motion clock when the same request is reissued.
    let prior=brain.tasking.front_moves.get(&id).copied().filter(|m|m.task==task);
    let excluded=brain.tasking.front_excluded.get(&id).copied();
    let post=prior.map(|m|m.waypoint).filter(|&at|Some(at)!=excluded
        &&vera20k_skylyn_core::knowledge::support::tether_step(u.cell,at,anchor)
        &&obs.is_cell_visible(at.0,at.1)&&orders::reachable(rules,obs,id,at)
        &&safety::safe_attack_leg(rules,obs,u,at,visible))
        .or_else(||host::follow_post(rules,obs,u,&host::Anchor{cell:anchor,members:members.clone()},visible,excluded));
    let Some(at)=post.filter(|&at|orders::reachable(rules,obs,id,at)) else{return false;};
    if obs.destination(id)==Some(at)&&prior.is_some_and(|m|m.waypoint==at){return true;}
    if !propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(at),
        Goal::Move{cell:at},step(Action::Move,Local::Rally,Method::Local)){return false;}
    if prior.is_none_or(|m|m.waypoint!=at){
        let eta=obs.object_type(rules,u.type_id).and_then(|t|super::action_tools::travel_time(t,u.cell,at))
            .unwrap_or(TickRange::exact(240));
        brain.tasking.front_moves.insert(id,Motion::new(task,now,u.cell,at,eta));
    }
    log::info!("auto play: ap067_regroup {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
        "from":u.cell,"post":at,"anchor":anchor,"members":members}));
    true
}

/// Quiet asset watch: known friendly property, known ground, safe leg,
/// positive local value. A stored post is a method of the exact current
/// duty. Combat can interrupt it; no hidden contact or enemy route is used.
fn asset_watch(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    u:&Unit,visible:&[EnemyEntity],local:Local)->bool{
    use vera20k_skylyn_core::knowledge::security::{WatchCandidate,watch_rank};
    let id=u.entity_id;let now=obs.tick();
    let Some(task)=brain.tasking.book.get(id).filter(|d|d.phase!=Phase::AwaitReview
        &&d.spec.objective()==Some(local)
        &&brain.procurement.allows_duty(brain,rules,obs,d.spec.lease,d.spec.goal)).map(|d|d.id)else{return false;};
    if !obs.forces_enabled()||!super::regional_advantage::usable(brain,obs,u)
        ||!mobile_field_unit(rules,obs,u)||u.health_permille<650{return false;}
    let radius=if local==Local::Defense{24}else{14};
    let mut assets:Vec<_>=brain.census.units.iter().filter(|v|v.slot==Slot::Building)
        .filter_map(|v|{
            if !obs.owns_object(v.entity_id){return None;}
            let at=obs.observed_object_cell(v.entity_id)?;
            let t=obs.entity_type(rules,v.entity_id)?;
            let value=if t.construction_yard||t.resource_destination{3}
                else if t.factory_type().is_some()||t.produce_cash_amount>0{2}
                else if t.capturable&&!t.bridge_repair_hut{1}else{return None;};
            (cell_distance(u.cell,at)<=radius).then_some((v.entity_id,at,value))
        }).collect();
    assets.sort_by_key(|&(a,at,value)|(std::cmp::Reverse(value),cell_distance(u.cell,at),a));
    assets.truncate(8);
    let guns=safety::envelopes(rules,obs,id,visible,true);
    let valid=|brain:&AssistBrain,at:Cell|obs.is_cell_visible(at.0,at.1)&&obs.is_cell_in_playfield(at.0,at.1)
        // Same scope as the final Defense move filter. A safe but
        // unauthorized post is not a candidate and cannot stall this actor.
        &&(local!=Local::Defense||brain.census.home_cells.iter().any(|&home|cell_distance(home,at)<=18)
            ||super::convergence::near_income(&brain.census,at))
        &&obs.is_ground_walkable(at.0,at.1)&&orders::reachable(rules,obs,id,at)
        &&safety::safe_leg(&guns,u.cell,at,false)
        &&brain.safety.known_control_leg(rules,obs,id,u.cell,at,false)
        &&(obs.destination(id)!=Some(at)||{
            let mut from=u.cell;
            obs.own_route_prefix(id).into_iter().all(|next|{
                let safe=safety::safe_leg(&guns,from,next,false)
                    &&brain.safety.known_control_leg(rules,obs,id,from,next,false);
                from=next;safe
            })
        });
    let old=brain.tasking.watch_posts.get(&id).copied();
    let near_asset=|asset,at|assets.iter().any(|&(a,base,_)|a==asset&&(4..=10).contains(&cell_distance(base,at)));
    let mut post=old.filter(|p|p.task==task&&near_asset(p.asset,p.cell)&&valid(brain,p.cell));
    if let Some(mut p)=post{
        if cell_distance(u.cell,p.cell)>1{
            if let Some(mut m)=p.motion{
                if observe_motion(obs,u,&mut m,false)==Progress::Stalled{
                    brain.tasking.watch_excluded.insert(id,(p.cell,now.saturating_add(300)));
                    post=None;
                }else{p.motion=Some(m);post=Some(p);}
            }
        }else{p.motion=None;post=Some(p);}
    }
    if post.is_none(){
        brain.tasking.watch_posts.remove(&id);
        let excluded=brain.tasking.watch_excluded.get(&id).filter(|(_,until)|now<*until).map(|&(at,_)|at);
        let others:Vec<_>=brain.tasking.watch_posts.iter().filter(|(other,p)|
            **other!=id&&brain.tasking.book.get(**other).is_some_and(|d|d.id==p.task&&d.phase!=Phase::AwaitReview)
            &&brain.census.unit(**other).is_some_and(|v|super::regional_advantage::usable(brain,obs,v))
            &&obs.owns_object(p.asset)
            &&(obs.observed_object_cell(**other).is_some_and(|at|cell_distance(at,p.cell)<=1)
                ||obs.destination(**other)==Some(p.cell)||p.motion.is_some())).map(|(_,p)|*p).collect();
        let neighbors:Vec<_>=others.iter().map(|p|p.cell).collect();
        let mut best=None;
        for &(asset,base,value) in &assets{
            let assigned=others.iter().filter(|p|p.asset==asset).count().min(2) as u8;
            for r in [5i32,8]{
                for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)]{
                    let (Ok(x),Ok(y))=(u16::try_from(i32::from(base.0)+dx),u16::try_from(i32::from(base.1)+dy))else{continue;};
                    let at=(x,y);
                    if Some(at)==excluded||!near_asset(asset,at){continue;}
                    let Some(rank)=watch_rank(WatchCandidate{asset,cell:at,value,
                        distance:cell_distance(u.cell,at).max(0) as u32,assigned},&neighbors)else{continue;};
                    if best.is_none_or(|(prior,_,_)|rank<prior)&&valid(brain,at){best=Some((rank,asset,at));}
                }
            }
        }
        post=best.map(|(_,asset,cell)|WatchPost{task,asset,cell,motion:None});
    }
    let Some(mut p)=post else{return false;};
    let arrived=cell_distance(u.cell,p.cell)<=1;
    let matching=obs.destination(id)==Some(p.cell);
    if arrived{
        if !safe_field_hold(brain,rules,obs,out,u,visible,true,obs.attack_target(id)){return false;}
        p.motion=None;
    }else{
        if !matching||obs.attack_target(id).is_some(){
            if !propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(p.cell),
                Goal::Move{cell:p.cell},step(Action::Move,local,Method::Local)){
                // Preserve an existing validated intent for retry; a failed
                // proposal is not evidence of movement.
                if old.is_none_or(|o|o.cell!=p.cell||o.task!=task){return false;}
            }
        }
        if p.motion.is_none(){
            let eta=obs.object_type(rules,u.type_id).and_then(|t|super::action_tools::travel_time(t,u.cell,p.cell))
                .unwrap_or(TickRange::exact(240));
            p.motion=Some(Motion::new(task,now,u.cell,p.cell,eta));
        }
    }
    brain.tasking.watch_posts.insert(id,p);
    if now%60==0||old.is_none_or(|o|o.cell!=p.cell){
        log::info!("auto play: ap091_watch {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,
            "asset":p.asset,"post":p.cell,"cell":u.cell,"arrived":arrived,
            "native_match":matching,"holding":arrived&&obs.attack_target(id).is_none()
                &&obs.destination(id).is_none_or(|at|cell_distance(u.cell,at)<=1)
                &&obs.own_destination_object(id).is_none(),"method":format!("{local:?}")
        }));
    }
    true
}

/// Allocate bounded approach recommendations across distinct local
/// threats. Exact Defense duties still own all execution, and local ready
/// fire is never delayed to wait for group assembly.
fn defense_responses(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,units:&[Unit],
    visible:&[EnemyEntity],fire:&GroupFirePlan)->BTreeMap<u64,u64>{
    let now=obs.tick();
    let mut contacts:Vec<_>=visible.iter().copied().filter(|e|home_threat(brain,rules,obs,*e)).collect();
    let risks:BTreeMap<_,_>=contacts.iter().filter_map(|&e|
        capture_risk(brain,rules,obs,e).map(|r|(e.entity_id,r))).collect();
    contacts.sort_by_key(|e|(std::cmp::Reverse(risks.get(&e.entity_id).map_or(0,|r|r.urgency)),
        brain.census.home_cells.iter().map(|&at|cell_distance(at,e.cell)).min().unwrap_or(i32::MAX),e.entity_id));
    contacts.truncate(24);
    let mut rows=Vec::new();let mut ready=Vec::new();let mut busy=Vec::new();
    for u in units.iter().filter(|u|super::regional_advantage::usable(brain,obs,u)
        &&!brain.tasking.rotating(u.entity_id)&&brain.tasking.book.get(u.entity_id)
            .is_some_and(|d|d.phase!=Phase::AwaitReview)).take(24){
        let id=u.entity_id;
        let admitted=|e:EnemyEntity|attack_ok(brain,rules,obs,u,e)
            &&!locally_vetoed(brain,now,id,e.entity_id)
            &&brain.tasking.ineffective.get(&(id,e.entity_id)).is_none_or(|&until|now>=until);
        if let Some(target)=fire.chosen.get(&id).copied().filter(|&target|local_fire(rules,obs,id,target)){
            busy.push(id);
            if obs.attack_target(id)==Some(target){ready.push((id,target));}
            continue;
        }
        if let Some(target)=obs.attack_target(id).filter(|&t|contacts.iter().any(|e|
            e.entity_id==t&&local_fire(rules,obs,id,t)&&admitted(*e))){
            ready.push((id,target));continue;
        }
        for &e in &contacts{
            if !admitted(e)||!obs.can_contribute_attack(rules,id,e.entity_id)
                ||brain.tasking.approach_retry.get(&(id,e.entity_id)).is_some_and(|&(_,until)|now<until)
                ||cell_distance(u.cell,e.cell)>30{continue;}
            let urgency=risks.get(&e.entity_id).map_or(0,|r|r.urgency);
            if local_fire(rules,obs,id,e.entity_id){
                // Unassigned ready fire is independently evaluated in
                // execution; do not invent a current shot for coverage.
                continue;
            }
            let Some(ty)=obs.object_type(rules,u.type_id)else{continue;};
            if !obs.has_zone_grid()||!obs.can_reach(ty.movement_zone,u.cell,e.cell){continue;}
            rows.push(vera20k_skylyn_core::knowledge::security::Response{actor:id,target:e.entity_id,urgency,
                distance:cell_distance(u.cell,e.cell).max(0) as u32});
        }
    }
    let selected=vera20k_skylyn_core::knowledge::security::distribute(&rows,&ready,&busy,24);
    if !risks.is_empty()&&now%60==0{
        log::info!("auto play: ap089_security {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"risk":risks.iter().map(|(&target,r)|
                (target,r.asset,r.urgency)).collect::<Vec<_>>(),"ready":ready,"planned_busy":busy,
            "approaches":selected.iter().map(|(&a,&t)|(a,t)).collect::<Vec<_>>()
        }));
    }
    selected
}

/// Every remote actor needs a physical peer among actual participants
/// or an observed nearby same-target ready native attack. Re-evaluate
/// after L3 asks so a refused participant cannot authorize a lone advance.
fn supported_launch(remote:&BTreeMap<u64,Cell>,standing:&BTreeMap<u64,Cell>)
    ->(BTreeSet<u64>,BTreeSet<u64>){
    let mut supported=BTreeSet::new();
    let mut witnesses=BTreeSet::new();
    for (&id,&at) in remote{
        if remote.iter().any(|(&peer,&cell)|peer!=id&&cell_distance(at,cell)<=10){
            supported.insert(id);
        }else if let Some((&peer,_))=standing.iter().find(|&(&peer,&cell)|
            peer!=id&&cell_distance(at,cell)<=10){
            supported.insert(id);
            witnesses.insert(peer);
        }
    }
    (supported,witnesses)
}

fn group(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,spec:Spec,units:&[Unit],visible:&[EnemyEntity],
    region_field:&super::regional_advantage::Field){
    let now=obs.tick();let Some(local)=spec.objective()else{return;};
    for u in units{sample_rotation(brain,rules,obs,u,visible,region_field);}
    // Choose a reachable common assembly region, not a global home tile
    // on another island. A released front supplies the reinforcement anchor.
    let previous=brain.tasking.groups.get(&spec.lease.demand);
    let front=previous.filter(|c|!c.released().is_empty());
    let usable=|u:&Unit|super::regional_advantage::usable(brain,obs,u)
        &&!brain.tasking.rotating(u.entity_id)
        &&brain.tasking.book.get(u.entity_id).is_some_and(|d|d.phase!=Phase::AwaitReview);
    let retained=brain.tasking.assembly_posts.get(&spec.lease.demand).copied();
    let candidates=retained.into_iter().chain(home(brain)).chain(units.iter().filter(|u|usable(u))
        .filter(|u|front.is_none_or(|c|c.released().contains(&u.entity_id))).map(|u|u.cell));
    let score=|at:Cell|{
            let reachable=units.iter().filter(|u|usable(u)
                &&orders::reachable(rules,obs,u.entity_id,at)).count();
            // Prefer destinations that have actual safe approaches, rather
            // than rallying the reinforcements into the enemy's gun position.
            let safe=units.iter().filter(|u|usable(u)).take(8).filter(|u|
                orders::reachable(rules,obs,u.entity_id,at)&&safety::safe_attack_leg(rules,obs,u,at,visible)).count();
            let near=units.iter().filter(|u|usable(u)&&cell_distance(u.cell,at)<=8).count();
            // For a stock rally or defense, prefer the stable friendly
            // anchor whenever equally reachable/safe. Do not shift the
            // assembly point just because one member moved a cell.
            (safe,reachable,matches!(local,Local::Rally|Local::Defense)&&home(brain)==Some(at),near,std::cmp::Reverse(at))
        };
    let mut scored=BTreeSet::new();
    let anchor=candidates.take(16).filter(|&at|scored.insert(at)&&obs.is_ground_walkable(at.0,at.1))
        .map(|at|(score(at),at)).max_by_key(|(s,_)|*s)
        .map(|(best,at)|retained.filter(|&old|obs.is_ground_walkable(old.0,old.1)
            &&{let q=score(old);q.0>0&&q.0==best.0&&q.1+1>=best.1&&q.3+1>=best.3}).unwrap_or(at));
    let Some(anchor)=anchor else{
        for u in units{if brain.tasking.rotating(u.entity_id){rotation_step(brain,rules,obs,out,u,visible,region_field);}
            else{shelter(brain,rules,obs,out,u,visible,true);}}
        return;
    };
    let members:BTreeSet<_>=units.iter().map(|u|u.entity_id).collect();
    let assembled:BTreeSet<_>=units.iter().filter(|u|usable(u)&&cell_distance(u.cell,anchor)<=8
        &&orders::reachable(rules,obs,u.entity_id,anchor)).map(|u|u.entity_id).collect();
    let live_members:BTreeSet<_>=units.iter().filter(|u|usable(u)).map(|u|u.entity_id).collect();
    brain.tasking.assembly_posts.insert(spec.lease.demand,anchor);
    let released=if local==Local::Defense{members.clone()}else{
        let cohort=brain.tasking.groups.entry(spec.lease.demand).or_default();
        // Only an exact coordinated operation still has an assembly
        // threshold. Independent field-control duties run separately.
        let release_threshold=spec.threshold;
        let prior=cohort.update(release_threshold,&members,&assembled);
        if matches!(spec.goal,Strategic::Attack(_))&&prior.len()>=2{
            let witnesses:BTreeSet<_>=prior.intersection(&live_members).copied().collect();
            let beside=units.iter().filter(|u|live_members.contains(&u.entity_id)&&!prior.contains(&u.entity_id)
                &&continuity_group::supported(u.entity_id,&witnesses,|id|units.iter().any(|v|v.entity_id==id
                    &&cell_distance(u.cell,v.cell)<=5&&orders::reachable(rules,obs,u.entity_id,v.cell))))
                .map(|u|u.entity_id).collect();
            cohort.join_supported(&members,&beside)
        }else{prior}
    };
    if now%150==0 {
        log::info!("auto play: ap033_cohort tick={now} decision={}:{} goal={:?} threshold={} members={} assembled={} released={}",
            spec.lease.demand.decision.id.0,spec.lease.demand.decision.revision,spec.goal,spec.threshold,
            members.len(),assembled.len(),released.len());
    }
    let previously_released=!released.is_empty();
    let released:BTreeSet<_>=released.intersection(&live_members).copied().collect();
    let target=match local{
        Local::Assault(id)=>visible.iter().find(|e|e.entity_id==id).copied(),
        Local::Contest(prize)=>super::economic_control::contest_defender(brain,rules,obs,prize,visible),
        _=>None,
    };
    if let Strategic::Attack(id)=spec.goal{
        if !previously_released&&target.is_some(){
            if let Some((until,preparing))=brain.director.l1.front_assembly(id,now){
                let distance=units.iter().filter(|u|live_members.contains(&u.entity_id)).map(|u|
                    u64::try_from(cell_distance(u.cell,anchor)).unwrap_or(0)).sum::<u64>();
                let watch=brain.tasking.assemblies.entry(id)
                    .or_insert_with(||AssemblyWatch::new(now,until,anchor));
                if watch.until!=until{*watch=AssemblyWatch::new(now,until,anchor);}
                let outcome=watch.observe(now,members.len() as u32,assembled.len() as u32,
                    spec.threshold,preparing,anchor,distance);
                if now%150==0||outcome==Assembly::Review{
                    log::info!("auto play: ap046_assembly {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"target":id,"until":until,
                        "required":spec.threshold,"members":members.len(),"assembled":assembled.len(),
                        "preparing":preparing,"outcome":format!("{outcome:?}")
                    }));
                }
                if outcome==Assembly::Review{
                    for u in units{
                        blocked(brain,now,u.entity_id,EndReason::NoProgress);
                        front_review_hold(brain,rules,obs,out,u,visible);
                    }
                    return;
                }
            }
        }else if previously_released{brain.tasking.assemblies.remove(&id);}
    }
    if matches!(local,Local::Assault(_))&&target.is_some_and(|e|pressure(brain,rules,obs,spec,e,units)){
        for u in units{
            if let (Some(e),Some(task))=(target,brain.tasking.book.get(u.entity_id).map(|d|d.id)){
                brain.tasking.front_veto.insert((u.entity_id,e.entity_id),(task,now.saturating_add(300)));
            }
            blocked(brain,now,u.entity_id,EndReason::NoProgress);
            front_review_hold(brain,rules,obs,out,u,visible);
        }
        return;
    }
    // A real home threat may be answered immediately. Otherwise no long
    // attack until the authorized cohort is physically gathered.
    let active_units:Vec<_>=units.iter().copied().filter(|u|live_members.contains(&u.entity_id)).collect();
    let advancing_progress=target.map(|e|observe_approaches(brain,rules,obs,&active_units,e,matches!(spec.goal,Strategic::Attack(_)))).unwrap_or_default();
    let coordinated_fire=matches!(spec.goal,Strategic::Attack(_)|Strategic::Defense|Strategic::AirDefense);
    let fire_plan=if coordinated_fire{group_fire(brain,rules,obs,out,units,visible,
        target.map(|e|e.entity_id),&released,local==Local::Defense,false,region_field)}else{GroupFirePlan::default()};
    for u in units.iter().filter(|u|fire_plan.withdraw.contains(&u.entity_id)){
        begin_rotation(brain,obs,u,continuity_group::Cause::Exposure);
    }
    let defense_targets=if local==Local::Defense{
        defense_responses(brain,rules,obs,units,visible,&fire_plan)
    }else{BTreeMap::new()};
    let released:BTreeSet<_>=released.difference(&fire_plan.withdraw).copied().collect();
    let diverted:BTreeSet<_>=fire_plan.chosen.iter().filter_map(|(&actor,&focus)|
        target.is_some_and(|e|e.entity_id!=focus).then_some(actor)).collect();
    let route_qualified:BTreeSet<_>=target.map(|e|units.iter().filter(|u|
        released.contains(&u.entity_id)&&!diverted.contains(&u.entity_id)&&super::regional_advantage::usable(brain,obs,u)
        &&attack_ok(brain,rules,obs,u,e)&&!locally_vetoed(brain,now,u.entity_id,e.entity_id)&&brain.tasking.approach_retry.get(&(u.entity_id,e.entity_id))
            .is_none_or(|&(_,until)|now>=until)&&brain.tasking.ineffective.get(&(u.entity_id,e.entity_id))
            .is_none_or(|&until|now>=until)).map(|u|u.entity_id).collect()).unwrap_or_default();
    let real_progress=front_progress(brain,obs,&active_units)||!advancing_progress.is_empty();
    if let Some(e)=target{
        if let Some(hp)=obs.health(e.entity_id){sample_trend(brain,now,e.entity_id,hp);}
    }
    // Do not sum guns or HP of detached actors. Quote each bounded pod
    // against the same exact target and choose one viable local front.
    let (quote,pod_members,anchor)=if let Some(e)=target.filter(|_|!released.is_empty()){
        let roster:Vec<_>=units.iter().copied().filter(|u|released.contains(&u.entity_id)
            &&!diverted.contains(&u.entity_id)).collect();
        let mut rows=super::regional_advantage::actor_rows(brain,rules,obs,e,&roster,region_field,
            |u|route_qualified.contains(&u.entity_id));
        let exposed:BTreeSet<_>=rows.iter().filter(|a|a.health>0&&a.current.and_then(|f|
            vera20k_skylyn_core::knowledge::risk::damage(f,90)).is_some_and(|n|n>=a.health/2))
            .map(|a|a.id).collect();
        for u in units.iter().filter(|u|exposed.contains(&u.entity_id)){
            begin_rotation(brain,obs,u,continuity_group::Cause::Exposure);
        }
        rows.retain(|a|!exposed.contains(&a.id));
        let positions:Vec<_>=roster.iter().filter(|u|super::regional_advantage::usable(brain,obs,u)
            &&!brain.tasking.rotating(u.entity_id)).map(|u|formation::Position{actor:u.entity_id,cell:u.cell}).collect();
        let hp=obs.health(e.entity_id).unwrap_or(0).max(0) as u64*1000;
        let recovery=brain.tasking.observed_recovery(e.entity_id,now);
        let evaluated:Vec<_>=formation::pods(&positions,5).into_iter().map(|mut pod|{
            // Geometric proximity across a wall/island is not shared ground
            // cohesion. Native connectivity remains independently required.
            let at=pod.anchor;
            pod.members.retain(|&id|brain.census.unit(id).is_some_and(|u|
                u.cell==at||orders::reachable(rules,obs,id,at)));
            let cohort:Vec<_>=rows.iter().copied().filter(|a|pod.members.contains(&a.id)).collect();
            let q=vera20k_skylyn_core::knowledge::region::assess(&cohort,hp,recovery,
                super::regional_advantage::POLICY);
            let coherent=q.admitted>=if spec.threshold==1{1}else{2};
            let viable=q.verdict==Verdict::Favorable&&coherent;
            let offer=continuity_group::Offer{pod,viable,favorable:q.verdict==Verdict::Favorable,
                admitted:q.admitted,useful:q.useful_ticks,risk:q.value_at_risk};
            (offer,q)
        }).collect();
        let offers:Vec<_>=evaluated.iter().map(|(o,_)|o.clone()).collect();
        let selection=continuity_group::choose(&offers,brain.tasking.active_pod(spec.lease.demand,e.entity_id));
        if let Some((offer,q))=selection.and_then(|i|evaluated.into_iter().nth(i)){
            let pod=offer.pod;
            if offer.viable{brain.tasking.active_pods.insert(spec.lease.demand,(e.entity_id,pod.clone()));}
            else{brain.tasking.active_pods.remove(&spec.lease.demand);}
            let pod_members=pod.members;
            let use_anchor=pod.anchor;
            if now%60==0{
                log::info!("auto play: ap047_pod {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"target":e.entity_id,
                    "released":released.len(),"members":pod_members,"diverted":diverted,
                    "eligible":q.admitted,"verdict":format!("{:?}",q.verdict),
                    "anchor":use_anchor,"threshold":spec.threshold
                }));
            }
            (Some(q),pod_members,use_anchor)
        }else{brain.tasking.active_pods.remove(&spec.lease.demand);(None,BTreeSet::new(),anchor)}
    }else{brain.tasking.active_pods.remove(&spec.lease.demand);(None,BTreeSet::new(),anchor)};
    let released:BTreeSet<_>=released.into_iter().filter(|&id|!brain.tasking.rotating(id)).collect();
    if now%60==0{
        let rotating:Vec<_>=units.iter().filter(|u|brain.tasking.rotating(u.entity_id)).map(|u|u.entity_id).collect();
        log::info!("auto play: ap067_cohort {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"decision":spec.lease.demand.decision.id.0,
            "revision":spec.lease.demand.decision.revision,"slot":spec.lease.demand.slot,
            "target":target.map(|e|e.entity_id),"released":released,"pod":pod_members,
            "eligible":quote.as_ref().map(|q|pod_members.iter().filter(|&&id|q.eligible(id)).collect::<Vec<_>>()),
            "rotating":rotating,"anchor":anchor}));
    }
    let coherent=quote.as_ref().is_some_and(|q|q.admitted>=if spec.threshold==1{1}else{2});
    let evidence=quote.as_ref().map(|q|match q.verdict{
        Verdict::Favorable if coherent=>FrontEvidence::Viable,
        Verdict::Favorable=>FrontEvidence::Uncertain,
        Verdict::Overexposed=>FrontEvidence::Risky,
        Verdict::NoNetEffect=>FrontEvidence::NoEffect,
        Verdict::TooSlow=>FrontEvidence::Uncertain,
        Verdict::Uncertain|Verdict::NoRoute=>FrontEvidence::Uncertain,
    }).or_else(||if target.is_none()&&(match local{
        Local::Assault(_)=>true,
        Local::Contest(prize)=>obs.observed_object_cell(prize).is_none(),
        _=>false,
    }){
        Some(FrontEvidence::TargetLost)
    }else if target.is_some()&&!released.is_empty(){Some(FrontEvidence::Uncertain)}else{None});
    let stage_anchor=if evidence==Some(FrontEvidence::Uncertain)&&quote.as_ref().is_some_and(|q|
        matches!(q.verdict,Verdict::Uncertain|Verdict::NoRoute)){
        target.and_then(|e|{
            let mut leaders:Vec<_>=units.iter().filter(|u|pod_members.contains(&u.entity_id)
                &&super::regional_advantage::usable(brain,obs,u)
                &&obs.can_contribute_attack(rules,u.entity_id,e.entity_id)).collect();
            leaders.sort_by_key(|u|(cell_distance(u.cell,e.cell),u.entity_id));
            leaders.into_iter().take(4).find_map(|u|{
                brain.tasking.front_moves.get(&u.entity_id).map(|m|m.waypoint)
                    .filter(|&at|safety::safe_attack_leg(rules,obs,u,at,visible))
                    .or_else(||super::regional_advantage::staging_post(rules,obs,u,e,visible,
                        brain.tasking.front_excluded.get(&u.entity_id).copied()))
            })
        })
    }else{None};
    let front_method=if let Some(evidence)=evidence{
        let watch_target=target.map_or_else(||match local{Local::Assault(id)|Local::Contest(id)=>id,_=>0},|e|e.entity_id);
        // The ordinary Assault budget belongs to this exact selected pod.
        // Detached, assembling, redirected and paused actors may move, but
        // their motion does not prove this front is closing on its target.
        let ordinary_attack=matches!(spec.goal,Strategic::Attack(_));
        let mut native_approaching=0usize;
        let mut native_ready=0usize;
        let mut closing=0usize;
        if ordinary_attack{
            if let Some(e)=target{
                for u in units{
                    let id=u.entity_id;
                    if !released.contains(&id)||!pod_members.contains(&id)||!route_qualified.contains(&id)
                        ||!quote.as_ref().is_some_and(|q|q.eligible(id))
                        ||brain.tracked.held(now,id)
                        ||obs.attack_target(id)!=Some(e.entity_id){continue;}
                    // Native guard fire can also affect this exact target;
                    // no remote order authority follows from this witness.
                    if local_fire(rules,obs,id,e.entity_id){native_ready+=1;}
                    else if u.mission.known()==Some(crate::sim::mission::MissionType::Attack){
                        native_approaching+=1;
                        if advancing_progress.contains(&id){closing+=1;}
                    }
                }
            }
        }
        let watch=brain.tasking.fronts.entry(spec.lease.demand).or_insert_with(||FrontWatch::new(watch_target,now));
        if watch.target!=watch_target{*watch=FrontWatch::new(watch_target,now);}
        let hp=target.and_then(|e|obs.health(e.entity_id)).filter(|&hp|hp>0).map(|hp|hp as u64*1000);
        let target_progress=if ordinary_attack{
            watch.observe_native_hp(now,hp,native_ready>0,ADVANCE_POLICY.sample_gap)
        }else{
            hp.is_some_and(|hp|watch.observe_hp(hp))
                &&target.is_some_and(|e|units.iter().any(|u|obs.attack_target(u.entity_id)==Some(e.entity_id)
                    &&local_fire(rules,obs,u.entity_id,e.entity_id)))
        };
        let mut method=watch.observe(now,evidence,stage_anchor.is_some(),real_progress||target_progress,FRONT_POLICY);
        let mut execution_review=false;
        if ordinary_attack{
            let execution_progress=closing>0||target_progress;
            let status=watch.observe_advance(now,method,execution_progress,native_ready>0,ADVANCE_POLICY);
            execution_review=status.review;
            if now%60==0||execution_review{
                log::info!("auto play: ap113_front_execution {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"target":watch_target,
                    "decision":spec.lease.demand.decision.id.0,"revision":spec.lease.demand.decision.revision,
                    "slot":spec.lease.demand.slot,"base_method":format!("{method:?}"),
                    "evidence":format!("{evidence:?}"),"native_approaching":native_approaching,
                    "native_ready":native_ready,"closing":closing,"target_progress":target_progress,
                    "idle_ticks":status.idle,"idle_limit":status.limit,"warning":status.idle>=300,
                    "execution_review":execution_review
                }));
            }
            if execution_review{method=FrontMethod::Review;}
        }
        if now%60==0||method==FrontMethod::Review{
            log::info!("auto play: ap043_front {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"decision":spec.lease.demand.decision.id.0,
                "revision":spec.lease.demand.decision.revision,"target":watch_target,"goal":format!("{:?}",spec.goal),
                "evidence":format!("{evidence:?}"),"method":format!("{method:?}"),"released":released.len(),
                "eligible":quote.as_ref().map(|q|q.admitted),"rate":quote.as_ref().map(|q|q.modeled_rate),
                "recovery90":quote.as_ref().and_then(|q|q.repair_rate),"useful_ticks":quote.as_ref().and_then(|q|q.useful_ticks),
                "exposed_value":quote.as_ref().map(|q|q.value_at_risk),"progress":real_progress,"target_progress":target_progress,
                "stage":stage_anchor
            }));
        }
        if method==FrontMethod::Review{
            if evidence==FrontEvidence::NoEffect{
                if let Some(e)=target{brain.tasking.stalemate=Some((e.entity_id,now.saturating_add(1800)));}
            }
            let reason=if evidence==FrontEvidence::TargetLost{EndReason::Unconfirmed}
                else if evidence==FrontEvidence::Risky{EndReason::SafetyBlocked}else{EndReason::NoProgress};
            for u in units{
                if let (Some(e),Some(task))=(target,brain.tasking.book.get(u.entity_id).map(|d|d.id)){
                    brain.tasking.front_veto.insert((u.entity_id,e.entity_id),(task,now.saturating_add(180)));
                }
                blocked(brain,now,u.entity_id,reason);
                if matches!(local,Local::Assault(_))&&reason!=EndReason::SafetyBlocked{
                    front_review_hold(brain,rules,obs,out,u,visible);
                }else{shelter(brain,rules,obs,out,u,visible,true);}
                brain.tasking.front_moves.remove(&u.entity_id);
            }
            // All participating duties now await the existing exact L1/L2
            // review. Only a new authorized episode may start another budget.
            if execution_review{brain.tasking.fronts.remove(&spec.lease.demand);}
            return;
        }
        method
    }else{
        if matches!(spec.goal,Strategic::Attack(_)){
            if let Some(watch)=brain.tasking.fronts.get_mut(&spec.lease.demand){
                watch.observe_native_hp(now,None,false,ADVANCE_POLICY.sample_gap);
                watch.observe_advance(now,FrontMethod::Hold,false,false,ADVANCE_POLICY);
            }
        }
        FrontMethod::Hold
    };
    if let Some(e)=target{
        for u in units{
            if let Some(task)=brain.tasking.book.get(u.entity_id).map(|d|d.id){
                let no_effect=evidence==Some(FrontEvidence::NoEffect);
                let danger=quote.as_ref().is_some_and(|q|q.danger(u.entity_id));
                if no_effect||danger{
                    brain.tasking.front_veto.insert((u.entity_id,e.entity_id),(task,now.saturating_add(30)));
                }else{brain.tasking.front_veto.remove(&(u.entity_id,e.entity_id));}
            }
        }
    }
    let remote_advantage=front_method==FrontMethod::Advance;
    // Collect actual same-target intents after higher priority local work.
    let mut remote_intents=BTreeMap::new();
    let mut standing_ready=BTreeMap::new();
    for u in units{
        let id=u.entity_id;
        if brain.tasking.book.get(id).is_some_and(|d|d.phase==Phase::AwaitReview){
            if !u.in_service(){shelter(brain,rules,obs,out,u,visible,true);}continue;
        }
        if out.ordered_this_frame(id)||u.in_service()||brain.census.factory_handoffs.contains_key(&id){continue;}
        if brain.tasking.rotating(id){
            rotation_step(brain,rules,obs,out,u,visible,region_field);continue;
        }
        if let Some(&t)=fire_plan.chosen.get(&id).filter(|&&t|local_fire(rules,obs,id,t)){
            if let Some(v)=units.iter().find(|v|v.entity_id!=id&&brain.tasking.rotating(v.entity_id)
                &&cell_distance(u.cell,v.cell)<=10&&immediate_threat(rules,obs,t,v.entity_id)){
                if now%60==0{log::info!("auto play: ap067_cover {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"peer":v.entity_id,
                    "target":t,"distance":cell_distance(u.cell,v.cell),"ready":true}));}
            }
        }
        if local==Local::Defense{
            let home_contacts=||visible.iter().copied().filter(|e|home_threat(brain,rules,obs,*e));
            let selected=fire_plan.chosen.get(&id).and_then(|&target|visible.iter().find(|e|e.entity_id==target).copied())
                 .or_else(||best_local_fire(brain,rules,obs,u,home_contacts(),None,true,region_field,visible));
            if let Some(e)=selected{
                if let Some(p)=brain.tasking.watch_posts.get_mut(&id){p.motion=None;}
                if now%60==0{
                    if let Some(r)=capture_risk(brain,rules,obs,e){
                        log::info!("auto play: ap089_response {}",serde_json::json!({
                            "tick":now,"house":obs.house().index(),"actor":id,"target":e.entity_id,
                            "asset":r.asset,"urgency":r.urgency,"method":"Fire",
                            "native_match":obs.attack_target(id)==Some(e.entity_id),
                            "ready":local_fire(rules,obs,id,e.entity_id)
                        }));
                    }
                }
                if now%60==0{log::info!("auto play: ap081_defense_response {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"target":e.entity_id,
                    "method":"Fire","distance":cell_distance(u.cell,e.cell),
                    "native_match":obs.attack_target(id)==Some(e.entity_id),
                    "ready":local_fire(rules,obs,id,e.entity_id)}));}
                if obs.attack_target(id)!=Some(e.entity_id){
                    let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(e.entity_id),Some(e.cell),
                        Goal::Attack{target:e.entity_id},step(Action::Attack,Local::Defense,Method::Native));
                }
            }else if !safety::safe_attack_leg(rules,obs,u,u.cell,visible){
                shelter(brain,rules,obs,out,u,visible,true);
            }else{
                // A nearby real home threat warrants a bounded approach,
                // not a remote native attack against an arbitrary contact.
                let next=defense_targets.get(&id).and_then(|&target|home_contacts().find(|e|e.entity_id==target));
                let mut staged=false;
                if let Some(e)=next{
                    let _=observe_approaches(brain,rules,obs,std::slice::from_ref(u),e,false);
                    let retry=brain.tasking.approach_retry.get(&(id,e.entity_id))
                        .is_some_and(|&(_,until)|now<until);
                    let peers:Vec<_>=units.iter().copied().filter(|v|cell_distance(u.cell,v.cell)<=10
                        &&super::regional_advantage::usable(brain,obs,v)&&!brain.tasking.rotating(v.entity_id)).take(24).collect();
                    let q=super::regional_advantage::quote(brain,rules,obs,e,&peers,region_field,|v|
                        attack_ok(brain,rules,obs,v,e));
                    let favorable=q.verdict==Verdict::Favorable&&q.eligible(id);
                    let capture_threat=obs.object_type(rules,e.type_id).is_some_and(|t|t.engineer)
                        &&!obs.can_hurt(rules,e.entity_id,id);
                    if !retry&&(favorable||capture_threat){
                        let reach=super::tactics::actual_threat_reach(rules,obs,id,e.entity_id);
                        if favorable&&reach>0&&cell_distance(u.cell,e.cell)<=reach.saturating_add(3){
                            // A close, positively quoted entry may fight rather than
                            // stall forever outside an equal-range danger envelope.
                            // Recheck actual progress and the current quote each period.
                            staged=obs.attack_target(id)==Some(e.entity_id)||propose(brain,rules,obs,out,id,
                                TrackedKind::Attack,Some(e.entity_id),Some(e.cell),Goal::Attack{target:e.entity_id},
                                step(Action::Attack,Local::Defense,Method::Local));
                            if staged{
                                brain.tasking.front_moves.remove(&id);
                                if now%60==0{log::info!("auto play: ap065_defense_entry {}",serde_json::json!({
                                    "tick":now,"house":obs.house().index(),"actor":id,"target":e.entity_id,
                                    "distance":cell_distance(u.cell,e.cell),"reach":reach,
                                    "eligible":q.eligible(id),"verdict":format!("{:?}",q.verdict)}));}
                            }
                        }
                        if !staged{
                        if let Some(m)=brain.tasking.front_moves.get_mut(&id){
                            match observe_motion(obs,u,m,false){
                                Progress::Stalled=>{
                                    let at=m.waypoint;
                                    brain.tasking.front_moves.remove(&id);
                                    brain.tasking.front_excluded.insert(id,at);
                                }
                                Progress::Reached=>{brain.tasking.front_moves.remove(&id);}
                                _=>{}
                            }
                        }
                        if let Some(post)=super::regional_advantage::staging_post(rules,obs,u,e,visible,
                            brain.tasking.front_excluded.get(&id).copied()).filter(|&at|
                            (brain.census.home_cells.iter().any(|&home|cell_distance(home,at)<=18)
                                ||super::convergence::near_income(&brain.census,at))){
                            let prior=brain.tasking.front_moves.get(&id).copied();
                            let post=prior.map(|m|m.waypoint).filter(|&at|
                                cell_distance(at,e.cell)<cell_distance(u.cell,e.cell)
                                &&(brain.census.home_cells.iter().any(|&home|cell_distance(home,at)<=18)
                                    ||super::convergence::near_income(&brain.census,at))
                                &&obs.is_cell_visible(at.0,at.1)&&orders::reachable(rules,obs,id,at)
                                &&safety::safe_attack_leg(rules,obs,u,at,visible)).unwrap_or(post);
                            staged=obs.destination(id)==Some(post);
                            if now%60==0{
                                if let Some(r)=capture_risk(brain,rules,obs,e){
                                    log::info!("auto play: ap089_response {}",serde_json::json!({
                                        "tick":now,"house":obs.house().index(),"actor":id,"target":e.entity_id,
                                        "asset":r.asset,"urgency":r.urgency,"method":"Stage","post":post,
                                        "native_match":staged,"ready":false
                                    }));
                                }
                            }
                            if now%60==0{log::info!("auto play: ap081_defense_response {}",serde_json::json!({
                                "tick":now,"house":obs.house().index(),"actor":id,"target":e.entity_id,
                                "method":"Stage","post":post,"distance":cell_distance(u.cell,e.cell),
                                "distributed":defense_targets.get(&id)==Some(&e.entity_id),
                                "native_match":staged,"capture_threat":capture_threat}));}
                            if !staged{
                                staged=propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(post),
                                    Goal::Move{cell:post},step(Action::Move,Local::Defense,Method::Local));
                            }
                            if staged&&prior.is_none_or(|m|m.waypoint!=post){
                                if let Some(task)=brain.tasking.book.get(id).map(|d|d.id){
                                    let eta=obs.object_type(rules,u.type_id)
                                        .and_then(|t|super::action_tools::travel_time(t,u.cell,post))
                                        .unwrap_or(vera20k_skylyn_core::knowledge::time::TickRange::exact(240));
                                    brain.tasking.front_moves.insert(id,Motion::new(task,now,u.cell,post,eta));
                                }
                                log::info!("auto play: ap065_defense_stage {}",serde_json::json!({
                                    "tick":now,"house":obs.house().index(),"actor":id,"target":e.entity_id,
                                    "post":post,"eligible":q.eligible(id),"verdict":format!("{:?}",q.verdict)}));
                            }
                        }
                        }
                    }
                }
                if staged{if let Some(p)=brain.tasking.watch_posts.get_mut(&id){p.motion=None;}}
                if !staged{
                    brain.tasking.front_moves.remove(&id);
                    brain.tasking.approaches.remove(&id);
                    if obs.attack_target(id).is_some(){cancel_front_attack(brain,rules,obs,out,u);}
                    else if spec.goal==Strategic::Defense&&asset_watch(brain,rules,obs,out,u,visible,Local::Defense){}
                    else if (brain.census.home_cells.iter().any(|&at|cell_distance(at,u.cell)<=12)
                        ||super::convergence::near_income(&brain.census,u.cell))
                        &&safe_field_hold(brain,rules,obs,out,u,visible,true,None){}
                    else if let Some(at)=safe_post(brain,rules,obs,u,anchor,visible){
                        if cell_distance(u.cell,at)>1&&obs.destination(id)!=Some(at){
                            let _=propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(at),
                                Goal::Move{cell:at},step(Action::Move,Local::Defense,Method::Local));
                        }
                    }
                }
            }
            continue;
        }
        if u.health_permille<550{
            shelter(brain,rules,obs,out,u,visible,true);continue;
        }
        // Only current-range secondary threats assigned within this group
        // can interrupt the exact objective. They were excluded from its
        // projected primary DPS. Native arbitration still owns admission.
        if let Some(contact)=fire_plan.chosen.get(&id).filter(|&&t|
            target.is_none_or(|e|e.entity_id!=t)||!released.contains(&id))
            .and_then(|&t|visible.iter().find(|e|e.entity_id==t).copied()){
            if obs.attack_target(id)!=Some(contact.entity_id){
                let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(contact.entity_id),Some(contact.cell),
                    Goal::Attack{target:contact.entity_id},step(Action::Attack,Local::LocalFire,Method::Local));
            }
            continue;
        }
        if target.is_some_and(|e|locally_vetoed(brain,now,id,e.entity_id)){
            brain.tasking.front_moves.remove(&id);
            hold_front(brain,rules,obs,out,u,anchor,visible,target.map(|e|e.entity_id),false,region_field);
            continue;
        }
        if target.is_some()&&!pod_members.is_empty()&&!pod_members.contains(&id)
            &&cell_distance(u.cell,anchor)>5{
            if regroup(brain,rules,obs,out,u,anchor,&pod_members,visible){
                brain.tasking.recovery.remove(&id);
            }else if let Some(task)=brain.tasking.book.get(id).map(|d|d.id){
                let r=brain.tasking.recovery.entry(id).or_insert_with(||
                    vera20k_skylyn_core::execution::Recovery::new(task,now));
                if r.exhausted(now){
                    brain.tasking.book.conclude(now,id,task,EndReason::NoProgress,ReviewScope::Actor);
                    front_review_hold(brain,rules,obs,out,u,visible);
                }else{hold_front(brain,rules,obs,out,u,u.cell,visible,target.map(|e|e.entity_id),false,region_field);}
            }
            continue;
        }
        if !released.contains(&id)||local==Local::Rally{
            // Assembly is not a reason to ignore an immediate attacker.
            // Stay in local firing range; never turn this into a remote rush.
            if let Some(contact)=best_local_fire(brain,rules,obs,u,visible.iter().copied(),None,true,region_field,visible){
                if obs.attack_target(id)!=Some(contact.entity_id){
                    let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(contact.entity_id),Some(contact.cell),
                        Goal::Attack{target:contact.entity_id},step(Action::Attack,Local::LocalFire,Method::Local));
                }
            }else if let Some(post)=target.filter(|_|!released.contains(&id)&&u.health_permille>=650)
                .and_then(|e|super::regional_advantage::staging_post(rules,obs,u,e,visible,None))
                .filter(|&at|cell_distance(at,anchor)<=8){
                // Pre-position inside the real assembly region without
                // launching the exact remote attack or inventing a peer.
                if obs.destination(id)!=Some(post){
                    let _=propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(post),
                        Goal::Move{cell:post},step(Action::Move,Local::Rally,Method::Local));
                }
            }else{rally(brain,rules,obs,out,u,anchor,visible);}
            continue;
        }
        if matches!(local,Local::Assault(_)|Local::Contest(_))&&evidence.is_some(){
            let danger=quote.as_ref().is_some_and(|q|q.danger(id));
            let ready=target.is_some_and(|e|local_fire(rules,obs,id,e.entity_id));
            let eligible=quote.as_ref().is_some_and(|q|q.eligible(id));
            let no_effect=evidence==Some(FrontEvidence::NoEffect);
            if danger||no_effect||!eligible||!remote_advantage&&!ready{
                if !danger&&!no_effect&&front_method==FrontMethod::Stage&&pod_members.contains(&id){
                    if let (Some(e),Some(post))=(target,stage_anchor){
                        let peer=units.iter().any(|v|v.entity_id!=id&&released.contains(&v.entity_id)
                            &&cell_distance(u.cell,v.cell)<=10);
                        if (peer||spec.threshold==1)&&stage_front(brain,rules,obs,out,u,local,e,post,visible){continue;}
                    }
                }
                brain.tasking.front_moves.remove(&id);
                let excluded=if no_effect||!eligible||danger{target.map(|e|e.entity_id)}else{None};
                hold_front(brain,rules,obs,out,u,anchor,visible,excluded,danger,region_field);
                continue;
            }
            // Switch back to native attack only after a positive region
            // quote; its first move is no longer a staging method.
            brain.tasking.front_moves.remove(&id);
        }
        if let Some(e)=target{
            if brain.tasking.ineffective.get(&(id,e.entity_id)).is_some_and(|&until|now<until){
                if let Some(contact)=best_local_fire(brain,rules,obs,u,visible.iter().copied().filter(|v|v.entity_id!=e.entity_id),None,false,region_field,visible){
                    if obs.attack_target(id)!=Some(contact.entity_id){
                        let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(contact.entity_id),Some(contact.cell),
                            Goal::Attack{target:contact.entity_id},step(Action::Attack,Local::LocalFire,Method::Local));
                    }
                }else{rally(brain,rules,obs,out,u,anchor,visible);}
                continue;
            }
            if attack_ok(brain,rules,obs,u,e){
                let ready=local_fire(rules,obs,id,e.entity_id);
                if ready&&!coordinated_fire{
                    let contact=best_local_fire(brain,rules,obs,u,visible.iter().copied().filter(|v|
                        v.entity_id==e.entity_id||obs.can_hurt(rules,v.entity_id,id)
                            &&obs.engage(rules,v.entity_id,id)==Engage::Ready),Some(e.entity_id),false,region_field,visible);
                    if contact.is_none(){
                        hold_front(brain,rules,obs,out,u,anchor,visible,Some(e.entity_id),false,region_field);
                        continue;
                    }
                    if let Some(v)=contact.filter(|v|v.entity_id!=e.entity_id){
                        if obs.attack_target(id)!=Some(v.entity_id){
                            let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(v.entity_id),Some(v.cell),
                                Goal::Attack{target:v.entity_id},step(Action::Attack,Local::LocalFire,Method::Local));
                        }
                        continue;
                    }
                }
                let native=obs.attack_target(id)==Some(e.entity_id)
                    &&u.mission.known()==Some(crate::sim::mission::MissionType::Attack);
                if ready{
                    // Independent local shots need no cohort. Only an
                    // already standing, same-target ready attack is a witness.
                    if native&&pod_members.contains(&id)&&route_qualified.contains(&id)
                        &&quote.as_ref().is_some_and(|q|q.eligible(id)){
                        standing_ready.insert(id,u.cell);
                    }
                    if obs.attack_target(id)!=Some(e.entity_id){
                        let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(e.entity_id),Some(e.cell),
                            Goal::Attack{target:e.entity_id},step(Action::Attack,local,Method::Native));
                    }
                }else if remote_advantage&&pod_members.contains(&id)&&route_qualified.contains(&id)
                    &&quote.as_ref().is_some_and(|q|q.eligible(id)){
                    remote_intents.insert(id,u.cell);
                }else if !remote_advantage{
                    if let Some(contact)=best_local_fire(brain,rules,obs,u,visible.iter().copied(),Some(e.entity_id),false,region_field,visible){
                        if obs.attack_target(id)!=Some(contact.entity_id){
                            let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(contact.entity_id),Some(contact.cell),
                                Goal::Attack{target:contact.entity_id},step(Action::Attack,Local::LocalFire,Method::Local));
                        }
                    }else{rally(brain,rules,obs,out,u,anchor,visible);}
                }else{rally(brain,rules,obs,out,u,anchor,visible);}
            }else if let Some(contact)=best_local_fire(brain,rules,obs,u,visible.iter().copied(),None,false,region_field,visible){
                if obs.attack_target(id)!=Some(contact.entity_id){
                    let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(contact.entity_id),Some(contact.cell),
                        Goal::Attack{target:contact.entity_id},step(Action::Attack,Local::LocalFire,Method::Local));
                }
            }else{rally(brain,rules,obs,out,u,anchor,visible);}
        }else if let Local::Contest(prize)=local{
            if let Some(at)=obs.observed_object_cell(prize).and_then(|at|safe_post(brain,rules,obs,u,at,visible)){
                if cell_distance(u.cell,at)>3&&obs.destination(id)!=Some(at){
                    let _=propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(at),Goal::Move{cell:at},
                        step(Action::Move,local,Method::Native));
                }
            }
        }else if matches!(local,Local::Assault(_)){
            rally(brain,rules,obs,out,u,anchor,visible);
        }
    }
    // A side effect of another actor's local work may have reserved this
    // actor in the same pass. Do not count it or replace its winner.
    remote_intents.retain(|id,_|!out.ordered_this_frame(*id));
    standing_ready.retain(|id,_|!out.ordered_this_frame(*id));
    if let Some(e)=target.filter(|_|!remote_intents.is_empty()){
        let goal=Goal::Attack{target:e.entity_id};
        let (preflight,_)=if spec.threshold==1{
            (remote_intents.keys().copied().collect(),BTreeSet::new())
        }else{supported_launch(&remote_intents,&standing_ready)};
        let mut actual=BTreeMap::new();
        let mut new_asks=BTreeMap::new();
        for &id in &preflight{
            let Some(u)=units.iter().find(|u|u.entity_id==id)else{continue;};
            if obs.attack_target(id)==Some(e.entity_id)
                &&u.mission.known()==Some(crate::sim::mission::MissionType::Attack){
                actual.insert(id,u.cell);
            }else if propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(e.entity_id),Some(e.cell),
                goal,step(Action::Attack,local,Method::Native)){
                if let Some(d)=brain.tasking.book.get(id){
                    new_asks.insert(id,ProposalOwner::Duty(d.id.0));
                    actual.insert(id,u.cell);
                }
            }
        }
        let (batch,standing_witnesses)=if spec.threshold==1{
            (actual.keys().copied().collect(),BTreeSet::new())
        }else{supported_launch(&actual,&standing_ready)};
        let failed:Vec<_>=preflight.iter().copied().filter(|id|!actual.contains_key(id)).collect();
        let waiting:Vec<_>=remote_intents.keys().copied().filter(|id|!batch.contains(id)).collect();
        for &id in &waiting{
            if let Some(&owner)=new_asks.get(&id){
                let withdrawn=out.withdraw_fresh_winner(id,goal,owner);
                debug_assert!(withdrawn,"fresh launch ask must be removable");
                brain.tasking.planned.remove(&id);
                brain.tracked.discard_unsubmitted(now,id,goal);
                if !withdrawn{
                    // Defensive fail-closed path for unexpected provenance
                    // changes: the same-frame final filter must veto this shot.
                    if let Some(task)=brain.tasking.book.get(id).map(|d|d.id){
                        brain.tasking.front_veto.insert((id,e.entity_id),(task,now.saturating_add(1)));
                    }
                }
            }
            // No phantom launch and no needless rally bounce. Only
            // interrupt an actual matching remote attack when unsupported.
            if !out.ordered_this_frame(id)&&obs.attack_target(id)==Some(e.entity_id){
                if let Some(u)=units.iter().find(|u|u.entity_id==id){
                    hold_front(brain,rules,obs,out,u,u.cell,visible,Some(e.entity_id),false,region_field);
                }
            }
        }
        for &id in &batch{
            if new_asks.contains_key(&id){
                log::info!("auto play: ap043_advance_step {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"target":e.entity_id,
                    "decision":spec.lease.demand.decision.id.0,"revision":spec.lease.demand.decision.revision,
                    "method":format!("{front_method:?}"),"verdict":quote.as_ref().map(|q|format!("{:?}",q.verdict)),
                    "eligible":quote.as_ref().is_some_and(|q|q.eligible(id)),"peer":spec.threshold>1,
                    "threshold":spec.threshold,"pod":pod_members,"diverted":diverted,"goal":format!("{:?}",spec.goal)}));
            }
        }
        if spec.threshold>1&&!batch.is_empty(){
            let mut required=batch.clone();
            required.extend(standing_witnesses.iter().copied());
            // Board still verifies every final winner, native mission,
            // control scope, target legality and atomic command budget.
            out.require_attack_cohort(e.entity_id,required.clone());
            log::info!("auto play: ap067_entry {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"target":e.entity_id,
                "batch":batch,"standing":standing_witnesses,"required":required,"authorized":true}));
        }
        if now%60==0||!new_asks.is_empty()||!failed.is_empty(){
            log::info!("auto play: ap112_cohort_launch {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"target":e.entity_id,
                "decision":spec.lease.demand.decision.id.0,"revision":spec.lease.demand.decision.revision,
                "threshold":spec.threshold,"intents":remote_intents.keys().collect::<Vec<_>>(),
                "preflight":preflight,"actual":actual.keys().collect::<Vec<_>>(),
                "batch":batch,"standing":standing_witnesses,"waiting":waiting,
                "ask_refused":failed,"new_asks":new_asks.keys().collect::<Vec<_>>() }));
        }
    }
}

/// Local guard fire may also be ineffective against a repairing structure.
/// Do not treat a repeated native click as progress or freeze all guards.
fn observe_local_pressure(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    visible:&[EnemyEntity]){
    let mut groups:BTreeMap<(DemandRef,u64),(Spec,Vec<Unit>)>=BTreeMap::new();
    for d in brain.tasking.book.iter().take(256){
        if d.phase==Phase::AwaitReview||matches!(d.contract.objective,Local::Assault(_)){continue;}
        let id=d.spec.lease.actor;
        let Some(target)=obs.attack_target(id)else{continue;};
        if !obs.visible_enemy_contains(target)||!obs.entity_type(rules,target).is_some_and(|t|
            t.category==crate::rules::object_type::ObjectCategory::Building){continue;}
        let Some(u)=brain.census.unit(id).copied()else{continue;};
        groups.entry((d.spec.lease.demand,target)).or_insert_with(||(d.spec,Vec::new())).1.push(u);
    }
    for ((_,target),(spec,units)) in groups.into_iter().take(24){
        if let Some(e)=visible.iter().find(|e|e.entity_id==target).copied(){
            if pressure(brain,rules,obs,spec,e,&units){
                for u in &units{
                    if !(obs.can_hurt(rules,target,u.entity_id)&&obs.engage(rules,target,u.entity_id)==Engage::Ready)
                        &&obs.attack_target(u.entity_id)==Some(target)
                        &&!safe_field_hold(brain,rules,obs,out,u,visible,true,Some(target)){
                        shelter(brain,rules,obs,out,u,visible,true);
                    }
                }
            }
        }
    }
}

/// AP049: siege is not a remote group assault. Range geometry only
/// authorizes a waypoint; an Attack requires current native readiness.
/// Open specialist stock may fire locally at a fixed priority target, but
/// only an exact Breach lease can authorize a new standoff leg.
fn launcher_open(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    u:&Unit,visible:&[EnemyEntity]){
    use super::siege_work as sw;
    let id=u.entity_id;let now=obs.tick();
    if u.in_service()||out.ordered_this_frame(id){return;}
    let current=obs.attack_target(id);
    let safe=u.health_permille>=550&&sw::safe_here(rules,obs,u,visible);
    let qualified=|e:EnemyEntity|sw::value(rules,obs,e.entity_id).is_some()
        &&!orders::active_capture_prize(brain,rules,obs,e)
        &&!brain.tasking.ineffective.get(&(id,e.entity_id)).is_some_and(|&until|now<until)
        &&!brain.tasking.local_veto.get(&(id,e.entity_id)).is_some_and(|&(_,until)|now<until);
    if safe{
        if let Some(e)=visible.iter().copied().find(|e|Some(e.entity_id)==current&&qualified(*e)){
            if sw::ready(rules,obs,u,e.entity_id,visible)||sw::waiting_at_post(rules,obs,u,e.entity_id){
                if now%60==0{log::info!("auto play: ap095_launcher {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"target":e.entity_id,"event":"hold_cycle"
                }));}
                return;
            }
        }
        let mut candidates:Vec<_>=visible.iter().copied().filter(|&e|qualified(e))
            .filter_map(|e|Some((std::cmp::Reverse(sw::value(rules,obs,e.entity_id)?),
                cell_distance(u.cell,e.cell),e.entity_id,e))).collect();
        candidates.sort_by_key(|(v,d,id,_)|(*v,*d,*id));
        if let Some((v,_,target,e))=candidates.into_iter().take(24)
            .find(|(_,_,target,_)|sw::ready(rules,obs,u,*target,visible)){
            if propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(target),Some(e.cell),
                Goal::Attack{target},step(Action::Attack,Local::LocalFire,Method::Local)){
                log::info!("auto play: ap095_launcher {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"target":target,
                    "event":"fixed_fire_proposed","value":format!("{:?}",v.0)
                }));
                return;
            }
        }
    }
    if !safe_field_hold(brain,rules,obs,out,u,visible,true,current){
        shelter(brain,rules,obs,out,u,visible,true);
    }
}

fn breach_work(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    target:u64,units:&[Unit],visible:&[EnemyEntity]){
    use vera20k_skylyn_core::knowledge::{siege::{self,Method as SiegeMethod},time::TickRange};
    let now=obs.tick();
    let local=Local::Assault(target);
    let contact=visible.iter().find(|e|e.entity_id==target).copied();
    for u in units{
        let id=u.entity_id;
        if !u.controllable()||u.in_service()||out.ordered_this_frame(id){continue;}
        let Some(task)=brain.tasking.book.get(id).map(|d|d.id)else{continue;};
        let safe=super::siege_work::safe_here(rules,obs,u,visible)&&u.health_permille>=550;
        let compatible=super::siege_work::compatible(rules,obs,u,target);
        let ready=safe&&super::siege_work::ready(rules,obs,u,target,visible);
        if let Some(m)=brain.tasking.front_moves.get_mut(&id){
            match observe_motion(obs,u,m,false){
                Progress::Stalled=>{
                    let at=m.waypoint;
                    brain.tasking.front_moves.remove(&id);brain.tasking.front_excluded.insert(id,at);
                    brain.tasking.recovery.entry(id).or_insert_with(||
                        vera20k_skylyn_core::execution::Recovery::new(task,now)).retry();
                }
                Progress::Reached=>{brain.tasking.front_moves.remove(&id);}
                _=>{}
            }
        }
        let waiting=safe&&compatible&&contact.is_some()
            &&super::siege_work::waiting_at_post(rules,obs,u,target);
        let exact=obs.attack_target(id)==Some(target);
        let sample=if exact||super::siege_work::missile_launcher(rules,obs,id){
            fire_sample(rules,obs,id,target)
        }else{Sample{tick:now,activity:Activity::Unknown}};
        let mut window=sample.activity.missile_window();
        let mut window_cycles=0;
        let assessment=if safe&&compatible&&contact.is_some()&&(ready||waiting){
            obs.health(target).filter(|&hp|hp>0).map_or(Assessment::Waiting,|hp|{
                let entry=brain.tasking.siege_effect.entry(id).or_insert_with(||
                    (task,target,Watch::new(now,hp),sample.clone(),window));
                if entry.0!=task||entry.1!=target{
                    *entry=(task,target,Watch::new(now,hp),sample.clone(),window);
                }
                let cycles=sample.cycles_since(&entry.3);
                entry.3=sample.clone();
                entry.4=entry.4.max(window);
                window=entry.4;
                let evidence=entry.2.cycles().saturating_add(cycles);
                let result=entry.2.observe(now,hp,cycles,Policy::siege(window));
                window_cycles=if result==Assessment::Waiting{entry.2.cycles()}else{evidence};
                result
            })
        }else{brain.tasking.siege_effect.remove(&id);Assessment::Waiting};
        let no_effect=assessment==Assessment::NoNetEffect
            ||brain.tasking.ineffective.get(&(id,target)).is_some_and(|&t|now<t);
        let unconfirmed=assessment==Assessment::Unconfirmed;
        let review=no_effect||unconfirmed;
        let post=if safe&&!ready&&!waiting&&!review{
            super::siege_work::post(rules,obs,u,target,visible,brain.tasking.front_excluded.get(&id).copied())
        }else{None};
        let method=siege::specialist_method(contact.is_some(),compatible,safe,ready,waiting,post.is_some(),review);
        let exhausted=brain.tasking.recovery.get(&id).is_some_and(|r|r.exhausted(now));
        if now%60==0||review||assessment==Assessment::Progress{
            log::info!("auto play: ap049_siege_step {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"target":target,
                "method":format!("{method:?}"),"safe_here":safe,"ready":ready,
                "compatible":compatible,"post":post,"no_effect":no_effect,"exhausted":exhausted,
                "assessment":format!("{assessment:?}"),"waiting_at_post":waiting,
                "activity":format!("{:?}",sample.activity),"window":window,"window_cycles":window_cycles
            }));
        }
        match method{
            SiegeMethod::Fire=>{
                brain.tasking.front_moves.remove(&id);brain.tasking.front_excluded.remove(&id);
                brain.tasking.recovery.remove(&id);
                if obs.attack_target(id)!=Some(target){
                    if let Some(e)=contact{
                        let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(target),Some(e.cell),
                            Goal::Attack{target},step(Action::Attack,local,Method::Local));
                    }
                }
            }
            SiegeMethod::Hold=>{
                brain.tasking.front_moves.remove(&id);
                // Preserve a real launch/reload in place. Only obsolete
                // movement is cancelled, never the current target's native mission.
                if !exact&&obs.destination(id).is_some_and(|p|cell_distance(u.cell,p)>1){
                    let _=safe_field_hold(brain,rules,obs,out,u,visible,true,None);
                }
            }
            SiegeMethod::Stage if !exhausted=>{
                let Some(at)=post else{continue;};
                let prior=brain.tasking.front_moves.get(&id).copied();
                if obs.destination(id)==Some(at)&&prior.is_some_and(|m|m.task==task&&m.waypoint==at){continue;}
                if propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(at),Goal::Move{cell:at},
                    step(Action::Move,local,Method::Local)){
                    if prior.is_none_or(|m|m.task!=task||m.waypoint!=at){
                        let eta=obs.object_type(rules,u.type_id).and_then(|t|super::action_tools::travel_time(t,u.cell,at))
                            .unwrap_or(TickRange::exact(240));
                        brain.tasking.front_moves.insert(id,Motion::new(task,now,u.cell,at,eta));
                    }
                }else{
                    brain.tasking.recovery.entry(id).or_insert_with(||
                        vera20k_skylyn_core::execution::Recovery::new(task,now));
                }
            }
            _=>{
                brain.tasking.front_moves.remove(&id);
                brain.tasking.recovery.entry(id).or_insert_with(||
                    vera20k_skylyn_core::execution::Recovery::new(task,now));
                if no_effect{
                    brain.tasking.ineffective.insert((id,target),now.saturating_add(900));
                    blocked(brain,now,id,EndReason::NoProgress);
                }else if unconfirmed{
                    blocked(brain,now,id,EndReason::Unconfirmed);
                }else if exhausted||contact.is_none()||!compatible{
                    blocked(brain,now,id,if contact.is_none(){EndReason::Unconfirmed}else{EndReason::SafetyBlocked});
                }
                // Never continue the native attack while out of range,
                // even if L1 has not yet reviewed this exact duty.
                shelter(brain,rules,obs,out,u,visible,true);
            }
        }
    }
}

/// AP048: support is a separate subordinate role. Follow actual leased
/// primary actors, re-evaluate local threats and never submit remote Attack.
fn support_front(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    front:u64,units:&[Unit],visible:&[EnemyEntity],field:&super::regional_advantage::Field){
    use super::front_support as host;
    use vera20k_skylyn_core::knowledge::support;
    let now=obs.tick();let local=Local::SupportFront(front);
    for u in units{sample_rotation(brain,rules,obs,u,visible,field);}
    let Some(a)=host::live_anchor(brain,rules,obs,front)else{
        for u in units{
            let still_live=brain.director.l1.support_plan(front,now).is_some_and(|p|
                brain.director.l1.council().demand(now,p.parent).is_some());
            let task=brain.tasking.book.get(u.entity_id).map(|d|d.id);
            let expired=task.is_none_or(|task|brain.tasking.recovery.entry(u.entity_id).or_insert_with(||
                vera20k_skylyn_core::execution::Recovery::new(task,now)).exhausted(now));
            if !still_live||expired{blocked(brain,now,u.entity_id,EndReason::Unconfirmed);}
            front_review_hold(brain,rules,obs,out,u,visible);
        }
        return;
    };
    let Some(plan)=brain.director.l1.support_plan(front,now)else{return;};
    let remaining=plan.until.saturating_sub(now);
    let parent=plan.parent;let stake=plan.stake;let support_started=plan.started;
    let quiet=matches!(parent,Strategic::Capture(_))&&plan.threats.is_empty()&&plan.product.is_none();
    let threats=host::opponents(brain,rules,obs,&a,front,visible);
    let quotes:Vec<_>=threats.iter().map(|e|support::LocalThreat{site:front,threat:e.quote,
        horizon:e.deadline.unwrap_or(support::WINDOW)}).collect();
    let mut rows=Vec::new();
    for u in units.iter().filter(|u|!out.ordered_this_frame(u.entity_id)&&!brain.tasking.rotating(u.entity_id)
        &&brain.tasking.book.get(u.entity_id).is_some_and(|d|d.phase!=Phase::AwaitReview)){
        for &e in &threats{
            if let Some(row)=host::candidate(brain,rules,obs,u,&a,e,field,visible){rows.push(row);}
        }
    }
    let offers:Vec<_>=rows.iter().map(|(c,_)|support::Offer{site:front,candidate:*c,incumbent:true}).collect();
    let coverage=support::select_joint(&[support::Duty{site:front,remaining,seats:units.len(),stake}],
        &quotes,&offers,&a.members,support::MAX_GUARDS);
    for u in units{
        let id=u.entity_id;
        if out.ordered_this_frame(id)||!u.controllable()||u.in_service()
            ||brain.census.factory_handoffs.contains_key(&id){continue;}
        let Some(task)=brain.tasking.book.get(id).map(|d|d.id)else{continue;};
        if brain.tasking.rotating(id){rotation_step(brain,rules,obs,out,u,visible,field);continue;}
        if brain.tasking.book.get(id).is_some_and(|d|d.phase==Phase::AwaitReview){
            shelter(brain,rules,obs,out,u,visible,true);continue;
        }
        if quiet&&now%60==0{
            let distance=cell_distance(u.cell,a.cell);
            log::info!("auto play: ap080_escort_observed {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"site":front,"actor":id,
                "protected":a.members,"anchor":a.cell,"from":u.cell,"distance":distance,
                "started":support_started,"task":task.0,"near":distance<=host::FOLLOW_RADIUS+2,"native_destination":obs.destination(id),
                "current_threats":threats.len()}));
        }
        let chosen=coverage.assigned.iter().map(|c|&c.choice).find(|c|c.actor==id);
        let ready=chosen.and_then(|c|threats.iter().find(|e|e.quote.target==c.target))
            .map(|e|e.contact).or_else(||brain.director.l1.support_plan(front,now)
                .filter(|p|matches!(p.parent,Strategic::Capture(_))&&u.traits.scout)
                .and_then(|_|threats.iter().map(|e|e.contact).find(|&e|
                    host::scout_escort(rules,obs,u,e)&&obs.engage(rules,id,e.entity_id)==Engage::Ready
                        &&threats.iter().any(|t|t.quote.target==e.entity_id&&t.deadline!=Some(0)))))
            .filter(|&e|host::legal_fire_at(brain,rules,obs,u,front,e.entity_id,visible,&a,field,||
                threats.iter().any(|t|t.quote.target==e.entity_id))
                &&brain.tasking.ineffective.get(&(id,e.entity_id)).is_none_or(|&until|now>=until));
        if let Some(e)=ready{
            brain.tasking.front_moves.remove(&id);brain.tasking.front_excluded.remove(&id);
            brain.tasking.recovery.remove(&id);
            if obs.attack_target(id)!=Some(e.entity_id){
                let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(e.entity_id),Some(e.cell),
                    Goal::Attack{target:e.entity_id},step(Action::Attack,local,Method::Local));
            }
            if now%60==0{trace_support(obs,id,front,&a,"Fire",Some(e.entity_id),None,true);}
            continue;
        }
        if !safety::safe_attack_leg(rules,obs,u,u.cell,visible){
            // The primary force is not a fictitious damage shield.
            shelter(brain,rules,obs,out,u,visible,true);continue;
        }
        if let Some(m)=brain.tasking.front_moves.get_mut(&id){
            match observe_motion(obs,u,m,false){
                Progress::Stalled=>{
                    let at=m.waypoint;
                    brain.tasking.front_moves.remove(&id);brain.tasking.front_excluded.insert(id,at);
                    brain.tasking.recovery.entry(id).or_insert_with(||
                        vera20k_skylyn_core::execution::Recovery::new(task,now)).retry();
                }
                Progress::Reached=>{
                    brain.tasking.front_moves.remove(&id);brain.tasking.front_excluded.remove(&id);
                    brain.tasking.recovery.remove(&id);
                }
                _=>{}
            }
        }
        let excluded=brain.tasking.front_excluded.get(&id).copied();
        let preferred=chosen.and_then(|c|rows.iter().find(|(r,_)|r.actor==id&&r.target==c.target))
            .map(|(_,at)|*at).filter(|&at|Some(at)!=excluded&&support::tether_step(u.cell,at,a.cell));
        let moving=cell_distance(u.cell,a.cell)>host::FOLLOW_RADIUS+2;
        let eta_to_anchor=obs.object_type(rules,u.type_id).and_then(|t|super::action_tools::travel_time(t,u.cell,a.cell));
        let timely=threats.iter().any(|e|coverage.residual.get(&e.quote.target).copied().unwrap_or(0)>0
            &&host::compatible_guard(rules,obs,u,e.contact,parent)
            &&eta_to_anchor.is_some_and(|eta|eta.latest()<e.deadline.unwrap_or(remaining).min(remaining)));
        // A real residual may justify a close interception. Even without
        // current fire, a live exact escort mandate may keep a bounded
        // tether to its physical parent; never chase a vanished enemy.
        let tether= moving&&remaining>60&&eta_to_anchor.is_some_and(|eta|eta.latest()<remaining)
            &&cell_distance(u.cell,a.cell)<=30;
        let prior=brain.tasking.front_moves.get(&id).filter(|m|m.task==task).map(|m|m.waypoint)
            .filter(|&at|Some(at)!=excluded&&support::tether_step(u.cell,at,a.cell)
                &&obs.is_cell_visible(at.0,at.1)&&orders::reachable(rules,obs,id,at)
                &&safety::safe_attack_leg(rules,obs,u,at,visible));
        let retained=prior.filter(|&at|obs.destination(id)==Some(at)&&chosen.is_some_and(|c|
            threats.iter().find(|e|e.quote.target==c.target).is_some_and(|&e|
                host::continuing_post(brain,rules,obs,u,&a,e,field,visible,at).is_some_and(|old|
                    rows.iter().find(|(r,_)|r.actor==id&&r.target==c.target).is_some_and(|(fresh,_)|
                        old.loss_permille<=fresh.loss_permille
                            &&old.travel<=fresh.travel
                            &&old.travel<e.deadline.unwrap_or(remaining).min(remaining))))));
        if let Some(at)=retained.filter(|_|now%60==0){
            log::info!("auto play: ap075_support_continue {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"front":front,"actor":id,"task":task.0,
                "target":chosen.map(|c|c.target),"post":at,"native_destination":obs.destination(id),
                "protected":a.members,"anchor":a.cell
            }));
        }
        let screen=if quiet&&!moving&&threats.is_empty(){
            obs.observed_object_cell(front).filter(|&site|obs.is_cell_visible(site.0,site.1))
                .and_then(|site|prior.filter(|&at|obs.destination(id)==Some(at)
                    &&(2..=5).contains(&cell_distance(at,a.cell))&&cell_distance(at,site)>=2
                    &&cell_distance(a.cell,site).saturating_sub(cell_distance(at,site))>=2)
                    .or_else(||host::screen_post(rules,obs,u,&a,site,visible,excluded)))
        }else{None};
        let post=retained.or(preferred).or_else(||(moving&&(timely||tether)).then(||prior.or_else(||
            host::follow_post(rules,obs,u,&a,visible,excluded))).flatten()).or(screen);
        if brain.tasking.recovery.get(&id).is_some_and(|r|r.exhausted(now)){
            blocked(brain,now,id,EndReason::NoProgress);front_review_hold(brain,rules,obs,out,u,visible);continue;
        }
        if let Some(at)=post{
            if screen==Some(at)&&now%60==0{
                log::info!("auto play: ap083_escort_screen {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"site":front,"actor":id,"task":task.0,
                    "protected":a.members,"anchor":a.cell,"post":at,"from":u.cell,
                    "native_match":obs.destination(id)==Some(at)}));
            }
            if obs.destination(id)!=Some(at)||!brain.tasking.front_moves.contains_key(&id){
                if propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(at),Goal::Move{cell:at},
                    step(Action::Move,local,Method::Native)){
                    if let Some(eta)=obs.object_type(rules,u.type_id).and_then(|t|super::action_tools::travel_time(t,u.cell,at)){
                        if brain.tasking.front_moves.get(&id).is_none_or(|m|m.task!=task||m.waypoint!=at){
                            brain.tasking.front_moves.insert(id,Motion::new(task,now,u.cell,at,eta));
                        }
                    }
                    trace_support(obs,id,front,&a,"Follow",chosen.map(|c|c.target),Some(at),false);
                }
            }
        }else{
            if chosen.is_some()||timely||tether{
                brain.tasking.recovery.entry(id).or_insert_with(||vera20k_skylyn_core::execution::Recovery::new(task,now));
            }else{brain.tasking.recovery.remove(&id);}
            brain.tasking.front_moves.remove(&id);
            // An old attack whose target left ready range must not continue
            // chasing. Stop also cancels a stale ally waypoint after movement.
            if obs.attack_target(id).is_some()||obs.destination(id).is_some(){
                brain.tracked.forget_primary(id);
                let _=propose(brain,rules,obs,out,id,TrackedKind::Guard,None,None,Goal::Stop,
                    step(Action::Stop,local,Method::Safety));
            }
            if now%60==0{trace_support(obs,id,front,&a,"Hold",None,None,false);}
        }
    }
}
fn trace_support(obs:&Observation<'_>,actor:u64,front:u64,a:&super::front_support::Anchor,
    method:&str,target:Option<u64>,post:Option<Cell>,ready:bool){
    log::info!("auto play: ap048_support_step {}",serde_json::json!({
        "tick":obs.tick(),"house":obs.house().index(),"front":front,"actor":actor,
        "protected":a.members,"anchor":a.cell,"from":obs.observed_object_cell(actor),
        "method":method,"target":target,"post":post,"ready":ready
    }));
}

/// AP044: follow the *observed* protected income subject. A guard exists
/// to protect a bounded region, not to chase enemies into their own base.
/// Native fire and orders continue through the same duty/lease arbiter.
fn protect_income(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    u:&Unit,site:u64,visible:&[EnemyEntity],region_field:&super::regional_advantage::Field){
    use super::economic_control as control;
    let id=u.entity_id;let now=obs.tick();
    let Some(task)=brain.tasking.book.get(id).map(|d|d.id)else{return;};
    let Some(anchor)=control::own_subject(rules,obs,site)else{
        blocked(brain,now,id,EndReason::TargetChanged);
        shelter(brain,rules,obs,out,u,visible,true);return;
    };
    let opponents=control::threats(rules,obs,site,visible);
    if opponents.is_empty(){
        brain.tasking.front_moves.remove(&id);
        brain.tasking.front_excluded.remove(&id);
        brain.tasking.recovery.remove(&id);
        front_review_hold(brain,rules,obs,out,u,visible);return;
    }
    // Do not continue an old enemy click after the mobile protected subject
    // has withdrawn or the rival left the protection region.
    if let Some(e)=best_local_fire(brain,rules,obs,u,opponents.iter().copied().filter(|e|
        cell_distance(u.cell,anchor)<=control::GUARD_RADIUS+2
        &&cell_distance(e.cell,anchor)<=control::GUARD_RADIUS+6),None,true,region_field,visible){
        let cohort:Vec<_>=brain.tasking.book.iter().filter(|d|d.spec.goal==Strategic::ProtectIncome(site))
            .filter_map(|d|brain.census.unit(d.spec.lease.actor).copied())
            .filter(|v|cell_distance(v.cell,anchor)<=control::GUARD_RADIUS+2).collect();
        let q=super::regional_advantage::quote(brain,rules,obs,e,&cohort,region_field,|v|
            local_fire(rules,obs,v.entity_id,e.entity_id));
        if q.verdict==Verdict::Favorable&&q.eligible(id){
            brain.tasking.front_veto.remove(&(id,e.entity_id));
            brain.tasking.front_moves.remove(&id);
            brain.tasking.front_excluded.remove(&id);
            brain.tasking.recovery.remove(&id);
            if obs.attack_target(id)!=Some(e.entity_id){
                let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(e.entity_id),Some(e.cell),
                    Goal::Attack{target:e.entity_id},step(Action::Attack,Local::ProtectIncome(site),Method::Local));
            }
            return;
        }
        brain.tasking.front_veto.insert((id,e.entity_id),(task,now.saturating_add(30)));
    }
    if !super::regional_advantage::usable(brain,obs,u)
        ||!safety::safe_attack_leg(rules,obs,u,u.cell,visible){
        blocked(brain,now,id,EndReason::SafetyBlocked);
        shelter(brain,rules,obs,out,u,visible,true);return;
    }
    if let Some(motion)=brain.tasking.front_moves.get_mut(&id){
        match observe_motion(obs,u,motion,false){
            Progress::Stalled=>{
                let post=motion.waypoint;
                brain.tasking.front_moves.remove(&id);
                brain.tasking.front_excluded.insert(id,post);
                let r=brain.tasking.recovery.entry(id)
                    .or_insert_with(||vera20k_skylyn_core::execution::Recovery::new(task,now));
                r.retry();
                log::info!("auto play: ap044_guard_stall tick={now} actor={id} site={site} task={} post={post:?}",task.0);
            }
            Progress::Reached=>{brain.tasking.front_moves.remove(&id);}
            _=>{}
        }
    }
    // Keep a currently legal post while its owner is moving to it, rather
    // than re-pathing on each small change in the miner's position.
    let post=brain.tasking.front_moves.get(&id).map(|m|m.waypoint)
        .filter(|&at|control::valid_post(rules,obs,u,anchor,at,visible))
        .or_else(||control::guard_post(rules,obs,u,anchor,&opponents,visible,
            brain.tasking.front_excluded.get(&id).copied()));
    if post.is_none()||brain.tasking.recovery.get(&id).is_some_and(|r|r.exhausted(now)){
        let recovery=brain.tasking.recovery.entry(id)
            .or_insert_with(||vera20k_skylyn_core::execution::Recovery::new(task,now));
        if recovery.exhausted(now){blocked(brain,now,id,EndReason::NoProgress);}
        shelter(brain,rules,obs,out,u,visible,true);return;
    }
    let at=post.unwrap();
    // When the safe post cannot deliver useful fire and the subject is
    // actually being attacked, holding forever is not successful defence.
    let covering=opponents.iter().any(|e|obs.can_hurt(rules,id,e.entity_id)
        &&cell_distance(at,e.cell)<=super::tactics::actual_threat_reach(rules,obs,id,e.entity_id));
    if !covering&&opponents.iter().any(|e|obs.attack_target(e.entity_id)==Some(site)){
        let recovery=brain.tasking.recovery.entry(id)
            .or_insert_with(||vera20k_skylyn_core::execution::Recovery::new(task,now));
        if recovery.exhausted(now){
            blocked(brain,now,id,EndReason::NoProgress);
            shelter(brain,rules,obs,out,u,visible,true);return;
        }
    }else if at==u.cell{
        brain.tasking.recovery.remove(&id);
        brain.tasking.front_excluded.remove(&id);
    }
    if out.ordered_this_frame(id){return;}
    if at==u.cell{
        // Clear the old moving attack or waypoint; do not churn native Guard.
        if obs.attack_target(id).is_some()||obs.destination(id).is_some(){
            brain.tracked.forget_primary(id);
            let _=propose(brain,rules,obs,out,id,TrackedKind::Guard,None,None,Goal::Stop,
                step(Action::Stop,Local::ProtectIncome(site),Method::Safety));
        }
        return;
    }
    if obs.destination(id)==Some(at)&&brain.tasking.front_moves.contains_key(&id){return;}
    if propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(at),Goal::Move{cell:at},
        step(Action::Move,Local::ProtectIncome(site),Method::Native)){
        if brain.tasking.front_moves.get(&id).is_none_or(|m|m.task!=task||m.waypoint!=at){
            if let Some(eta)=obs.object_type(rules,u.type_id).and_then(|t|super::action_tools::travel_time(t,u.cell,at)){
                brain.tasking.front_moves.insert(id,Motion::new(task,now,u.cell,at,eta));
            }
        }
        log::info!("auto play: ap044_guard_step {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"actor":id,"task":task.0,"site":site,
            "anchor":anchor,"post":at,"distance":cell_distance(anchor,at),
            "covering":covering,"owned":obs.owns_object(site)}));
    }
}

/// AP034: all new garrison entrants share one exact L1 target. Current
/// installed own occupants are observed, not inferred from commands.
fn garrison(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    spec:Spec,units:&[Unit],target:u64,visible:&[EnemyEntity]){
    use vera20k_skylyn_core::integration::{GarrisonEntry,garrison_capacity_entry,garrison_option};
    let now=obs.tick();
    let Some(b)=obs.occupiable_buildings(rules).find(|b|b.building_id==target
        &&obs.is_cell_visible(b.cell.0,b.cell.1))else{return;};
    let installed=obs.own_occupants(target).len();
    let mut ready:Vec<_>=units.iter().filter(|u|
        super::field_service::can_stage(brain,rules,obs,u,target,b.cell,visible)
        &&!out.ordered_this_frame(u.entity_id)
        &&!brain.tracked.held(now,u.entity_id)).collect();
    ready.sort_by_key(|u|(safety::native_capture_target(obs,u)!=Some(target),
        cell_distance(u.cell,b.cell),u.entity_id));
    ready.truncate(spec.threshold as usize);
    let mobile_before=super::field_service::mobile_before(brain,rules,obs,&ready);
    let contacts=super::field_service::contacts(rules,obs,&ready,target,b.cell,visible);
    let quiet=super::field_service::quiet_value(brain,rules,obs,&ready,target,b.cell,visible);
    let screen=if contacts>0{super::field_service::local_screen(brain,rules,obs,&ready,b.cell,visible)}else{0};
    let Some((mut required,mode))=garrison_capacity_entry(installed,b.room as usize,ready.len(),mobile_before,contacts,
        quiet.is_some_and(|q|q.mineral.meaningful()),quiet.map_or(0,|q|q.protected_assets),
        quiet.map_or(0,|q|q.traffic),screen)else{return;};
    // A truncated exposed cohort is not authorized by a lower threshold.
    if required>spec.threshold as usize{return;}
    let neutral=obs.visible_passive_structure(target)&&!obs.owns_object(target);
    let option=garrison_option(installed.saturating_add(b.room as usize),installed,required,
        quiet.map_or(100,|q|q.score().max(100)),neutral,false);
    let opening=neutral&&installed==0&&contacts==0
        &&!ready.iter().any(|u|safety::native_capture_target(obs,u)==Some(target));
    if opening&&option.net<=0{return;}
    let atomic_option=opening&&garrison_option(b.room as usize,0,1,100,true,false).net<=0;
    if atomic_option{
        // The native cohort gate requires at least three (or full smaller
        // capacity). Submit a viable opening tranche, not a 10-order monolith.
        let Some(first)=(3..=required).find(|&n|
            garrison_option(b.room as usize,0,n,100,true,false).net>0)else{return;};
        required=first;
    }
    ready.truncate(required);
    let intended:BTreeSet<_>=ready.iter().map(|u|u.entity_id).collect();
    let mobile=mobile_before.saturating_sub(ready.len());
    let mut cohort=BTreeSet::new();
    let mut standing=0usize;
    let mut proposed=0usize;
    for u in ready{
        let id=u.entity_id;
        if safety::native_capture_target(obs,u)==Some(target){cohort.insert(id);standing+=1;continue;}
        let goal=Goal::Capture{target};
        if propose(brain,rules,obs,out,id,TrackedKind::Capture,Some(target),Some(b.cell),goal,
            step(Action::Capture,Local::Garrison(target),Method::Native)){
            brain.tracked.tasks.claim_requested(now,id,JobKind::Garrison,Some(target),Some(b.cell),u.cell,goal);
            cohort.insert(id);proposed+=1;
        }
    }
    log::info!("auto play: ap049_garrison {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"site":target,"installed":installed,
        "capacity":installed.saturating_add(b.room as usize),"room":b.room,"required":required,"cohort":cohort.len(),"contacts":contacts,"quiet_control":quiet.is_some(),"quiet_cells":quiet.map(|q|q.mineral.cells),"quiet_value":quiet.map(|q|q.mineral.known_weight),
        "protected_assets":quiet.map(|q|q.protected_assets),"traffic":quiet.map_or(0,|q|q.traffic),
        "mobile_after":mobile,"mode":format!("{:?}",mode)
    }));
    // An option that needs a group cannot be opened with an arbitrary
    // single-order remainder when the admission budget is exhausted.
    if cohort.len()==required||!atomic_option&&mode==GarrisonEntry::QuietBatch&&!cohort.is_empty(){
        log::info!("auto play: ap081_garrison_request {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"site":target,"actors":cohort,
            "asset_only":contacts==0&&quiet.is_some_and(|q|!q.mineral.meaningful()&&q.protected_assets>0),
            "installed":installed}));
        let members=cohort.len();
        if mode==GarrisonEntry::Cohort||atomic_option{
            out.require_garrison_cohort(target,cohort);
        }
        // Quiet entries use normal native Capture independently; a
        // board budget smaller than building capacity can make progress.
        log::info!("auto play: ap118_garrison_entry {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"site":target,"mode":format!("{mode:?}"),
            "capacity":installed.saturating_add(b.room as usize),"room":b.room,
            "installed":installed,"planned":required,"members":members,"standing":standing,"proposed":proposed
        }));
        log::info!("auto play: ap097_garrison_entry {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"site":target,"mode":format!("{:?}",mode),
            "installed":installed,"members":members,"standing":standing,"proposed":proposed,
            "capacity":installed.saturating_add(b.room as usize),"room":b.room,
            "mobile_after":mobile,"contacts":contacts
        }));
    }else{
        // No partial approach after losing an individual arbiter request.
        if atomic_option||mode==GarrisonEntry::Cohort{
            out.require_garrison_cohort(target,intended);
        }
        for id in cohort{brain.tasking.planned.remove(&id);}
    }
}

fn run_ferry(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity],out:&mut Outbox){
    use vera20k_skylyn_core::knowledge::transport::{Journey,Stage};
    let Some(plan)=brain.director.l1.ferry()else{brain.tasking.ferry=None;return;};
    let mut j=brain.tasking.ferry.take().filter(|j|j.plan==plan).unwrap_or_else(||Journey::new(plan));
    let before=j.stage;
    let mut e=super::ferry_work::evidence(brain,rules,obs,plan,visible);
    if [plan.passenger,plan.carrier].iter().any(|&a|brain.tasking.book.get(a)
        .is_some_and(|d|super::ferry_work::is_ferry(d.spec.goal)&&d.phase==Phase::AwaitReview)){
        e.safe=false;
    }
    let stage=j.observe(obs.tick(),e);
    brain.tasking.ferry=Some(j);
    if before!=stage{
        log::info!("auto play: ap061_ferry {}",serde_json::json!({"tick":obs.tick(),"house":obs.house().index(),
            "event":"transition","target":plan.target,"passenger":plan.passenger,"carrier":plan.carrier,
            "started":plan.started,"from":format!("{:?}",before),"stage":format!("{:?}",stage),"aboard":e.aboard,
            "manifest_exact":e.exact_manifest,"landed_route":e.landed_route,"live":e.live,"safe":e.safe,
            "leases":e.leases,"passenger_cell":e.passenger,"carrier_cell":e.carrier}));
    }
    if matches!(stage,Stage::Landed|Stage::Abort){
        brain.director.l1.report_ferry(plan,stage);return;
    }
    for actor in [plan.carrier,plan.passenger]{
        let Some(goal)=super::ferry_work::command(plan,stage,e,actor)else{continue;};
        let (kind,target,cell,action)=match goal{
            Goal::Move{cell} if obs.destination(actor)!=Some(cell)=>(TrackedKind::Move,None,Some(cell),Action::Move),
            Goal::Enter{target} if obs.own_destination_object(actor)!=Some(target)=>(TrackedKind::Enter,Some(target),None,Action::Enter),
            Goal::Unload if brain.census.unit(actor).is_some_and(|u|
                u.mission.known()!=Some(crate::sim::mission::MissionType::Unload))=>
                (TrackedKind::Enter,None,Some(plan.landing),Action::Unload),
            _=>continue,
        };
        let local=if actor==plan.passenger{Local::FerryPassenger(plan.target)}else{Local::FerryCarrier(plan.target)};
        propose(brain,rules,obs,out,actor,kind,target,cell,goal,step(action,local,Method::Local));
    }
}

pub(super) fn run(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity],out:&mut Outbox){
    let now=obs.tick();
    if !obs.forces_enabled()||now%PERIOD!=0{return;}
    run_ferry(brain,rules,obs,visible,out);
    observe_local_pressure(brain,rules,obs,out,visible);
    // Subtask refusals/no-progress are fed back to L1 before any repeat.
    let duties:Vec<_>=brain.tasking.book.iter().map(|d|(d.spec,d.phase)).collect();
    let region_field=brain.regional_frame.get(rules,obs,visible);
    let firing:BTreeSet<_>=duties.iter().filter_map(|(spec,_)|obs.attack_target(spec.lease.actor))
        .filter(|&target|obs.visible_enemy_contains(target)&&obs.is_hostile(target)).collect();
    // Keep a positive recovery observation alive through a short local hold,
    // while still visible. The trend itself resets after its bounded window;
    // an abandoned shot must not create a permanent target blacklist.
    let recovering:Vec<_>=brain.tasking.trends.iter().filter_map(|(&target,t)|
        (!firing.contains(&target)&&t.recovery90(now).is_some_and(|r|r>0)
            &&obs.visible_enemy_contains(target)&&obs.is_hostile(target)).then_some(target)).collect();
    for target in firing.into_iter().chain(recovering).take(128){
        if let Some(hp)=obs.health(target){sample_trend(brain,now,target,hp);}
    }
    // One read-only local fire recommendation pass for active open duties.
    // Only native-ready contact actors enter the bounded pool, so a remote
    // unit does not claim a firing share or consume a slot.
    let field_units:Vec<_>=if !visible.is_empty()&&visible.len()<=512{
        duties.iter().filter_map(|(spec,phase)|{
            let id=spec.lease.actor;
            let u=brain.census.unit(id)?;
            (*phase!=Phase::AwaitReview&&field_objective(spec.goal).is_some()
                &&mobile_field_unit(rules,obs,u)&&u.health_permille>=650
                &&super::regional_advantage::usable(brain,obs,u)
                &&!out.ordered_this_frame(id)
                &&visible.iter().any(|e|local_fire(rules,obs,id,e.entity_id))).then_some(*u)
        }).take(96).collect()
    }else{Vec::new()};
    let mut field_fire=GroupFirePlan::default();
    let positions:Vec<_>=field_units.iter().map(|u|(u.entity_id,u.cell)).collect();
    for batch in vera20k_skylyn_core::knowledge::reinforcement::local_batches(&positions){
        if batch.len()<2{continue;}
        let units:Vec<_>=field_units.iter().filter(|u|batch.contains(&u.entity_id)).copied().collect();
        let released=units.iter().map(|u|u.entity_id).collect();
        let plan=group_fire(brain,rules,obs,out,&units,visible,None,&released,false,true,&region_field);
        if now%60==0{
            log::info!("auto play: ap085_local_group {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"members":batch,
                "ready_choices":plan.chosen.iter().filter(|(id,target)|obs.attack_target(**id)==Some(**target)
                    &&local_fire(rules,obs,**id,**target)).map(|(&id,&target)|(id,target)).collect::<Vec<_>>(),
                "withdraw":plan.withdraw.len()}));
        }
        field_fire.chosen.extend(plan.chosen);
        field_fire.withdraw.extend(plan.withdraw);
    }
    let links=front_links(brain,rules,obs,visible,out,&field_fire);
    let mut groups:BTreeMap<DemandRef,(Spec,Vec<Unit>)>=BTreeMap::new();
    for (spec,phase) in duties{
        let id=spec.lease.actor;
        if super::ferry_work::is_ferry(spec.goal){continue;}
        let Some(u)=brain.census.unit(id).copied()else{continue;};
        if !u.controllable()||obs.owned_by_hand(id)||brain.census.factory_handoffs.contains_key(&id){continue;}
        if phase==Phase::AwaitReview{
            if u.traits.engineer&&matches!(spec.goal,Strategic::Capture(_)){
                if u.in_service()&&safety::native_capture_target(obs,&u).is_none(){continue;}
                if !safe_field_hold(brain,rules,obs,out,&u,visible,true,None){
                    shelter(brain,rules,obs,out,&u,visible,true);
                }
            }else{
                if u.in_service(){continue;}
                if matches!(spec.objective(),Some(Local::Assault(_)|Local::SupportFront(_))){
                    front_review_hold(brain,rules,obs,out,&u,visible);
                }else{shelter(brain,rules,obs,out,&u,visible,true);}
            }
            continue;
        }
        if super::siege_work::missile_launcher(rules,obs,id)
            &&matches!(spec.goal,Strategic::Muster|Strategic::MobileStandby){
            launcher_open(brain,rules,obs,out,&u,visible);continue;
        }
        match spec.objective(){
            Some(Local::Capture(target))=>capture(brain,rules,obs,out,&u,target,visible),
            Some(Local::Raid(target))=>raid(brain,rules,obs,out,&u,target,visible),
            Some(Local::ProtectIncome(site))=>protect_income(brain,rules,obs,out,&u,site,visible,&region_field),
            Some(Local::Survey)=>{
                if super::counterintel::protected(brain,rules,obs,&u,visible){continue;}
                // After an exact raid/observation retires, a native old
                // attack can outlive its ledger. Stop only that obsolete
                // attack, then let the single recon owner choose the next leg.
                if let Some((_,old))=brain.tasking.field_hold.get(&id).copied().filter(|(until,_)|now<*until){
                    if obs.attack_target(id)==Some(old)&&!(obs.can_hurt(rules,old,id)
                        &&obs.engage(rules,old,id)==Engage::Ready){
                        if !safe_field_hold(brain,rules,obs,out,&u,visible,true,Some(old)){
                            shelter(brain,rules,obs,out,&u,visible,true);
                        }
                    }else if obs.attack_target(id)!=Some(old){
                        brain.tasking.field_hold.remove(&id);
                    }
                }
                // Observation conclusions are sampled before L1, not by a
                // second scout movement planner or a crate pickup receipt.
            }
            Some(Local::Standby) if u.traits.engineer=>{
                if !brain.tracked.tasks.active(id,JobKind::Disarm)
                    &&!obs.own_visible_bomb_carriers().any(|target|obs.can_disarm_own_bomb(rules,id,target)){
                    if !safe_field_hold(brain,rules,obs,out,&u,visible,true,None){
                        shelter(brain,rules,obs,out,&u,visible,true);
                    }
                }
            }
            Some(Local::Standby) if spec.goal==Strategic::MobileStandby=>{
                // Idle stock has an authorized staging objective, not a
                // mandate to begin a new remote legacy attack.
                if let Some((_,old))=brain.tasking.field_hold.get(&id).copied().filter(|(until,_)|now<*until){
                    if obs.attack_target(id)==Some(old)&&!local_fire(rules,obs,id,old){
                        if safe_field_hold(brain,rules,obs,out,&u,visible,true,Some(old)){continue;}
                    }else{
                        brain.tasking.field_hold.remove(&id);
                        log::info!("auto play: ap084_open_release {}",serde_json::json!({
                            "tick":now,"house":obs.house().index(),"actor":id,"old":old,
                            "native_target":obs.attack_target(id)}));
                    }
                }
                let parasite=obs.object_type(rules,u.type_id).is_some_and(|ty|
                    super::advantage::parasite_stock(rules,ty,u.traits));
                if parasite{
                    let obsolete=obs.attack_target(id).filter(|&t|
                        !(obs.can_hurt(rules,t,id)&&obs.engage(rules,t,id)==Engage::Ready));
                    if !safe_field_hold(brain,rules,obs,out,&u,visible,true,obsolete){
                        shelter(brain,rules,obs,out,&u,visible,true);
                    }
                }else if (u.traits.combat||u.traits.scout)&&u.traits.armed
                    &&!u.traits.irreplaceable&&!u.traits.suicide&&!u.traits.harvester
                    &&!u.traits.engineer&&!u.traits.carries
                    &&super::census::ground_combatant(rules,obs,&u)
                    &&!super::siege_work::missile_launcher(rules,obs,id){
                    field_actor(brain,rules,obs,out,&u,visible,&region_field,&field_fire,&links);
                }else if let Some(e)=super::regional_advantage::usable(brain,obs,&u).then(||
                    best_local_fire(brain,rules,obs,&u,visible.iter().copied(),None,true,&region_field,visible)).flatten(){
                    if obs.attack_target(id)!=Some(e.entity_id){
                        let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(e.entity_id),Some(e.cell),
                            Goal::Attack{target:e.entity_id},step(Action::Attack,Local::LocalFire,Method::Local));
                    }
                }else if !safe_field_hold(brain,rules,obs,out,&u,visible,true,obs.attack_target(id)){
                    shelter(brain,rules,obs,out,&u,visible,true);
                }
            }
            Some(Local::Rally) if spec.goal==Strategic::Muster=>
                field_actor(brain,rules,obs,out,&u,visible,&region_field,&field_fire,&links),
            Some(Local::Assault(_)|Local::Contest(_)|Local::Rally|Local::Defense|Local::Garrison(_)|Local::Screen(_)|Local::SupportFront(_))=>{
                groups.entry(spec.lease.demand).or_insert_with(||(spec,Vec::new())).1.push(u);
            }
            _=>{}, // native miner, scout, yard and safe reserve execution
        }
    }
    for (_, (spec,units)) in groups{
        if let Strategic::Garrison(target)=spec.goal{garrison(brain,rules,obs,out,spec,&units,target,visible);}
        else if let Strategic::Breach(target)=spec.goal{breach_work(brain,rules,obs,out,target,&units,visible);}
        else if let Strategic::ScreenBreach(_)=spec.goal{
            for u in &units{shelter(brain,rules,obs,out,u,visible,true);}
        }
        else if let Strategic::SupportFront(front)=spec.goal{support_front(brain,rules,obs,out,front,&units,visible,&region_field);}
        else{group(brain,rules,obs,out,spec,&units,visible,&region_field);}
    }
    // Previously accepted legacy native attacks can keep chasing without
    // issuing a new order. Correct autonomous launchers even when an
    // ordinary duty, not a Breach duty, previously owned the attack.
    let unsafe_launchers:Vec<_>=brain.census.units.iter().filter(|u|
        u.controllable()&&!u.in_service()&&!obs.owned_by_hand(u.entity_id)&&!out.ordered_this_frame(u.entity_id)
        &&super::siege_work::missile_launcher(rules,obs,u.entity_id)
        &&obs.attack_target(u.entity_id).is_some_and(|id|
            super::siege_work::value(rules,obs,id).is_none()
            ||visible.iter().copied().any(|e|e.entity_id==id&&orders::active_capture_prize(brain,rules,obs,e))
            ||!super::siege_work::safe_here(rules,obs,u,visible)
            ||!(super::siege_work::ready(rules,obs,u,id,visible)
                ||super::siege_work::waiting_at_post(rules,obs,u,id)))).copied().take(16).collect();
    for u in &unsafe_launchers{
        let bound=brain.tasking.owns(u.entity_id);
        let target=obs.attack_target(u.entity_id);
        log::info!("auto play: ap095_launcher {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"actor":u.entity_id,"target":target,
            "event":"obsolete_attack_review"
        }));
        if !safe_field_hold(brain,rules,obs,out,u,visible,bound,target){
            shelter(brain,rules,obs,out,u,visible,bound);
        }
    }
    // If the successor has not proposed a replacement, retire the still
    // standing old attack through the normal safety/native door. Never
    // translate a queued Stop into observed completion or cancel human work.
    let handoffs:Vec<_>=brain.tasking.retired_attacks.iter().filter_map(|(&actor,handoff)|{
        let u=brain.census.unit(actor).copied()?;
        let target=handoff.target;
        if !u.controllable()||u.in_service()||obs.owned_by_hand(actor)||!obs.owns_object(actor)
            ||obs.attack_target(actor)!=Some(target)||out.ordered_this_frame(actor)
            ||brain.census.factory_handoffs.contains_key(&actor){return None;}
        let can_hold=brain.tasking.goal(actor).is_none_or(|g|matches!(g,
            Strategic::Muster|Strategic::MobileStandby|Strategic::Defense|Strategic::AirDefense|Strategic::Reserve|Strategic::Rebuild));
        if can_hold&&local_fire(rules,obs,actor,target)&&immediate_threat(rules,obs,target,actor){return None;}
        Some((u,target))
    }).take(LIMIT).collect();
    for (u,target) in handoffs{
        let bound=brain.tasking.owns(u.entity_id);
        if !safe_field_hold(brain,rules,obs,out,&u,visible,bound,Some(target)){
            shelter(brain,rules,obs,out,&u,visible,bound);
        }
    }
    let returning:Vec<_>=brain.tasking.returning.keys().copied().take(LIMIT).collect();
    for id in returning{
        if brain.tasking.owns(id){continue;}
        let Some(u)=brain.census.unit(id).copied()else{continue;};
        shelf_return(brain,rules,obs,out,&u,visible);
    }
    // Extra engineers without a lease never take a speculative neutral site.
    // Recover them to safe availability while waiting for L1/L2.
    let unallocated:Vec<_>=brain.census.units.iter().copied().filter(|u|u.traits.engineer&&u.controllable()
        &&!brain.tasking.owns(u.entity_id)&&brain.tracked.tasks.get(u.entity_id).is_none()
        &&!brain.specialist_shuttles.values().any(|t|t.has_passenger(u.entity_id))).take(LIMIT).collect();
    for u in unallocated{
        if !safe_field_hold(brain,rules,obs,out,&u,visible,false,None){
            shelter(brain,rules,obs,out,&u,visible,false);
        }
    }
}
fn shelf_return(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,u:&Unit,visible:&[EnemyEntity]){
    if let Some((_,old))=brain.tasking.field_hold.get(&u.entity_id).copied().filter(|(until,_)|obs.tick()<*until){
        if safe_field_hold(brain,rules,obs,out,u,visible,false,Some(old)){return;}
    }
    if (u.traits.scout||u.traits.engineer)&&safe_field_hold(brain,rules,obs,out,u,visible,false,None){
        if obs.attack_target(u.entity_id).is_none()&&obs.destination(u.entity_id).is_none()
            &&obs.own_destination_object(u.entity_id).is_none()&&!u.in_service(){
            brain.tasking.returning.remove(&u.entity_id);
        }
        return;
    }
    if home(brain).is_some_and(|at|cell_distance(at,u.cell)<=8)
        &&obs.attack_target(u.entity_id).is_none()&&!u.in_service(){
        brain.tasking.returning.remove(&u.entity_id);return;
    }
    shelter(brain,rules,obs,out,u,visible,false);
}

/// A recurring survey waits at a safe field position between local methods.
/// Do not replace a temporarily absent waypoint with a competing home trip.
/// An exposed scout still invokes the existing L4 shelter path.
pub(super) fn idle_scouts(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity],out:&mut Outbox){
    let now=obs.tick();
    if !obs.forces_enabled()||now%30!=0{return;}
    let ids:Vec<_>=brain.tasking.book.iter().filter(|d|d.phase!=Phase::AwaitReview&&matches!(d.spec.goal,Strategic::Survey|Strategic::SurveyAsset(_)))
        .map(|d|d.spec.lease.actor).take(LIMIT).collect();
    for id in ids{
        if brain.recon.sweeping(id)||brain.crate_claims.contains_key(&id)
            ||obs.destination(id).is_some()||obs.attack_target(id).is_some()||out.ordered_this_frame(id){continue;}
        if let Some(u)=brain.census.unit(id).copied(){
            if !safety::safe_attack_leg(rules,obs,&u,u.cell,visible){
                shelter(brain,rules,obs,out,&u,visible,true);
            }else if now%120==0{
                log::info!("auto play: ap053_survey_wait {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"reason":"safe_field_retry"}));
            }
        }
    }
}

/// Final native step qualification. Only deliberately delegated scout/miner
/// actions, own native yard operation, and immediate L4 safety/fire overrides
/// can enter from other passes. A random strategic Move is not a fallback.
fn delegated(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,actor:u64,goal:Goal,
    objective:Local,visible:&[EnemyEntity])->Option<WorkStep>{
    let now=obs.tick();
    let kind=brain.tracked.recorded_kind_for(now,actor,goal);
    let u=brain.census.unit(actor)?;
    if goal==Goal::Scatter&&super::build::clearing_blocker(brain,rules,obs,actor)
        &&safety::safe_attack_leg(rules,obs,u,u.cell,visible){
        return Some(step(Action::Stop,Local::Shelter,Method::Safety));
    }
    let safety_move=matches!(kind,Some(TrackedKind::Dodge|TrackedKind::Kite|TrackedKind::Avoid))
        ||brain.safety.specialist_returning(actor)
        ||brain.miner_avoid_until.get(&actor).is_some_and(|&t|now<t);
    if safety_move {
        match goal{
            Goal::Move{cell} if cell_distance(u.cell,cell)<=12
                ||safety::withdrawal_leg_safe(rules,obs,u,cell,visible)=>
                return Some(step(Action::Move,Local::Shelter,Method::Safety)),
            Goal::Stop|Goal::Scatter=>return Some(step(Action::Stop,Local::Shelter,Method::Safety)),
            _=>{},
        }
    }
    if let Goal::Attack{target}=goal{
        if brain.tasking.rotating(actor){return None;}
        if objective==Local::Standby&&u.traits.engineer&&obs.can_disarm_own_bomb(rules,actor,target)
            &&brain.tracked.tasks.get(actor).is_some_and(|j|j.kind==JobKind::Disarm&&j.target==Some(target)){
            return Some(step(Action::Attack,Local::Disarm,Method::Safety));
        }
        let guard_context=match objective{
            Local::SupportFront(front)=>super::front_support::legal_fire(brain,rules,obs,u,front,target,visible),
            Local::ProtectIncome(site)=>super::economic_control::own_subject(rules,obs,site)
                .is_some_and(|at|cell_distance(u.cell,at)<=super::economic_control::GUARD_RADIUS+2
                    &&obs.observed_object_cell(target).is_some_and(|p|cell_distance(at,p)<=super::economic_control::GUARD_RADIUS+6)
                    &&(obs.attack_target(target)==Some(actor)
                        ||super::economic_control::threats(rules,obs,site,visible).iter().any(|e|e.entity_id==target))),
            _=>true,
        };
        if guard_context&&local_fire(rules,obs,actor,target)&&!obs.visible_enemy_invulnerable(target)
            &&visible.iter().find(|e|e.entity_id==target).is_some_and(|e|!orders::active_capture_prize(brain,rules,obs,*e)){
            return Some(step(Action::Attack,Local::LocalFire,Method::Local));
        }
    }
    match (objective,goal){
        (Local::Survey,Goal::Move{cell}) if brain.recon.sweeping(actor)
            ||brain.crate_claims.get(&actor).is_some_and(|(at,until)|*at==cell&&now<*until)=>
            Some(step(Action::Move,Local::Survey,Method::Native)),
        (Local::Survey,Goal::Attack{target}) if brain.recon.raid_target(actor,now)==Some(target)
            &&obs.visible_enemy_contains(target)&&obs.entity_type(rules,target)
                .is_some_and(|t|t.category==crate::rules::object_type::ObjectCategory::Infantry)
            &&obs.can_hurt(rules,actor,target)&&obs.engage(rules,actor,target)==Engage::Ready=>
            Some(step(Action::Attack,Local::Survey,Method::Local)),
        (Local::Survey,Goal::GuardAt{cell}) if brain.recon.counterwatch_post(actor)==Some(cell)
            &&brain.tasking.survey(actor)=>Some(step(Action::Guard,Local::Survey,Method::Native)),
        (Local::Survey,Goal::Guard|Goal::Stop)=>Some(step(Action::Stop,Local::Survey,Method::Native)),
        (Local::Mining,Goal::Harvest{..})=>Some(step(Action::Harvest,Local::Mining,Method::Native)),
        (Local::Mining,Goal::Enter{target}) if brain.mining.pending_service(now,actor,target)
            &&orders::ore_truck(rules,obs,u)&&obs.own_mining_bay(rules,target).is_some()=>
            Some(step(Action::Harvest,Local::Mining,Method::Native)),
        (Local::Mining,Goal::Move{cell}) if safety::withdrawal_leg_safe(rules,obs,u,cell,visible)=>
            Some(step(Action::Move,Local::Shelter,Method::Safety)),
        (Local::Deploy,Goal::Deploy)=>Some(step(Action::Deploy,Local::Deploy,Method::Native)),
        (Local::Deploy,Goal::Move{..}) if brain.tracked.tasks.get(actor).is_some_and(|j|j.kind==JobKind::Yard)=>
            Some(step(Action::Move,Local::Deploy,Method::Native)),
        _=>None,
    }
}

pub(super) fn filter(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity],out:&mut Outbox){
    let now=obs.tick();
    // Do not remove the ledger during its own final review: helpers read
    // the exact same live leases, rotations and support anchors.
    let verified:BTreeSet<_>=out.orders.iter().filter_map(|o|
        brain.tasking.book.get(o.actor).filter(|d|out.winner_is(o.actor,o.goal,ProposalOwner::Duty(d.id.0)))
        .map(|_|o.actor)).collect();
    let cohorts:BTreeSet<_>=out.garrison_cohorts.keys().copied().collect();
    let mut singles=BTreeMap::<u64,usize>::new();
    for o in &out.orders{
        if let Goal::Capture{target}=o.goal{
            if brain.tasking.matches(o.actor,Strategic::Garrison(target)){
                *singles.entry(target).or_default()+=1;
            }
        }
    }
    let quiet_rooms:BTreeMap<_,_>=if singles.is_empty(){BTreeMap::new()}else{
        obs.occupiable_buildings(rules).filter(|b|singles.contains_key(&b.building_id))
            .map(|b|(b.building_id,b.room as usize)).collect()
    };
    out.review_retain_orders(|o|{
        let actor=o.actor;
        if obs.owned_by_hand(actor)||!obs.owns_object(actor){return false;}
        let parasite=brain.census.unit(actor).is_some_and(|u|obs.object_type(rules,u.type_id)
            .is_some_and(|ty|super::advantage::parasite_stock(rules,ty,u.traits)));
        let missile=super::siege_work::missile_launcher(rules,obs,actor);
        if matches!(o.goal,Goal::AttackMove{..})&&parasite{return false;}
        if missile&&matches!(o.goal,Goal::AttackMove{..}|Goal::AttackCell{..}|Goal::Guard|Goal::GuardAt{..}){return false;}
        if let Goal::Attack{target}=o.goal{
            if super::crush_response::chase_veto(rules,obs,actor,target){return false;}
            if brain.tasking.retired_attacks.get(&actor).is_some_and(|h|h.target==target)
                &&!(verified.contains(&actor)||local_fire(rules,obs,actor,target)&&immediate_threat(rules,obs,target,actor)){
                return false;
            }
            if parasite{
                let raid=brain.tasking.book.get(actor).is_some_and(|d|
                    matches!(d.spec.goal,Strategic::Raid(id)|Strategic::Intercept(id) if id==target));
                let retaliation=obs.visible_enemy_contains(target)&&obs.is_hostile(target)
                    &&obs.can_hurt(rules,target,actor)&&obs.engage(rules,target,actor)==Engage::Ready
                    &&local_fire(rules,obs,actor,target);
                if !raid&&!retaliation{return false;}
            }
            if brain.tasking.ineffective.get(&(actor,target)).is_some_and(|&until|now<until)
                &&!(obs.can_hurt(rules,target,actor)&&obs.engage(rules,target,actor)==Engage::Ready){return false;}
            if missile{
                let Some(u)=brain.census.unit(actor)else{return false;};
                if super::siege_work::value(rules,obs,target).is_none()
                    ||!super::siege_work::ready(rules,obs,u,target,visible)
                    ||!visible.iter().copied().any(|e|e.entity_id==target&&!orders::active_capture_prize(brain,rules,obs,e)){
                    log::info!("auto play: ap095_launcher {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":actor,"target":target,"event":"unqualified_veto"
                    }));
                    return false;
                }
            }
            if brain.tasking.local_veto.get(&(actor,target)).is_some_and(|&(task,until)|
                now<until&&brain.tasking.book.get(actor).is_some_and(|d|d.id==task)){return false;}
            if brain.tasking.front_veto.get(&(actor,target)).is_some_and(|&(task,until)|
                now<until&&brain.tasking.book.get(actor).is_some_and(|d|d.id==task)){return false;}
        }
        if let Some(d)=brain.tasking.book.get(actor){
            let spec=d.spec;let task=d.id;
            let Some(lease)=brain.procurement.stock_lease(actor)else{return false;};
            let work=brain.tasking.planned.get(&actor).filter(|&&(at,goal,_)|at==now&&goal==o.goal&&verified.contains(&actor)).map(|&(_,_,s)|s)
                .or_else(||delegated(brain,rules,obs,actor,o.goal,d.contract.objective,visible));
            let scoped=(obs.forces_enabled()||obs.production_enabled()&&d.contract.objective==Local::Deploy)
                &&!obs.owned_by_hand(actor)&&obs.owns_object(actor)
                &&brain.procurement.allows_duty(brain,rules,obs,lease,spec.goal);
            if let Some(work)=work{
                if brain.tasking.rotating(actor)&&work.method!=Method::Safety{return false;}
                if d.phase==Phase::AwaitReview&&work.local_goal==Local::LocalFire{
                    if !matches!(o.goal,Goal::Attack{target} if local_fire(rules,obs,actor,target)
                        &&obs.can_hurt(rules,target,actor)&&obs.engage(rules,target,actor)==Engage::Ready){return false;}
                }
                if super::ferry_work::is_ferry(spec.goal)&&work.method!=Method::Safety{
                    let Some(plan)=brain.director.l1.ferry()else{return false;};
                    let Some(j)=brain.tasking.ferry.filter(|j|j.plan==plan)else{return false;};
                    let e=super::ferry_work::evidence(brain,rules,obs,plan,visible);
                    if super::ferry_work::actor_for(plan,spec.goal)!=Some(actor)
                        ||super::ferry_work::command(plan,j.stage,e,actor)!=Some(o.goal){return false;}
                }
                if let Strategic::Raid(target)|Strategic::Intercept(target)=spec.goal{
                    if let Goal::Move{cell}=o.goal{
                        if work.local_goal==Local::Raid(target)&&work.method!=Method::Safety
                            &&brain.census.unit(actor).is_some_and(|u|u.traits.scout){
                            let Some(u)=brain.census.unit(actor)else{return false;};
                            if !visible.iter().copied().any(|e|e.entity_id==target
                                &&super::recon::interception_valid(rules,obs,u,e,cell,visible)){return false;}
                        }
                    }
                    if let Goal::Attack{target:actual}=o.goal{
                        let Some(u)=brain.census.unit(actor)else{return false;};
                        let cooling=brain.tasking.raid_recovery.get(&actor)
                            .is_some_and(|w|w.task()==task&&w.waiting(now));
                        if work.local_goal==Local::Raid(target){
                            if actual!=target||cooling||!super::advantage::raid_actor_eligible(brain,rules,obs,u,target)
                                ||u.traits.scout&&obs.engage(rules,actor,target)!=Engage::Ready{return false;}
                        }else if work.local_goal!=Local::LocalFire||!local_fire(rules,obs,actor,actual)
                            ||(cooling&&!(obs.can_hurt(rules,actual,actor)&&obs.engage(rules,actual,actor)==Engage::Ready)){
                            return false;
                        }
                    }
                }
                if let Strategic::Garrison(site)=spec.goal{
                    if let Goal::Capture{target}=o.goal{
                        let Some(u)=brain.census.unit(actor)else{return false;};
                        let Some(at)=obs.observed_object_cell(site)else{return false;};
                        if target!=site||!verified.contains(&actor)||work.local_goal!=Local::Garrison(site)
                            ||!super::field_service::can_stage(brain,rules,obs,u,site,at,visible){return false;}
                        if !cohorts.contains(&site){
                            // AP119: AP118's quiet batch must survive this
                            // final gate. Recheck total room and each member.
                            // Empty high-option neutral sites still require
                            // a real cohort, never arbitrary partial admission.
                            let Some(ty)=obs.entity_type(rules,actor)else{return false;};
                            let Some(&room)=quiet_rooms.get(&site)else{return false;};
                            let installed=obs.own_occupants(site).len();
                            if !vera20k_skylyn_core::integration::quiet_garrison_batch(
                                room,installed,singles.get(&site).copied().unwrap_or(0),
                                obs.visible_passive_structure(site))
                                ||super::field_service::quiet_for(brain,rules,obs,site,at,ty,visible).is_none()
                                ||super::combat_value::occupied_contacts(rules,obs,site,at,ty,
                                    obs.own_elite(actor),visible)>0{return false;}
                        }
                    }
                }
                if let Strategic::Breach(target)=spec.goal{
                    let Some(u)=brain.census.unit(actor)else{return false;};
                    match o.goal{
                        Goal::Attack{target:id} if id!=target||!super::siege_work::ready(rules,obs,u,target,visible)=>return false,
                        Goal::Move{cell} if work.method!=Method::Safety=>{
                            if super::siege_work::post(rules,obs,u,target,visible,brain.tasking.front_excluded.get(&actor).copied())!=Some(cell){return false;}
                        }
                        Goal::AttackMove{..}=>return false,
                        _=>{}
                    }
                }
                if matches!(spec.goal,Strategic::Muster|Strategic::MobileStandby){
                    if let Goal::Attack{target}=o.goal{
                        if !local_fire(rules,obs,actor,target){return false;}
                    }
                    if let Goal::Move{cell}=o.goal{
                        if let Some(leg)=brain.tasking.field_legs.get(&actor).filter(|l|
                            l.task==task&&l.post==cell){
                            let Some(u)=brain.census.unit(actor)else{return false;};
                            let safe=if leg.maneuver{
                                if work.method!=Method::Safety&&work.risk!=Risk::Moderate{return false;}
                                let field=brain.regional_frame.get(rules,obs,visible);
                                leg.contact.and_then(|target|visible.iter().copied().find(|e|e.entity_id==target))
                                    .is_some_and(|e|obs.tick().saturating_sub(leg.started)<90
                                        &&maneuver_quote(brain,rules,obs,u,e,cell,visible,&field).is_some())
                            }else{safety::safe_attack_leg(rules,obs,u,cell,visible)};
                            if work.method!=Method::Safety&&(!verified.contains(&actor)
                                ||!orders::reachable(rules,obs,actor,cell)
                                ||!safe
                                ||leg.support.is_some_and(|link|!front_link_valid(brain,rules,obs,link)
                                    ||!obs.is_cell_visible(cell.0,cell.1)
                                    ||!obs.selected_direct_fire(rules,actor,link.target).is_some_and(|f|f.output90_milli>0))
                                ||leg.contact.is_some()&&(!obs.is_cell_visible(cell.0,cell.1)
                                    ||!visible.iter().any(|e|Some(e.entity_id)==leg.contact
                                        &&(1..=12).contains(&cell_distance(e.cell,cell))&&attack_ok(brain,rules,obs,u,*e)
                                        &&obs.can_contribute_attack(rules,actor,e.entity_id)))){
                                return false;
                            }
                        }
                    }
                }
                if d.contract.objective==Local::Defense{
                    if let Goal::Move{cell}=o.goal{
                        if work.method==Method::Local&&work.local_goal==Local::Defense{
                            let Some(u)=brain.census.unit(actor)else{return false;};
                            if !verified.contains(&actor)||!orders::reachable(rules,obs,actor,cell)
                                ||!obs.is_cell_visible(cell.0,cell.1)
                                ||!safety::safe_attack_leg(rules,obs,u,cell,visible)
                                ||!(brain.census.home_cells.iter().any(|&home|cell_distance(home,cell)<=18)
                                    ||super::convergence::near_income(&brain.census,cell)){return false;}
                        }
                    }
                    if let Goal::Attack{target}=o.goal{
                        if !local_fire(rules,obs,actor,target){
                            let Some(u)=brain.census.unit(actor)else{return false;};
                            let Some(e)=visible.iter().find(|e|e.entity_id==target).copied()else{return false;};
                            let reach=super::tactics::actual_threat_reach(rules,obs,actor,target);
                            if !verified.contains(&actor)||work.local_goal!=Local::Defense||work.method!=Method::Local
                                ||reach<=0||cell_distance(u.cell,e.cell)>reach.saturating_add(3)
                                ||!home_threat(brain,rules,obs,e)||!attack_ok(brain,rules,obs,u,e){return false;}
                        }
                    }
                }
                if let Local::ProtectIncome(site)=d.contract.objective{
                    if work.method!=Method::Safety&&!brain.director.l1.income_stock(site,actor){return false;}
                    let Some(u)=brain.census.unit(actor)else{return false;};
                    match o.goal{
                        Goal::Attack{target}=>{
                            let Some(at)=super::economic_control::own_subject(rules,obs,site)else{return false;};
                            if cell_distance(u.cell,at)>super::economic_control::GUARD_RADIUS+2
                                ||obs.engage(rules,actor,target)!=Engage::Ready||!obs.can_hurt(rules,actor,target)
                                ||!obs.visible_enemy_contains(target)||!obs.is_hostile(target)
                                ||!(obs.attack_target(target)==Some(actor)||super::economic_control::threats(rules,obs,site,visible)
                                    .iter().any(|e|e.entity_id==target)){return false;}
                        }
                        Goal::Move{cell} if work.method!=Method::Safety=>{
                            let Some(at)=super::economic_control::own_subject(rules,obs,site)else{return false;};
                            if super::economic_control::threats(rules,obs,site,visible).is_empty()
                                ||!super::economic_control::valid_post(rules,obs,u,at,cell,visible){return false;}
                        }
                        Goal::AttackMove{..}=>return false,
                        _=>{}
                    }
                }
                if let Local::SupportFront(front)=d.contract.objective{
                    let Some(u)=brain.census.unit(actor)else{return false;};
                    if work.method!=Method::Safety&&brain.director.l1.support_plan(front,now).is_none_or(|p|
                        obs.object_type(rules,u.type_id).is_none_or(|ty|!p.stock_or_product(actor,
                            crate::sim::control::knowledge_query::Provider{category:ty.category,type_id:u.type_id}))){
                        return false;
                    }
                    match o.goal{
                        Goal::Attack{target} if !super::front_support::legal_fire(brain,rules,obs,u,front,target,visible)=>return false,
                        Goal::Move{cell} if work.method!=Method::Safety=>{
                            let Some(a)=super::front_support::live_anchor(brain,rules,obs,front)else{return false;};
                            if !vera20k_skylyn_core::knowledge::support::tether_step(u.cell,cell,a.cell)
                                ||!orders::reachable(rules,obs,actor,cell)||!obs.is_cell_visible(cell.0,cell.1)
                                ||!safety::safe_attack_leg(rules,obs,u,cell,visible){return false;}
                        }
                        _=>{}
                    }
                }
                if let Some(request)=brain.tasking.book.propose(now,actor,lease,scoped,work){
                    brain.tasking.pending.insert(actor,(o.goal,request));
                    log::info!("auto play: ap033_step {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":actor,"task":task.0,
                        "lease":lease.id,"serial":request.serial,"event":"proposed",
                        "action":format!("{:?}",work.action),"local":format!("{:?}",work.local_goal),
                        "native":format!("{:?}",o.goal)}));
                    return true;
                }
            }
            log::debug!("auto play: ap033_order_blocked tick={now} actor={actor} goal={:?} mandate={:?}",o.goal,spec.goal);
            return false;
        }
        if brain.director.l1.ferry().is_some_and(|p|actor==p.carrier||actor==p.passenger){
            // Pending allocation / in-limbo actors cannot receive legacy work.
            return false;
        }
        // Lease without a mobile duty (e.g. scope off) is not authorization.
        // No unleased engineer may start a neutral/hostile economic capture.
        if let Goal::Capture{target}=o.goal{
            if brain.census.unit(actor).is_some_and(|u|u.traits.engineer)
                &&!obs.owns_object(target) {return false;}
            if brain.census.unit(actor).is_some_and(|u|u.traits.occupier)
                &&obs.can_garrison(rules,actor,target){return false;}
        }
        // While L1 owns a coordinated front, legacy idle attack orders
        // must not dispatch an unallocated ground fighter on its own.
        if brain.census.unit(actor).is_some_and(|u|super::census::ground_combatant(rules,obs,u)){
            let u=brain.census.unit(actor).expect("checked census");
            let home_port=|cell|brain.census.home_cells.iter().any(|&h|cell_distance(h,cell)<=18);
            match o.goal{
                Goal::Attack{target} if !local_fire(rules,obs,actor,target)=>{
                    let home_threat=obs.observed_object_cell(target).is_some_and(|at|
                        brain.census.home_cells.iter().any(|&h|cell_distance(h,at)<=18)
                        &&brain.census.unit(actor).is_some_and(|u|cell_distance(u.cell,at)<=20));
                    if !home_threat{return false;}
                }
                Goal::AttackMove{cell} if !home_port(cell)=>return false,
                Goal::Move{cell} if !home_port(cell)&&cell_distance(u.cell,cell)>12
                    &&!matches!(brain.tracked.recorded_kind_for(now,actor,o.goal),
                        Some(TrackedKind::Dodge|TrackedKind::Avoid|TrackedKind::Kite))=>return false,
                _=>{}
            }
        }
        true
    });
    // Leased actors cannot be commandeered as a passenger/controller's new
    // independent managed task. Local retreat/kite remain genuine L4.
    out.attachments.retain(|a|if brain.tasking.rotating(a.actor){
        matches!(a.kind,crate::sim::control::MicroKind::Retreat)
    }else{(!brain.tasking.owns(a.actor)&&!brain.tasking.retired_attacks.contains_key(&a.actor))
        ||matches!(a.kind,crate::sim::control::MicroKind::Kite|crate::sim::control::MicroKind::Retreat)});
    use crate::sim::command::Command;
    out.commands.retain(|cmd|match *cmd{
        Command::DeployMcv{entity_id} if brain.tasking.owns(entity_id)=>false,
        // Native stop/retract are preserved only for safety/physical handoff,
        // not an alternative strategic assignment.
        Command::Stop{entity_id} if brain.tasking.owns(entity_id)=>
            brain.census.factory_handoffs.contains_key(&entity_id),
        _=>true,
    });
}


#[cfg(all(test, tests_sim_p_s))]
mod ap101_tests{
    use super::*;
    use vera20k_skylyn_core::{assignment::Disposition,contracts::{DecisionId,DecisionRef},
        demand::StockLease};

    #[test]
    fn ap115_unchanged_empty_snapshot_still_cleans_local_state(){
        use crate::sim::arena_fixture::{clear_ground_ini,rival_arena};
        let rules=RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nSpeed=5\n"
        )).expect("synthetic rules");
        let mut sim=rival_arena(&rules,0xA115);
        sim.intern_rule_type_ids(&rules);sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let obs=Observation::new(&sim,owner).with_work_scope(true,true,true);
        let mut brain=AssistBrain::new(0xA115);
        let now=obs.tick();
        brain.tasking.house=Some(owner);
        assert!(brain.tasking.book.matches_current_snapshot(now,&[],true));
        brain.tasking.shelter_stops.insert(7,now);
        brain.tasking.capture_retry.insert((7,8),now);
        brain.tasking.local_veto.insert((7,9),(TaskId(1),now));
        brain.tasking.field_hold.insert(7,(now,9));
        brain.tasking.planned.insert(7,(now,Goal::Stop,step(Action::Stop,Local::Shelter,Method::Safety)));
        sync(&mut brain,&rules,&obs);
        assert!(brain.tasking.book.matches_current_snapshot(now,&[],true));
        assert!(brain.tasking.planned.is_empty()&&brain.tasking.shelter_stops.is_empty()
            &&brain.tasking.capture_retry.is_empty()&&brain.tasking.local_veto.is_empty()
            &&brain.tasking.field_hold.is_empty());
    }

    #[test]
    fn ap102_negative_local_timing_only_rebinds_exact_observed_unexpired_rows(){
        let old=TaskId(10);let next=TaskId(11);
        let mut rows=BTreeMap::from([
            ((7,100),(old,150)),((7,101),(old,99)),((7,102),(old,150)),
            ((7,103),(TaskId(9),150)),((8,100),(old,150)),
        ]);
        assert_eq!(rebind_local_veto(&mut rows,7,old,next,100,|target|target!=102),1);
        assert_eq!(rows[&(7,100)],(next,150));
        assert_eq!(rows[&(7,101)],(old,99));
        assert_eq!(rows[&(7,102)],(old,150));
        assert_eq!(rows[&(7,103)],(TaskId(9),150));
        assert_eq!(rows[&(8,100)],(old,150));
    }

    #[test]
    fn access_wait_preserves_exact_duty_and_bounds_review_retry(){
        let mut state=State::default();
        let actor=7;let target=8;
        let spec=Spec{lease:StockLease{id:1,actor,demand:DemandRef{
            decision:DecisionRef{id:DecisionId(1),revision:1},slot:0}},
            goal:Strategic::Capture(target),deadline:None,threshold:1};
        state.book.sync(0,[spec],true);
        let task=state.book.get(actor).unwrap().id;
        state.pause_capture_access(0,actor,target+1);
        assert!(!state.recovery.contains_key(&actor));
        for now in [0,15,60,239]{
            state.pause_capture_access(now,actor,target);
            let duty=state.book.get(actor).unwrap();
            assert_eq!(duty.id,task);
            assert_eq!(duty.phase,Phase::Recovering);
            assert_eq!(duty.spec.lease,spec.lease);
        }
        state.pause_capture_access(240,actor,target);
        let notice=state.book.pending_reviews().next().unwrap();
        assert_eq!(notice.task,task);
        assert_eq!(notice.reason,EndReason::Unconfirmed);
        assert_eq!(notice.scope,ReviewScope::Actor);
        state.pause_capture_access(255,actor,target);
        assert_eq!(state.book.pending_reviews().next(),Some(notice));
        assert!(state.book.acknowledge_review(notice,Disposition::Retain));
        state.pause_capture_access(300,actor,target);
        assert!(state.book.pending_reviews().next().is_none());
        assert!(!state.recovery.contains_key(&actor));
        state.pause_capture_access(420,actor,target);
        assert_eq!(state.book.get(actor).unwrap().id,task);
        assert!(state.recovery.contains_key(&actor));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod ap112_launch_tests{
    use super::*;
    #[test]
    fn ap112_remote_peer_must_be_near_and_real(){
        let remote=BTreeMap::from([(1,(10,10)),(2,(11,10)),(3,(30,30))]);
        let (batch,standing)=supported_launch(&remote,&BTreeMap::new());
        assert_eq!(batch,BTreeSet::from([1,2]));
        assert!(standing.is_empty());
        let after=BTreeMap::from([(1,(10,10)),(3,(30,30))]);
        assert!(supported_launch(&after,&BTreeMap::new()).0.is_empty());
    }
    #[test]
    fn ap112_native_ready_witness_has_to_be_nearby(){
        let remote=BTreeMap::from([(1,(10,10)),(2,(40,40))]);
        let ready=BTreeMap::from([(3,(20,10)),(4,(25,25))]);
        let (batch,standing)=supported_launch(&remote,&ready);
        assert_eq!(batch,BTreeSet::from([1]));
        assert_eq!(standing,BTreeSet::from([3]));
    }
}
