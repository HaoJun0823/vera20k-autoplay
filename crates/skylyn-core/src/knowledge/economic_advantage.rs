//! AP066: economic opportunity and exclusive strategic stock comparison.
//! All values are advisory utility proxies, not wallet receipts or leases.
//! No native ids other than caller-supplied opaque actor/candidate keys.
use std::{cmp::Reverse,collections::BTreeSet};
use crate::{ActorId,Tick};
use super::initiative::Value;

#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct Services{
    pub replacement:u64,pub operational:bool,
    pub worker:bool,pub refinery:bool,pub production:bool,
    pub construction:bool,pub power:bool,
    /// Known current rule terms, not a sampled rival income stream.
    /// Startup is deliberately absent: that past receipt cannot be denied.
    pub recurring:Option<(u64,Tick)>,
}
pub fn target_value(s:Services)->Value{
    let base=s.replacement.max(200);
    let service=if !s.operational{0}else{
        // The biggest actual capability matters; do not add the same
        // building's value again for every role that it happens to have.
        [if s.worker{base.saturating_mul(3)/4}else{0},
         if s.refinery{base.saturating_mul(3)/4}else{0},
         if s.production{base/3}else{0},
         if s.construction{base/2}else{0},
         if s.power{base/4}else{0}].into_iter().max().unwrap_or(0)
    };
    let denial=if s.operational{s.recurring.filter(|&(a,p)|a>0&&p>0)
        .map_or(0,|(a,p)|a.saturating_mul(900)/p)}else{0};
    Value{replacement:s.replacement,service,conditional_denial:denial.min(4_000)}
}

/// Conditional useful disruption, on the same score scale as a stock
/// exchange; no assumption that a bite, parasite or shot will complete.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Pressure{
    pub value:Value,pub contested:u64,pub arrival:Tick,pub cost:u64,
    pub actor_value:u64,pub qualified:bool,
}
impl Pressure{
    pub fn utility(self)->u64{
        // A potential oil race is a one-time preference; never two receipts.
        self.value.useful().saturating_add(self.contested.min(4000)/2)
    }
    pub fn score(self)->Option<u64>{
        if !self.qualified{return None;}
        let time=self.arrival.saturating_add(60);
        let friction=time.saturating_add(self.cost/4).saturating_add(self.actor_value/8);
        Some(self.utility().saturating_mul(4096)/friction.max(1))
    }
}

/// Timelier opportunities beat equal conditional returns requiring longer
/// travel. Preserve the caller's economic/service class and method gates.
pub fn capture_density(gain:i64,distance:u32)->i64{
    gain.saturating_mul(96)/(64i64.saturating_add(i64::from(distance).saturating_mul(4)))
}

#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub enum Lane{Intercept,Raid,Front}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Offer{
    pub key:usize,pub lane:Lane,pub target:ActorId,pub actors:BTreeSet<ActorId>,
    pub score:u64,pub committed:bool,pub new_investment:bool,
}
/// Choose at most one per lane, with disjoint exact physical actors, and
/// at most one fresh optional destructive investment per review. Existing
/// commitments are not competing speculative projects. Alternate offers
/// can fill a lane when its highest-scoring actor was already selected.
pub fn select(offers:&[Offer],protected:&BTreeSet<ActorId>)->Vec<usize>{
    let mut candidates:Vec<_>=offers.iter().filter(|o|o.committed||o.score>0
        &&(!o.actors.is_empty()||o.new_investment)).collect();
    candidates.sort_by_key(|o|(!o.committed,Reverse(o.score),o.lane,o.target,o.key));
    let mut used=protected.clone();let mut lanes=BTreeSet::new();let mut targets=BTreeSet::new();
    let mut buying=false;let mut result=Vec::new();
    for o in candidates{
        if lanes.contains(&o.lane)||!o.actors.is_disjoint(&used)||o.new_investment&&buying
            ||!o.committed&&targets.contains(&o.target){continue;}
        lanes.insert(o.lane);targets.insert(o.target);used.extend(o.actors.iter().copied());
        buying|=o.new_investment;result.push(o.key);
    }
    result
}

