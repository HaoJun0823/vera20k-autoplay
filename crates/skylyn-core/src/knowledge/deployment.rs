//! AP071: an individual field leg, independent of formation size or purchases.
//! The host supplies actual distance, safety, route and value observations.
use crate::{Tick,execution::{TravelEvidence,TravelSample}};

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Status { Travel, Hold, Complete, Blocked }
#[derive(Debug,Clone,Copy)]
pub struct Leg {
    started:Tick, progress_at:Tick, best:u32, arrived:Option<Tick>,evidence:TravelEvidence,
}
impl Leg {
    pub fn new(now:Tick,distance:u32)->Self{
        Self{started:now,progress_at:now,best:distance,arrived:None,evidence:TravelEvidence::default()}
    }
    pub fn observe(&mut self,now:Tick,distance:u32,safe:bool)->Status{
        self.observe_native(now,distance,safe,true)
    }
    /// Resume a physically interrupted leg without renewing its lifetime.
    pub fn resume(&mut self,now:Tick,distance:u32){
        self.progress_at=now;self.best=distance;self.arrived=None;self.evidence=TravelEvidence::default();
    }
    pub fn observe_native(&mut self,now:Tick,distance:u32,safe:bool,matching:bool)->Status{
        if !safe{return Status::Blocked;}
        if distance<=1{
            let since=*self.arrived.get_or_insert(now);
            return if now.saturating_sub(since)>=180{Status::Complete}else{Status::Hold};
        }
        if self.arrived.take().is_some(){self.progress_at=now;self.best=distance;self.evidence=TravelEvidence::default();}
        match self.evidence.sample(matching){
            TravelSample::First=>self.best=distance,
            TravelSample::Resumed=>self.best=self.best.min(distance),
            TravelSample::Continuous if distance<self.best=>{self.best=distance;self.progress_at=now;}
            _=>{}
        }
        if now.saturating_sub(self.progress_at)>=240||now.saturating_sub(self.started)>=900{
            Status::Blocked
        }else{Status::Travel}
    }
}

/// Nonmonetary preference only. No movement or purchase authority. Local
/// economic contact outranks a speculative mineral field; duplicate coverage
/// is penalized; a frontier remains a useful independent task.
pub fn value(economic:bool,mineral:u64,frontier:bool,forward:u32,distance:u32,covered:u32)->i64{
    (if economic{900i64}else{0})+(mineral.min(600) as i64)
        +(if frontier{150}else{0})
        +i64::from(forward.min(14))*8-i64::from(distance)*9-i64::from(covered.min(4))*250
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn single_actor_travels_holds_and_completes_on_observed_arrival(){
        let mut p=Leg::new(0,8);
        assert_eq!(p.observe(15,7,true),Status::Travel);
        assert_eq!(p.observe(30,1,true),Status::Hold);
        assert_eq!(p.observe(209,1,true),Status::Hold);
        assert_eq!(p.observe(210,1,true),Status::Complete);
    }
    #[test]fn indefinite_staging_and_unsafety_are_not_completion(){
        let mut p=Leg::new(10,10);
        assert_eq!(p.observe(249,10,true),Status::Travel);
        assert_eq!(p.observe(250,10,true),Status::Blocked);
        let mut p=Leg::new(0,10);
        assert_eq!(p.observe(1,9,false),Status::Blocked);
    }
    #[test]fn valuable_distinct_posts_beat_duplicate_coverage(){
        assert!(value(true,0,false,1,6,0)>value(false,600,true,1,6,0));
        assert!(value(false,200,true,3,6,0)>value(false,200,true,3,6,1));
        assert!(value(false,500,false,2,6,0)>value(false,40,false,2,6,0));
    }
}

#[test]
fn native_field_progress_and_bounded_resumption(){
    let mut p=Leg::new(0,10);
    assert_eq!(p.observe_native(15,9,false,true),Status::Blocked);
    assert_eq!(p.observe_native(15,9,true,false),Status::Travel);
    assert_eq!(p.observe_native(240,5,true,false),Status::Blocked);
    let mut p=Leg::new(0,10);
    for now in [200,400,600,800]{
        p.resume(now,10);
        assert_eq!(p.observe_native(now+15,9,true,true),Status::Travel);
    }
    p.resume(899,9);
    assert_eq!(p.observe_native(900,8,true,true),Status::Blocked);
    assert_eq!(p.observe_native(901,1,true,false),Status::Hold);
}
