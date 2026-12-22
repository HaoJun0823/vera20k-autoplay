//! AP033: the L2->individual L3 obligation. No native command, map, mission,
//! or game clock. A lease is a reservation; a duty is the right to pursue
//! its explicitly delegated local objective. Native acceptance is not success.
use std::collections::{BTreeMap,BTreeSet};
use crate::{ActorId,Tick,contracts::{DemandRef,EndReason,MissionId,TaskId,TaskIds},
    autonomy::{Choice,Delegation,Fallback,FallbackTrigger,Risk,Step,TaskContract},
    decision::{Capability,Goal},demand::StockLease};

/// Distinguish the strategic objective from an individual step. The host
/// supplies the exact target/route, verifies it, and maps its native action.
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub enum Local {
    Capture(ActorId),Survey,Mining,Rally,Assault(ActorId),Contest(ActorId),
    Raid(ActorId),Defense,Deploy,Standby,Shelter,LocalFire,Disarm,Garrison(ActorId),Screen(ActorId),ProtectIncome(ActorId),SupportFront(ActorId),FerryPassenger(ActorId),FerryCarrier(ActorId),
}
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub enum Action { Move,Attack,Capture,Harvest,Guard,Deploy,Stop,Enter,Unload }
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub enum Method { Native,Local,Safety }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Spec {
    pub lease:StockLease,pub goal:Goal,pub deadline:Option<Tick>,pub threshold:u32,
}
impl Spec {
    fn valid_at(self,now:Tick)->bool{
        self.threshold!=0&&self.objective().is_some()&&self.deadline.is_none_or(|until|now<until)
    }
    pub fn objective(self)->Option<Local>{
        Some(match self.goal{
            Goal::Capture(id)|Goal::BridgeRepair(id)=>Local::Capture(id),
            Goal::FerryPassenger(id)=>Local::FerryPassenger(id),
            Goal::FerryCarrier(id)=>Local::FerryCarrier(id),
            Goal::Garrison(id)=>Local::Garrison(id),
            Goal::ScreenBreach(id)=>Local::Screen(id),
            Goal::SupportFront(id)=>Local::SupportFront(id),
            Goal::ProtectIncome(id)=>Local::ProtectIncome(id),
            Goal::Survey|Goal::SurveyAsset(_)=>Local::Survey,
            Goal::Foundation(Capability::Harvester)=>Local::Mining,
            Goal::Foundation(Capability::YardMaker)|Goal::Expansion=>Local::Deploy,
            Goal::Attack(id)|Goal::Breach(id)=>Local::Assault(id),
            Goal::Contest(id)=>Local::Contest(id),
            Goal::Raid(id)|Goal::Intercept(id)=>Local::Raid(id),
            Goal::Defense|Goal::AirDefense=>Local::Defense,
            Goal::Muster|Goal::Rebuild=>Local::Rally,
            Goal::Reserve|Goal::EngineerStandby|Goal::MobileStandby=>Local::Standby,
            _=>return None,
        })
    }
}
/// Open combat stock can keep its enclosing mission over a direct,
/// compatible evidence revision. Exact targets and specialist work are
/// deliberately excluded from this physical continuity policy.
pub fn stock_mission_continues(goal:Goal)->bool{
    matches!(goal,Goal::Muster|Goal::Rebuild|Goal::Defense|Goal::AirDefense|Goal::MobileStandby)
}
/// Recurring duties own a sequence of native steps, not one waypoint.
/// Exact asset surveys are reviewed by the host when the asset changes;
/// the enclosing general survey never expires on arrival.
fn recurring(local:Local)->bool{
    matches!(local,Local::Survey|Local::Mining|Local::Rally|Local::Standby|Local::Defense|Local::ProtectIncome(_))
}
fn choices<T:Copy+Ord>(values:&[T])->Choice<T>{Choice::OneOf(values.iter().copied().collect())}
fn contract(spec:Spec,id:TaskId,objective:Local)->TaskContract<Action,Method,Local>{
    use Action as A;
    use Local as L;
    let mut actions=vec![A::Move,A::Guard,A::Stop];
    let mut goals=vec![objective,L::Shelter];
    match objective{
        L::Capture(_)|L::Garrison(_)=>actions.push(A::Capture),
        L::FerryPassenger(_)=>actions.push(A::Enter),
        L::FerryCarrier(_)=>actions.push(A::Unload),
        L::Survey=>{actions.push(A::Attack);goals.push(L::LocalFire);}
        L::Mining=>actions.push(A::Harvest),
        L::SupportFront(_)=>{actions.push(A::Attack);goals.push(L::LocalFire);}
        L::Deploy=>actions.push(A::Deploy),
        L::Assault(_)|L::Contest(_)|L::Raid(_)|L::Defense|L::Rally|L::Screen(_)|L::ProtectIncome(_)=>{
            actions.push(A::Attack);goals.push(L::LocalFire);
            goals.push(L::Rally);
        }
        L::Standby if spec.goal==Goal::EngineerStandby=>{
            actions.push(A::Attack);goals.push(L::Disarm);
        }
        L::Standby if matches!(spec.goal,Goal::Reserve|Goal::MobileStandby)=>{
            actions.push(A::Attack);goals.push(L::LocalFire);
        }
        _=>{},
    }
    let mut fallback=Vec::new();
    for trigger in [FallbackTrigger::Satisfied,FallbackTrigger::TargetChanged,
        FallbackTrigger::Blocked,FallbackTrigger::Unconfirmed]{
        let local_goal=match (objective,trigger){
            (goal,FallbackTrigger::Satisfied|FallbackTrigger::TargetChanged|FallbackTrigger::Unconfirmed)
                if recurring(goal)=>goal,
            _=>L::Shelter,
        };
        fallback.push(Fallback{trigger,local_goal});
    }
    TaskContract{id,demand:spec.lease.demand,actor:spec.lease.actor,objective,
        expires_at:spec.deadline,
        delegation:Delegation{actions:choices(&actions),methods:choices(&[Method::Native,Method::Local,Method::Safety]),
            local_goals:choices(&goals),resource_limit:0,risk_limit:Risk::Moderate},fallback}
}
/// Observed or proposed phases are deliberately distinct. A short tactical
/// retreat may suspend the assignment but cannot create a new objective.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Phase { Assigned,Working,Recovering,AwaitReview }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Receipt { Queued,Standing,Deferred,Refused,Suppressed }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Request {pub actor:ActorId,pub task:TaskId,pub lease:u64,pub tick:Tick,pub serial:u64}
/// Terminal notices carry the exact old task and stock lease, not an
/// unqualified actor or a queue acceptance. Only L1 may choose a disposition.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ReviewScope { Actor, Objective }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct ReviewNotice {
    pub task:TaskId,pub lease:StockLease,pub goal:Goal,pub observed_at:Tick,
    pub reason:EndReason,pub scope:ReviewScope,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Disposition { ReconsiderObjective, ReleaseActor, Retain }
