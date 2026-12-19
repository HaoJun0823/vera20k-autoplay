//! AP047: bounded heterogeneous reinforcement, local cohesion and fire
//! allocation. Inputs are observations or explicitly hypothetical rows.
//! Results are advisory; no lease, authority, native path or weapon command.
use std::{cmp::Reverse,collections::{BTreeMap,BTreeSet}};
use crate::{ActorId,Tick};
use super::region::{self,Actor,Policy,Verdict};

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Reinforcement{
    pub physical:BTreeSet<ActorId>,
    /// Includes a paid pipeline if the caller has separately witnessed it.
    pub future:u32,
    pub useful:Tick,
    pub exposed_value:u64,
    pub distance:u32,
}

/// Find the minimum number of one additional product in a mixed cohort.
/// Existing actors retain their individual direct-fire and survival models;
/// future actors receive private scratch ids never exposed to the caller.
/// Each projected body must independently survive the same regional model.
pub fn reinforce(existing:&[Actor],template:Actor,hp:u64,recovery:Option<u64>,
    policy:Policy,limit:u32)->Option<Reinforcement>{
    if template.outgoing.unknown||template.outgoing.per90==0{return None;}
    let limit=limit.min(16);
    let mut seen=BTreeSet::new();
    let mut actual:Vec<_>=existing.iter().take(24).copied().filter(|a|
        !a.outgoing.unknown&&a.outgoing.per90>0&&a.health>0&&seen.insert(a.id)
        &&a.entry.is_some_and(|e|!e.pressure.unknown)
        &&a.current.is_some_and(|f|!f.unknown)).collect();
    // Rank direct contributors by known rate and travel. With a full weak
    // roster, leave space for a useful replacement rather than rejecting
    // every candidate merely because 16 physical actors were observed.
    actual.sort_by_key(|a|(Reverse(a.outgoing.per90),Reverse(a.ready),
        a.entry.map_or(u32::MAX,|e|e.distance),a.id));
    for future in 1..=limit{
        let mut rows=Vec::new();let mut real=BTreeMap::new();
        for a in actual.iter().take((limit-future) as usize){
            let id=rows.len() as u64+1;
            real.insert(id,a.id);rows.push(Actor{id,..*a});
        }
        let first_future=rows.len() as u64+1;
        for i in 0..future{rows.push(Actor{id:first_future+u64::from(i),..template});}
        let q=region::assess(&rows,hp,recovery,policy);
        if q.verdict!=Verdict::Favorable{continue;}
        if !(0..future).all(|n|q.eligible(first_future+u64::from(n))){continue;}
        let physical:BTreeSet<_>=real.iter().filter_map(|(&id,&actor)|q.eligible(id).then_some(actor)).collect();
        let total=physical.len() as u32+future;
        if total<2||total>limit{continue;}
        return Some(Reinforcement{physical,future,useful:q.useful_ticks?,
            exposed_value:q.value_at_risk,distance:q.distance});
    }
    None
}

pub type Cell=(u16,u16);
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Position{pub actor:ActorId,pub cell:Cell}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Pod{pub anchor:Cell,pub members:BTreeSet<ActorId>}

pub fn distance(a:Cell,b:Cell)->u16{a.0.abs_diff(b.0).max(a.1.abs_diff(b.1))}

/// Bounded local subgroups around real positions and pair midpoints. A chain of scattered
/// actors cannot make a single long-range cohort by transitive connectivity.
/// Radius is maximum member-to-center distance; all members must also be
/// within twice that radius of one another. Dedup exact member sets.
pub fn pods(positions:&[Position],radius:u16)->Vec<Pod>{
    let mut rows=positions.to_vec();
    rows.sort_by_key(|p|(p.actor,p.cell));
    rows.dedup_by_key(|p|p.actor);
    rows.truncate(24);
    let mut centers:BTreeSet<Cell>=rows.iter().map(|p|p.cell).collect();
    for (i,a) in rows.iter().enumerate(){
        for b in rows.iter().skip(i+1){
            if distance(a.cell,b.cell)<=radius.saturating_mul(2){
                let middle=|x:u16,y:u16|((u32::from(x)+u32::from(y))/2) as u16;
                centers.insert((middle(a.cell.0,b.cell.0),middle(a.cell.1,b.cell.1)));
            }
        }
    }
    let mut out:Vec<Pod>=Vec::new();
    let mut seen=BTreeSet::new();
    for center in centers{
        let members:BTreeSet<_>=rows.iter().filter(|q|distance(center,q.cell)<=radius)
            .map(|q|q.actor).collect();
        if members.is_empty()||!seen.insert(members.clone()){continue;}
        let anchor=rows.iter().filter(|q|members.contains(&q.actor))
            .min_by_key(|q|(distance(center,q.cell),q.actor)).map_or(center,|q|q.cell);
        out.push(Pod{anchor,members});
    }
    out.sort_by_key(|p|(Reverse(p.members.len()),p.anchor));
    out.truncate(6);out
}

/// Local fire choice, all rows already filtered by live range and legality.
/// Effect is modeled one-window pressure; it is NOT damage or a kill.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Shot{
    pub actor:ActorId,pub target:ActorId,pub score:u64,
    pub effect:Option<u64>,pub target_hp:u64,pub current:bool,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Allocation{pub actor:ActorId,pub target:ActorId,pub effect:Option<u64>}

