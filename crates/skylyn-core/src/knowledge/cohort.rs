//! AP067: continuity of an observed local fighting group. No authority,
//! native path, purchase, repair command or strategic target selection.
use std::{cmp::Reverse,collections::BTreeSet};
use crate::{ActorId,Tick};
use super::formation::{distance,Pod};

/// Re-entry must not contradict the local exchange risk gate. The known
/// regional damage bound remains meaningful even with unmodeled effects.
pub fn reentry_clear(hp:u64,pressure:Option<crate::combat_value::Fire>)->bool{
    hp>0&&pressure.is_some_and(|p|p.damage(90).saturating_mul(1000)/hp<450)
}
pub const WOUNDED:u16=550;
pub const RECOVERED:u16=700;
const STABLE:Tick=60;
const LIMIT:Tick=360;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Cause{Wounded,Exposure}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum RotationStep{Withdraw,Rest,Ready,Review}
#[derive(Debug,Clone,Copy)]
pub struct Rotation{pub cause:Cause,pub started:Tick,safe_since:Option<Tick>}
impl Rotation{
    pub fn new(now:Tick,cause:Cause)->Self{Self{cause,started:now,safe_since:None}}
    /// Readiness is a continuous fresh observation, not a timeout that
    /// heals the actor. Host revalidates the local quote on re-entry.
    pub fn observe(&mut self,now:Tick,health:u16,safe:bool,in_service:bool)->RotationStep{
        if health<WOUNDED{self.cause=Cause::Wounded;}
        if now.saturating_sub(self.started)>=LIMIT{return RotationStep::Review;}
        let enough=health>=if self.cause==Cause::Wounded{RECOVERED}else{WOUNDED};
        if !safe||!enough||in_service{
            self.safe_since=None;
            return if safe{RotationStep::Rest}else{RotationStep::Withdraw};
        }
        let since=*self.safe_since.get_or_insert(now);
        if now.saturating_sub(since)>=STABLE{RotationStep::Ready}else{RotationStep::Rest}
    }
}

#[derive(Debug,Clone)]
pub struct Offer{
    pub pod:Pod,pub viable:bool,pub favorable:bool,pub admitted:usize,
    pub useful:Option<Tick>,pub risk:u64,
}
/// Current facts always beat history. Preserve a moving pod only when its
/// current quote is comparable, not just because it was chosen last time.
pub fn choose(offers:&[Offer],prior:Option<&Pod>)->Option<usize>{
    let rank=|o:&Offer|(o.viable,o.favorable,o.admitted,Reverse(o.useful.unwrap_or(Tick::MAX)),
        Reverse(o.risk),Reverse(o.pod.anchor));
    let (best_i,best)=offers.iter().enumerate().max_by_key(|(_,o)|rank(o))?;
    let Some(prior)=prior else{return Some(best_i);};
    if !best.viable{return Some(best_i);}
    let comparable=|a:u64,b:u64|a<=b.saturating_add(b/4);
    offers.iter().enumerate().filter(|(_,o)|{
        let overlap=o.pod.members.intersection(&prior.members).count();
        o.viable&&o.admitted>=best.admitted&&overlap>=2&&overlap*2>=prior.members.len()
            &&distance(o.pod.anchor,prior.anchor)<=8
            &&(match (o.useful,best.useful){(Some(a),Some(b))=>comparable(a,b),_=>false})
            &&comparable(o.risk,best.risk)
    }).max_by_key(|(_,o)|(o.pod.members.intersection(&prior.members).count(),rank(o)))
        .map(|(i,_)|i).or(Some(best_i))
}

/// A lone released survivor is not a bridge granting release to a chain
/// of distant arrivals. Two actual healthy compatible witnesses suffice.
pub fn supported(actor:ActorId,peers:&BTreeSet<ActorId>,near:impl Fn(ActorId)->bool)->bool{
    peers.iter().filter(|&&p|p!=actor&&near(p)).take(2).count()>=2
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn reentry_rejects_the_same_regional_pressure_that_caused_withdrawal(){
        use crate::combat_value::Fire;
        assert!(!reentry_clear(100_000,Some(Fire{volley:10_000,per90:35_000,unknown:false})));
        assert!(!reentry_clear(100_000,Some(Fire{volley:10_000,per90:40_000,unknown:true})));
        assert!(!reentry_clear(100_000,None));
        assert!(!reentry_clear(0,Some(Fire::default())));
        assert!(reentry_clear(100_000,Some(Fire{volley:5_000,per90:10_000,unknown:false})));
    }
    #[test]fn wounded_needs_real_recovery_and_stable_safety(){
        let mut r=Rotation::new(0,Cause::Wounded);
        assert_eq!(r.observe(15,540,false,false),RotationStep::Withdraw);
        assert_eq!(r.observe(90,690,true,false),RotationStep::Rest);
        assert_eq!(r.observe(120,710,true,false),RotationStep::Rest);
        assert_eq!(r.observe(150,710,false,false),RotationStep::Withdraw);
        assert_eq!(r.observe(165,710,true,false),RotationStep::Rest);
        assert_eq!(r.observe(225,710,true,false),RotationStep::Ready);
    }
    #[test]fn no_repair_is_bounded_and_service_is_not_readiness(){
        let mut r=Rotation::new(0,Cause::Wounded);
        assert_eq!(r.observe(300,1000,true,true),RotationStep::Rest);
        assert_eq!(r.observe(360,530,true,false),RotationStep::Review);
    }
    #[test]fn exposure_can_rejoin_without_inventing_healing(){
        let mut r=Rotation::new(15,Cause::Exposure);
        assert_eq!(r.observe(30,630,true,false),RotationStep::Rest);
        assert_eq!(r.observe(90,630,true,false),RotationStep::Ready);
    }
    fn offer(ids:&[u64],anchor:(u16,u16),useful:u64,viable:bool)->Offer{
        Offer{pod:Pod{anchor,members:ids.iter().copied().collect()},viable,favorable:viable,
            admitted:2,useful:Some(useful),risk:10}
    }
    #[test]fn comparable_live_pod_is_retained_but_unsafe_one_is_not(){
        let prior=offer(&[1,2],(5,5),100,true).pod;
        let mut rows=[offer(&[2,3],(6,6),100,true),offer(&[1,2],(6,5),120,true)];
        assert_eq!(choose(&rows,Some(&prior)),Some(1));
        rows[1].viable=false;
        assert_eq!(choose(&rows,Some(&prior)),Some(0));
    }
    #[test]fn one_witness_is_not_a_group(){
        let peers=BTreeSet::from([1,2,3]);
        assert!(!supported(4,&peers,|p|p==1));
        assert!(supported(4,&peers,|p|p<=2));
    }
}
