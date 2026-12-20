//! Stock-only cross-region delivery. Native movement and boarding are
//! observations, never receipt-derived success. No world or engine types.
use crate::{ActorId,Tick};
pub type Cell=(u16,u16);
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Plan {
    pub target:ActorId,pub passenger:ActorId,pub carrier:ActorId,
    pub pickup:Cell,pub landing:Cell,pub started:Tick,pub until:Tick,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Stage { Gather,Board,Transit,Unload,Landed,Abort }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Evidence {
    pub live:bool,pub safe:bool,pub leases:bool,
    pub passenger:Option<Cell>,pub carrier:Option<Cell>,
    pub aboard:bool,pub exact_manifest:bool,pub empty:bool,
    pub landed_route:bool,
}
#[derive(Debug,Clone,Copy)]
pub struct Journey {
    pub plan:Plan,pub stage:Stage,
    boarded:bool,last_progress:Tick,furthest:u8,best_distance:u32,
}
fn distance(a:Cell,b:Cell)->u32{u32::from(a.0.abs_diff(b.0))+u32::from(a.1.abs_diff(b.1))}
impl Journey {
    pub fn new(plan:Plan)->Self{Self{plan,stage:Stage::Gather,boarded:false,last_progress:plan.started,furthest:0,best_distance:u32::MAX}}
    pub fn observe(&mut self,now:Tick,e:Evidence)->Stage{
        if matches!(self.stage,Stage::Landed|Stage::Abort){return self.stage;}
        let p=self.plan;
        let next=if !e.live||!e.safe||now<p.started||now>=p.until||e.carrier.is_none()
            ||p.passenger==p.carrier||p.target==p.passenger||p.target==p.carrier||p.pickup==p.landing{Stage::Abort}
        else if !e.leases {
            if e.aboard||self.boarded{Stage::Abort}else{Stage::Gather}
        }else if e.aboard {
            if !e.exact_manifest{Stage::Abort}else{
                self.boarded=true;
                if e.carrier==Some(p.landing){Stage::Unload}else{Stage::Transit}
            }
        }else if self.boarded{
            if e.empty&&e.landed_route&&e.passenger.is_some_and(|at|distance(at,p.landing)<=4){Stage::Landed}
            else{Stage::Abort}
        }else if !e.empty||e.passenger.is_none(){Stage::Abort}
        else if e.carrier==Some(p.pickup)&&e.passenger.is_some(){Stage::Board}
        else{Stage::Gather};
        // Mere oscillation or repeated order acceptance is not progress.
        let metric=match next{
            Stage::Gather=>e.carrier.map_or(u32::MAX,|at|distance(at,p.pickup)),
            Stage::Board=>e.passenger.map_or(u32::MAX,|at|distance(at,p.pickup)),
            Stage::Transit=>e.carrier.map_or(u32::MAX,|at|distance(at,p.landing)),
            _=>0,
        };
        let rank=match next{Stage::Gather=>0,Stage::Board=>1,Stage::Transit=>2,Stage::Unload=>3,Stage::Landed=>4,Stage::Abort=>0};
        if rank>self.furthest||rank==self.furthest&&metric<self.best_distance{
            self.furthest=rank;self.best_distance=metric;self.last_progress=now;
        }
        // A lost lease must also be bounded, including unfilled stock.
        if next==Stage::Landed{self.stage=next;}
        else if now.saturating_sub(self.last_progress)>=300
            ||(!e.leases&&now.saturating_sub(p.started)>=120){self.stage=Stage::Abort;}
        else{self.stage=next;}
        self.stage
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    fn plan()->Plan{Plan{target:1,passenger:2,carrier:3,pickup:(2,2),landing:(20,20),started:0,until:1500}}
    fn evidence()->Evidence{Evidence{live:true,safe:true,leases:true,passenger:Some((2,2)),carrier:Some((2,2)),aboard:false,exact_manifest:false,empty:true,landed_route:false}}
    #[test]fn boarding_and_landing_are_observed(){
        let mut j=Journey::new(plan());let mut e=evidence();
        assert_eq!(j.observe(0,e),Stage::Board);
        assert_eq!(j.observe(30,e),Stage::Board);
        e.aboard=true;e.exact_manifest=true;e.empty=false;e.passenger=None;
        assert_eq!(j.observe(45,e),Stage::Transit);
        e.carrier=Some((20,20));assert_eq!(j.observe(90,e),Stage::Unload);
        e.aboard=false;e.empty=true;e.passenger=Some((21,20));e.landed_route=true;
        assert_eq!(j.observe(105,e),Stage::Landed);
    }
    #[test]fn stalled_boarding_and_unexpected_cargo_abort(){
        let mut j=Journey::new(plan());let e=evidence();j.observe(0,e);
        assert_eq!(j.observe(300,e),Stage::Abort);
        let mut j=Journey::new(plan());let mut e=evidence();e.empty=false;
        assert_eq!(j.observe(0,e),Stage::Abort);
    }
    #[test]fn no_lease_or_oscillation_cannot_keep_the_operation_alive(){
        let mut j=Journey::new(plan());let mut e=evidence();e.leases=false;
        assert_eq!(j.observe(0,e),Stage::Gather);
        assert_eq!(j.observe(120,e),Stage::Abort);
        let mut j=Journey::new(plan());let mut e=evidence();
        assert_eq!(j.observe(0,e),Stage::Board);
        e.carrier=Some((3,2));assert_eq!(j.observe(90,e),Stage::Gather);
        e.carrier=Some((2,2));assert_eq!(j.observe(180,e),Stage::Board);
        assert_eq!(j.observe(300,e),Stage::Abort);
    }
    #[test]fn wrong_bank_or_revoked_authority_cannot_succeed(){
        let mut j=Journey::new(plan());let mut e=evidence();e.aboard=true;e.exact_manifest=true;e.empty=false;
        j.observe(0,e);e.aboard=false;e.empty=true;e.passenger=Some((3,3));e.landed_route=true;
        assert_eq!(j.observe(15,e),Stage::Abort);
        let mut j=Journey::new(plan());let mut e=evidence();e.live=false;
        assert_eq!(j.observe(0,e),Stage::Abort);
    }
}