#[cfg(test)]
mod tests{
    use super::*;
    fn offer(key:usize,lane:Lane,actors:&[u64],score:u64)->Offer{
        Offer{key,lane,target:100+key as u64,actors:actors.iter().copied().collect(),
            score,committed:false,new_investment:false}
    }
    #[test]fn same_actor_not_two_plans_and_alternative_fills_lane(){
        let rows=[offer(0,Lane::Front,&[1,2],100),offer(1,Lane::Raid,&[1],90),
            offer(2,Lane::Raid,&[3],70),offer(3,Lane::Intercept,&[4],80)];
        assert_eq!(select(&rows,&BTreeSet::from([4])),vec![0,2]);
    }
    #[test]fn paid_or_leased_commitment_beats_speculation(){
        let rows=[offer(0,Lane::Front,&[1,2],999),
            Offer{committed:true,..offer(1,Lane::Raid,&[1],0)}];
        assert_eq!(select(&rows,&BTreeSet::new()),vec![1]);
    }
    #[test]fn no_second_fresh_destructive_investment(){
        let rows=[Offer{new_investment:true,..offer(0,Lane::Raid,&[],50)},
            Offer{new_investment:true,..offer(1,Lane::Front,&[2],100)},
            offer(2,Lane::Intercept,&[3],20)];
        assert_eq!(select(&rows,&BTreeSet::new()),vec![1,2]);
    }
    #[test]fn fresh_front_and_raid_do_not_duplicate_same_target(){
        let a=offer(0,Lane::Front,&[1,2],100);
        let b=Offer{target:a.target,..offer(1,Lane::Raid,&[3],90)};
        assert_eq!(select(&[a,b],&BTreeSet::new()),vec![0]);
    }
    #[test]fn no_fictional_stock_or_zero_score(){
        assert!(select(&[offer(0,Lane::Front,&[],99),offer(1,Lane::Raid,&[2],0)],&BTreeSet::new()).is_empty());
    }
    #[test]fn workers_and_recurring_income_are_not_just_replacement_cost(){
        let b=Services{replacement:800,operational:true,..Default::default()};
        assert!(target_value(Services{worker:true,..b}).useful()>target_value(b).useful());
        let oil=Services{replacement:0,recurring:Some((100,90)),..b};
        assert!(target_value(oil).useful()>1);
        assert_eq!(target_value(Services{operational:false,..oil}).conditional_denial,0);
    }
    #[test]fn opportunity_time_and_stock_reuse_matter(){
        let p=Pressure{value:Value{replacement:800,service:800,conditional_denial:0},
            contested:0,arrival:30,cost:0,actor_value:500,qualified:true};
        assert!(p.score()>Pressure{cost:500,arrival:300,..p}.score());
        assert!(Pressure{contested:1000,..p}.score()>p.score());
        assert_eq!(Pressure{qualified:false,..p}.score(),None);
        assert!(capture_density(600,4)>capture_density(800,30));
    }
}


// AP082: an investment must leave enough present cash to operate it.
// Neither a prospective unlock nor measured income is spendable money.
pub fn development_gain(free:u64,step:u64,unit:u64,ordinary:u64,base:u64,unlocked:u64)->Option<u64>{
    if step==0||unit==0||ordinary==0||base==0{return None;}
    let gain=unlocked.checked_sub(base)?;
    if gain<base.div_ceil(2)||free<step.saturating_add(unit).saturating_add(ordinary.saturating_mul(3)){return None;}
    Some(gain)
}

/// AP118 time capital: an unlock must leave present operating cash and
/// have enough useful production time after its entire prerequisite chain.
/// Cycles are conditional opportunities, not delivered stock or forecast cash.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct DevelopmentTime{
    pub first_effect:u64,pub horizon:u64,pub cycles:u64,pub value:u64,pub density:u64,
}
pub fn timed_development(free:u64,step:u64,unit:u64,ordinary:u64,base:u64,unlocked:u64,
    step_ticks:u64,unit_ticks:u64,ordinary_ticks:u64)->Option<DevelopmentTime>{
    if step==0||unit==0||ordinary==0||base==0||step_ticks==0||unit_ticks==0||ordinary_ticks==0{return None;}
    let gain=unlocked.checked_sub(base).filter(|&n|n>0)?;
    let cost=step.checked_add(unit)?;
    if free<cost.saturating_add(ordinary.saturating_mul(3)){return None;}
    let first_effect=step_ticks.checked_add(unit_ticks)?;
    let horizon=ordinary_ticks.saturating_mul(8).clamp(5400,10800);
    // Use the same conservative upper time margin as the host portfolio.
    let latest=first_effect.saturating_mul(3)/2+1;
    let cycle=unit_ticks.saturating_mul(3)/2+1;
    let cycles=1+horizon.checked_sub(latest)?/cycle;
    if cycles<2{return None;}
    let value=gain.saturating_mul(cycles.min(6));
    let density=value.saturating_mul(4096)/latest.saturating_add(cost/4).max(1);
    Some(DevelopmentTime{first_effect,horizon,cycles,value,density})
}

