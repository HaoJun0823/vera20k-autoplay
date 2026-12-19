//! AP039-040: execution feedback and bounded suspension independent from
//! native admission. A pause doesn't report completion or revoke the goal.
use crate::{Tick,contracts::TaskId};
use crate::knowledge::{navigation::Cell,time::TickRange};
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Progress{Moving,Waiting,Reached,Stalled}
#[derive(Debug,Clone,Copy)]
pub struct Motion{
    pub task:TaskId,pub waypoint:Cell,best:u32,last:Tick,grace:Tick,
}
fn distance(a:Cell,b:Cell)->u32{u32::from(a.0.abs_diff(b.0))+u32::from(a.1.abs_diff(b.1))}
impl Motion{
    pub fn new(task:TaskId,now:Tick,from:Cell,waypoint:Cell,estimate:TickRange)->Self{
        Self{task,waypoint,best:distance(from,waypoint),last:now,grace:estimate.latest().saturating_add(30).clamp(60,300)}
    }
    /// Progress is a measured position improvement, never a fresh command.
    /// Safety suspension isn't itself progress or a permanent path failure.
    pub fn observe(&mut self,now:Tick,at:Cell,paused:bool)->Progress{
        let d=distance(at,self.waypoint);
        if d==0{return Progress::Reached;}
        if d<self.best{self.best=d;self.last=now;return Progress::Moving;}
        if paused{return Progress::Waiting;}
        if now.saturating_sub(self.last)>=self.grace{Progress::Stalled}else{Progress::Waiting}
    }
}
#[derive(Debug,Clone,Copy)]
pub struct Recovery{pub task:TaskId,first:Tick,attempts:u8}
impl Recovery{
    pub fn new(task:TaskId,now:Tick)->Self{Self{task,first:now,attempts:0}}
    pub fn retry(&mut self){self.attempts=self.attempts.saturating_add(1);}
    pub fn exhausted(self,now:Tick)->bool{self.attempts>=3||now.saturating_sub(self.first)>=240}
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