/// L1's proposed response to a terminal notice, before validating the
/// current demand and physical cohort. No spend or native order authority.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ReviewPlan {
    Objective{pause:Tick,settled:bool},
    Actor{pause:Tick,hold_purchases:bool},
    Retain,
}
pub fn review_plan(n:ReviewNotice,other_live:bool)->ReviewPlan{
    let settled=matches!(n.reason,EndReason::EffectObserved|EndReason::TargetChanged);
    let exact=matches!(n.goal,Goal::Capture(_)|Goal::Contest(_)|Goal::SurveyAsset(_)
        |Goal::Attack(_)|Goal::Breach(_)|Goal::Raid(_)|Goal::Intercept(_)|Goal::BridgeRepair(_)
        |Goal::Garrison(_)|Goal::ProtectIncome(_)|Goal::SupportFront(_));
    let deploy=matches!(n.goal,Goal::Expansion|Goal::Foundation(Capability::YardMaker));
    if settled&&n.scope==ReviewScope::Actor&&(deploy||matches!(n.goal,Goal::Garrison(_))){
        return ReviewPlan::Actor{pause:90,hold_purchases:false};
    }
    let recurring_group=matches!(n.goal,Goal::Muster|Goal::Rebuild|Goal::Defense|Goal::AirDefense);
    // Failure of the chosen engineer/scout is not evidence against every
    // other actor that could service the same site. No replacement purchase
    // is released by this notification.
    let alternate_actor=matches!(n.goal,Goal::Capture(_)|Goal::SurveyAsset(_)|Goal::BridgeRepair(_));
    if !settled&&n.scope==ReviewScope::Actor&&(recurring_group||alternate_actor||other_live&&exact){
        return ReviewPlan::Actor{pause:360,hold_purchases:true};
    }
    if !settled&&deploy{
        // Explicit stock release/retry, not a permanent terminal lock of
        // the only physical yard maker and not a new replacement purchase.
        return ReviewPlan::Actor{pause:150,hold_purchases:true};
    }
    if exact{
        return ReviewPlan::Objective{pause:if settled{60}else{360},settled};
    }
    ReviewPlan::Retain
}
#[derive(Debug)]
pub struct Duty {
    pub spec:Spec,pub id:TaskId,pub mission:MissionId,pub phase:Phase,pub retry_at:Tick,
    pub contract:TaskContract<Action,Method,Local>,
    pending:Option<(Request,Step<Action,Method,Local>)>,refusals:u8,
    review:Option<(ReviewNotice,Option<Disposition>)>,
}
impl Duty {
    fn conclude(&mut self,now:Tick,reason:EndReason,scope:ReviewScope){
        if self.review.is_some(){return;}
        self.pending=None;self.phase=Phase::AwaitReview;self.retry_at=now.saturating_add(60);
        self.review=Some((ReviewNotice{task:self.id,lease:self.spec.lease,goal:self.spec.goal,
            observed_at:now,reason,scope},None));
    }
    pub fn pending_review(&self)->Option<ReviewNotice>{
        self.review.and_then(|(notice,ack)|ack.is_none().then_some(notice))
    }
    pub fn disposition(&self)->Option<Disposition>{
        self.review.and_then(|(_,ack)|ack)
    }
    pub fn allows(&self,now:Tick,lease:StockLease,scoped:bool,step:Step<Action,Method,Local>)->bool{
        if self.spec.lease!=lease{return false;}
        // Independent checks cannot allow capture-with-Shelter or attack-
        // with-Mining merely because a different dimension was delegated.
        let shape=match step.local_goal{
            Local::Capture(_)|Local::Garrison(_)=>matches!(step.action,Action::Capture|Action::Move),
            Local::FerryPassenger(_)=>matches!(step.action,Action::Enter|Action::Move),
            Local::FerryCarrier(_)=>matches!(step.action,Action::Unload|Action::Move),
            Local::Mining=>matches!(step.action,Action::Harvest|Action::Move|Action::Guard|Action::Stop),
            Local::Deploy=>matches!(step.action,Action::Deploy|Action::Move),
            Local::LocalFire=>step.action==Action::Attack,
            Local::Disarm=>step.action==Action::Attack&&step.method==Method::Safety,
            Local::Shelter=>matches!(step.action,Action::Move|Action::Guard|Action::Stop),
            Local::Rally|Local::Standby=>matches!(step.action,Action::Move|Action::Guard|Action::Stop),
            Local::Survey|Local::Assault(_)|Local::Contest(_)|Local::Raid(_)|Local::Defense|Local::Screen(_)|Local::ProtectIncome(_)|Local::SupportFront(_)=>
                matches!(step.action,Action::Move|Action::Attack|Action::Guard|Action::Stop),
        };
        if !shape{return false;}
        if self.phase==Phase::AwaitReview && step.local_goal!=Local::Shelter
            && step.local_goal!=Local::LocalFire{return false;}
        self.contract.check_step(now,self.id,Some(lease.demand),scoped,&step,0).is_ok()
    }
    pub fn continuation(&self,now:Tick,reason:EndReason,scoped:bool,current:Option<DemandRef>)
        ->crate::autonomy::Continuation<'_,Local>{
        self.contract.continuation(now,reason,scoped,current,|_|true)
    }
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Change { Assigned{spec:Spec,id:TaskId},Retired{spec:Spec,id:TaskId,reason:EndReason},
    Rebound{previous:Spec,spec:Spec,id:TaskId} }
