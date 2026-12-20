//! AP039-040: execution feedback and bounded suspension independent from
//! native admission. A pause doesn't report completion or revoke the goal.
use crate::{Tick,contracts::TaskId};
use crate::knowledge::{navigation::Cell,time::TickRange};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Progress{Moving,Waiting,Reached,Stalled}
/// Shared native movement evidence classifier. Reacquisition is a baseline,
/// never attributable progress. Hosts supply only the current native match.
#[derive(Debug,Clone,Copy,Default)]
pub(crate) struct TravelEvidence{seen:bool,continuous:bool}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(crate) enum TravelSample{Absent,First,Resumed,Continuous}
impl TravelEvidence{
    pub(crate) fn sample(&mut self,matching:bool)->TravelSample{
        if !matching{self.continuous=false;return TravelSample::Absent;}
        let sample=if !self.seen{TravelSample::First}
            else if !self.continuous{TravelSample::Resumed}else{TravelSample::Continuous};
        self.seen=true;self.continuous=true;sample
    }
}
#[derive(Debug,Clone,Copy)]
pub struct Motion{
    pub task:TaskId,pub waypoint:Cell,best:u32,last:Tick,grace:Tick,evidence:TravelEvidence,
}
fn distance(a:Cell,b:Cell)->u32{u32::from(a.0.abs_diff(b.0))+u32::from(a.1.abs_diff(b.1))}
impl Motion{
    pub fn new(task:TaskId,now:Tick,from:Cell,waypoint:Cell,estimate:TickRange)->Self{
        Self{task,waypoint,best:distance(from,waypoint),last:now,grace:estimate.latest().saturating_add(30).clamp(60,300),evidence:TravelEvidence::default()}
    }
    /// Caller has verified the same objective and that the actual native
    /// destination still matches. Transfer only physical progress, never
    /// a request, receipt or authority from the previous task.
    pub fn rebind(mut self,task:TaskId)->Self{self.task=task;self}
    /// Progress is a measured position improvement, never a fresh command.
    /// Safety suspension isn't itself progress or a permanent path failure.
    pub fn observe(&mut self,now:Tick,at:Cell,paused:bool)->Progress{
        let d=distance(at,self.waypoint);
        if d==0{return Progress::Reached;}
        if d<self.best{self.best=d;self.last=now;return Progress::Moving;}
        if paused{return Progress::Waiting;}
        if now.saturating_sub(self.last)>=self.grace{Progress::Stalled}else{Progress::Waiting}
    }
    /// A requested waypoint is not a native mission. Only a matching
    /// current destination can attribute incremental movement to this leg.
    /// Arrival is a physical fact even if native navigation has cleared.
    pub fn observe_native(&mut self,now:Tick,at:Cell,matching:bool,paused:bool)->Progress{
        let d=distance(at,self.waypoint);
        if d==0{return Progress::Reached;}
        if paused{self.evidence.sample(false);return Progress::Waiting;}
        match self.evidence.sample(matching){
            TravelSample::First=>{self.best=d;self.last=now;Progress::Waiting}
            TravelSample::Continuous=>self.observe(now,at,false),
            sample=>{
                if sample==TravelSample::Resumed{self.best=self.best.min(d);}
                if now.saturating_sub(self.last)>=self.grace{Progress::Stalled}else{Progress::Waiting}
            }
        }
    }

}
#[derive(Debug,Clone,Copy)]
pub struct Recovery{pub task:TaskId,first:Tick,attempts:u8}
impl Recovery{
    pub fn new(task:TaskId,now:Tick)->Self{Self{task,first:now,attempts:0}}
    pub fn rebind(mut self,task:TaskId)->Self{self.task=task;self}
    pub fn retry(&mut self){self.attempts=self.attempts.saturating_add(1);}
    pub fn exhausted(self,now:Tick)->bool{self.attempts>=3||now.saturating_sub(self.first)>=240}
}
/// Reusable cooldown around an existing bounded recovery episode. Calls
/// from different feedback routes during a window count as one attempt.
#[derive(Debug,Clone,Copy)]
pub struct RetryWindow{recovery:Recovery,until:Tick}
impl RetryWindow{
    pub fn new(task:TaskId,now:Tick)->Self{Self{recovery:Recovery::new(task,now),until:now}}
    pub fn task(self)->TaskId{self.recovery.task}
    pub fn until(self)->Tick{self.until}
    pub fn waiting(self,now:Tick)->bool{now<self.until}
    pub fn pause(&mut self,now:Tick,delay:Tick)->bool{
        if self.recovery.exhausted(now){return false;}
        if !self.waiting(now){
            self.recovery.retry();
            self.until=now.saturating_add(delay);
        }
        !self.recovery.exhausted(now)
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn command_resubmission_is_not_progress(){
        let mut m=Motion::new(TaskId(1),0,(0,0),(3,0),TickRange::exact(30));
        assert_eq!(m.observe(15,(1,0),false),Progress::Moving);
        assert_eq!(m.observe(40,(1,0),false),Progress::Waiting);
        assert_eq!(m.observe(75,(1,0),false),Progress::Stalled);
        assert_eq!(m.observe(76,(1,0),true),Progress::Waiting);
        assert_eq!(m.observe(90,(3,0),false),Progress::Reached);
    }
    #[test]fn bounded_recovery(){
        let mut r=Recovery::new(TaskId(5),100);r.retry();
        assert!(!r.exhausted(120));assert!(r.exhausted(340));
        r.retry();r.retry();assert!(r.exhausted(130));
    }
}

