//! AP048: marginal local support, distinct from primary damage and stock.
//! All rates/health are milli-HP. No actor reservation, engine or authority.
use std::{cmp::Reverse,collections::{BTreeMap,BTreeSet}};
use crate::ActorId;

pub const MAX_GUARDS:usize=3;
pub const WINDOW:u64=180;
pub const FOLLOW_RADIUS:u16=6;
pub const MAX_LEG:u16=12;
/// Intermediate legs can close distance to the observed ally. A near guard
/// cannot wander outside the local tether, and no step is an unlimited chase.
pub fn tether_step(from:super::formation::Cell,post:super::formation::Cell,anchor:super::formation::Cell)->bool{
    let d=super::formation::distance;
    let before=d(from,anchor);let after=d(post,anchor);
    post!=from&&d(from,post)<=MAX_LEG&&(after<=FOLLOW_RADIUS||before>FOLLOW_RADIUS&&after<before)
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Threat{
    pub target:ActorId,pub hp:u64,
    /// Exposure-weighted protected capital proxy, not expected monetary loss.
    pub exposed:u64,
    /// Known ready response from primary actors already firing at this threat.
    pub responding90:u64,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Candidate{
    pub actor:ActorId,pub target:ActorId,pub rate90:u64,
    /// Independently modeled current/entry loss, not mitigation by peers.
    pub loss_permille:u16,pub travel:u64,pub cost:u64,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Choice{
    pub actor:ActorId,pub target:ActorId,pub pressure:u64,pub score:u64,
}
#[derive(Debug,Clone,Default,PartialEq,Eq)]
pub struct Coverage{
    pub assigned:Vec<Choice>,pub residual:BTreeMap<ActorId,u64>,
}
fn initial(t:Threat)->u64{
    t.hp.saturating_sub(t.responding90.saturating_mul(WINDOW)/90)
}
fn pressure(c:Candidate)->u64{
    // No theoretical full-window pressure from a distant or unsafe guard.
    (c.rate90.saturating_mul(WINDOW.saturating_sub(c.travel))/90).saturating_mul(3)/4
}
fn rank(t:Threat,c:Candidate,left:u64)->Option<(u64,u64)>{
    if t.hp==0||t.exposed==0||left==0||c.rate90==0||c.loss_permille>450||c.travel>=WINDOW{return None;}
    let p=pressure(c).min(left);
    // Independent positive effect, not a token incompatible guard.
    if p==0||p<t.hp.div_ceil(12).min(left){return None;}
    let benefit=t.exposed.saturating_mul(p)/t.hp;
    let friction=1000u64.saturating_add(u64::from(c.loss_permille)*2)
        .saturating_add(c.travel.saturating_mul(4)).saturating_add(c.cost/4);
    let score=benefit.saturating_mul(1000)/friction;
    (score>0).then_some((score,p))
}
/// Greedy marginal coverage over distinct physical actors and distinct threats.
/// No primary actor may be allocated again and no pressure is credited twice.
pub fn select(threats:&[Threat],candidates:&[Candidate],primary:&BTreeSet<ActorId>,limit:usize)->Coverage{
    let threats:BTreeMap<_,_>=threats.iter().take(8).filter(|t|t.hp>0&&t.exposed>0)
        .map(|&t|(t.target,t)).collect();
    let mut out=Coverage{assigned:Vec::new(),residual:threats.iter().map(|(&id,&t)|(id,initial(t))).collect()};
    let mut used=primary.clone();
    for _ in 0..limit.min(MAX_GUARDS){
        let best=candidates.iter().take(256).filter(|c|!used.contains(&c.actor))
            .filter_map(|&c|rank(*threats.get(&c.target)?,c,*out.residual.get(&c.target)?)
                .map(|(score,p)|(score,Reverse(c.travel),Reverse(c.actor),Reverse(c.target),c,p)))
            .max_by_key(|(score,travel,actor,target,_,_)|(*score,*travel,*actor,*target));
        let Some((score,_,_,_,c,p))=best else{break;};
        used.insert(c.actor);out.assigned.push(Choice{actor:c.actor,target:c.target,pressure:p,score});
        if let Some(left)=out.residual.get_mut(&c.target){*left=left.saturating_sub(p);}
    }
    out
}
/// An additional product is a separate conditional quote, never a physical
/// guard. Require an uncovered threat, arrival within the parent window and
/// cost below the independently exposed capital plus meaningful effect.
pub fn purchase(threat:Threat,left:u64,rate90:u64,loss_permille:u16,cost:u64,arrival:u64,remaining:u64)->Option<u64>{
    if cost==0||cost>threat.exposed||arrival.saturating_add(WINDOW)>remaining{return None;}
    // The acquisition must still address a substantial residual rather
    // than adding an unlimited stream of replacements to a satisfied screen.
    if left<threat.hp.div_ceil(3){return None;}
    let c=Candidate{actor:0,target:threat.target,rate90,loss_permille,travel:0,cost};
    let (score,p)=rank(threat,c,left)?;
    if p<threat.hp.div_ceil(3).min(left){return None;}
    let benefit=threat.exposed.saturating_mul(p)/threat.hp;
    if benefit<cost{return None;}
    Some(score.saturating_mul(1024)/(1024u64.saturating_add(arrival)))
}

#[cfg(test)]
mod tests{
    use super::*;
    fn t(target:u64,exposed:u64)->Threat{Threat{target,hp:100_000,exposed,responding90:0}}
    fn c(actor:u64,target:u64,rate90:u64)->Candidate{Candidate{actor,target,rate90,loss_permille:0,travel:0,cost:100}}
    #[test]fn unique_specialists_protect_different_targets(){
        let result=select(&[t(10,900),t(11,800)],&[c(1,10,80_000),c(2,11,80_000),c(1,11,100_000),c(9,10,200_000)],&BTreeSet::from([9]),3);
        assert_eq!(result.assigned.len(),2);
        assert_eq!(result.assigned.iter().map(|a|a.actor).collect::<BTreeSet<_>>(),BTreeSet::from([1,2]));
        assert_eq!(result.assigned.iter().map(|a|a.target).collect::<BTreeSet<_>>(),BTreeSet::from([10,11]));
    }
    #[test]fn saturated_or_already_answered_threat_gets_no_guard(){
        let mut answered=t(10,900);answered.responding90=60_000;
        let result=select(&[answered,t(11,800)],&[c(1,10,100_000),c(2,11,100_000),c(3,11,100_000)],&BTreeSet::new(),3);
        assert_eq!(result.assigned.len(),1);assert_eq!(result.assigned[0].actor,2);
    }
    #[test]fn unsafe_distant_and_incompatible_candidates_fail_closed(){
        let rows=[Candidate{loss_permille:451,..c(1,10,100_000)},Candidate{travel:180,..c(2,10,100_000)},c(3,10,0),c(4,99,100_000)];
        assert!(select(&[t(10,900)],&rows,&BTreeSet::new(),3).assigned.is_empty());
    }
    #[test]fn tether_bounds_following_and_prevents_chasing(){
        let a=(20,20);
        assert!(tether_step((0,20),(10,20),a));
        assert!(!tether_step((0,20),a,a));
        assert!(tether_step((16,20),(22,20),a));
        assert!(!tether_step((16,20),(28,20),a));
        assert!(!tether_step((0,20),(0,25),a));
    }
    #[test]fn purchase_needs_current_residual_time_and_value(){
        let target=t(10,1000);
        assert!(purchase(target,100_000,90_000,100,500,240,900).is_some());
        assert!(purchase(target,20_000,90_000,100,500,240,900).is_none());
        assert!(purchase(target,100_000,90_000,100,500,800,900).is_none());
        assert!(purchase(target,100_000,30_000,100,900,240,900).is_none());
    }
}