#[derive(Debug,Default)]
pub struct Book {
    rows:BTreeMap<ActorId,Duty>,ids:TaskIds,serial:u64,
}
impl Book {
    pub fn get(&self,actor:ActorId)->Option<&Duty>{self.rows.get(&actor)}
    pub fn iter(&self)->impl Iterator<Item=&Duty>+'_ {self.rows.values()}
    pub fn pending_reviews(&self)->impl Iterator<Item=ReviewNotice>+'_ {
        self.rows.values().filter_map(Duty::pending_review)
    }
    /// A failed forwarding attempt must not consume the notice. Only an
    /// exact acknowledgement for the current task and lease can do that.
    pub fn acknowledge_review(&mut self,notice:ReviewNotice,disposition:Disposition)->bool{
        let Some(d)=self.rows.get_mut(&notice.lease.actor)else{return false;};
        if d.pending_review()!=Some(notice){return false;}
        if disposition==Disposition::Retain{
            // L1 retained this exact duty; acknowledge and allow a bounded
            // retry. AwaitReview with an already acknowledged Retain has
            // no future notice to unlock it.
            d.review=None;d.phase=Phase::Recovering;d.refusals=0;
            d.retry_at=d.retry_at.max(notice.observed_at.saturating_add(180));
        }else{d.review=Some((notice,Some(disposition)));}
        true
    }
    pub fn release_authorized(&self,lease:StockLease)->bool{
        self.rows.get(&lease.actor).is_some_and(|d|d.spec.lease==lease
            &&d.disposition()==Some(Disposition::ReleaseActor))
    }
    /// Explicit conclusion of the enclosing objective, not of one
    /// recurring child step (a crate pickup, assembly leg, ferry leg).
    pub fn conclude(&mut self,now:Tick,actor:ActorId,task:TaskId,reason:EndReason,
        scope:ReviewScope)->bool{
        let Some(d)=self.rows.get_mut(&actor).filter(|d|d.id==task)else{return false;};
        d.conclude(now,reason,scope);true
    }
    pub fn retire(&mut self,actor:ActorId,reason:EndReason)->Option<Change>{
        let d=self.rows.remove(&actor)?;
        Some(Change::Retired{spec:d.spec,id:d.id,reason})
    }
    /// Read-only no-change witness for the host's freshly validated, ordered
    /// physical snapshot. Exact identity AND the admission predicates of sync
    /// must match. A duplicate, missing, reordered, expired or changed spec
    /// takes the ordinary sync path. This never asserts native work progress.
    pub fn matches_current_snapshot(&self, now:Tick, specs:&[Spec], scoped:bool)->bool{
        scoped&&self.rows.len()==specs.len()&&self.rows.values().zip(specs).all(|(d,s)|
            d.spec==*s&&s.valid_at(now))
    }

    /// Live exact leases are the only assignment source. Duplicate actor
    /// evidence is ambiguous and fails closed. Revisions never inherit a binding.
    pub fn sync(&mut self,now:Tick,specs:impl IntoIterator<Item=Spec>,scoped:bool)->Vec<Change>{
        self.sync_continuing(now,specs,scoped,&BTreeSet::new())
    }

    /// L2/host supplied candidates must already have a verified direct L1
    /// stock-continuity witness and a newly allocated qualified lease. Narrow
    /// Open combat stock only. Never carry pending requests, refusal counts
    /// or terminal reviews; fresh binding and contract are mandatory.
    pub fn sync_continuing(&mut self,now:Tick,specs:impl IntoIterator<Item=Spec>,scoped:bool,
        continuing:&BTreeSet<ActorId>)->Vec<Change>{
        self.sync_budgeted(now,specs,scoped,continuing,&BTreeSet::new())
    }

    /// A differential resize requires the separate L1 quota witness plus
    /// the existing host stock-continuity qualification. A live request or
    /// terminal review cannot be rebound. Old lease keys still fail closed.
    pub fn sync_budgeted(&mut self,now:Tick,specs:impl IntoIterator<Item=Spec>,scoped:bool,
        continuing:&BTreeSet<ActorId>,resizing:&BTreeSet<ActorId>)->Vec<Change>{
        let mut desired=BTreeMap::new();let mut ambiguous=BTreeSet::new();
        if scoped{
            for s in specs{
                if !s.valid_at(now){continue;}
                if desired.insert(s.lease.actor,s).is_some(){ambiguous.insert(s.lease.actor);}
            }
        }
        for id in ambiguous{desired.remove(&id);}
        let mut inherited=BTreeMap::new();
        let mut changes=Vec::new();
        for &actor in continuing{
            let Some(old)=self.rows.get_mut(&actor)else{continue;};
            let Some(next)=desired.get(&actor)else{continue;};
            let prior=old.spec.lease.demand;
            let successor=next.lease.demand;
            if old.spec.goal==next.goal&&stock_mission_continues(next.goal)
                &&old.phase!=Phase::AwaitReview&&old.spec.deadline==next.deadline
                &&old.spec.deadline.is_none_or(|until|now<until)
                &&old.spec.lease.id!=next.lease.id
                &&prior.slot==successor.slot&&prior.decision.id==successor.decision.id
                &&prior.decision.revision.checked_add(1)==Some(successor.decision.revision){
                if resizing.contains(&actor)&&old.spec.threshold!=next.threshold
                    &&old.pending.is_none()&&old.review.is_none(){
                    let previous=old.spec;
                    let Some(objective)=next.objective()else{continue;};
                    old.spec=*next;
                    old.contract=contract(*next,old.id,objective);
                    // Working means a prior step was admitted, not proof of
                    // completion; native observation still drives progress.
                    changes.push(Change::Rebound{previous,spec:*next,id:old.id});
                    continue;
                }
                // Only a negative timing constraint can survive: it does
                // not assert that a prior command is still working.
                let phase=if old.phase==Phase::Recovering{Phase::Recovering}else{Phase::Assigned};
                inherited.insert(actor,(old.mission,phase,old.retry_at.max(now)));
            }
        }
        let old:Vec<_>=self.rows.iter().filter_map(|(&id,d)|
            (desired.get(&id)!=Some(&d.spec)).then_some(id)).collect();
        for id in old{
            if let Some(c)=self.retire(id,if scoped{EndReason::Superseded}else{EndReason::ScopeReleased}){changes.push(c);}
        }
        for (actor,spec) in desired{
            if self.rows.contains_key(&actor){continue;}
            let Some(id)=self.ids.allocate()else{break;};
            let Some(objective)=spec.objective()else{continue;};
            let (mission,phase,retry_at)=inherited.remove(&actor)
                .unwrap_or((MissionId(id.0),Phase::Assigned,now));
            self.rows.insert(actor,Duty{spec,id,mission,phase,retry_at,
                contract:contract(spec,id,objective),pending:None,refusals:0,review:None});
            changes.push(Change::Assigned{spec,id});
        }
        changes
    }
    pub fn propose(&mut self,now:Tick,actor:ActorId,lease:StockLease,scoped:bool,
        step:Step<Action,Method,Local>)->Option<Request>{
        let d=self.rows.get_mut(&actor)?;
        if d.pending.is_some()||(!matches!(step.method,Method::Safety)&&now<d.retry_at)
            ||!d.allows(now,lease,scoped,step){return None;}
        self.serial=self.serial.checked_add(1)?;
        let request=Request{actor,task:d.id,lease:lease.id,tick:now,serial:self.serial};
        d.pending=Some((request,step));Some(request)
    }
    pub fn receipt(&mut self,now:Tick,request:Request,receipt:Receipt)->bool{
        let Some(d)=self.rows.get_mut(&request.actor)else{return false;};
        let Some((expected,work))=d.pending else{return false;};
        if expected!=request||now<request.tick{return false;}
        d.pending=None;
        // Admission of a subordinate interruption says nothing about
        // whether the enclosing objective's method recovered.
        if work.method==Method::Safety||matches!(work.local_goal,Local::Shelter|Local::LocalFire|Local::Disarm){
            return true;
        }
        match receipt{
            Receipt::Queued|Receipt::Standing=>{
                if matches!(d.phase,Phase::Assigned|Phase::Recovering){d.phase=Phase::Working;}
                d.refusals=0;
            }
            Receipt::Deferred|Receipt::Suppressed=>{},
            Receipt::Refused=>{
                d.refusals=d.refusals.saturating_add(1);
                d.retry_at=now.saturating_add(30);
                if d.refusals>=3&&d.phase!=Phase::AwaitReview{
                    if recurring(d.contract.objective){
                        d.phase=Phase::Recovering;d.retry_at=now.saturating_add(180);
                    }else{
                        d.conclude(now,EndReason::RefusalsExhausted,ReviewScope::Actor);
                    }
                }
            }
        }
        true
    }
    /// A temporary method interruption is not a strategic termination.
    pub fn suspend(&mut self,now:Tick,actor:ActorId,task:TaskId)->bool{
        let Some(d)=self.rows.get_mut(&actor)else{return false;};
        if d.id!=task||d.phase==Phase::AwaitReview{return false;}
        d.phase=Phase::Recovering;d.retry_at=d.retry_at.max(now);d.pending=None;true
    }
    pub fn expire_requests(&mut self,now:Tick){
        for d in self.rows.values_mut(){
            if d.pending.is_some_and(|(r,_)|r.tick<now){d.pending=None;}
        }
    }
    /// Observed subtask termination, not an admission receipt. A specialist
    /// blocked repeatedly waits for L2/L1 instead of cycling its command.
    pub fn outcome(&mut self,now:Tick,actor:ActorId,task:TaskId,reason:EndReason)->bool{
        let Some(d)=self.rows.get_mut(&actor)else{return false;};
        if d.id!=task{return false;}
        if d.phase==Phase::AwaitReview{return true;}
        d.pending=None;
        match reason{
            EndReason::NoProgress|EndReason::RefusalsExhausted|EndReason::SafetyBlocked=>{
                if recurring(d.contract.objective){
                    d.phase=Phase::Recovering;d.retry_at=now.saturating_add(180);
                }else{
                    d.conclude(now,reason,ReviewScope::Actor);
                }
            }
            EndReason::EffectObserved if matches!(d.contract.objective,Local::FerryPassenger(_)|Local::FerryCarrier(_))=>{
                // One native leg can finish without satisfying the delivery.
                d.phase=Phase::Assigned;d.retry_at=now.saturating_add(15);
            }
            EndReason::EffectObserved|EndReason::TargetChanged|EndReason::Unconfirmed=>{
                if recurring(d.contract.objective){
                    d.phase=Phase::Assigned;d.retry_at=now.saturating_add(15);
                }else{d.conclude(now,reason,ReviewScope::Actor);}
            }
            _=>{d.phase=Phase::Recovering;d.retry_at=now.saturating_add(60);}
        }
        true
    }
}