/// AP043: a front's method remains subordinate to the same exact mandate.
/// Positive observations, not clock passage or a submitted Move, renew it.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum FrontEvidence{Viable,Uncertain,Risky,NoEffect,TargetLost}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum FrontMethod{Advance,Stage,Hold,Review}
#[derive(Debug,Clone,Copy)]
pub struct FrontPolicy{
    pub confirmation:Tick,
    pub idle_limit:Tick,
    pub recovery_limit:Tick,
    pub lost_limit:Tick,
}
#[derive(Debug,Clone,Copy)]
pub struct FrontWatch{
    pub target:u64,
    since:Option<Tick>,
    progress:Tick,
    positive:Option<Tick>,
    last:Tick,
    lost_since:Option<Tick>,
    best_hp:Option<u64>,
}
impl FrontWatch{
    pub fn new(target:u64,now:Tick)->Self{
        Self{target,since:None,progress:now,positive:None,last:now,lost_since:None,best_hp:None}
    }
    /// Net improvement against the previous low-water mark, not gross
    /// damage followed by the same amount of recovery.
    pub fn observe_hp(&mut self,hp:u64)->bool{
        let Some(best)=self.best_hp else{self.best_hp=Some(hp);return false;};
        if best.saturating_sub(hp)>=(best/20).max(1000){
            self.best_hp=Some(hp);true
        }else{false}
    }
    pub fn observe(&mut self,now:Tick,evidence:FrontEvidence,stage_available:bool,real_progress:bool,
        policy:FrontPolicy)->FrontMethod{
        if now<self.last{*self=Self::new(self.target,now);}
        self.last=now;
        if evidence==FrontEvidence::Viable{
            if self.since.is_none(){return FrontMethod::Advance;}
            let first=*self.positive.get_or_insert(now);
            if now.saturating_sub(first)>=policy.confirmation{
                self.since=None;self.positive=None;self.lost_since=None;
                self.progress=now;return FrontMethod::Advance;
            }
            // A positive sample awaiting confirmation is evidence, but not a
            // fresh command or a reset of the original blocked deadline.
            return FrontMethod::Hold;
        }
        self.positive=None;
        if self.since.is_none(){self.since=Some(now);self.progress=now;}
        let start=self.since.unwrap_or(now);
        if real_progress&&evidence==FrontEvidence::Uncertain{self.progress=now;}
        if evidence==FrontEvidence::TargetLost{
            let lost=*self.lost_since.get_or_insert(now);
            if now.saturating_sub(lost)>=policy.lost_limit{return FrontMethod::Review;}
        }else{self.lost_since=None;}
        if now.saturating_sub(start)>=policy.recovery_limit||now.saturating_sub(self.progress)>=policy.idle_limit{
            return FrontMethod::Review;
        }
        if evidence==FrontEvidence::Uncertain&&stage_available{FrontMethod::Stage}else{FrontMethod::Hold}
    }
}
#[cfg(test)]
mod front_tests{
    use super::*;
    fn policy()->FrontPolicy{FrontPolicy{confirmation:30,idle_limit:180,recovery_limit:600,lost_limit:120}}
    #[test]
    fn recovered_advantage_needs_separated_samples(){
        let mut w=FrontWatch::new(2,0);let p=policy();
        assert_eq!(w.observe(0,FrontEvidence::Viable,true,false,p),FrontMethod::Advance);
        assert_eq!(w.observe(15,FrontEvidence::Risky,true,false,p),FrontMethod::Hold);
        assert_eq!(w.observe(30,FrontEvidence::Viable,true,false,p),FrontMethod::Hold);
        assert_eq!(w.observe(45,FrontEvidence::Viable,true,false,p),FrontMethod::Hold);
        assert_eq!(w.observe(60,FrontEvidence::Viable,true,false,p),FrontMethod::Advance);
    }
    #[test]
    fn staging_commands_cannot_permanently_defer_review(){
        let mut w=FrontWatch::new(2,0);let p=policy();
        assert_eq!(w.observe(0,FrontEvidence::Uncertain,true,false,p),FrontMethod::Stage);
        assert_eq!(w.observe(170,FrontEvidence::Uncertain,true,false,p),FrontMethod::Stage);
        assert_eq!(w.observe(180,FrontEvidence::Uncertain,true,false,p),FrontMethod::Review);
    }
    #[test]
    fn actual_motion_renews_idle_window_but_not_whole_recovery(){
        let mut w=FrontWatch::new(2,0);let p=policy();
        for t in [0,150,300,450]{assert_eq!(w.observe(t,FrontEvidence::Uncertain,true,true,p),FrontMethod::Stage);}
        assert_eq!(w.observe(600,FrontEvidence::Uncertain,true,true,p),FrontMethod::Review);
    }
    #[test]
    fn recovered_hp_is_not_new_progress(){
        let mut w=FrontWatch::new(2,0);
        assert!(!w.observe_hp(100_000));
        assert!(w.observe_hp(90_000));
        assert!(!w.observe_hp(100_000));
        assert!(!w.observe_hp(90_000));
        assert!(w.observe_hp(80_000));
    }
    #[test]
    fn lost_visibility_is_not_a_kill(){
        let mut w=FrontWatch::new(2,0);let p=policy();
        assert_eq!(w.observe(0,FrontEvidence::TargetLost,false,false,p),FrontMethod::Hold);
        assert_eq!(w.observe(120,FrontEvidence::TargetLost,false,false,p),FrontMethod::Review);
    }
}

