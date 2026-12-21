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

/// Quiet escort stock must never consume the last two free line bodies.
pub fn quiet_escort_allowed(free_line:usize,consumes_line:bool,remaining:u64)->bool{
    remaining>60&&free_line>=2+usize::from(consumes_line)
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

// AP050: compare independent duties over one physical stock pool. A local
// threat is still relative to its protected actors; a hostile ID has only
// one shared damage budget even if it threatens two adjacent duties.
pub const MAX_DUTIES:usize=8;
pub const MAX_JOINT_GUARDS:usize=12;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Duty {
    pub site:ActorId,
    pub remaining:u64,
    pub seats:usize,
    /// Conditional stake of a positive economic opportunity. Never cash
    /// and never assumed guaranteed damage prevented.
    pub stake:u64,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct LocalThreat {
    pub site:ActorId,
    pub threat:Threat,
    /// Observed opportunity bound (e.g. protected actor under ready fire).
    /// No known current loss deadline means the parent window suffices.
    pub horizon:u64,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Offer { pub site:ActorId,pub candidate:Candidate,pub incumbent:bool }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct JointChoice { pub site:ActorId,pub choice:Choice,pub horizon:u64,pub travel:u64 }
#[derive(Debug,Clone,Default,PartialEq,Eq)]
pub struct JointCoverage {
    pub assigned:Vec<JointChoice>,
    pub residual:BTreeMap<ActorId,u64>,
    pub local_residual:BTreeMap<(ActorId,ActorId),u64>,
}
fn timed_rank(t:Threat,c:Candidate,left:u64,horizon:u64,stake:u64)->Option<(u64,u64)>{
    if t.hp==0||t.exposed==0||left==0||c.rate90==0||c.loss_permille>450||c.travel>=horizon{return None;}
    let p=(c.rate90.saturating_mul(horizon.saturating_sub(c.travel))/90).saturating_mul(3)/4;
    let p=p.min(left);
    if p==0||p<t.hp.div_ceil(12).min(left){return None;}
    // A conditional economic stake magnifies the protected asset value
    // without allowing an arbitrarily cheap actor to invent huge benefit.
    let economic=stake.min(t.exposed.saturating_mul(4));
    let benefit=t.exposed.saturating_add(economic).saturating_mul(p)/t.hp;
    let friction=1000u64.saturating_add(u64::from(c.loss_permille)*2)
        .saturating_add(c.travel.saturating_mul(4)).saturating_add(c.cost/4);
    let score=benefit.saturating_mul(1000)/friction;
    (score>0).then_some((score,p))
}

/// A single deterministic greedy marginal comparison, not a sequence of
/// parent-owned allocators. Shared contacts consume a common residual and
/// all selected/leased primary actors are excluded. An existing guard gets
/// only a small continuity preference; a better real opportunity can win.
pub fn select_joint(duties:&[Duty],threats:&[LocalThreat],offers:&[Offer],
    reserved:&BTreeSet<ActorId>,limit:usize)->JointCoverage{
    let duties:BTreeMap<_,_>=duties.iter().take(MAX_DUTIES)
        .filter(|d|d.remaining>0&&d.seats>0).map(|d|(d.site,*d)).collect();
    let mut local=BTreeMap::new();
    let mut out=JointCoverage::default();
    for t in threats.iter().take(MAX_DUTIES*8){
        let Some(d)=duties.get(&t.site)else{continue;};
        if t.threat.hp==0||t.threat.exposed==0{continue;}
        let horizon=t.horizon.min(d.remaining).min(WINDOW);
        if horizon==0{continue;}
        let key=(t.site,t.threat.target);
        let left=t.threat.hp.saturating_sub(t.threat.responding90.saturating_mul(horizon)/90);
        local.insert(key,(t.threat,horizon,d.stake));
        out.local_residual.insert(key,left);
        // Use the largest observed ready response, not a sum of the same
        // actor's overlapping response quotes. Never award > target HP.
        out.residual.entry(t.threat.target).and_modify(|old|*old=(*old).min(left)).or_insert(left);
    }
    let mut seats=BTreeMap::<ActorId,usize>::new();
    let mut used=reserved.clone();
    for _ in 0..limit.min(MAX_JOINT_GUARDS){
        let best=offers.iter().take(MAX_DUTIES*256).filter(|o|!used.contains(&o.candidate.actor))
            .filter_map(|o|{
                let d=duties.get(&o.site)?;
                if seats.get(&o.site).copied().unwrap_or(0)>=d.seats.min(MAX_GUARDS){return None;}
                let c=o.candidate;
                let &(t,horizon,stake)=local.get(&(o.site,c.target))?;
                let left=out.residual.get(&c.target).copied()?.min(*out.local_residual.get(&(o.site,c.target))?);
                let (score,p)=timed_rank(t,c,left,horizon,stake)?;
                let continuity=if o.incumbent{score/8}else{0};
                let rank=(score.saturating_add(continuity),score,Reverse(c.travel),Reverse(o.site),Reverse(c.actor),Reverse(c.target));
                Some((rank,JointChoice{site:o.site,choice:Choice{actor:c.actor,target:c.target,pressure:p,score},
                    horizon,travel:c.travel}))
            }).max_by_key(|(rank,_)|*rank);
        let Some((_,choice))=best else{break;};
        used.insert(choice.choice.actor);
        *seats.entry(choice.site).or_default()+=1;
        let target=choice.choice.target;let p=choice.choice.pressure;
        if let Some(left)=out.residual.get_mut(&target){*left=left.saturating_sub(p);}
        // Local quotes must not re-credit the same global hostile body.
        for (&(_,id),left) in &mut out.local_residual{
            if id==target{*left=left.saturating_sub(p);}
        }
        out.assigned.push(choice);
    }
    out
}

/// Conditional lifetime under a currently ready known incoming weapon.
/// A volley alone can exhaust the actor; do not promise rescue from a
/// reinforcement that arrives afterwards. Unknown damage is not zero DPS.
pub fn exposure_window(hp:u64,volley:u64,rate90:u64)->Option<u64>{
    if hp==0||rate90==0{return None;}
    let after=hp.saturating_sub(volley);
    Some(after.saturating_mul(90).div_ceil(rate90))
}

#[cfg(test)]
mod joint_tests{
    use super::*;
    fn duty(site:u64,stake:u64,remaining:u64)->Duty{Duty{site,remaining,seats:3,stake}}
    fn threat(site:u64,target:u64,exposed:u64,horizon:u64)->LocalThreat{
        LocalThreat{site,horizon,threat:Threat{target,hp:100_000,exposed,responding90:0}}
    }
    fn offer(site:u64,actor:u64,target:u64,travel:u64)->Offer{
        Offer{site,incumbent:false,candidate:Candidate{actor,target,rate90:90_000,loss_permille:0,travel,cost:100}}
    }
    #[test]fn scarce_guard_compares_parents_not_input_order(){
        let ds=[duty(1,0,180),duty(2,1000,180)];
        let ts=[threat(1,10,200,180),threat(2,20,300,180)];
        let os=[offer(1,5,10,0),offer(2,5,20,0),offer(1,6,10,0)];
        let q=select_joint(&ds,&ts,&os,&BTreeSet::new(),3);
        assert_eq!(q.assigned.iter().map(|c|(c.site,c.choice.actor)).collect::<Vec<_>>(),vec![(2,5),(1,6)]);
        let p=select_joint(&ds,&ts,&os,&BTreeSet::from([5]),3);
        assert_eq!(p.assigned.len(),1);
        assert_eq!(p.assigned[0].choice.actor,6);
    }
    #[test]fn overlapping_contact_gets_one_health_budget(){
        let ds=[duty(1,0,180),duty(2,0,180)];
        let ts=[threat(1,10,200,180),threat(2,10,300,180)];
        let os=[offer(1,5,10,0),offer(2,6,10,0),offer(2,7,10,0)];
        let q=select_joint(&ds,&ts,&os,&BTreeSet::new(),8);
        assert_eq!(q.assigned.len(),1);
        assert_eq!(q.residual[&10],0);
        assert_eq!(q.local_residual[&(1,10)],0);
    }
    #[test]fn timely_weakly_exposed_duty_beats_too_late_reinforcement(){
        let ds=[duty(1,5000,180),duty(2,0,180)];
        let ts=[threat(1,10,5000,35),threat(2,20,100,180)];
        let os=[offer(1,5,10,35),offer(2,5,20,0)];
        let q=select_joint(&ds,&ts,&os,&BTreeSet::new(),3);
        assert_eq!(q.assigned[0].site,2);
        assert!(super::super::time::conditional_leg(256,256,0).is_none());
        assert_eq!(super::super::time::conditional_leg(0,0,0).unwrap().latest(),0);
        assert!(super::super::time::conditional_leg(256,512,15).unwrap().latest()>super::super::time::conditional_leg(256,512,30).unwrap().latest());
        assert_eq!(exposure_window(100_000,100_000,90_000),Some(0));
    }
}

#[cfg(test)]
mod ap080_tests{
    use super::*;
    #[test]
    fn quiet_escort_never_spends_the_defense_floor(){
        assert!(!quiet_escort_allowed(1,false,300));
        assert!(!quiet_escort_allowed(2,true,300));
        assert!(quiet_escort_allowed(3,true,300));
        assert!(quiet_escort_allowed(2,false,300));
        assert!(!quiet_escort_allowed(10,true,60));
    }
}
