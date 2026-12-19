//! AP036-038: bounded, deterministic comparison of explicit action sequences.
//! A quoted future receipt is never money in the wallet. A project describes
//! its entire currently known prerequisite chain; only the first step may be
//! authorized. No engine ids, clocks, orders or native queue ownership here.
use crate::Tick;
use super::time::TickRange;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Intent { RestoreIncome, ExpandIncome, CaptureIncome, EnableProduction, Protect, Information, Force, Service }

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Project<K>{
    pub first:K,
    pub first_cost:u64,
    pub total_cost:u64,
    pub time:TickRange,
    pub intent:Intent,
    /// Relative utility in caller-defined units, not estimated wallet cash.
    pub utility:u64,
    /// Conditional net receipts, not a source of current funding.
    pub net_receipts:Option<i64>,
    pub renewable:bool,
    pub conditional:bool,
}

#[derive(Debug,Clone,Copy)]
pub struct Situation{
    pub free:u64,
    /// True only with an observed working income channel (not a building
    /// count, assumed combat phase, one-off capture or starting bank).
    pub working_income:bool,
    pub core_danger:bool,
    /// Observed income quote (credits, elapsed simulation ticks). Discounted
    /// in planning only; never increases the currently spendable first step.
    pub measured_rate:Option<(u64,Tick)>,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Reject { Unfunded, IncomeDeadlock, ConditionalRisk, Invalid }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Evaluation<K>{pub first:K,pub score:u64,pub rejection:Option<Reject>}
#[derive(Debug,Clone)]
pub struct Selection<K>{pub selected:Option<K>,pub selected_index:Option<usize>,pub reserve:Option<u64>,pub evaluations:Vec<Evaluation<K>>}

/// An income bridge must be renewably productive or have a positive net
/// conditional return; the adapter checks rule terms and route evidence.
/// A guaranteed alternative is preferred if failure of the conditional
/// project would consume the only path out of economic deadlock.
fn recovery<K>(p:&Project<K>)->bool{
    matches!(p.intent,Intent::RestoreIncome|Intent::CaptureIncome)
        &&(p.renewable||p.net_receipts.is_some_and(|m|m>0))
}
pub fn select<K:Copy+Ord>(s:Situation,projects:&[Project<K>])->Selection<K>{
    let sound=|p:&Project<K>|p.total_cost>=p.first_cost&&p.time.latest()>0;
    let reserve=projects.iter().filter(|p|sound(p)&&recovery(p)&&!p.conditional)
        .map(|p|p.total_cost).min();
    let affordable_recovery=projects.iter().any(|p|sound(p)&&recovery(p)&&p.total_cost<=s.free);
    let mut evaluations=Vec::with_capacity(projects.len());
    for p in projects{
        let rec=recovery(p);
        let forecast=if s.working_income{s.measured_rate.filter(|&(_,ticks)|ticks>0)
            .map_or(0,|(money,ticks)|money.saturating_mul(p.time.latest().min(3600))/ticks/2)}else{0};
        let fail=if !sound(p){Some(Reject::Invalid)}
            else if p.first_cost>s.free||p.total_cost>s.free.saturating_add(forecast){Some(Reject::Unfunded)}
            else if !s.working_income&&!rec&&!(s.core_danger&&p.intent==Intent::Protect)
                &&(!affordable_recovery||reserve.is_none_or(|r|s.free.saturating_sub(p.total_cost)<r)){
                Some(Reject::IncomeDeadlock)
            }else if !s.working_income&&rec&&p.conditional&&reserve.is_some_and(|r|
                r<=s.free&&s.free.saturating_sub(p.total_cost)<r){
                Some(Reject::ConditionalRisk)
            }else{None};
        // Utility per time plus investment friction. This is a relative
        // comparison, not exact ROI and not a search over hidden game state.
        let return_value=p.net_receipts.unwrap_or(0).max(0) as u64;
        let benefit=p.utility.saturating_add(return_value.min(20_000));
        let elapsed=p.time.latest().max(1);
        let density=benefit.saturating_mul(1024)/(elapsed.saturating_add(p.total_cost/4).max(1));
        let mut score=density;
        if !s.working_income&&rec{score=score.saturating_add(1_000_000);}
        // A bounded scouting investment may precede revenue creation only
        // when the entire independent recovery route remains financeable.
        // The adapter supplies information value only for an actual gap.
        if !s.working_income&&p.intent==Intent::Information&&p.utility>0
            &&reserve.is_some_and(|r|s.free.saturating_sub(p.total_cost)>=r)
            &&!s.core_danger{score=score.saturating_add(1_000_000);}
        if s.core_danger&&p.intent==Intent::Protect{score=score.saturating_add(2_000_000);}
        evaluations.push(Evaluation{first:p.first,score,rejection:fail});
    }
    let selected_index=evaluations.iter().enumerate().filter(|(_,e)|e.rejection.is_none()&&e.score>0)
        .max_by_key(|(i,e)|(e.score,std::cmp::Reverse(e.first),std::cmp::Reverse(*i))).map(|(i,_)|i);
    let selected=selected_index.map(|i|evaluations[i].first);
    Selection{selected,selected_index,reserve,evaluations}
}

#[cfg(test)]
mod tests{
    use super::*;
    fn p(key:u8,cost:u64,t:Tick,intent:Intent,renewable:bool,conditional:bool,net:Option<i64>)->Project<u8>{
        Project{first:key,first_cost:cost,total_cost:cost,time:TickRange::exact(t),intent,utility:1000,
            net_receipts:net,renewable,conditional}
    }
    #[test]
    fn exactly_2000_cannot_spend_barracks_first(){
        let a=p(1,2000,1200,Intent::RestoreIncome,true,false,None);
        let b=p(2,500,200,Intent::EnableProduction,false,false,None);
        let r=select(Situation{free:2000,working_income:false,core_danger:false,measured_rate:None},&[a,b]);
        assert_eq!(r.selected,Some(1));assert_eq!(r.evaluations[1].rejection,Some(Reject::IncomeDeadlock));
    }
    #[test]
    fn positive_oil_with_fallback_can_beat_slow_mining(){
        let a=p(1,2000,1200,Intent::RestoreIncome,true,false,None);
        let mut b=p(2,1000,400,Intent::CaptureIncome,true,true,Some(1200));b.first_cost=500;
        let r=select(Situation{free:3000,working_income:false,core_danger:false,measured_rate:None},&[a,b]);
        assert_eq!(r.selected,Some(2));assert_eq!(r.reserve,Some(2000));
        assert_eq!(select(Situation{free:2000,working_income:false,core_danger:false,measured_rate:None},&[a,b]).selected,Some(1));
    }
    #[test]
    fn conditional_receipts_cannot_pay_for_prerequisite(){
        let mut a=p(1,500,300,Intent::CaptureIncome,true,true,Some(1000));a.total_cost=1200;
        assert_eq!(select(Situation{free:1000,working_income:false,core_danger:false,measured_rate:None},&[a]).selected,None);
    }
    #[test]
    fn no_income_escape_except_real_emergency(){
        let a=p(1,500,100,Intent::Force,false,false,None);
        let b=p(2,500,100,Intent::Protect,false,false,None);
        let s=Situation{free:500,working_income:false,core_danger:false,measured_rate:None};
        assert_eq!(select(s,&[a,b]).selected,None);
        assert_eq!(select(Situation{core_danger:true,..s},&[a,b]).selected,Some(2));
    }
    #[test]
    fn measured_income_can_fund_later_steps_not_first_step(){
        let mut a=p(1,500,900,Intent::Force,false,false,None);a.total_cost=1500;
        let s=Situation{free:500,working_income:true,core_danger:false,measured_rate:Some((2000,900))};
        assert_eq!(select(s,&[a]).selected,Some(1));
        assert_eq!(select(Situation{free:499,..s},&[a]).selected,None);
    }
    #[test]
    fn actual_income_allows_contextual_non_income_actions(){
        let a=p(1,500,100,Intent::Information,false,false,None);
        let b=p(2,500,1000,Intent::EnableProduction,false,false,None);
        assert_eq!(select(Situation{free:500,working_income:true,core_danger:false,measured_rate:None},&[a,b]).selected,Some(1));
    }
}