/// Watch an admitted native approach by observed closing distance. A moving
/// enemy, fresh queued order or movement sideways does not reset the clock.
#[derive(Debug,Clone,Copy)]
pub struct ApproachWatch{
    pub task:TaskId,
    pub target:u64,
    last:Tick,best:u32,position:Cell,grace:Tick,
}
impl ApproachWatch{
    pub fn new(task:TaskId,target:u64,now:Tick,position:Cell,distance:u32)->Self{
        Self{task,target,last:now,best:distance,position,
            grace:u64::from(distance).saturating_mul(24).saturating_add(30).clamp(90,300)}
    }
    pub fn observe(&mut self,now:Tick,position:Cell,distance:u32,ready:bool,paused:bool)->Progress{
        if ready{return Progress::Reached;}
        let moved=position!=self.position;
        self.position=position;
        if moved&&distance<self.best{self.best=distance;self.last=now;return Progress::Moving;}
        if paused{return Progress::Waiting;}
        if now.saturating_sub(self.last)>=self.grace{Progress::Stalled}else{Progress::Waiting}
    }
}
#[cfg(test)]
mod approach_tests{
    use super::*;
    #[test]
    fn native_attack_click_and_enemy_movement_do_not_prove_closing(){
        let mut a=ApproachWatch::new(TaskId(1),9,0,(1,1),3);
        assert_eq!(a.observe(30,(1,1),2,false,false),Progress::Waiting);
        assert_eq!(a.observe(102,(1,1),2,false,false),Progress::Stalled);
        assert_eq!(a.observe(103,(2,1),1,false,false),Progress::Moving);
        assert_eq!(a.observe(105,(2,1),1,true,false),Progress::Reached);
    }
}

