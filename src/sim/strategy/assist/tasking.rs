//! AP033 live adapter: L2 lease -> L3 duty -> native step. TaskLedger is the
//! specialist execution journal; the portable Book owns the obligation, not
//! pathfinding, native missions, purchase approval or the player's controls.
use std::collections::{BTreeMap,BTreeSet};
use crate::{rules::ruleset::RuleSet,sim::{control::{Goal,brain::{Outbox,ProposalOwner},
    observation::{EnemyEntity,Engage,Observation}},intern::InternedId}};
use vera20k_skylyn_core::{assignment::{Action,Book,Change,Cohort,Local,Method,Phase,PressureWatch,Receipt,Request,Spec},
    autonomy::{Risk,Step},contracts::{DemandRef,EndReason,TaskId},decision::{Capability,Goal as Strategic},
    execution::{ApproachWatch,FrontEvidence,FrontMethod,FrontPolicy,FrontWatch,Motion,Progress},
    knowledge::{region::{HealthTrend,Verdict},initiative::{Assembly,AssemblyWatch},formation}};
use super::{AssistBrain,advance::cell_distance,census::{Slot,Unit},orders,safety,
    tasks::{JobEnd,JobKind},tracked::TrackedKind};
type Cell=(u16,u16);
type WorkStep=Step<Action,Method,Local>;
const PERIOD:u64=15;
const LIMIT:usize=128;