/// AP118 expansion is a complete conditional project, not an MCV alone.
/// Keep three ordinary responses and a finite time-to-first-income window.
pub fn expansion_time_affordable(free:u64,cost:u64,ticks:u64,ordinary:u64)->bool{
    cost>0&&ticks>0&&ordinary>0&&ticks.saturating_mul(3)/2+1<=7200
        &&free>=cost.saturating_add(ordinary.saturating_mul(3))
}
#[cfg(test)]
mod ap118_time_tests{
    use super::*;
    #[test]fn full_chain_time_and_cash_are_independent_resources(){
        let quote=|free,step_ticks,unit_ticks|timed_development(free,2000,1000,500,1000,1200,step_ticks,unit_ticks,200);
        let quick=quote(5000,300,200).unwrap();
        assert!(quick.density>quote(5000,900,200).unwrap().density);
        assert!(quote(4499,300,200).is_none());
        assert!(quote(5000,5000,200).is_none());
        assert!(quote(5000,300,3000).is_none());
        assert!(expansion_time_affordable(8000,5500,2200,700));
        assert!(!expansion_time_affordable(7599,5500,2200,700));
        assert!(!expansion_time_affordable(20000,5500,6000,700));
    }
}

/// The capacity sample identifies an exact legal plant; the host counts
/// existing qualifying buildings independently, including captured stock.
/// AP099 optional capacity only. First producers and reconstruction are
/// deliberately outside this policy. The conservative ceiling is not a rule.
pub fn optional_factory(owned:u32,elapsed:u64,busy:u64,progress:u32,
    income:Option<i32>,burn:i32,extra:i64,free:i32,plant:i32,unit:i32,defense:i32)->bool{
    if owned!=1||elapsed<600||busy.saturating_mul(100)<elapsed.saturating_mul(85)
        ||progress<4||plant<=0||unit<=0||extra<=0{return false;}
    let Some(income)=income.filter(|&n|n>0)else{return false;};
    let running=i64::from(burn.max(0)).saturating_add(extra);
    if i64::from(income)<running{return false;}
    i64::from(free)>=i64::from(plant)+i64::from(unit)*2+i64::from(defense.max(0))
}
#[cfg(test)]
mod ap099_tests{
    use super::*;
    #[test]fn only_fresh_sustained_profitable_capacity(){
        let allowed=|n,elapsed,income,free|optional_factory(n,elapsed,570,8,income,600,300,free,2000,700,500);
        assert!(allowed(1,600,Some(1000),3900));
        assert!(!allowed(2,600,Some(1000),10000));
        assert!(!allowed(1,300,Some(1000),10000));
        assert!(!allowed(1,600,None,10000));
        assert!(!allowed(1,600,Some(899),10000));
        assert!(!allowed(1,600,Some(1000),3899));
    }
    #[test]fn no_idle_or_stalled_capacity(){
        assert!(!optional_factory(1,600,500,8,Some(1000),600,300,5000,2000,700,500));
        assert!(!optional_factory(1,600,600,0,Some(1000),600,300,5000,2000,700,500));
    }
}

pub fn capacity_threshold(have:u32,workload:bool,legal:bool)->Option<u32>{
    (have>0&&workload&&legal).then(||have.saturating_add(1))
}

#[cfg(test)]
mod ap082_tests{
    use super::*;
    #[test] fn tech_must_pay_for_a_meaningful_increment_and_leave_operating_cash(){
        assert_eq!(development_gain(5000,2000,1000,500,1000,1600),Some(600));
        assert_eq!(development_gain(4499,2000,1000,500,1000,1600),None);
        assert_eq!(development_gain(5000,2000,1000,500,1000,1499),None);
        assert_eq!(development_gain(5000,2000,1000,500,0,1600),None);
    }
    #[test] fn production_capacity_is_an_increment_not_a_cash_target(){
        assert_eq!(capacity_threshold(2,true,true),Some(3));
        assert_eq!(capacity_threshold(2,false,true),None);
        assert_eq!(capacity_threshold(2,true,false),None);
        assert_eq!(capacity_threshold(0,true,true),None);
    }
}
