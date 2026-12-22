//! AP046: exchange timing and investment evidence. No actor handles, native
//! queues, purchases, authority, wall clock, or map names belong here.
use crate::Tick;
use super::time::TickRange;

/// An observed replacement-cost proxy and conditional economic importance.
/// A useful exchange is not the certainty of a kill or the rival's cash loss.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Value {
    pub replacement:u64,
    pub service:u64,
    pub conditional_denial:u64,
}
impl Value {
    /// AP043's exchange horizon prices partial effect (roughly 25% HP).
    /// Never credit an entire destroyed building or predicted cash.
    pub fn useful(self)->u64{
        (self.replacement/4).saturating_add(self.service/2)
            .saturating_add(self.conditional_denial.min(4_000)/4).max(1)
    }
}
/// Current free cash after the host's actual native commitments. A witnessed
/// income stream may inform future planning, never authorize a present debit.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub struct Funding {
    pub free:u64,
    /// A currently witnessed and measured stream, credits per 900 ticks.
    pub income_per_900:Option<u64>,
}
impl Funding {
    pub fn forecast(self,span:Tick)->u64{
        self.income_per_900.unwrap_or(0).saturating_mul(span.min(5400))/1800
    }
    pub fn saving_time(self,cost:u64)->Option<Tick>{
        let deficit=cost.saturating_sub(self.free);
        if deficit==0{return Some(0);}
        let income=self.income_per_900.filter(|&n|n>0)?;
        u64::try_from((u128::from(deficit)*1800).div_ceil(u128::from(income))).ok()
    }
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Stock {
    pub count:u32,pub in_range:u32,pub travel:Tick,pub useful:Tick,
    pub exposure_value:u64,
}
pub fn stock_score(value:Value,s:Stock)->Option<u64>{
    // An isolated distant combatant is not a coordinated expedition.
    // A safe in-range actor can still make useful local fire.
    if s.count==0||s.count==1&&s.in_range==0{return None;}
    let friction=s.travel.saturating_add(s.useful.max(15))
        .saturating_add(s.exposure_value/3).saturating_add(u64::from(s.count)*15);
    Some(value.useful().saturating_mul(4096)/friction.max(1))
}

/// One known homogeneous acquisition scenario, measured against one
/// conditional local exchange. Physical units and exact in-flight products
/// are separate inputs. No hypothetical body counts as physical stock.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Preparation{
    pub required:u32,
    pub physical:u32,
    pub paid:u32,
    pub unit_cost:u64,
    pub unit_ticks:Tick,
    pub line_wait:Tick,
    pub travel:Tick,
    pub useful:Tick,
    pub horizon:Tick,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Quote{
    pub missing:u32,
    pub new_cost:u64,
    pub time:TickRange,
    pub saving:Tick,
    pub score:u64,
    /// Advisory tail hold while an exact first step is in flight. Future
    /// income is discounted; no extra wallet or independent reserve.
    pub tail_hold:u64,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Reject{Invalid,NoGap,NoFunding,TooLate}
pub fn preparation(value:Value,p:Preparation,f:Funding)->Result<Quote,Reject>{
    if p.required==0||p.unit_ticks==0||p.horizon==0{return Err(Reject::Invalid);}
    let missing=p.required.saturating_sub(p.physical).saturating_sub(p.paid);
    if missing==0{return Err(Reject::NoGap);}
    let cost=p.unit_cost.saturating_mul(u64::from(missing));
    let saving=f.saving_time(cost).ok_or(Reject::NoFunding)?;
    let serial=p.unit_ticks.saturating_mul(u64::from(missing));
    let effect=p.travel.saturating_add(p.useful.max(15)).saturating_add(60);
    // Native base build times and geometric routes are estimates. Saving
    // and producing can overlap, but their serial sum is a cautious bound.
    let low=p.line_wait.saturating_add(serial).saturating_add(effect).max(saving);
    let high=p.line_wait.saturating_add(serial.saturating_mul(3)/2).saturating_add(effect)
        .saturating_add(saving).max(low);
    if high>p.horizon{return Err(Reject::TooLate);}
    let time=TickRange::new(low,high).ok_or(Reject::Invalid)?;
    let score=value.useful().saturating_mul(4096)/
        high.saturating_add(cost/4).max(1);
    let remaining=cost.saturating_sub(p.unit_cost);
    // Discounted income over the eventual serial acquisition interval is
    // applied once; the actual L2 queue debt is already excluded from free.
    let tail_hold=remaining.saturating_sub(f.forecast(serial.saturating_sub(p.unit_ticks)));
    Ok(Quote{missing,new_cost:cost,time,saving,score,tail_hold})
}

/// An absolute preparation window, fixed when the exact target/product
/// plan is chosen. Polling, refusals and merely re-quoting do not renew it.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Window{pub started:Tick,pub until:Tick}
impl Window{
    pub fn new(now:Tick,duration:Tick)->Self{
        Self{started:now,until:now.saturating_add(duration)}
    }
    pub fn remaining(self,now:Tick)->Tick{self.until.saturating_sub(now)}
    pub fn live(self,now:Tick)->bool{now>=self.started&&now<self.until}
}

/// A live preparation can wait briefly for a new quote or for an exact paid
/// product. Repeated absence of a quote is not progress and must free the
/// strategic slot for other L1 options. The original deadline always wins.
pub fn unquoted_wait(window:Window,since:Option<Tick>,now:Tick,in_flight:bool)->Option<Tick>{
    if !window.live(now){return None;}
    // Real paid work may take longer than the normal quote retry interval.
    // Start a fresh absence interval once that actual flight ends.
    let since=if in_flight{now}else{since.filter(|&at|at>=window.started&&at<=now).unwrap_or(now)};
    (in_flight||now.saturating_sub(since)<360).then_some(since)
}

/// L3 measures physical assembly, not repeated accepted orders or
/// hypothetical deliveries. The absolute L1 window cannot be renewed.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct AssemblyWatch{
    pub until:Tick,
    last_progress:Tick,
    members:u32,
    assembled:u32,
    anchor:(u16,u16),
    distance:u64,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Assembly{Waiting,Ready,Review}
impl AssemblyWatch{
    pub fn new(now:Tick,until:Tick,anchor:(u16,u16))->Self{
        Self{until,last_progress:now,members:0,assembled:0,anchor,distance:u64::MAX}
    }
    pub fn observe(&mut self,now:Tick,members:u32,assembled:u32,required:u32,
        preparing:bool,anchor:(u16,u16),distance:u64)->Assembly{
        if now>=self.until{return Assembly::Review;}
        if assembled>=required.max(1){return Assembly::Ready;}
        // Anchor changes alone are not progress. Compare distances only
        // with the same roster size and same gathering point.
        if members>self.members||assembled>self.assembled||
            members==self.members&&anchor==self.anchor&&distance.saturating_add(2)<self.distance{
            self.last_progress=now;
        }
        if anchor!=self.anchor||members!=self.members{self.distance=distance;}else{self.distance=self.distance.min(distance);}
        self.members=members;self.assembled=assembled;
        self.anchor=anchor;
        if preparing&&members<required{return Assembly::Waiting;}
        if now.saturating_sub(self.last_progress)>=450{Assembly::Review}else{Assembly::Waiting}
    }
}

/// AP104: one explicit first action is evaluated against actual free cash.
/// A witnessed, positively measured stream already supports the portable
/// readiness quota and the portfolio protects real recovery/commitments.
/// Without that evidence retain the old two-product liquidity floor.
/// This is a candidate filter, never purchase authorization.
pub fn single_response_affordable(free:u64,price:u64,working_income:bool,measured_income:bool)->bool{
    price<=free&&(working_income&&measured_income||price.saturating_mul(2)<=free)
}

/// AP105: retain the original value-ranked order while reserving some
/// of the bounded assessment budget for genuinely nearby contacts.
/// Selection here means assessment only, not a target or attack decision.
pub fn local_target_indices(distances:&[u32],limit:usize,local_limit:usize,radius:u32)->Vec<usize>{
    let mut nearby:Vec<_>=distances.iter().enumerate().filter(|&(_,d)|*d<=radius).map(|(i,&d)|(d,i)).collect();
    nearby.sort_unstable();
    let mut picks:std::collections::BTreeSet<_>=nearby.into_iter().take(local_limit.min(limit)).map(|(_,i)|i).collect();
    for i in 0..distances.len(){if picks.len()>=limit{break;}picks.insert(i);}
    picks.into_iter().collect()
}

/// Demand-driven readiness if no worthwhile exact front exists. Use actual
/// protected income sites and observed threats, not elapsed opening time.
/// Unit cost is a feasible ordinary ground product proxy. One bounded
/// purchase is a L1 choice; no ongoing L2 army-production permission.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Readiness{
    pub sites:u32,pub threats:u32,pub existing:u32,pub unit_cost:u64,
    pub working_income:bool,pub measured_income:bool,pub funding:Funding,
    /// Real missing mobile response with a feasible, affordable provider.
    pub mobility_gap:bool,
}
pub fn readiness(r:Readiness)->Option<u32>{
    if !r.working_income||r.unit_cost==0||r.sites==0&&r.threats==0{return None;}
    // A stable witnessed economy with a substantial free cash balance may
    // deploy part of that balance even while its rate sample is unavailable.
    // Do not invent a future income rate, and keep the larger cash cushion.
    if !r.measured_income&&r.funding.free<r.unit_cost.saturating_mul(6){return None;}
    // Retain funds for at least one more ordinary response rather than
    // consuming all currently available liquidity on a general reserve.
    if r.funding.free<r.unit_cost.saturating_mul(2){return None;}
    // One isolated soldier per income site is not a response group. Protect
    // at least a pair where there is an economic commitment; add observed
    // threats, but keep the reserve finite and auditable. Price is a
    // representative feasible line product, not the cheapest recruit.
    let local_need=r.threats.min(6).saturating_add(r.sites.min(3).saturating_mul(2));
    // L1 invests a bounded share of *surplus* liquid capital and witnessed
    // income into a mobile field force even when enemy intelligence is sparse.
    // Keep three representative units worth of capital outside the
    // investment calculation. The exact portfolio still protects economy.
    let retained=if r.measured_income{3}else{5};
    let surplus=r.funding.free.saturating_sub(r.unit_cost.saturating_mul(retained))/2;
    let replenishment=if r.measured_income{r.funding.income_per_900.unwrap_or(0).min(r.funding.free/4)}else{0};
    let investment=surplus.saturating_add(replenishment)/r.unit_cost;
    let gap=if r.mobility_gap{r.existing.saturating_add(1)}else{0};
    let desired=local_need.max(gap).max(u32::try_from(investment).unwrap_or(u32::MAX)).clamp(1,16);
    let affordable=(r.funding.free/r.unit_cost).saturating_sub(if r.measured_income{1}else{5});
    let need=desired.min(r.existing.saturating_add(u32::try_from(affordable).unwrap_or(u32::MAX)));
    (need>r.existing).then_some(need)
}

/// AP109: a one-product incremental capital opportunity, not a new
/// absolute army-size goal. The old bounded local readiness policy still
/// handles its original cases. Native L1 must supply a sustained idle-line
/// witness and a current exact provider quote; the single portfolio and L2
/// still own selection, actual coverage, funds, admission and delivery.
pub fn capacity_increment(r:Readiness,product_cost:u64,idle_line:bool,
    delivery_pending:bool)->Option<u32>{
    if !r.working_income||!r.measured_income
        ||r.funding.income_per_900.is_none_or(|n|n==0)
        ||r.sites==0&&r.threats==0||r.unit_cost==0||product_cost==0
        ||!idle_line||delivery_pending||readiness(r).is_some(){return None;}
    // Preserve the existing three representative-unit liquidity cushion;
    // spend at most half of the present surplus on this one candidate.
    // Do not add the measured income to cash, or price all existing troops
    // a second time. The portfolio independently protects actual recovery.
    let surplus=r.funding.free.saturating_sub(r.unit_cost.saturating_mul(3));
    if product_cost>surplus/2{return None;}
    r.existing.checked_add(1)
}

/// AP118: a real idle production cycle is perishable. An observed working
/// economy with large cash reserves can replace an unavailable rate sample,
/// but cannot replace the real line, exact delivery time or receipt.
pub fn idle_production_increment(r:Readiness,product_cost:u64,native_ticks:u64,
    idle_line:bool,delivery_pending:bool)->Option<u32>{
    if !r.working_income||r.sites==0&&r.threats==0||r.unit_cost==0||product_cost==0
        ||native_ticks==0||native_ticks.saturating_mul(3)/2+1>3600
        ||!idle_line||delivery_pending||readiness(r).is_some(){return None;}
    let cushion=if r.measured_income{3}else{6};
    let surplus=r.funding.free.saturating_sub(r.unit_cost.saturating_mul(cushion));
    // Require two more equivalents of present cash after the cushion.
    if product_cost>surplus/2{return None;}
    r.existing.checked_add(1)
}
#[cfg(test)]
mod ap118_idle_tests{
    use super::*;
    #[test]fn real_cash_without_rate_can_use_an_idle_cycle(){
        let r=Readiness{sites:2,threats:0,existing:25,unit_cost:700,working_income:true,
            measured_income:false,funding:Funding{free:10000,income_per_900:None},mobility_gap:false};
        assert_eq!(idle_production_increment(r,800,300,true,false),Some(26));
        assert_eq!(idle_production_increment(r,800,300,false,false),None);
        assert_eq!(idle_production_increment(r,800,300,true,true),None);
        assert_eq!(idle_production_increment(r,800,3000,true,false),None);
        let poor=Readiness{funding:Funding{free:5000,..r.funding},..r};
        assert_eq!(idle_production_increment(poor,800,300,true,false),None);
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    fn v()->Value{Value{replacement:2000,service:1000,conditional_denial:500}}
    fn p()->Preparation{Preparation{required:4,physical:1,paid:1,unit_cost:700,
        unit_ticks:150,line_wait:150,travel:200,useful:90,horizon:2700}}
    #[test]fn ap069_unquoted_assembly_releases_without_renewing_original_deadline(){
        let w=Window::new(6495,3762);
        assert_eq!(unquoted_wait(w,None,6555,false),Some(6555));
        assert_eq!(unquoted_wait(w,Some(6555),6914,false),Some(6555));
        assert_eq!(unquoted_wait(w,Some(6555),6915,false),None);
        assert_eq!(unquoted_wait(w,Some(6555),7500,true),Some(7500));
        assert_eq!(unquoted_wait(w,Some(7500),7501,false),Some(7500));
        assert_eq!(unquoted_wait(w,Some(7500),10257,true),None);
    }
    #[test]fn stock_is_not_future_purchase_and_lone_remote_actor_is_not_a_cohort(){
        let a=Stock{count:1,in_range:0,travel:100,useful:50,exposure_value:0};
        assert!(stock_score(v(),a).is_none());
        assert!(stock_score(v(),Stock{in_range:1,..a}).is_some());
        assert!(stock_score(v(),Stock{count:2,..a}).is_some());
    }
    #[test]fn full_deficit_and_timing_are_quoted(){
        let f=Funding{free:2000,income_per_900:None};
        let q=preparation(v(),p(),f).unwrap();
        assert_eq!(q.missing,2);assert_eq!(q.new_cost,1400);
        assert!(q.time.latest()>q.time.earliest());assert_eq!(q.tail_hold,700);
        assert!(matches!(preparation(v(),Preparation{horizon:300,..p()},f),Err(Reject::TooLate)));
    }
    #[test]fn real_income_may_fund_future_but_not_current_purchase(){
        let f=Funding{free:400,income_per_900:Some(1800)};
        let q=preparation(v(),p(),f).unwrap();
        assert_eq!(q.saving,1000);assert_eq!(f.free,400);
        assert_eq!(preparation(v(),p(),Funding{free:400,income_per_900:None}),Err(Reject::NoFunding));
    }
    #[test]fn slower_or_costlier_equivalent_has_lower_score(){
        let f=Funding{free:5000,income_per_900:None};
        let a=preparation(v(),p(),f).unwrap();
        let b=preparation(v(),Preparation{unit_ticks:500,unit_cost:1000,..p()},f).unwrap();
        assert!(a.score>b.score);
    }
    #[test]fn paid_pipeline_is_not_stock_and_does_not_buy_duplicate(){
        let f=Funding{free:2000,income_per_900:None};
        assert_eq!(preparation(v(),Preparation{physical:2,paid:2,..p()},f),Err(Reject::NoGap));
        let q=preparation(v(),Preparation{physical:0,paid:1,..p()},f);
        assert_eq!(q,Err(Reject::NoFunding));
    }
    #[test]fn clock_does_not_renew_on_review(){
        let w=Window::new(100,700);
        assert_eq!(w.remaining(400),400);
        assert!(w.live(799));assert!(!w.live(800));assert_eq!(w.remaining(900),0);
    }
    #[test]fn assembly_waits_for_real_delivery_but_not_forever(){
        let mut w=AssemblyWatch::new(0,1000,(1,1));
        assert_eq!(w.observe(0,1,1,3,true,(1,1),0),Assembly::Waiting);
        assert_eq!(w.observe(700,1,1,3,true,(1,1),0),Assembly::Waiting);
        assert_eq!(w.observe(1000,1,1,3,true,(1,1),0),Assembly::Review);
    }
    #[test]fn physical_progress_not_repeated_orders_controls_assembly(){
        let mut w=AssemblyWatch::new(0,2000,(1,1));
        assert_eq!(w.observe(0,2,0,2,false,(1,1),20),Assembly::Waiting);
        assert_eq!(w.observe(300,2,1,2,false,(1,1),10),Assembly::Waiting);
        assert_eq!(w.observe(600,2,1,2,false,(2,1),10),Assembly::Waiting);
        assert_eq!(w.observe(750,2,1,2,false,(2,1),10),Assembly::Review);
        assert_eq!(w.observe(800,2,2,2,false,(2,1),0),Assembly::Ready);
    }
    #[test]fn reserve_is_bounded_by_actual_need_and_free_cash(){
        let r=Readiness{sites:1,threats:2,existing:0,unit_cost:500,
            working_income:true,measured_income:true,mobility_gap:false,funding:Funding{free:1000,income_per_900:Some(1000)}};
        assert_eq!(readiness(r),Some(1));assert_eq!(readiness(Readiness{existing:4,..r}),None);
        assert_eq!(readiness(Readiness{sites:2,threats:0,existing:2,funding:Funding{free:4000,..r.funding},..r}),Some(4));
        assert_eq!(readiness(Readiness{measured_income:false,..r}),None);
        assert_eq!(readiness(Readiness{funding:Funding{free:999,..r.funding},..r}),None);
        assert_eq!(readiness(Readiness{sites:0,threats:0,..r}),None);
        // AP052 HillBtwn: four units, two income sites, free cash above
        // 11k and measured receipts; '4 already exist' must not stop L1.
        let mature=Readiness{sites:2,threats:0,existing:4,unit_cost:700,
            funding:Funding{free:11550,income_per_900:Some(1180)},..r};
        assert_eq!(readiness(mature),Some(8));
        assert_eq!(readiness(Readiness{existing:8,..mature}),None);
    }
}