#[derive(Debug,Default)]
pub(super) struct State{
    book:Book,house:Option<InternedId>,
    planned:BTreeMap<u64,(u64,Goal,WorkStep)>,
    pending:BTreeMap<u64,(Goal,Request)>,
    groups:BTreeMap<DemandRef,Cohort>,
    pressure:BTreeMap<(DemandRef,u64),PressureWatch>,
    fire_samples:BTreeMap<(DemandRef,u64,u64),(Option<i32>,Option<i32>)>,
    stalemate:Option<(u64,u64)>,
    ineffective:BTreeMap<(u64,u64),u64>,
    // A consumed or revoked objective may leave a living specialist.
    // Scope release is excluded: do not return a human-owned actor.
    returning:BTreeMap<u64,u64>,
    // Temporary availability after L1 retires an assault; never a target or lease.
    field_hold:BTreeMap<u64,(u64,u64)>,
    notified:BTreeSet<TaskId>,coordinated:bool,
    moves:BTreeMap<u64,vera20k_skylyn_core::execution::Motion>,
    recovery:BTreeMap<u64,vera20k_skylyn_core::execution::Recovery>,
    excluded_post:BTreeMap<u64,Cell>,
    fronts:BTreeMap<DemandRef,FrontWatch>,
    assemblies:BTreeMap<u64,AssemblyWatch>,
    front_moves:BTreeMap<u64,Motion>,
    siege_effect:BTreeMap<u64,(TaskId,vera20k_skylyn_core::knowledge::siege::EffectWatch)>,
    front_excluded:BTreeMap<u64,Cell>,
    trends:BTreeMap<u64,HealthTrend>,
    front_veto:BTreeMap<(u64,u64),(TaskId,u64)>,
    approaches:BTreeMap<u64,ApproachWatch>,
    approach_retry:BTreeMap<(u64,u64),(TaskId,u64)>,
}
impl State{
    pub(super) fn matches(&self,actor:u64,goal:Strategic)->bool{
        self.book.get(actor).is_some_and(|d|d.spec.goal==goal)
    }
    pub(super) fn matches_lease(&self,lease:vera20k_skylyn_core::demand::StockLease)->bool{
        self.book.get(lease.actor).is_some_and(|d|d.spec.lease==lease)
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
        self.goal(actor)==Some(Strategic::Survey)
    }
    fn trace_change(&self,now:u64,c:Change){
        let (spec,id,event,reason)=match c{
            Change::Assigned{spec,id}=>(spec,id,"assigned",None),
            Change::Retired{spec,id,reason}=>(spec,id,"retired",Some(format!("{reason:?}"))),
        };
        log::info!("auto play: ap033_duty {}",serde_json::json!({
            "tick":now,"house":self.house.map(|x|x.index()),"event":event,
            "actor":spec.lease.actor,"lease":spec.lease.id,"task":id.0,
            "decision":[spec.lease.demand.decision.id.0,u64::from(spec.lease.demand.decision.revision),u64::from(spec.lease.demand.slot)],
            "goal":format!("{:?}",spec.goal),"reason":reason}));
    }
    pub(super) fn release(&mut self,now:u64,actor:u64,reason:EndReason){
        if let Some(c)=self.book.retire(actor,reason){self.trace_change(now,c);}
        self.planned.remove(&actor);self.pending.remove(&actor);self.returning.remove(&actor);self.field_hold.remove(&actor);
        self.moves.remove(&actor);self.recovery.remove(&actor);self.excluded_post.remove(&actor);
        self.siege_effect.remove(&actor);self.front_moves.remove(&actor);self.front_excluded.remove(&actor);self.approaches.remove(&actor);
    }
    pub(super) fn scope_changed(&mut self,now:u64){
        for c in self.book.sync(now,[],false){self.trace_change(now,c);}
        self.planned.clear();self.pending.clear();self.groups.clear();
        self.pressure.clear();self.fire_samples.clear();self.stalemate=None;self.ineffective.clear();
        self.returning.clear();self.field_hold.clear();self.notified.clear();self.coordinated=false;
        self.moves.clear();self.recovery.clear();self.excluded_post.clear();
        self.fronts.clear();self.assemblies.clear();self.siege_effect.clear();self.front_moves.clear();self.front_excluded.clear();self.trends.clear();self.front_veto.clear();self.approaches.clear();self.approach_retry.clear();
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
    pub(super) fn outcome(&mut self,now:u64,end:JobEnd)->Option<(Strategic,vera20k_skylyn_core::demand::StockLease)>{
        let id=end.job.duty?;
        if let Some(d)=self.book.get(end.actor).filter(|d|d.id==id){
            let continuation=d.continuation(now,end.reason,true,Some(d.spec.lease.demand));
            log::debug!("auto play: ap033_continuation tick={now} actor={} task={} next={continuation:?}",end.actor,id.0);
        }
        if matches!(end.reason,EndReason::NoProgress|EndReason::SafetyBlocked|EndReason::Unconfirmed)
            &&self.book.get(end.actor).is_some_and(|d|d.id==id&&matches!(d.spec.goal,Strategic::Capture(_))){
            let retry=self.recovery.entry(end.actor).or_insert_with(||vera20k_skylyn_core::execution::Recovery::new(id,now));
            if retry.task!=id{*retry=vera20k_skylyn_core::execution::Recovery::new(id,now);}
            retry.retry();
            if !retry.exhausted(now)&&self.book.suspend(now,end.actor,id){
                if let Some(m)=self.moves.remove(&end.actor){self.excluded_post.insert(end.actor,m.waypoint);}
                log::info!("auto play: ap041_method_suspend tick={now} actor={} task={} reason={:?}",end.actor,id.0,end.reason);
                return None;
            }
        }
        if self.book.outcome(now,end.actor,id,end.reason){
            log::info!("auto play: ap033_subtask_end tick={now} actor={} task={} native_job={} reason={:?}",
                end.actor,id.0,end.job.id.0,end.reason);
            if matches!(end.reason,EndReason::NoProgress|EndReason::RefusalsExhausted|EndReason::SafetyBlocked){
                if let Some(d)=self.book.get(end.actor).filter(|d|d.phase==Phase::AwaitReview){
                    if self.notified.insert(id){return Some((d.spec.goal,d.spec.lease));}
                }
            }
        }
        None
    }
}

fn spec_for(brain:&AssistBrain,obs:&Observation<'_>)->Vec<Spec>{
    let council=brain.director.l1.council();let now=obs.tick();
    let by_demand:BTreeMap<_,_>=council.records().filter_map(|r|
        council.demand(now,r.need.goal).map(|d|(d,r))).collect();
    brain.procurement.stock_leases().filter_map(|lease|{
        let r=by_demand.get(&lease.demand)?;
        let spec=Spec{lease,goal:r.need.goal,deadline:r.deadline,threshold:r.need.threshold};
        let objective=spec.objective()?;
        if !obs.forces_enabled()&&!(obs.production_enabled()&&objective==Local::Deploy){return None;}
        let u=brain.census.unit(lease.actor)?;
        (u.slot!=Slot::Building&&u.controllable()&&obs.owns_object(lease.actor)
            &&!obs.owned_by_hand(lease.actor)&&obs.observed_object_cell(lease.actor).is_some()).then_some(spec)
    }).collect()
}

/// Called after L2 allocation, before individual passes. Stale native task
/// context is removed without reviving an obsolete decision or resetting a
/// paid/held unit. A matching native specialist subtask can be adopted.
pub(super) fn sync(brain:&mut AssistBrain,obs:&Observation<'_>){
    let now=obs.tick();let desired=spec_for(brain,obs);
    let mut state=std::mem::take(&mut brain.tasking);
    if state.house.is_some_and(|h|h!=obs.house()){state=State::default();}
    state.house=Some(obs.house());state.planned.clear();
    state.coordinated=obs.forces_enabled()&&brain.director.l1.council().records().any(|r|
        matches!(r.need.goal,Strategic::Muster|Strategic::Attack(_)|Strategic::Breach(_)|Strategic::Contest(_)));
    state.pending.retain(|_,(_,r)|r.tick>=now);state.book.expire_requests(now);
    let mut continuation=BTreeMap::new();
    let mut carry:BTreeMap<DemandRef,(DemandRef,u32,BTreeSet<u64>)>=BTreeMap::new();
    for next in &desired{
        if let Some(old)=state.book.get(next.lease.actor).filter(|d|
            d.spec.goal==next.goal&&d.spec!=*next){
            continuation.insert(next.lease.actor,next.goal);
            if old.spec.lease.demand!=next.lease.demand{
                let entry=carry.entry(next.lease.demand).or_insert_with(||
                    (old.spec.lease.demand,next.threshold,BTreeSet::new()));
                if entry.0==old.spec.lease.demand{entry.2.insert(next.lease.actor);}
            }
        }
    }
    // Preserve a watch across exact mandate revisions for the same L1
    // window. Revoked targets do not retain an independent L3 task.
    state.assemblies.retain(|&target,w|brain.director.l1.front_assembly(target,now)
        .is_some_and(|(until,_)|until==w.until));
    let changes=state.book.sync(now,desired,obs.forces_enabled()||obs.production_enabled());
    for (next,(old,threshold,actors)) in carry{
        if let Some(cohort)=state.groups.get(&old){
            let mut inherited=Cohort::default();
            inherited.inherit(cohort,&actors,threshold);
            if !inherited.released().is_empty(){
                log::info!("auto play: ap034_cohort_transfer tick={now} from={old:?} to={next:?} members={}",inherited.released().len());
                state.groups.insert(next,inherited);
                if let Some(watch)=state.fronts.get(&old).copied(){state.fronts.insert(next,watch);}
            }
        }
    }
    for c in changes{
        state.trace_change(now,c);
        match c{
            Change::Retired{spec,id,reason}=>{
                let actor=spec.lease.actor;
                state.pending.remove(&actor);state.notified.remove(&id);
                state.moves.remove(&actor);state.recovery.remove(&actor);state.excluded_post.remove(&actor);
                state.siege_effect.remove(&actor);state.front_moves.remove(&actor);state.front_excluded.remove(&actor);state.approaches.remove(&actor);
                brain.tracked.tasks.clear_duty_context(actor);
                if continuation.contains_key(&actor){
                    // Only the new exact duty may admit a new request. The
                    // observed native trip and matching Job may be adopted.
                    log::info!("auto play: ap034_duty_transfer tick={now} actor={actor} goal={:?}",spec.goal);
                    continue;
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
                    &&matches!(spec.objective(),Some(Local::Capture(_)|Local::Raid(_)|Local::Assault(_)|Local::Contest(_)|Local::Garrison(_)|Local::ProtectIncome(_)|Local::SupportFront(_))){
                    state.returning.insert(actor,now.saturating_add(360));
                    if let Some(Local::Assault(target)|Local::SupportFront(target))=spec.objective(){
                        state.field_hold.insert(actor,(now.saturating_add(300),target));
                    }
                }
            }
            Change::Assigned{spec,id:_}=>{
                let actor=spec.lease.actor;
                state.returning.remove(&actor);
                if spec.goal!=Strategic::MobileStandby{state.field_hold.remove(&actor);}
                // Old strategic fronts must not also pursue a different target.
                if matches!(spec.objective(),Some(Local::Assault(_)|Local::Contest(_)|Local::Rally|Local::Defense|Local::Raid(_)|Local::Screen(_)|Local::ProtectIncome(_)|Local::SupportFront(_))){
                    super::advance::ordinary::forget_actor(brain,actor);
                }
            }
        }
    }
    let current:BTreeSet<_>=state.book.iter().map(|d|d.spec.lease.demand).collect();
    state.groups.retain(|d,_|current.contains(d));
    state.fronts.retain(|d,_|current.contains(d));
    state.trends.retain(|&target,t|obs.visible_enemy_contains(target)&&now.saturating_sub(t.last)<=45);
    let book=&state.book;
    state.front_veto.retain(|&(actor,_),(task,until)|now<*until&&book.get(actor).is_some_and(|d|d.id==*task));
    state.approach_retry.retain(|&(actor,_),(task,until)|now<*until&&book.get(actor).is_some_and(|d|d.id==*task));
    state.fire_samples.retain(|(d,actor,target),_|current.contains(d)&&obs.owns_object(*actor)
        &&obs.attack_target(*actor)==Some(*target)&&obs.visible_enemy_contains(*target));
    let observed:BTreeSet<_>=state.fire_samples.keys().map(|(d,_,target)|(*d,*target)).collect();
    state.pressure.retain(|key,_|observed.contains(key));
    state.ineffective.retain(|(actor,_),until|now<*until&&obs.owns_object(*actor));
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
    let context=state.book.iter().map(|d|(d.spec.lease.actor,(d.spec,d.id))).collect();
    brain.tracked.tasks.set_duty_context(now,context);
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
fn local_fire(rules:&RuleSet,obs:&Observation<'_>,actor:u64,target:u64)->bool{
    obs.visible_enemy_contains(target)&&obs.is_hostile(target)&&obs.can_contribute_attack(rules,actor,target)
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
    let rear=home(brain).unwrap_or(u.cell);
    let exposed=!safety::safe_attack_leg(rules,obs,u,u.cell,visible);
    let post=if exposed{safety::local_reset_post(rules,obs,u,visible,rear)}
        else if cell_distance(u.cell,rear)>8{safe_post(brain,rules,obs,u,rear,visible)}else{None};
    let goal=post.filter(|&p|cell_distance(u.cell,p)>1).map_or_else(||{
        if u.in_service()||obs.attack_target(id).is_some()||obs.destination(id).is_some(){
            Some(Goal::Stop)
        }else{None}
    },|cell|Some(Goal::Move{cell}));
    let Some(goal)=goal else{return;};
    if matches!(goal,Goal::Move{cell} if obs.destination(id)==Some(cell)){return;}
    // An old capture/attack/retreat primary must not silently resume after
    // returning to base. A tactical escape is still reviewed by native safety.
    if matches!(goal,Goal::Stop|Goal::Move{..}){brain.tracked.forget_primary(id);}
    let (kind,cell,action)=match goal{
        Goal::Move{cell}=>(if exposed{TrackedKind::Avoid}else{TrackedKind::Move},Some(cell),Action::Move),
        _=>(TrackedKind::Guard,None,Action::Stop),
    };
    if bound{
        let _=propose(brain,rules,obs,out,id,kind,None,cell,goal,step(action,Local::Shelter,Method::Safety));
    }else{
        // Only standard recovery of an actual retired/unallocated actor, not
        // a substitute economic objective or new expenditure.
        let _=orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,kind,None,cell,goal);
    }
}
/// Retired or blocked forces may preserve a *currently safe* local position
/// for the next L1 review rather than automatically march all the way home.
/// No new combat objective, local preview of future routes, or spending.
fn safe_field_hold(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    u:&Unit,visible:&[EnemyEntity],bound:bool,obsolete:Option<u64>)->bool{
    let id=u.entity_id;
    if !obs.forces_enabled()||u.health_permille<650||!super::regional_advantage::usable(brain,obs,u)
        ||!obs.is_cell_visible(u.cell.0,u.cell.1)||!safety::safe_attack_leg(rules,obs,u,u.cell,visible){
        return false;
    }
    if out.ordered_this_frame(id){return true;}
    if obs.attack_target(id).is_some_and(|t|Some(t)!=obsolete&&local_fire(rules,obs,id,t)
        &&obs.can_hurt(rules,t,id)&&obs.engage(rules,t,id)==Engage::Ready){return true;}
    if obs.attack_target(id).is_some()||obs.destination(id).is_some(){
        brain.tracked.forget_primary(id);
        let sent=if bound{
            propose(brain,rules,obs,out,id,TrackedKind::Guard,None,None,Goal::Stop,
                step(Action::Stop,Local::Shelter,Method::Safety))
        }else{
            orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                TrackedKind::Guard,None,None,Goal::Stop)
        };
        // The order remains a proposal, not observed completion.
        if !sent{return false;}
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
fn blocked(brain:&mut AssistBrain,now:u64,actor:u64,reason:EndReason){
    let Some((id,spec))=brain.tasking.book.get(actor).map(|d|(d.id,d.spec))else{return;};
    if !brain.tasking.notified.insert(id){return;}
    brain.tasking.book.outcome(now,actor,id,reason);
    let reported=super::procurement::review_task(brain,now,spec.goal,spec.lease);
    log::info!("auto play: ap033_task_review tick={now} actor={actor} task={} goal={:?} reason={reason:?} l1={reported}",id.0,spec.goal);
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
    if brain.safety.specialist_returning(id)||!safety::capture_leg_safe(rules,obs,id,u.cell,u.cell,visible){
        shelter(brain,rules,obs,out,u,visible,true);
    }else if obs.destination(id).is_some()||safety::native_capture_target(obs,u).is_some(){
        // Safe local hold rather than an unnecessary trip all the way home.
        if !out.ordered_this_frame(id){
            let _=propose(brain,rules,obs,out,id,TrackedKind::Guard,None,None,Goal::Stop,
                step(Action::Stop,Local::Shelter,Method::Safety));
        }
    }
}

fn capture_detour(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    u:&Unit,target:u64,site:Cell,visible:&[EnemyEntity])->bool{
    use vera20k_skylyn_core::{execution::{Motion,Progress,Recovery},knowledge::time::TickRange};
    let id=u.entity_id;let now=obs.tick();
    let Some(task)=brain.tasking.book.get(id).map(|d|d.id)else{return false;};
    if let Some(mut motion)=brain.tasking.moves.remove(&id).filter(|m|m.task==task){
        let post=motion.waypoint;
        let current_safe=brain.safety.specialist_route(false,u.cell,post)
            &&safety::capture_leg_safe(rules,obs,id,u.cell,post,visible);
        match motion.observe(now,u.cell,false){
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
    let Some((post,path_cost))=super::action_tools::capture_detour(rules,obs,u,&posts,visible,
        brain.tasking.excluded_post.get(&id).copied())else{return false;};
    if !brain.safety.specialist_route(false,u.cell,post){return false;}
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
        if let Some(d)=brain.tasking.book.get(id){
            let task=d.id;brain.tasking.book.outcome(now,id,task,EndReason::TargetChanged);
        }
        shelter(brain,rules,obs,out,u,visible,true);return;
    }
    let site=if bridge{
        obs.visible_damaged_bridges(rules).find(|e|e.building_id==target).map(|e|e.cell)
    }else{
        obs.engineering_sites(rules).find(|(e,repair)|!*repair&&e.entity_id==target).map(|(e,_)|e.cell)
    };
    let Some(site)=site else{
        if !bridge&&!obs.owns_object(target){
            // Native Capture already has the target and its exact job has
            // a previously observed footprint. A brief loss of sight is not
            // a new Capture proposal or proof of failure.
            let ongoing=safety::native_capture_target(obs,u)==Some(target)
                &&brain.tracked.tasks.get(id).filter(|j|j.kind==job_kind&&j.target==Some(target))
                    .and_then(|j|j.cell).is_some_and(|at|!obs.is_cell_visible(at.0,at.1)
                        &&safety::capture_leg_safe(rules,obs,id,u.cell,at,visible));
            if ongoing&&!brain.safety.specialist_returning(id){return;}
            if let Some(post)=super::asset_intel::approach(&brain.asset_intel,rules,obs,u,target,visible){
                if !brain.safety.specialist_returning(id)&&brain.safety.specialist_route(false,u.cell,post)
                    &&cell_distance(u.cell,post)>0{
                    if !out.ordered_this_frame(id)&&!u.in_service()&&obs.destination(id)!=Some(post){
                        let remembered=brain.asset_intel.remembered(obs,target).map(|s|s.cell);
                        let goal=Goal::Move{cell:post};
                        if propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(post),
                            goal,step(Action::Move,Local::Capture(target),Method::Native)){
                            // Use the same exact native subtask progress/
                            // outcome journal, with a Move rather than a
                            // speculative Capture against a hidden object.
                            brain.tracked.tasks.claim_requested(now,id,job_kind,Some(target),remembered,u.cell,goal);
                            log::info!("auto play: ap035_asset_approach tick={now} actor={id} target={target} post={post:?}");
                        }
                    }
                    return;
                }
            }
        }
        log::info!("auto play: ap035_capture_review tick={now} actor={id} target={target} reason=no_current_legal_site observed={} remembered={} native={:?}",
            obs.current_contact(rules,target).is_some(),brain.asset_intel.remembered(obs,target).is_some(),safety::native_capture_target(obs,u));
        if bridge{blocked(brain,now,id,EndReason::Unconfirmed);shelter(brain,rules,obs,out,u,visible,true);}
        else{capture_wait(brain,rules,obs,out,u,visible,EndReason::Unconfirmed);}
        return;
    };
    // Re-evaluate current individual exposure, legal entry and actual
    // perimeter route. No blanket permanent dangerous-district veto.
    let safe=obs.can_take_building(rules,id,target)
        &&(bridge||super::site_risk::capture_site_safe(&brain.census,rules,obs,target,visible))
        &&safety::specialist_approach_safe(rules,obs,id,target)
        &&safety::capture_leg_safe(rules,obs,id,u.cell,site,visible);
    if !safe||brain.safety.specialist_returning(id){
        // A bad direct leg is NOT proof that no safe route exists. Only
        // current legal entry and real site safety permit an alternate path.
        if !bridge&&!brain.safety.specialist_returning(id)
            &&obs.can_take_building(rules,id,target)
            &&super::site_risk::capture_site_safe(&brain.census,rules,obs,target,visible)
            &&capture_detour(brain,rules,obs,out,u,target,site,visible){return;}
        log::info!("auto play: ap035_capture_review tick={now} actor={id} target={target} reason=preflight_safe_failure native_legal={} site_safe={} route_safe={} returning={}",
            obs.can_take_building(rules,id,target),bridge||super::site_risk::capture_site_safe(&brain.census,rules,obs,target,visible),
            safety::specialist_approach_safe(rules,obs,id,target)&&safety::capture_leg_safe(rules,obs,id,u.cell,site,visible),
            brain.safety.specialist_returning(id));
        brain.tasking.moves.remove(&id);
        if !bridge{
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
        }
    }
}
fn raid(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,u:&Unit,target:u64,visible:&[EnemyEntity]){
    let id=u.entity_id;let now=obs.tick();
    if !super::advantage::raid_actor_eligible(brain,rules,obs,u,target){
        blocked(brain,now,id,EndReason::SafetyBlocked);
        if let Some(job)=brain.tracked.tasks.get(id).filter(|j|j.kind==JobKind::EconomicRaid){
            brain.tracked.tasks.release_with_reason(id,EndReason::SafetyBlocked);
            brain.tracked.retire_ended_job(id,job);
        }
        shelter(brain,rules,obs,out,u,visible,true);return;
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
    if cell_distance(u.cell,anchor)<=5{
        if let Some(target)=obs.attack_target(u.entity_id).filter(|&t|!local_fire(rules,obs,u.entity_id,t)){
            brain.tracked.retire_primary(u.entity_id,Goal::Attack{target});
            let _=propose(brain,rules,obs,out,u.entity_id,TrackedKind::Guard,None,None,Goal::Stop,
                step(Action::Stop,Local::Rally,Method::Native));
        }
        return;
    }
    let Some(at)=safe_post(brain,rules,obs,u,anchor,visible)else{return;};
    if obs.destination(u.entity_id)==Some(at){return;}
    let _=propose(brain,rules,obs,out,u.entity_id,TrackedKind::Move,None,Some(at),
        Goal::Move{cell:at},step(Action::Move,Local::Rally,Method::Native));
}
fn attack_ok(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity)->bool{
    obs.is_hostile(e.entity_id)&&!orders::active_capture_prize(brain,rules,obs,e)
        &&!obs.visible_enemy_invulnerable(e.entity_id)
        &&super::advance::ordinary::route_ok(brain,rules,obs,u,e)
}
/// Compare current in-range options, subject to the existing task and route
/// gates. No remote target expansion, speculative shots or hidden contacts.
fn best_local_fire(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    candidates:impl Iterator<Item=EnemyEntity>,assigned:Option<u64>,protected:bool)->Option<EnemyEntity>{
    use crate::sim::control::knowledge_query::{Query,QueryBudget};
    use vera20k_skylyn_core::knowledge::actions::{self,LocalFire};
    let now=obs.tick();let id=u.entity_id;
    let mut contacts:Vec<_>=candidates.filter(|e|local_fire(rules,obs,id,e.entity_id)
        &&brain.tasking.ineffective.get(&(id,e.entity_id)).is_none_or(|&until|now>=until)).collect();
    contacts.sort_by_key(|e|(cell_distance(u.cell,e.cell),e.entity_id));
    let mut query=Query::new(obs,rules,QueryBudget::new(72));
    let mut quotes=Vec::new();
    for e in contacts.iter().take(12){
        if !attack_ok(brain,rules,obs,u,*e){continue;}
        let Some(fire)=query.fire(id,e.entity_id).value else{continue;};
        let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
        let retaliates=obs.can_hurt(rules,e.entity_id,id)&&obs.engage(rules,e.entity_id,id)==Engage::Ready;
        let incoming=if retaliates{query.fire(e.entity_id,id).value
            .filter(|q|!q.model.uncertain).map(|q|q.model.output90_milli)}else{Some(0)};
        let value=u64::try_from(obs.cost_of(rules,ty).max(100)).unwrap_or(100);
        let defended_threat=protected&&orders::is_combat_unit(rules,ty)
            &&(super::convergence::near_income(&brain.census,e.cell)
                ||brain.census.home_cells.iter().any(|&at|cell_distance(at,e.cell)<=12));
        quotes.push(LocalFire{target:e.entity_id,value,finish:fire.finish_ticks,
            incoming90_milli:incoming,own_health:u64::try_from(obs.health(id).unwrap_or(1).max(1)).unwrap_or(1),
            retaliates,defended_threat,assigned:assigned==Some(e.entity_id),
            current:obs.attack_target(id)==Some(e.entity_id),
            distance:u32::try_from(cell_distance(u.cell,e.cell)).unwrap_or(u32::MAX)});
    }
    let chosen=actions::choose_fire(&quotes)?;
    if obs.attack_target(id)!=Some(chosen){
        if let Some(q)=quotes.iter().find(|q|q.target==chosen){
            log::info!("auto play: ap042_local_choice tick={now} house={} actor={id} target={chosen} options={} finish={:?} incoming90={:?} score={}",
                obs.house().index(),quotes.len(),q.finish,q.incoming90_milli,actions::fire_score(q));
        }
    }
    contacts.into_iter().find(|e|e.entity_id==chosen)
}

/// One short-window allocation for actual local fire. Prioritize guns
/// threatening real nearby peers; do not chase new strategic targets.
fn group_fire(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&Outbox,
    units:&[Unit],visible:&[EnemyEntity],primary:Option<u64>,released:&BTreeSet<u64>,
    defense:bool)->BTreeMap<u64,u64>{
    use vera20k_skylyn_core::knowledge::{actions::{self,LocalFire},formation::Shot};
    use crate::sim::control::knowledge_query::{Query,QueryBudget};
    let now=obs.tick();
    let mut shots=Vec::new();
    for u in units.iter().filter(|u|super::regional_advantage::usable(brain,obs,u)
        &&!out.ordered_this_frame(u.entity_id)).take(24){
        let id=u.entity_id;
        if brain.tasking.book.get(id).is_none_or(|d|d.phase==Phase::AwaitReview){continue;}
        if !safety::safe_attack_leg(rules,obs,u,u.cell,visible){continue;}
        let mut contacts:Vec<_>=visible.iter().take(4096).copied().filter(|e|
            local_fire(rules,obs,id,e.entity_id)&&attack_ok(brain,rules,obs,u,*e)
            &&brain.tasking.ineffective.get(&(id,e.entity_id)).is_none_or(|&until|now>=until)).collect();
        contacts.sort_by_key(|e|(cell_distance(u.cell,e.cell),e.entity_id));
        let mut query=Query::new(obs,rules,QueryBudget::new(96));
        for e in contacts.into_iter().take(12){
            let target=e.entity_id;
            let main=primary==Some(target)&&released.contains(&id);
            let threat=units.iter().take(24).any(|v|cell_distance(u.cell,v.cell)<=10
                &&super::regional_advantage::usable(brain,obs,v)
                &&obs.can_hurt(rules,target,v.entity_id)&&obs.engage(rules,target,v.entity_id)==Engage::Ready);
            let home_threat=defense&&brain.census.home_cells.iter().any(|&at|cell_distance(at,e.cell)<=18);
            if !main&&!threat&&!home_threat{continue;}
            let Some(fire)=query.fire(id,target).value else{continue;};
            let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
            let retaliates=obs.can_hurt(rules,target,id)&&obs.engage(rules,target,id)==Engage::Ready;
            let incoming=if retaliates{query.fire(target,id).value.filter(|x|!x.model.uncertain)
                .map(|x|x.model.output90_milli)}else{Some(0)};
            let current=obs.attack_target(id)==Some(target);
            let q=LocalFire{target,value:obs.cost_of(rules,ty).max(100) as u64,finish:fire.finish_ticks,
                incoming90_milli:incoming,own_health:obs.health(id).unwrap_or(1).max(1) as u64,
                retaliates,defended_threat:threat||home_threat,assigned:main,current,
                distance:cell_distance(u.cell,e.cell).max(0) as u32};
            let direct=super::combat_value::ready_fire(rules,obs,id,target);
            let effect=(!direct.unknown&&direct.per90>0).then_some(direct.per90.max(direct.volley));
            let hp=obs.health(target).unwrap_or(0).max(0) as u64*1000;
            let mut score=actions::fire_score(&q);
            if !main&&hp>0{
                if let Some(front)=primary{
                    let covered=super::front_support::standing_response(brain,rules,obs,front,u,e);
                    if covered>=hp{score=(score/4).max(1);}
                    else if covered>=hp/2{score=(score/2).max(1);}
                }
            }
            shots.push(Shot{actor:id,target,score,effect,target_hp:hp,current});
        }
    }
    let selected=formation::allocate_fire(&shots);
    if now%60==0&&!selected.is_empty(){
        log::info!("auto play: ap047_local_fire {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"primary":primary,"options":shots.len(),
            "choices":selected.iter().map(|a|serde_json::json!({"actor":a.actor,"target":a.target,
                "effect":a.effect})).collect::<Vec<_>>()
        }));
    }
    selected.into_iter().map(|a|(a.actor,a.target)).collect()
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
        let sample=(obs.own_rearm_start(id),obs.own_ammo(id));
        if matching{
            let old=brain.tasking.fire_samples.insert(key,sample);
            ready+=1;
            if old.is_some_and(|(rearm,ammo)|
                sample.0.zip(rearm).is_some_and(|(a,b)|a>b)
                    ||sample.1.zip(ammo).is_some_and(|(a,b)|a>=0&&b>=0&&a<b)){
                cycles=cycles.saturating_add(1);
            }
        }else{brain.tasking.fire_samples.remove(&key);}
    }
    let key=(spec.lease.demand,target.entity_id);
    if ready==0{
        brain.tasking.pressure.remove(&key);
        return false;
    }
    let watch=brain.tasking.pressure.entry(key).or_insert_with(||PressureWatch::new(now,hp));
    if watch.observe(now,hp,cycles){
        brain.tasking.stalemate=Some((target.entity_id,now.saturating_add(1800)));
        for u in units{
            if obs.attack_target(u.entity_id)==Some(target.entity_id){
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
        match motion.observe(now,u.cell,paused){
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
fn observe_approaches(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,units:&[Unit],target:EnemyEntity)->bool{
    let now=obs.tick();let mut progressed=false;
    for u in units{
        let id=u.entity_id;
        let Some(task)=brain.tasking.book.get(id).map(|d|d.id)else{continue;};
        if obs.attack_target(id)!=Some(target.entity_id)||local_fire(rules,obs,id,target.entity_id){
            brain.tasking.approaches.remove(&id);continue;
        }
        let d=cell_distance(u.cell,target.cell).max(0) as u32;
        let watch=brain.tasking.approaches.entry(id).or_insert_with(||ApproachWatch::new(task,target.entity_id,now,u.cell,d));
        if watch.task!=task||watch.target!=target.entity_id{
            *watch=ApproachWatch::new(task,target.entity_id,now,u.cell,d);
        }
        match watch.observe(now,u.cell,d,false,u.in_service()||brain.tracked.held(now,id)){
            Progress::Moving=>{progressed=true;}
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
    anchor:Cell,visible:&[EnemyEntity],excluded:Option<u64>,danger:bool){
    if danger||!safety::safe_attack_leg(rules,obs,u,u.cell,visible){
        shelter(brain,rules,obs,out,u,visible,true);return;
    }
    if let Some(e)=best_local_fire(brain,rules,obs,u,visible.iter().copied()
        .filter(|e|Some(e.entity_id)!=excluded),None,false){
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

fn group(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,spec:Spec,units:&[Unit],visible:&[EnemyEntity],
    region_field:&super::regional_advantage::Field){
    let now=obs.tick();let Some(local)=spec.objective()else{return;};
    // Choose a reachable common assembly region, not a global home tile
    // on another island. A released front supplies the reinforcement anchor.
    let previous=brain.tasking.groups.get(&spec.lease.demand);
    let front=previous.filter(|c|!c.released().is_empty());
    let usable=|u:&Unit|u.health_permille>=550&&!u.in_service()
        &&!brain.census.factory_handoffs.contains_key(&u.entity_id);
    let candidates=home(brain).into_iter().chain(units.iter().filter(|u|usable(u))
        .filter(|u|front.is_none_or(|c|c.released().contains(&u.entity_id))).map(|u|u.cell));
    let anchor=candidates.take(16).filter(|&at|obs.is_ground_walkable(at.0,at.1))
        .max_by_key(|&at|{
            let reachable=units.iter().filter(|u|usable(u)
                &&orders::reachable(rules,obs,u.entity_id,at)).count();
            // Prefer destinations that have actual safe approaches, rather
            // than rallying the reinforcements into the enemy's gun position.
            let safe=units.iter().filter(|u|usable(u)).take(8).filter(|u|
                orders::reachable(rules,obs,u.entity_id,at)&&safety::safe_attack_leg(rules,obs,u,at,visible)).count();
            let near=units.iter().filter(|u|usable(u)&&cell_distance(u.cell,at)<=8).count();
            (safe,reachable,near,std::cmp::Reverse(at))
        });
    let Some(anchor)=anchor else{
        for u in units{shelter(brain,rules,obs,out,u,visible,true);}
        return;
    };
    let members:BTreeSet<_>=units.iter().map(|u|u.entity_id).collect();
    let assembled:BTreeSet<_>=units.iter().filter(|u|cell_distance(u.cell,anchor)<=8
        &&orders::reachable(rules,obs,u.entity_id,anchor)
        &&!brain.census.factory_handoffs.contains_key(&u.entity_id)
        &&!u.in_service()&&u.health_permille>=550).map(|u|u.entity_id).collect();
    let released=if local==Local::Defense{members.clone()}else{
        let cohort=brain.tasking.groups.entry(spec.lease.demand).or_default();
        let prior=cohort.update(spec.threshold,&members,&assembled);
        if matches!(spec.goal,Strategic::Attack(_))&&prior.len()>=2{
            let beside=units.iter().filter(|u|usable(u)&&!prior.contains(&u.entity_id)
                &&units.iter().any(|v|usable(v)&&prior.contains(&v.entity_id)
                    &&cell_distance(u.cell,v.cell)<=5&&orders::reachable(rules,obs,u.entity_id,v.cell))).map(|u|u.entity_id).collect();
            cohort.join_supported(&members,&beside)
        }else{prior}
    };
    if now%150==0 {
        log::info!("auto play: ap033_cohort tick={now} decision={}:{} goal={:?} threshold={} members={} assembled={} released={}",
            spec.lease.demand.decision.id.0,spec.lease.demand.decision.revision,spec.goal,spec.threshold,
            members.len(),assembled.len(),released.len());
    }
    let target=match local{
        Local::Assault(id)=>visible.iter().find(|e|e.entity_id==id).copied(),
        Local::Contest(prize)=>super::economic_control::contest_defender(brain,rules,obs,prize,visible),
        _=>None,
    };
    if let Strategic::Attack(id)=spec.goal{
        if released.is_empty()&&target.is_some(){
            if let Some((until,preparing))=brain.director.l1.front_assembly(id,now){
                let distance=units.iter().filter(|u|usable(u)).map(|u|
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
        }else if !released.is_empty(){brain.tasking.assemblies.remove(&id);}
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
    let advancing_progress=target.is_some_and(|e|observe_approaches(brain,rules,obs,units,e));
    let coordinated_fire=matches!(spec.goal,Strategic::Attack(_)|Strategic::Defense|Strategic::AirDefense);
    let fire_plan=if coordinated_fire{group_fire(brain,rules,obs,out,units,visible,
        target.map(|e|e.entity_id),&released,local==Local::Defense)}else{BTreeMap::new()};
    let diverted:BTreeSet<_>=fire_plan.iter().filter_map(|(&actor,&focus)|
        target.is_some_and(|e|e.entity_id!=focus).then_some(actor)).collect();
    let route_qualified:BTreeSet<_>=target.map(|e|units.iter().filter(|u|
        released.contains(&u.entity_id)&&!diverted.contains(&u.entity_id)&&super::regional_advantage::usable(brain,obs,u)
        &&attack_ok(brain,rules,obs,u,e)&&brain.tasking.approach_retry.get(&(u.entity_id,e.entity_id))
            .is_none_or(|&(_,until)|now>=until)&&brain.tasking.ineffective.get(&(u.entity_id,e.entity_id))
            .is_none_or(|&until|now>=until)).map(|u|u.entity_id).collect()).unwrap_or_default();
    let remote:BTreeSet<_>=target.map(|e|route_qualified.iter().copied().filter(|&id|
        !local_fire(rules,obs,id,e.entity_id)).collect()).unwrap_or_default();
    let real_progress=front_progress(brain,obs,units)||advancing_progress;
    if let Some(e)=target{
        if let Some(hp)=obs.health(e.entity_id){sample_trend(brain,now,e.entity_id,hp);}
    }
    // Do not sum guns or HP of detached actors. Quote each bounded pod
    // against the same exact target and choose one viable local front.
    let (quote,pod_members,anchor)=if let Some(e)=target.filter(|_|!released.is_empty()){
        let positions:Vec<_>=units.iter().filter(|u|released.contains(&u.entity_id)
            &&super::regional_advantage::usable(brain,obs,u)&&!diverted.contains(&u.entity_id))
            .map(|u|formation::Position{actor:u.entity_id,cell:u.cell}).collect();
        let roster:Vec<_>=units.iter().copied().filter(|u|released.contains(&u.entity_id)
            &&!diverted.contains(&u.entity_id)).collect();
        let rows=super::regional_advantage::actor_rows(brain,rules,obs,e,&roster,region_field,
            |u|route_qualified.contains(&u.entity_id));
        let hp=obs.health(e.entity_id).unwrap_or(0).max(0) as u64*1000;
        let recovery=brain.tasking.observed_recovery(e.entity_id,now);
        let selected=formation::pods(&positions,5).into_iter().map(|mut pod|{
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
            let key=(viable,q.verdict==Verdict::Favorable,q.admitted,
                std::cmp::Reverse(q.useful_ticks.unwrap_or(u64::MAX)),
                std::cmp::Reverse(q.value_at_risk),std::cmp::Reverse(pod.anchor));
            (key,q,pod)
        }).max_by_key(|(key,_,_)|*key);
        if let Some((_,q,pod))=selected{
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
        }else{(None,BTreeSet::new(),anchor)}
    }else{(None,BTreeSet::new(),anchor)};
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
        let watch=brain.tasking.fronts.entry(spec.lease.demand).or_insert_with(||FrontWatch::new(watch_target,now));
        if watch.target!=watch_target{*watch=FrontWatch::new(watch_target,now);}
        let target_progress=target.and_then(|e|obs.health(e.entity_id)).filter(|&hp|hp>0)
            .is_some_and(|hp|watch.observe_hp(hp as u64*1000))
            &&target.is_some_and(|e|units.iter().any(|u|obs.attack_target(u.entity_id)==Some(e.entity_id)
                &&local_fire(rules,obs,u.entity_id,e.entity_id)));
        let method=watch.observe(now,evidence,stage_anchor.is_some(),real_progress||target_progress,FRONT_POLICY);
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
            return;
        }
        method
    }else{FrontMethod::Hold};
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
    // Only members individually qualified in the current quote may be
    // included in a remote batch. No unconditional Breach bypass.
    let remote:BTreeSet<_>=remote.into_iter().filter(|id|
        quote.as_ref().is_some_and(|q|q.eligible(*id))).collect();
    let mut batch=BTreeSet::new();
    for u in units{
        let id=u.entity_id;
        if brain.tasking.book.get(id).is_some_and(|d|d.phase==Phase::AwaitReview){
            shelter(brain,rules,obs,out,u,visible,true);continue;
        }
        if out.ordered_this_frame(id)||u.in_service()||brain.census.factory_handoffs.contains_key(&id){continue;}
        if local==Local::Defense{
            let home_contacts=||visible.iter().copied().filter(|e|brain.census.home_cells.iter().any(|&at|cell_distance(at,e.cell)<=18));
            let selected=fire_plan.get(&id).and_then(|&target|visible.iter().find(|e|e.entity_id==target).copied())
                .or_else(||best_local_fire(brain,rules,obs,u,home_contacts(),None,true)).or_else(||
                home_contacts().filter(|e|!local_fire(rules,obs,id,e.entity_id)&&attack_ok(brain,rules,obs,u,*e)
                    &&brain.tasking.ineffective.get(&(id,e.entity_id)).is_none_or(|&until|now>=until))
                    .min_by_key(|e|(cell_distance(u.cell,e.cell),e.entity_id)));
            if let Some(e)=selected{
                if obs.attack_target(id)!=Some(e.entity_id){
                    let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(e.entity_id),Some(e.cell),
                        Goal::Attack{target:e.entity_id},step(Action::Attack,Local::Defense,Method::Native));
                }
            }else{rally(brain,rules,obs,out,u,anchor,visible);}
            continue;
        }
        if u.health_permille<550{
            shelter(brain,rules,obs,out,u,visible,true);continue;
        }
        // Only current-range secondary threats assigned within this group
        // can interrupt the exact objective. They were excluded from its
        // projected primary DPS. Native arbitration still owns admission.
        if let Some(contact)=fire_plan.get(&id).filter(|&&t|
            target.is_none_or(|e|e.entity_id!=t)||!released.contains(&id))
            .and_then(|&t|visible.iter().find(|e|e.entity_id==t).copied()){
            if obs.attack_target(id)!=Some(contact.entity_id){
                let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(contact.entity_id),Some(contact.cell),
                    Goal::Attack{target:contact.entity_id},step(Action::Attack,Local::LocalFire,Method::Local));
            }
            continue;
        }
        if !released.contains(&id)||local==Local::Rally{
            // Assembly is not a reason to ignore an immediate attacker.
            // Stay in local firing range; never turn this into a remote rush.
            if let Some(contact)=best_local_fire(brain,rules,obs,u,visible.iter().copied().filter(|e|
                obs.can_hurt(rules,e.entity_id,id)&&obs.engage(rules,e.entity_id,id)==Engage::Ready),None,true){
                if obs.attack_target(id)!=Some(contact.entity_id){
                    let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(contact.entity_id),Some(contact.cell),
                        Goal::Attack{target:contact.entity_id},step(Action::Attack,Local::LocalFire,Method::Local));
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
                hold_front(brain,rules,obs,out,u,anchor,visible,excluded,danger);
                continue;
            }
            // Switch back to native attack only after a positive region
            // quote; its first move is no longer a staging method.
            brain.tasking.front_moves.remove(&id);
        }
        if let Some(e)=target{
            if brain.tasking.ineffective.get(&(id,e.entity_id)).is_some_and(|&until|now<until){
                if let Some(contact)=best_local_fire(brain,rules,obs,u,visible.iter().copied().filter(|v|v.entity_id!=e.entity_id),None,false){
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
                            &&obs.engage(rules,v.entity_id,id)==Engage::Ready),Some(e.entity_id),false);
                    if let Some(v)=contact.filter(|v|v.entity_id!=e.entity_id){
                        if obs.attack_target(id)!=Some(v.entity_id){
                            let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(v.entity_id),Some(v.cell),
                                Goal::Attack{target:v.entity_id},step(Action::Attack,Local::LocalFire,Method::Local));
                        }
                        continue;
                    }
                }
                // Remote releases go in batches. Already standing attacks
                // count as actual members, not speculative queue commands.
                let peer=units.iter().any(|v|v.entity_id!=id&&released.contains(&v.entity_id)
                    &&cell_distance(v.cell,u.cell)<=10&&(remote.contains(&v.entity_id)
                        ||quote.as_ref().is_some_and(|q|q.eligible(v.entity_id))
                            &&local_fire(rules,obs,v.entity_id,e.entity_id)));
                let standing_support=units.iter().any(|v|v.entity_id!=id&&pod_members.contains(&v.entity_id)
                    &&quote.as_ref().is_some_and(|q|q.eligible(v.entity_id))
                    &&cell_distance(u.cell,v.cell)<=10&&obs.attack_target(v.entity_id)==Some(e.entity_id)
                    &&local_fire(rules,obs,v.entity_id,e.entity_id));
                if ready||remote_advantage&&(peer&&(remote.len()>=2||standing_support)||spec.threshold==1){
                    if obs.attack_target(id)==Some(e.entity_id){if !ready{batch.insert(id);}continue;}
                    if propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(e.entity_id),Some(e.cell),
                        Goal::Attack{target:e.entity_id},step(Action::Attack,local,Method::Native))&&!ready{
                        batch.insert(id);
                        log::info!("auto play: ap043_advance_step {}",serde_json::json!({
                            "tick":now,"house":obs.house().index(),"actor":id,"target":e.entity_id,
                            "decision":spec.lease.demand.decision.id.0,"revision":spec.lease.demand.decision.revision,
                            "method":format!("{front_method:?}"),"verdict":quote.as_ref().map(|q|format!("{:?}",q.verdict)),
                            "eligible":quote.as_ref().is_some_and(|q|q.eligible(id)),"peer":peer,"threshold":spec.threshold,
                            "pod":pod_members,"diverted":diverted,
                            "goal":format!("{:?}",spec.goal)}));
                    }
                }else if !remote_advantage{
                    if let Some(contact)=best_local_fire(brain,rules,obs,u,visible.iter().copied(),Some(e.entity_id),false){
                        if obs.attack_target(id)!=Some(contact.entity_id){
                            let _=propose(brain,rules,obs,out,id,TrackedKind::Attack,Some(contact.entity_id),Some(contact.cell),
                                Goal::Attack{target:contact.entity_id},step(Action::Attack,Local::LocalFire,Method::Local));
                        }
                    }else{rally(brain,rules,obs,out,u,anchor,visible);}
                }else{rally(brain,rules,obs,out,u,anchor,visible);}
            }else if let Some(contact)=best_local_fire(brain,rules,obs,u,visible.iter().copied(),None,false){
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
    if let Some(e)=target{
        if batch.len()>=2{out.require_attack_cohort(e.entity_id,batch);}
        else if spec.threshold>1{
            if let Some(&id)=batch.iter().next(){
                let supported=units.iter().any(|v|v.entity_id!=id&&pod_members.contains(&v.entity_id)
                    &&quote.as_ref().is_some_and(|q|q.eligible(v.entity_id))
                    &&obs.attack_target(v.entity_id)==Some(e.entity_id)&&local_fire(rules,obs,v.entity_id,e.entity_id)
                    &&brain.census.unit(id).is_some_and(|u|cell_distance(u.cell,v.cell)<=10));
                if !supported&&obs.attack_target(id)!=Some(e.entity_id){
                    // Erase authorization, not the pre-resolve order vector.
                    brain.tasking.planned.remove(&id);
                }
            }
        }

    }
}

/// Local guard fire may also be ineffective against a repairing structure.
/// Do not treat a repeated native click as progress or freeze all guards.
fn observe_local_pressure(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    visible:&[EnemyEntity]){
    let mut groups:BTreeMap<(DemandRef,u64),(Spec,Vec<Unit>)>=BTreeMap::new();
    for d in brain.tasking.book.iter().take(256){
        if matches!(d.contract.objective,Local::Assault(_)){continue;}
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
                    if !obs.can_hurt(rules,target,u.entity_id){
                        shelter(brain,rules,obs,out,u,visible,true);
                    }
                }
            }
        }
    }
}

/// AP049: siege is not a remote group assault. Range geometry only
/// authorizes a waypoint; an Attack requires current native readiness.
fn breach_work(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,
    target:u64,units:&[Unit],visible:&[EnemyEntity]){
    use vera20k_skylyn_core::knowledge::{siege::{self,EffectWatch,Method as SiegeMethod},time::TickRange};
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
            match m.observe(now,u.cell,false){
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
        let no_effect=if ready&&obs.attack_target(id)==Some(target){
            obs.health(target).is_some_and(|hp|{
                let entry=brain.tasking.siege_effect.entry(id).or_insert_with(||(task,EffectWatch::new(now,hp)));
                if entry.0!=task{*entry=(task,EffectWatch::new(now,hp));}
                entry.1.observe(now,hp)
            })
        }else{brain.tasking.siege_effect.remove(&id);false};
        let no_effect=no_effect||brain.tasking.ineffective.get(&(id,target)).is_some_and(|&t|now<t);
        let post=if safe&&!ready&&!no_effect{
            super::siege_work::post(rules,obs,u,target,visible,brain.tasking.front_excluded.get(&id).copied())
        }else{None};
        let method=siege::method(contact.is_some(),compatible,safe,ready,post.is_some(),no_effect);
        let exhausted=brain.tasking.recovery.get(&id).is_some_and(|r|r.exhausted(now));
        if now%60==0||no_effect{
            log::info!("auto play: ap049_siege_step {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"target":target,
                "method":format!("{method:?}"),"safe_here":safe,"ready":ready,
                "compatible":compatible,"post":post,"no_effect":no_effect,"exhausted":exhausted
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
    let parent=plan.parent;let stake=plan.stake;
    let threats=host::opponents(brain,rules,obs,&a,front,visible);
    let quotes:Vec<_>=threats.iter().map(|e|support::LocalThreat{site:front,threat:e.quote,
        horizon:e.deadline.unwrap_or(support::WINDOW)}).collect();
    let mut rows=Vec::new();
    for u in units.iter().filter(|u|!out.ordered_this_frame(u.entity_id)){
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
        if u.health_permille<550{
            shelter(brain,rules,obs,out,u,visible,true);continue;
        }
        let chosen=coverage.assigned.iter().map(|c|&c.choice).find(|c|c.actor==id);
        let ready=chosen.and_then(|c|threats.iter().find(|e|e.quote.target==c.target))
            .map(|e|e.contact).or_else(||brain.director.l1.support_plan(front,now)
                .filter(|p|matches!(p.parent,Strategic::Capture(_))&&u.traits.scout)
                .and_then(|_|threats.iter().map(|e|e.contact).find(|&e|
                    host::scout_escort(rules,obs,u,e)&&obs.engage(rules,id,e.entity_id)==Engage::Ready
                        &&threats.iter().any(|t|t.quote.target==e.entity_id&&t.deadline!=Some(0)))))
            .filter(|&e|host::legal_fire(brain,rules,obs,u,front,e.entity_id,visible)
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
            match m.observe(now,u.cell,false){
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
        let moving=cell_distance(u.cell,a.cell)>host::FOLLOW_RADIUS;
        let eta_to_anchor=obs.object_type(rules,u.type_id).and_then(|t|super::action_tools::travel_time(t,u.cell,a.cell));
        let timely=threats.iter().any(|e|coverage.residual.get(&e.quote.target).copied().unwrap_or(0)>0
            &&host::compatible_guard(rules,obs,u,e.contact,parent)
            &&eta_to_anchor.is_some_and(|eta|eta.latest()<e.deadline.unwrap_or(remaining).min(remaining)));
        // A real residual with an arrival window may justify closing the
        // tether. A late, already covered or vanished opportunity is not
        // permission to continue walking behind the protected actor.
        let post=preferred.or_else(||(moving&&timely).then(||
            host::follow_post(rules,obs,u,&a,visible,excluded)).flatten());
        if brain.tasking.recovery.get(&id).is_some_and(|r|r.exhausted(now)){
            blocked(brain,now,id,EndReason::NoProgress);front_review_hold(brain,rules,obs,out,u,visible);continue;
        }
        if let Some(at)=post{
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
            if chosen.is_some()||timely{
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
        &&cell_distance(e.cell,anchor)<=control::GUARD_RADIUS+6),None,true){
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
        match motion.observe(now,u.cell,false){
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
    use vera20k_skylyn_core::integration::{garrison_ready,garrison_additions};
    let now=obs.tick();
    let Some(b)=obs.occupiable_buildings(rules).find(|b|b.building_id==target
        &&obs.is_cell_visible(b.cell.0,b.cell.1))else{return;};
    let installed=obs.own_occupants(target).len();
    let mut ready:Vec<_>=units.iter().filter(|u|
        super::field_service::can_stage(brain,rules,obs,u,target,b.cell,visible)
        &&!out.ordered_this_frame(u.entity_id)
        &&!brain.tracked.held(now,u.entity_id)).collect();
    ready.sort_by_key(|u|(cell_distance(u.cell,b.cell),u.entity_id));
    let mobile_before=brain.census.available_ground_fighters(rules,obs);
    let contacts=super::field_service::contacts(rules,obs,&ready,b.cell,visible);
    let required=garrison_additions(installed,b.room as usize,ready.len(),mobile_before,contacts)
        .min(spec.threshold as usize);
    if required==0{return;}
    ready.truncate(required);
    let mobile=mobile_before.saturating_sub(ready.len());
    if !garrison_ready(installed,ready.len(),b.room as usize,mobile){
        // A visible shortfall is not permission to send a solitary rifle.
        if units.len()>=spec.threshold as usize && ready.is_empty(){
            if let Some(u)=units.first(){blocked(brain,now,u.entity_id,EndReason::SafetyBlocked);}
        }
        return;
    }
    let mut cohort=BTreeSet::new();
    for u in ready{
        let id=u.entity_id;
        if safety::native_capture_target(obs,u)==Some(target){cohort.insert(id);continue;}
        let goal=Goal::Capture{target};
        if propose(brain,rules,obs,out,id,TrackedKind::Capture,Some(target),Some(b.cell),goal,
            step(Action::Capture,Local::Garrison(target),Method::Native)){
            brain.tracked.tasks.claim_requested(now,id,JobKind::Garrison,Some(target),Some(b.cell),u.cell,goal);
            cohort.insert(id);
        }
    }
    log::info!("auto play: ap049_garrison {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"site":target,"installed":installed,
        "required":required,"cohort":cohort.len(),"contacts":contacts,"mobile_after":mobile
    }));
    if cohort.len()==required{
        out.require_garrison_cohort(target,cohort);
    }else{
        // No partial approach after losing an individual arbiter request.
        for id in cohort{brain.tasking.planned.remove(&id);}
    }
}

pub(super) fn run(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity],out:&mut Outbox){
    let now=obs.tick();
    if !obs.forces_enabled()||now%PERIOD!=0{return;}
    observe_local_pressure(brain,rules,obs,out,visible);
    // Subtask refusals/no-progress are fed back to L1 before any repeat.
    let duties:Vec<_>=brain.tasking.book.iter().map(|d|(d.spec,d.phase)).collect();
    let region_field=super::regional_advantage::Field::read(rules,obs,visible);
    let mut groups:BTreeMap<DemandRef,(Spec,Vec<Unit>)>=BTreeMap::new();
    for (spec,phase) in duties{
        let id=spec.lease.actor;
        let Some(u)=brain.census.unit(id).copied()else{continue;};
        if !u.controllable()||obs.owned_by_hand(id)||brain.census.factory_handoffs.contains_key(&id){continue;}
        if phase==Phase::AwaitReview{
            blocked(brain,now,id,EndReason::Unconfirmed);
            if matches!(spec.objective(),Some(Local::Assault(_)|Local::SupportFront(_))){
                front_review_hold(brain,rules,obs,out,&u,visible);
            }else{shelter(brain,rules,obs,out,&u,visible,true);}
            continue;
        }
        match spec.objective(){
            Some(Local::Capture(target))=>capture(brain,rules,obs,out,&u,target,visible),
            Some(Local::Raid(target))=>raid(brain,rules,obs,out,&u,target,visible),
            Some(Local::ProtectIncome(site))=>protect_income(brain,rules,obs,out,&u,site,visible,&region_field),
            Some(Local::Survey) if matches!(spec.goal,Strategic::SurveyAsset(_))=>{
                if let Strategic::SurveyAsset(target)=spec.goal{
                    if let Some(at)=obs.observed_object_cell(target)
                        .or_else(||brain.asset_intel.remembered(obs,target).map(|s|s.cell))
                        .and_then(|at|safe_post(brain,rules,obs,&u,at,visible)){
                        if cell_distance(u.cell,at)>3&&obs.destination(id)!=Some(at){
                            let _=propose(brain,rules,obs,out,id,TrackedKind::Move,None,Some(at),Goal::Move{cell:at},
                                step(Action::Move,Local::Survey,Method::Native));
                        }
                    }else{blocked(brain,now,id,EndReason::SafetyBlocked);}
                }
            }
            Some(Local::Standby) if u.traits.engineer=>{
                if !brain.tracked.tasks.active(id,JobKind::Disarm)
                    &&!obs.own_visible_bomb_carriers().any(|target|obs.can_disarm_own_bomb(rules,id,target)){
                    shelter(brain,rules,obs,out,&u,visible,true);
                }
            }
            Some(Local::Standby) if spec.goal==Strategic::MobileStandby=>{
                // Idle stock has an authorized staging objective, not a
                // mandate to begin a new remote legacy attack.
                if let Some((_,old))=brain.tasking.field_hold.get(&id).copied().filter(|(until,_)|now<*until){
                    if safe_field_hold(brain,rules,obs,out,&u,visible,true,Some(old)){continue;}
                }
                if obs.attack_target(id).is_none_or(|t|!local_fire(rules,obs,id,t)){
                    shelter(brain,rules,obs,out,&u,visible,true);
                }
            }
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
        u.controllable()&&!obs.owned_by_hand(u.entity_id)&&!out.ordered_this_frame(u.entity_id)
        &&super::siege_work::missile_launcher(rules,obs,u.entity_id)
        &&obs.attack_target(u.entity_id).is_some_and(|id|
            !obs.visible_enemy_contains(id)||obs.engage(rules,u.entity_id,id)!=Engage::Ready
            ||!super::siege_work::safe_here(rules,obs,u,visible))).copied().take(16).collect();
    for u in &unsafe_launchers{
        let bound=brain.tasking.owns(u.entity_id);
        shelter(brain,rules,obs,out,u,visible,bound);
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
    for u in unallocated{shelter(brain,rules,obs,out,&u,visible,false);}
}
fn shelf_return(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox,u:&Unit,visible:&[EnemyEntity]){
    if let Some((_,old))=brain.tasking.field_hold.get(&u.entity_id).copied().filter(|(until,_)|obs.tick()<*until){
        if safe_field_hold(brain,rules,obs,out,u,visible,false,Some(old)){return;}
    }
    if home(brain).is_some_and(|at|cell_distance(at,u.cell)<=8)
        &&obs.attack_target(u.entity_id).is_none()&&!u.in_service(){
        brain.tasking.returning.remove(&u.entity_id);return;
    }
    shelter(brain,rules,obs,out,u,visible,false);
}

/// An exhausted exploration/collection subtask is not an instruction to idle
/// away from home. Let active recon and native movement finish first.
pub(super) fn idle_scouts(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity],out:&mut Outbox){
    let now=obs.tick();
    if !obs.forces_enabled()||now%30!=0{return;}
    let ids:Vec<_>=brain.tasking.book.iter().filter(|d|d.spec.goal==Strategic::Survey)
        .map(|d|d.spec.lease.actor).take(LIMIT).collect();
    for id in ids{
        if brain.recon.sweeping(id)||brain.crate_claims.contains_key(&id)
            ||obs.destination(id).is_some()||obs.attack_target(id).is_some()||out.ordered_this_frame(id){continue;}
        if let Some(u)=brain.census.unit(id).copied(){shelter(brain,rules,obs,out,&u,visible,true);}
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
        (Local::Survey,Goal::Attack{target}) if brain.recon.sweeping(actor)
            &&obs.visible_enemy_contains(target)&&obs.entity_type(rules,target)
                .is_some_and(|t|t.category==crate::rules::object_type::ObjectCategory::Infantry)
            &&obs.can_hurt(rules,actor,target)&&cell_distance(u.cell,obs.observed_object_cell(target)?)<=10=>
            Some(step(Action::Attack,Local::Survey,Method::Local)),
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
    let now=obs.tick();let mut state=std::mem::take(&mut brain.tasking);
    let verified:BTreeSet<_>=out.orders.iter().filter_map(|o|
        state.book.get(o.actor).filter(|d|out.winner_is(o.actor,o.goal,ProposalOwner::Duty(d.id.0)))
        .map(|_|o.actor)).collect();
    out.review_retain_orders(|o|{
        let actor=o.actor;
        if obs.owned_by_hand(actor)||!obs.owns_object(actor){return false;}
        if matches!(o.goal,Goal::AttackMove{..})&&super::siege_work::missile_launcher(rules,obs,actor){return false;}
        if let Goal::Attack{target}=o.goal{
            if super::siege_work::missile_launcher(rules,obs,actor){
                let Some(u)=brain.census.unit(actor)else{return false;};
                if !obs.visible_enemy_contains(target)||!obs.is_hostile(target)
                    ||!obs.can_hurt(rules,actor,target)||obs.engage(rules,actor,target)!=Engage::Ready
                    ||!super::siege_work::safe_here(rules,obs,u,visible){return false;}
            }
            if state.front_veto.get(&(actor,target)).is_some_and(|&(task,until)|
                now<until&&state.book.get(actor).is_some_and(|d|d.id==task)){return false;}
            if state.ineffective.get(&(actor,target)).is_some_and(|until|now<*until)
                &&!obs.can_hurt(rules,target,actor){return false;}
        }
        if let Some(d)=state.book.get(actor){
            let spec=d.spec;let task=d.id;
            let Some(lease)=brain.procurement.stock_lease(actor)else{return false;};
            let work=state.planned.get(&actor).filter(|&&(at,goal,_)|at==now&&goal==o.goal&&verified.contains(&actor)).map(|&(_,_,s)|s)
                .or_else(||delegated(brain,rules,obs,actor,o.goal,d.contract.objective,visible));
            let scoped=(obs.forces_enabled()||obs.production_enabled()&&d.contract.objective==Local::Deploy)
                &&!obs.owned_by_hand(actor)&&obs.owns_object(actor)
                &&brain.director.l1.council().mandates().requirement(now,lease.demand).is_some();
            if let Some(work)=work{
                if let Strategic::Breach(target)=spec.goal{
                    let Some(u)=brain.census.unit(actor)else{return false;};
                    match o.goal{
                        Goal::Attack{target:id} if id!=target||!super::siege_work::ready(rules,obs,u,target,visible)=>return false,
                        Goal::Move{cell} if work.method!=Method::Safety=>{
                            if super::siege_work::post(rules,obs,u,target,visible,state.front_excluded.get(&actor).copied())!=Some(cell){return false;}
                        }
                        Goal::AttackMove{..}=>return false,
                        _=>{}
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
                if let Some(request)=state.book.propose(now,actor,lease,scoped,work){
                    state.pending.insert(actor,(o.goal,request));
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
    out.attachments.retain(|a|!state.owns(a.actor)
        ||matches!(a.kind,crate::sim::control::MicroKind::Kite|crate::sim::control::MicroKind::Retreat));
    use crate::sim::command::Command;
    out.commands.retain(|cmd|match *cmd{
        Command::DeployMcv{entity_id} if state.owns(entity_id)=>false,
        // Native stop/retract are preserved only for safety/physical handoff,
        // not an alternative strategic assignment.
        Command::Stop{entity_id} if state.owns(entity_id)=>
            brain.census.factory_handoffs.contains_key(&entity_id),
        _=>true,
    });
    brain.tasking=state;
}
