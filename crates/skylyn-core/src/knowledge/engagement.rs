//! AP065: conditional local exchange value, independent of the native engine.
//! HP and fire are milli-HP; rates are per 90 ticks. Model output is not
//! witnessed damage. Missing pressure and missing repair history differ.
use crate::combat_value::Fire;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Method{Engage,Probe,HoldRepair,Withdraw,HoldUnknown}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Opportunity{
    pub actor_hp:u64,pub replacement:u64,pub target_hp:u64,pub target_value:u64,
    pub outgoing:Fire,pub pressure:Option<Fire>,pub recovery:Option<u64>,
    /// Other legal, currently ready nearby weapons; not reserved damage.
    pub peer_rate:u64,
    pub safe_position:bool,pub protective:bool,pub immediate:bool,
    pub assigned:bool,pub current:bool,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Assessment{
    pub method:Method,pub score:u64,pub effect:Option<u64>,pub load:u64,
    pub finish:Option<u64>,pub loss_permille:Option<u64>,
}
impl Assessment{
    pub fn admitted(self)->bool{matches!(self.method,Method::Engage|Method::Probe)}
}

/// Discount sustained rate for interruption, mobility and imperfect uptime.
pub fn sustained(f:Fire)->Option<u64>{
    (!f.unknown&&f.per90>0).then(||f.per90.saturating_mul(650)/1000).filter(|&v|v>0)
}

pub fn assess(o:Opportunity)->Assessment{
    let mut a=Assessment{method:Method::HoldUnknown,score:0,effect:sustained(o.outgoing),
        load:o.target_hp.saturating_add(o.recovery.unwrap_or(0)),finish:None,loss_permille:None};
    if o.actor_hp==0||o.target_hp==0{return a;}
    let pressure=o.pressure.unwrap_or(Fire{unknown:true,..Fire::default()});
    let repair=o.recovery.unwrap_or(0);
    let net=a.effect.unwrap_or(0).saturating_add(o.peer_rate).saturating_sub(repair);
    if net>0{
        a.finish=Some(o.target_hp.saturating_mul(90).div_ceil(net));
    }
    // Incoming regional model remains a risk even when the target is
    // passive. Known risk is retained when the rest of the model is unknown.
    // Do not use hypothetical peer fire to shorten one's exposure.
    let own_net=a.effect.unwrap_or(0).saturating_sub(repair);
    let own_finish=(own_net>0).then(||o.target_hp.saturating_mul(90).div_ceil(own_net));
    let window=own_finish.unwrap_or(90).clamp(30,90);
    let exposure=pressure.damage(window);
    let loss=exposure.saturating_mul(1000)/o.actor_hp;
    a.loss_permille=(!pressure.unknown).then_some(loss);
    if pressure.volley>=o.actor_hp||loss>=650
        ||loss>=450&&!(o.immediate&&own_finish.is_some_and(|n|n<=45)){
        a.method=Method::Withdraw;return a;
    }
    if repair>0&&net==0&&!o.protective&&!o.immediate{
        a.method=Method::HoldRepair;return a;
    }
    let unknown=pressure.unknown||a.effect.is_none();
    if unknown||repair>0&&net==0{
        if !(o.immediate||o.protective&&o.safe_position||o.assigned&&o.safe_position){
            return a;
        }
        a.method=Method::Probe;
        // Known suppression pressure can offset recovery; neither
        // that pressure nor an unknown shot is a damage receipt.
        a.effect=a.effect.filter(|_|!unknown);
        if unknown{a.finish=None;}
        a.score=if o.immediate{120}else if o.protective{80}else{25};
        return a;
    }
    a.method=Method::Engage;
    let utility=o.target_value.max(1).saturating_mul(90)/a.finish.unwrap_or(360).clamp(30,360);
    let at_risk=o.replacement.saturating_mul(loss)/1000;
    a.score=utility.saturating_mul(1000)/at_risk.saturating_add(1000);
    if o.protective{a.score=a.score.saturating_mul(2);}
    if o.immediate{a.score=a.score.saturating_mul(2);}
    if o.assigned{a.score=a.score.saturating_mul(110)/100;}
    if o.current{a.score=a.score.saturating_mul(120)/100;}
    a.score=a.score.max(1);
    a
}

#[cfg(test)]
mod tests{
    use super::*;
    fn fire(rate:u64,volley:u64)->Fire{Fire{per90:rate,volley,unknown:false}}
    fn base()->Opportunity{Opportunity{actor_hp:100_000,replacement:900,target_hp:100_000,
        target_value:1000,outgoing:fire(100_000,20_000),pressure:Some(Fire::default()),
        recovery:None,peer_rate:0,safe_position:true,protective:false,immediate:false,assigned:true,current:false}}
    #[test]fn passive_target_does_not_hide_crossfire(){
        let q=assess(Opportunity{pressure:Some(fire(100_000,70_000)),..base()});
        assert_eq!(q.method,Method::Withdraw);
    }
    #[test]fn repair_requires_net_effect_or_real_protection(){
        let q=Opportunity{recovery:Some(70_000),..base()};
        assert_eq!(assess(q).method,Method::HoldRepair);
        assert_eq!(assess(Opportunity{peer_rate:20_000,..q}).method,Method::Engage);
        assert_eq!(assess(Opportunity{immediate:true,..q}).method,Method::Probe);
    }
    #[test]fn hypothetical_peer_cannot_shorten_exposure(){
        let q=Opportunity{pressure:Some(fire(60_000,10_000)),peer_rate:900_000,..base()};
        assert_eq!(assess(q).method,Method::Withdraw);
    }
    #[test]fn uncertainty_is_not_safe_or_reserved_damage(){
        let q=assess(Opportunity{pressure:None,safe_position:false,..base()});
        assert_eq!(q.method,Method::HoldUnknown);
        let q=assess(Opportunity{pressure:None,..base()});
        assert_eq!(q.method,Method::Probe);assert_eq!(q.effect,None);
        let q=assess(Opportunity{pressure:Some(Fire{unknown:true,..fire(0,100_000)}),..base()});
        assert_eq!(q.method,Method::Withdraw);
    }
    #[test]fn value_time_risk_and_continuity_all_matter(){
        let q=base();
        assert!(assess(Opportunity{current:true,..q}).score>assess(q).score);
        assert!(assess(Opportunity{target_value:2000,..q}).score>assess(q).score);
        assert!(assess(Opportunity{pressure:Some(fire(30_000,10_000)),..q}).score<assess(q).score);
    }
}