/// A release-ready group is derived only from the actual assembled actors,
/// not factory receipts or issued moves. Reinforcements join as a batch.
#[derive(Debug,Default)]
pub struct Cohort{released:BTreeSet<ActorId>}
impl Cohort{
    pub fn released(&self)->&BTreeSet<ActorId>{&self.released}
    /// Carry only the observed participation of actors whose exact objective
    /// survives a revision. Old task/lease/request identities never carry.
    pub fn inherit(&mut self,old:&Self,members:&BTreeSet<ActorId>,threshold:u32){
        let retained:BTreeSet<_>=old.released.intersection(members).copied().collect();
        if retained.len()>=threshold as usize && threshold>0{self.released=retained;}
    }
    /// AP047: one reinforcement may join only *after* the host witnesses
    /// its physical arrival beside an already released group. This is not
    /// permission to send a lone replacement forward from a factory.
    pub fn join_supported(&mut self,members:&BTreeSet<ActorId>,beside:&BTreeSet<ActorId>)->BTreeSet<ActorId>{
        self.released.retain(|id|members.contains(id));
        if self.released.len()>=2{
            self.released.extend(beside.intersection(members).copied());
        }
        self.released.clone()
    }
    pub fn update(&mut self,threshold:u32,members:&BTreeSet<ActorId>,assembled:&BTreeSet<ActorId>)->BTreeSet<ActorId>{
        self.released.retain(|id|members.contains(id));
        if threshold==0{return self.released.clone();}
        if threshold>1&&self.released.len()==1{self.released.clear();}
        let ready:BTreeSet<_>=assembled.intersection(members).copied().collect();
        let missing:BTreeSet<_>=ready.difference(&self.released).copied().collect();
        if self.released.is_empty(){
            if ready.len()>=threshold as usize{self.released.extend(ready);}
        }else{
            // Never dispatch a single replacement to an established front.
            if missing.len()>=2 && self.released.len()+missing.len()>=threshold as usize{
                self.released.extend(missing);
            }
        }
        self.released.clone()
    }
}

#[cfg(test)]
mod tests;