#[cfg(test)]
#[test]
fn ap060_real_mobility_gap_is_not_raw_headcount(){
    let r=Readiness{sites:2,threats:0,existing:12,unit_cost:700,
        working_income:true,measured_income:true,mobility_gap:true,
        funding:Funding{free:8500,income_per_900:Some(800)}};
    assert_eq!(readiness(r),Some(13));
    assert_eq!(readiness(Readiness{mobility_gap:false,..r}),None);
}


#[cfg(test)]
mod ap079_tests{
    use super::*;
    #[test]
    fn unmeasured_income_can_spend_only_large_witnessed_cash_surplus(){
        let r=Readiness{sites:1,threats:0,existing:0,unit_cost:500,
            working_income:true,measured_income:false,mobility_gap:false,
            funding:Funding{free:5000,income_per_900:None}};
        assert_eq!(readiness(r),Some(2));
        assert_eq!(readiness(Readiness{funding:Funding{free:2999,..r.funding},..r}),None);
        assert_eq!(readiness(Readiness{funding:Funding{free:3000,..r.funding},..r}),Some(1));
        assert_eq!(readiness(Readiness{working_income:false,..r}),None);
        assert_eq!(readiness(Readiness{existing:2,..r}),None);
        assert_eq!(readiness(Readiness{funding:Funding{income_per_900:Some(90000),..r.funding},..r}),Some(2));
    }
}