#[cfg(test)]
#[test]
fn ap068_physical_progress_rebind_preserves_failure_clocks(){
    use crate::knowledge::time::TickRange;
    let mut m=Motion::new(TaskId(1),0,(0,0),(3,0),TickRange::exact(30));
    assert_eq!(m.observe(15,(1,0),false),Progress::Moving);
    let mut m=m.rebind(TaskId(2));
    assert_eq!(m.task,TaskId(2));
    assert_eq!(m.observe(75,(1,0),false),Progress::Stalled);
    let mut r=Recovery::new(TaskId(1),0);r.retry();r.retry();
    let mut r=r.rebind(TaskId(2));r.retry();
    assert_eq!(r.task,TaskId(2));assert!(r.exhausted(60));
}

#[test]
fn native_destination_is_required_for_travel_progress(){
    let mut m=Motion::new(TaskId(1),0,(0,0),(10,0),TickRange::exact(30));
    assert_eq!(m.observe_native(15,(2,0),false,false),Progress::Waiting);
    assert_eq!(m.observe_native(60,(4,0),false,false),Progress::Stalled);
    assert_eq!(m.observe_native(61,(4,0),true,false),Progress::Waiting);
    assert_eq!(m.observe_native(76,(5,0),true,false),Progress::Moving);
    assert_eq!(m.observe_native(90,(6,0),false,false),Progress::Waiting);
    assert_eq!(m.observe_native(100,(6,0),true,false),Progress::Waiting);
    assert_eq!(m.observe_native(136,(6,0),true,false),Progress::Stalled);
    assert_eq!(m.observe_native(140,(10,0),false,false),Progress::Reached);
}

#[test]
fn duplicate_retry_feedback_does_not_renew_window(){
    let mut w=RetryWindow::new(TaskId(5),100);
    assert!(w.pause(100,120));
    assert!(w.pause(101,120));
    assert!(w.pause(219,120));
    assert_eq!(w.until(),220);
    assert!(!w.waiting(220));
    assert!(w.pause(220,120));
    assert_eq!(w.until(),340);
    assert!(!w.pause(340,120));
    assert!(!w.pause(341,120));
}

/// A retired attack is a physical observation, not an active assignment.
/// Nothing here authorizes an order or accepts a new strategic goal.
#[derive(Debug,Clone,Copy)]
pub struct AttackHandoff{pub retired:TaskId,pub target:crate::ActorId}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum HandoffStatus{Pending,NativeChanged,Reauthorized,ScopeReleased}
impl AttackHandoff{
    pub fn observe(self,scoped:bool,actual:Option<crate::ActorId>,exact_successor:bool)->HandoffStatus{
        if !scoped{HandoffStatus::ScopeReleased}
        else if actual!=Some(self.target){HandoffStatus::NativeChanged}
        else if exact_successor{HandoffStatus::Reauthorized}
        else{HandoffStatus::Pending}
    }
}

#[test]
fn native_handoff_requires_real_change_or_current_exact_authority(){
    let h=AttackHandoff{retired:TaskId(3),target:20};
    // A new assignment to a different goal, or a Stop receipt, is not
    // evidence that the native pursuit has actually changed.
    assert_eq!(h.observe(true,Some(20),false),HandoffStatus::Pending);
    assert_eq!(h.observe(true,None,false),HandoffStatus::NativeChanged);
    assert_eq!(h.observe(true,Some(21),false),HandoffStatus::NativeChanged);
    assert_eq!(h.observe(true,Some(20),true),HandoffStatus::Reauthorized);
    assert_eq!(h.observe(false,Some(20),true),HandoffStatus::ScopeReleased);
}