/// Check the *selected* local pressure, not the hypothetical potential of
/// the whole candidate list. Every rate is a model, not a damage receipt.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct LocalShot{
    pub shot:super::formation::Shot,
    pub cell:super::formation::Cell,
    pub recovery:u64,
    pub protective:bool,
}
pub fn allocate(rows:&[LocalShot])->Vec<super::formation::Allocation>{
    use std::collections::{BTreeMap,BTreeSet};
    use super::formation::{allocate_fire,distance};
    let rows=&rows[..rows.len().min(288)];
    let index:BTreeMap<_,_>=rows.iter().map(|r|((r.shot.actor,r.shot.target),r)).collect();
    let failing=|chosen:&[super::formation::Allocation]|->BTreeSet<(u64,u64)>{
        chosen.iter().filter_map(|a|{
            let r=index.get(&(a.actor,a.target))?;
            if r.recovery==0||r.protective{return None;}
            let rate=chosen.iter().filter(|b|b.target==a.target&&index.get(&(b.actor,b.target)).is_some_and(|s|distance(r.cell,s.cell)<=10))
                .fold(0u64,|sum,b|sum.saturating_add(b.effect.unwrap_or(0)));
            (rate<=r.recovery).then_some((a.actor,a.target))
        }).collect()
    };
    let first=allocate_fire(&rows.iter().map(|r|r.shot).collect::<Vec<_>>());
    let bad=failing(&first);
    if bad.is_empty(){return first;}
    // One bounded retry can switch ineffective actors to other targets.
    let second=allocate_fire(&rows.iter().filter(|r|!bad.contains(&(r.shot.actor,r.shot.target)))
        .map(|r|r.shot).collect::<Vec<_>>());
    // Removing a failed actor can invalidate nearby contributors too.
    // Monotonic deletion, at most 24 actors; no invented third allocation.
    let mut result=second;
    loop{
        let bad=failing(&result);
        if bad.is_empty(){return result;}
        result.retain(|a|!bad.contains(&(a.actor,a.target)));
    }
}

#[cfg(test)]
mod allocation_tests{
    use super::*;
    use super::super::formation::Shot;
    fn row(actor:u64,target:u64,cell:(u16,u16),recovery:u64,score:u64)->LocalShot{
        LocalShot{shot:Shot{actor,target,effect:Some(60),score,target_hp:1000,current:false},
            cell,recovery,protective:false}
    }
    #[test]fn two_local_guns_can_overcome_recovery(){
        assert_eq!(allocate(&[row(1,3,(5,5),100,100),row(2,3,(6,5),100,100)]).len(),2);
    }
    #[test]fn detached_guns_and_lone_ineffective_gun_are_not_credit(){
        assert!(allocate(&[row(1,3,(5,5),100,100),row(2,3,(25,5),100,100)]).is_empty());
        let out=allocate(&[row(1,3,(5,5),100,100),row(1,4,(5,5),0,20)]);
        assert_eq!(out[0].target,4);
    }
    #[test]fn immediate_protection_can_be_suppression(){
        assert_eq!(allocate(&[LocalShot{protective:true,..row(1,3,(5,5),100,100)}]).len(),1);
    }
}