#[cfg(test)]
#[test]
fn ap104_one_action_does_not_require_two_prices_when_income_is_observed(){
    assert!(single_response_affordable(1340,900,true,true));
    assert!(!single_response_affordable(899,900,true,true));
    assert!(!single_response_affordable(1340,900,false,true));
    assert!(!single_response_affordable(1340,900,true,false));
    assert!(single_response_affordable(1800,900,true,false));
}

#[cfg(test)]
#[test]
fn ap105_target_budget_preserves_value_order_and_nearby_chances(){
    let d=[40,39,38,37,36,35,34,33,5,12,3];
    assert_eq!(local_target_indices(&d,8,3,18),vec![0,1,2,3,4,8,9,10]);
    assert_eq!(local_target_indices(&d,8,0,18),(0..8).collect::<Vec<_>>());
    assert_eq!(local_target_indices(&d,8,3,2),(0..8).collect::<Vec<_>>());
    assert_eq!(local_target_indices(&d[..2],8,3,18),vec![0,1]);
}

#[cfg(test)]
#[test]
fn ap109_incremental_capacity_uses_present_surplus_not_total_stock_or_future_cash(){
    // AP106 / 20778 at 21600 had 27 spare line actors, free=26309
    // and income=2760. 700 is an illustrative legal product price,
    // not an inferred exact unit from the archived log.
    let r=Readiness{sites:2,threats:3,existing:27,unit_cost:700,
        working_income:true,measured_income:true,mobility_gap:false,
        funding:Funding{free:26309,income_per_900:Some(2760)}};
    assert_eq!(readiness(r),None);
    assert_eq!(capacity_increment(r,700,true,false),Some(28));
    assert_eq!(capacity_increment(Readiness{existing:85,..r},700,true,false),Some(86));
    assert_eq!(capacity_increment(r,13000,true,false),None);
    let constrained=Readiness{funding:Funding{free:3499,income_per_900:Some(90000)},..r};
    assert_eq!(capacity_increment(constrained,700,true,false),None);
    assert_eq!(capacity_increment(Readiness{funding:Funding{free:3500,..constrained.funding},..constrained},700,true,false),Some(28));
    assert_eq!(capacity_increment(r,700,false,false),None);
    assert_eq!(capacity_increment(r,700,true,true),None);
    assert_eq!(capacity_increment(r,0,true,false),None);
    assert_eq!(capacity_increment(Readiness{working_income:false,..r},700,true,false),None);
    assert_eq!(capacity_increment(Readiness{measured_income:false,..r},700,true,false),None);
    assert_eq!(capacity_increment(Readiness{funding:Funding{income_per_900:None,..r.funding},..r},700,true,false),None);
    assert_eq!(capacity_increment(Readiness{sites:0,threats:0,..r},700,true,false),None);
    assert_eq!(capacity_increment(Readiness{existing:u32::MAX,..r},700,true,false),None);
    // Existing small local gaps still use the ordinary policy.
    let ordinary=Readiness{existing:2,..r};
    assert!(readiness(ordinary).is_some());
    assert_eq!(capacity_increment(ordinary,700,true,false),None);
}