/// Assign constrained weapons first; flexible weapons then prefer targets
/// without already sufficient modeled pressure. Unknown special effects
/// never reserve fictional HP. If only one target is legal, even saturated
/// it remains eligible (earlier shots may miss or be interrupted).
pub fn allocate_fire(shots:&[Shot])->Vec<Allocation>{
    let mut by_actor:BTreeMap<ActorId,Vec<Shot>>=BTreeMap::new();
    for &s in shots.iter().take(288){
        if s.score==0||s.target_hp==0{continue;}
        let v=by_actor.entry(s.actor).or_default();
        if !v.iter().any(|q|q.target==s.target){v.push(s);}
    }
    let mut order:Vec<_>=by_actor.keys().copied().collect();
    order.sort_by_key(|a|(by_actor[a].len(),Reverse(by_actor[a].iter().map(|s|s.score).max().unwrap_or(0)),*a));
    let mut promised:BTreeMap<ActorId,u64>=BTreeMap::new();
    let mut out=Vec::new();
    for actor in order{
        let candidates=&by_actor[&actor];
        let best=candidates.iter().max_by_key(|s|{
            let used=promised.get(&s.target).copied().unwrap_or(0);
            // Discount excess but do not claim an observed kill.
            let residual=s.target_hp.saturating_sub(used);
            let adjusted=if residual==0{s.score/8}
                else if let Some(effect)=s.effect.filter(|&n|n>0){
                    (s.score.saturating_mul(residual.min(effect))/effect).saturating_add(s.score/8)
                }else{s.score};
            (adjusted,s.current,Reverse(s.target))
        });
        if let Some(s)=best{
            if let Some(effect)=s.effect{
                let used=promised.entry(s.target).or_default();
                *used=used.saturating_add(effect);
            }
            out.push(Allocation{actor,target:s.target,effect:s.effect});
        }
    }
    out.sort_by_key(|a|a.actor);out
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{combat_value::Fire,knowledge::region::Entry};
    fn actor(id:u64,rate:u64)->Actor{
        Actor{id,health:100_000,replacement:500,ready:false,
            outgoing:Fire{per90:rate,volley:0,unknown:false},
            entry:Some(Entry{pressure:Fire::default(),approach:0,distance:2}),current:Some(Fire::default())}
    }
    fn p()->Policy{Policy{horizon:90,useful_permille:250,loss_permille:450,uptime_permille:1000}}
    #[test]fn mixed_existing_units_reduce_the_exact_future_deficit(){
        let physical=[actor(u64::MAX,60_000),actor(1,30_000)];
        let template=actor(1,40_000);
        let a=reinforce(&physical,template,440_000,None,p(),16).unwrap();
        assert_eq!(a.future,1);assert_eq!(a.physical,BTreeSet::from([1,u64::MAX]));
        let b=reinforce(&[],template,440_000,None,p(),16).unwrap();
        assert_eq!(b.future,3);assert!(b.physical.is_empty());
    }
    #[test]fn incompatible_or_exposed_existing_is_not_credit(){
        let mut unsafe_actor=actor(4,100_000);
        unsafe_actor.entry.as_mut().unwrap().pressure=Fire{volley:100_000,per90:100_000,unknown:false};
        let a=reinforce(&[unsafe_actor,actor(5,0)],actor(1,40_000),440_000,None,p(),16).unwrap();
        assert!(a.physical.is_empty());assert_eq!(a.future,3);
    }
    #[test]fn projected_actor_never_survives_by_borrowing_another_actors_health(){
        let mut template=actor(1,40_000);
        template.entry.as_mut().unwrap().pressure.unknown=true;
        assert!(reinforce(&[actor(5,100_000)],template,440_000,None,p(),16).is_none());
    }
    #[test]fn scattered_chain_is_not_one_cohort(){
        let x=[Position{actor:1,cell:(1,1)},Position{actor:2,cell:(6,1)},
            Position{actor:3,cell:(11,1)},Position{actor:4,cell:(16,1)}];
        let out=pods(&x,5);
        assert!(out.iter().all(|p|p.members.len()<=3));
        assert!(out.iter().any(|p|p.members.len()==3));
    }
    #[test]fn pair_near_each_other_can_form_without_actor_at_midpoint(){
        let out=pods(&[Position{actor:1,cell:(0,0)},Position{actor:2,cell:(9,0)}],5);
        assert!(out.iter().any(|p|p.members==BTreeSet::from([1,2])));
    }
    #[test]fn full_weak_roster_can_make_room_for_a_stronger_product(){
        let stock:Vec<_>=(1..=16).map(|id|actor(id,1000)).collect();
        let a=reinforce(&stock,actor(40,100_000),440_000,None,p(),16).unwrap();
        assert_eq!(a.future,1);assert_eq!(a.physical.len(),15);
    }
    fn s(actor:u64,target:u64,score:u64,effect:Option<u64>)->Shot{
        Shot{actor,target,score,effect,target_hp:100,current:false}
    }
    #[test]fn constrained_anti_armor_shot_precedes_flexible_weapon(){
        let a=allocate_fire(&[s(1,7,100,Some(100)),s(1,8,90,Some(80)),s(2,7,100,Some(100))]);
        assert_eq!(a[0].target,8);assert_eq!(a[1].target,7);
    }
    #[test]fn unknown_effect_does_not_claim_fake_kill_and_only_target_still_legal(){
        let a=allocate_fire(&[s(2,7,100,None),s(1,7,100,Some(100)),s(1,8,60,Some(80))]);
        assert_eq!(a[0].target,7);
        let a=allocate_fire(&[s(2,7,100,Some(100)),s(1,7,100,Some(100))]);
        assert_eq!(a.len(),2);
    }
}
