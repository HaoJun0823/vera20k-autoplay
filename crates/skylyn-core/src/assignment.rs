//! AP033: the L2->individual L3 obligation. No native command, map, mission,
//! or game clock. A lease is a reservation; a duty is the right to pursue
//! its explicitly delegated local objective. Native acceptance is not success.
use std::collections::{BTreeMap,BTreeSet};
use crate::{ActorId,Tick,contracts::{DemandRef,EndReason,TaskId,TaskIds},
    autonomy::{Choice,Delegation,Fallback,FallbackTrigger,Risk,Step,TaskContract},
    decision::{Capability,Goal},demand::StockLease};

/// Distinguish the strategic objective from an individual step. The host
/// supplies the exact target/route, verifies it, and maps its native action.
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub enum Local {
    Capture(ActorId),Survey,Mining,Rally,Assault(ActorId),Contest(ActorId),
    Raid(ActorId),Defense,Deploy,Standby,Shelter,LocalFire,Disarm,Garrison(ActorId),Screen(ActorId),ProtectIncome(ActorId),SupportFront(ActorId),
}
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub enum Action { Move,Attack,Capture,Harvest,Guard,Deploy,Stop }
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub enum Method { Native,Local,Safety }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Spec {
    pub lease:StockLease,pub goal:Goal,pub deadline:Option<Tick>,pub threshold:u32,
}
impl Spec {
    pub fn objective(self)->Option<Local>{
        Some(match self.goal{
            Goal::Capture(id)|Goal::BridgeRepair(id)=>Local::Capture(id),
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
fn choices<T:Copy+Ord>(values:&[T])->Choice<T>{Choice::OneOf(values.iter().copied().collect())}
fn contract(spec:Spec,id:TaskId,objective:Local)->TaskContract<Action,Method,Local>{
    use Action as A;
    use Local as L;
    let mut actions=vec![A::Move,A::Guard,A::Stop];
    let mut goals=vec![objective,L::Shelter];
    match objective{
        L::Capture(_)|L::Garrison(_)=>actions.push(A::Capture),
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
            (L::Survey,FallbackTrigger::Satisfied|FallbackTrigger::TargetChanged|FallbackTrigger::Unconfirmed)=>L::Survey,
            (L::Mining,FallbackTrigger::Satisfied|FallbackTrigger::TargetChanged|FallbackTrigger::Unconfirmed)=>L::Mining,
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
#[derive(Debug)]
pub struct Duty {
    pub spec:Spec,pub id:TaskId,pub phase:Phase,pub retry_at:Tick,
    pub contract:TaskContract<Action,Method,Local>,
    pending:Option<Request>,refusals:u8,
}
impl Duty {
    pub fn allows(&self,now:Tick,lease:StockLease,scoped:bool,step:Step<Action,Method,Local>)->bool{
        if self.spec.lease!=lease{return false;}
        // Independent checks cannot allow capture-with-Shelter or attack-
        // with-Mining merely because a different dimension was delegated.
        let shape=match step.local_goal{
            Local::Capture(_)|Local::Garrison(_)=>matches!(step.action,Action::Capture|Action::Move),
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
pub enum Change { Assigned{spec:Spec,id:TaskId},Retired{spec:Spec,id:TaskId,reason:EndReason} }
#[derive(Debug,Default)]
pub struct Book {
    rows:BTreeMap<ActorId,Duty>,ids:TaskIds,serial:u64,
}
impl Book {
    pub fn get(&self,actor:ActorId)->Option<&Duty>{self.rows.get(&actor)}
    pub fn iter(&self)->impl Iterator<Item=&Duty>+'_ {self.rows.values()}
    pub fn retire(&mut self,actor:ActorId,reason:EndReason)->Option<Change>{
        let d=self.rows.remove(&actor)?;
        Some(Change::Retired{spec:d.spec,id:d.id,reason})
    }
    /// Live exact leases are the only assignment source. Duplicate actor
    /// evidence is ambiguous and fails closed. Revisions never inherit a task.
    pub fn sync(&mut self,now:Tick,specs:impl IntoIterator<Item=Spec>,scoped:bool)->Vec<Change>{
        let mut desired=BTreeMap::new();let mut ambiguous=BTreeSet::new();
        if scoped{
            for s in specs{
                if s.threshold==0||s.objective().is_none()||s.deadline.is_some_and(|t|now>=t){continue;}
                if desired.insert(s.lease.actor,s).is_some(){ambiguous.insert(s.lease.actor);}
            }
        }
        for id in ambiguous{desired.remove(&id);}
        let mut changes=Vec::new();
        let old:Vec<_>=self.rows.iter().filter_map(|(&id,d)|
            (desired.get(&id)!=Some(&d.spec)).then_some(id)).collect();
        for id in old{
            if let Some(c)=self.retire(id,if scoped{EndReason::Superseded}else{EndReason::ScopeReleased}){changes.push(c);}
        }
        for (actor,spec) in desired{
            if self.rows.contains_key(&actor){continue;}
            let Some(id)=self.ids.allocate()else{break;};
            let Some(objective)=spec.objective()else{continue;};
            self.rows.insert(actor,Duty{spec,id,phase:Phase::Assigned,retry_at:now,
                contract:contract(spec,id,objective),pending:None,refusals:0});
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
        d.pending=Some(request);Some(request)
    }
    pub fn receipt(&mut self,now:Tick,request:Request,receipt:Receipt)->bool{
        let Some(d)=self.rows.get_mut(&request.actor)else{return false;};
        if d.pending!=Some(request)||now<request.tick{return false;}
        d.pending=None;
        match receipt{
            Receipt::Queued|Receipt::Standing=>{
                if matches!(d.phase,Phase::Assigned|Phase::Recovering){d.phase=Phase::Working;}
                d.refusals=0;
            }
            Receipt::Deferred|Receipt::Suppressed=>{},
            Receipt::Refused=>{
                d.refusals=d.refusals.saturating_add(1);
                d.retry_at=now.saturating_add(30);
                if d.refusals>=3{
                    d.phase=if matches!(d.contract.objective,Local::Survey|Local::Mining|Local::Rally|Local::Standby){
                        Phase::Recovering
                    }else{Phase::AwaitReview};
                    d.retry_at=now.saturating_add(180);
                }
            }
        }
        true
    }
    /// A temporary method interruption is not a strategic termination.
    pub fn suspend(&mut self,now:Tick,actor:ActorId,task:TaskId)->bool{
        let Some(d)=self.rows.get_mut(&actor)else{return false;};
        if d.id!=task||d.phase==Phase::AwaitReview{return false;}
        d.phase=Phase::Recovering;d.retry_at=now;d.pending=None;true
    }
    pub fn expire_requests(&mut self,now:Tick){
        for d in self.rows.values_mut(){
            if d.pending.is_some_and(|r|r.tick<now){d.pending=None;}
        }
    }
    /// Observed subtask termination, not an admission receipt. A specialist
    /// blocked repeatedly waits for L2/L1 instead of cycling its command.
    pub fn outcome(&mut self,now:Tick,actor:ActorId,task:TaskId,reason:EndReason)->bool{
        let Some(d)=self.rows.get_mut(&actor)else{return false;};
        if d.id!=task{return false;}
        d.pending=None;
        match reason{
            EndReason::NoProgress|EndReason::RefusalsExhausted|EndReason::SafetyBlocked=>{
                d.phase=if matches!(d.contract.objective,Local::Survey|Local::Mining|Local::Rally|Local::Standby){
                    Phase::Recovering
                }else{Phase::AwaitReview};
                d.retry_at=now.saturating_add(180);
            }
            EndReason::EffectObserved|EndReason::TargetChanged|EndReason::Unconfirmed=>{
                if matches!(d.contract.objective,Local::Survey|Local::Mining){
                    d.phase=Phase::Assigned;d.retry_at=now.saturating_add(15);
                }else{d.phase=Phase::AwaitReview;d.retry_at=now.saturating_add(60);}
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

/// Windowed target health versus actual matched weapon-cycle evidence.
/// Target HP is a collective observation, not attribution to a given actor.
/// A queue, a standing Attack or elapsed time alone never proves pressure.
#[derive(Debug,Clone,Copy)]
pub struct PressureWatch{start:Tick,hp:i32,cycles:u32}
impl PressureWatch{
    pub fn new(now:Tick,hp:i32)->Self{Self{start:now,hp,cycles:0}}
    pub fn observe(&mut self,now:Tick,hp:i32,cycles:u32)->bool{
        if now<self.start||hp<=0{return false;}
        self.cycles=self.cycles.saturating_add(cycles);
        if now.saturating_sub(self.start)<450||self.cycles<3{return false;}
        let ineffective=self.hp.saturating_sub(hp)<=1.max(self.hp/50);
        *self=Self::new(now,hp);
        ineffective
    }
}

#[cfg(test)]
mod tests;
