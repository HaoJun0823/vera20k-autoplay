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
    select_inner(s,projects,false)
}
fn select_inner<K:Copy+Ord>(s:Situation,projects:&[Project<K>],protected_recovery:bool)->Selection<K>{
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
            else if !s.working_income&&!protected_recovery&&!rec&&!(s.core_danger&&p.intent==Intent::Protect)
                &&(!affordable_recovery||reserve.is_none_or(|r|s.free.saturating_sub(p.total_cost)<r)){
                Some(Reject::IncomeDeadlock)
            }else if !s.working_income&&!protected_recovery&&rec&&p.conditional&&reserve.is_some_and(|r|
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

/// Caller-provided exact receipt status, distinct from selection, attempted
/// submission, or observation of another same-type object.
#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct ReceiptProgress{
    pub in_flight:bool,
    pub delivered:bool,
}
/// Portable continuation state; the host binds its authority token and
/// translates actual receipts. Never claims native queue ownership.
#[derive(Debug,Clone,Copy)]
pub struct Sequence<K,D>{
    pub first:K,
    pub demand:Option<D>,
    pub since:Tick,
    pub until:Tick,
    pub tail:u64,
    pub executed:bool,
    pub recovery:bool,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct SequenceReview{
    pub keep:bool,
    pub hold:u64,
    pub in_flight:bool,
    pub recovery:bool,
}
impl<K:Copy,D:Copy> Sequence<K,D>{
    pub fn observe(&mut self,now:Tick,root_needed:bool,evidence:ReceiptProgress,unconfirmed_window:Tick)->SequenceReview{
        if now>=self.until||!root_needed{
            return SequenceReview{keep:false,hold:0,in_flight:false,recovery:false};
        }
        let flight=evidence.in_flight&&!evidence.delivered;
        self.executed|=flight||evidence.delivered;
        SequenceReview{keep:self.executed||now.saturating_sub(self.since)<=unconfirmed_window,
            hold:if flight{self.tail}else{0},in_flight:flight,recovery:flight&&self.recovery}
    }
}

impl<K:Copy+PartialEq,D:Copy> Sequence<K,D>{
    /// Earlier actual execution already gives the root continuity value.
    /// Before execution only the exact still-authorized same first step
    /// avoids real downstream planning work; a bare suggestion is free to change.
    pub fn operation_continues(&self,first:K,authorized:impl FnOnce(D)->bool)->bool{
        self.executed||(self.first==first&&self.demand.is_some_and(authorized))
    }
}

/// A logical root, an authority slot and an actual independent native line
/// are distinct. A shared prerequisite must not be purchased twice.
#[derive(Debug,Clone,Copy)]
pub struct Candidate<K,G,L>{
    pub project:Project<K>,
    pub root:G,
    pub authority:G,
    pub line:L,
    /// Observed root execution or exact still-authorized same first step.
    /// A bare recommendation is not a downstream commitment.
    pub continuing:bool,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum BatchReject{Individual(Reject),NoUtility,Conflict,CurrentCash,ChainCash,RecoveryReserve,IncomeContingency,Limit}
#[derive(Debug,Clone)]
pub struct Batch<K>{
    pub indices:Vec<usize>,
    pub evaluations:Vec<Evaluation<K>>,
    pub rejected:Vec<Option<BatchReject>>,
    pub reserve:Option<u64>,
    pub held:u64,
    pub recovery_protected:bool,
    pub first_cost:u64,
    pub chain_cost:u64,
    pub forecast:u64,
}
#[derive(Debug,Clone,Copy,Default)]
pub struct Commitment{
    /// Unavoidable next capital steps after actual native execution.
    pub tail:u64,
    /// A nonconditional productive recovery is currently executing.
    pub recovery_in_flight:bool,
}
/// Advisory capital hold is deducted once. Expected receipts never fund a
/// first action. One discounted income stream funds the aggregate horizon,
/// not one copy per project. Stable greedy search is bounded by the caller's
/// actual line capacity; it conservatively preserves the strongest project.
pub fn select_batch<K:Copy+Ord,G:Copy+Ord,L:Copy+Ord>(
    situation:Situation,candidates:&[Candidate<K,G,L>],commitment:Commitment,limit:usize
)->Batch<K>{
    select_batch_with_contingency(situation,candidates,commitment,0,limit)
}
/// A threatened remaining income channel may require a real replacement
/// quote. Protect the aggregate discretionary batch, not just each
/// individual product. Income creation and protection may use that capital.
pub fn select_batch_with_contingency<K:Copy+Ord,G:Copy+Ord,L:Copy+Ord>(
    situation:Situation,candidates:&[Candidate<K,G,L>],commitment:Commitment,contingency:u64,limit:usize
)->Batch<K>{
    let held=if situation.core_danger{0}else{commitment.tail.min(situation.free)};
    let protected_recovery=!situation.core_danger&&commitment.recovery_in_flight
        &&commitment.tail<=situation.free;
    let s=Situation{free:situation.free-held,..situation};
    let contingency=if s.core_danger{0}else{contingency.min(s.free)};
    let discretionary=|p:&Project<K>|!matches!(p.intent,Intent::RestoreIncome|Intent::CaptureIncome|Intent::ExpandIncome|Intent::Protect);
    let projects:Vec<_>=candidates.iter().map(|c|c.project).collect();
    let single=select_inner(s,&projects,protected_recovery);
    let mut rejected=vec![None;candidates.len()];
    let mut order:Vec<_>=(0..candidates.len()).collect();
    // Continuation breaks close comparisons; it cannot override a real
    // emergency or the restoration/scouting tier of the individual model.
    order.sort_by_key(|&i|{
        let c=&candidates[i];let score=single.evaluations[i].score;
        let bonus=if c.continuing{(score%1_000_000)/8}else{0};
        (contingency>0&&discretionary(&c.project),std::cmp::Reverse(score.saturating_add(bonus)),c.project.first,c.root,i)
    });
    let mut indices:Vec<usize>=Vec::new();
    let mut first_cost=0u64;let mut chain_cost=0u64;let mut horizon=0u64;let mut forecast=0u64;
    let mut secured_recovery=protected_recovery;
    for i in order{
        let c=&candidates[i];let p=&c.project;let e=&single.evaluations[i];
        let first=first_cost.saturating_add(p.first_cost);
        let chain=chain_cost.saturating_add(p.total_cost);
        let latest=horizon.max(p.time.latest());
        let future=if s.working_income{s.measured_rate.filter(|&(_,ticks)|ticks>0)
            .map_or(0,|(money,ticks)|money.saturating_mul(latest.min(3600))/ticks/2)}else{0};
        let rec=secured_recovery||recovery(p)&&!p.conditional;
        let emergency=s.core_danger&&p.intent==Intent::Protect;
        let reason=if let Some(r)=e.rejection{Some(BatchReject::Individual(r))}
            else if e.score==0{Some(BatchReject::NoUtility)}
            else if indices.len()>=limit{Some(BatchReject::Limit)}
            else if indices.iter().any(|&j|{
                let other=&candidates[j];
                c.line==other.line||c.root==other.root||c.authority==other.authority||p.first==other.project.first
            }){Some(BatchReject::Conflict)}
            else if first>s.free{Some(BatchReject::CurrentCash)}
            else if chain>s.free.saturating_add(future){Some(BatchReject::ChainCash)}
            else if contingency>0&&discretionary(p)&&s.free.saturating_sub(chain)<contingency{
                Some(BatchReject::IncomeContingency)}
            else if !s.working_income&&!protected_recovery&&!rec&&!emergency&&single.reserve.is_some_and(|r|
                r<=s.free&&s.free.saturating_sub(chain)<r){Some(BatchReject::RecoveryReserve)}
            else{None};
        rejected[i]=reason;
        if reason.is_none(){
            indices.push(i);first_cost=first;chain_cost=chain;horizon=latest;forecast=future;
            secured_recovery=rec;
        }
    }
    Batch{indices,evaluations:single.evaluations,rejected,reserve:single.reserve,held,recovery_protected:protected_recovery,first_cost,chain_cost,forecast}
}

#[cfg(test)]
mod tests{
    use super::*;
    fn p(key:u8,cost:u64,t:Tick,intent:Intent,renewable:bool,conditional:bool,net:Option<i64>)->Project<u8>{
        Project{first:key,first_cost:cost,total_cost:cost,time:TickRange::exact(t),intent,utility:1000,
            net_receipts:net,renewable,conditional}
    }
    fn c(p:Project<u8>,root:u8,line:u8)->Candidate<u8,u8,u8>{
        Candidate{project:p,root,authority:p.first,line,continuing:false}
    }
    #[test]
    fn ap117_only_live_exact_first_step_gets_unexecuted_continuation(){
        let mut p=Sequence{first:1u8,demand:Some(7u8),since:10,until:1000,
            tail:500,executed:false,recovery:false};
        assert!(p.operation_continues(1,|d|d==7));
        assert!(!p.operation_continues(1,|_|false));
        assert!(!p.operation_continues(2,|_|true));
        p.demand=None;
        assert!(!p.operation_continues(1,|_|true));
        p.executed=true;
        assert!(p.operation_continues(2,|_|false));
    }
    #[test]
    fn sequence_keeps_no_money_for_bare_selection_and_releases_on_delivery(){
        let mut plan=Sequence{first:1u8,demand:Some(7u8),since:10,until:1000,
            tail:500,executed:false,recovery:true};
        let r=plan.observe(20,true,ReceiptProgress::default(),180);
        assert!(r.keep);assert_eq!(r.hold,0);assert!(!plan.executed);
        let r=plan.observe(40,true,ReceiptProgress{in_flight:true,delivered:false},180);
        assert_eq!(r.hold,500);assert!(r.recovery);assert!(plan.executed);
        let r=plan.observe(60,true,ReceiptProgress{in_flight:false,delivered:true},180);
        assert_eq!(r.hold,0);assert!(r.keep);assert!(plan.executed);
        assert!(!plan.observe(70,false,ReceiptProgress{in_flight:true,delivered:false},180).keep);
        assert_eq!(plan.observe(1000,true,ReceiptProgress{in_flight:true,delivered:false},180).hold,0);
    }
    #[test]
    fn batch_has_one_wallet_one_line_and_one_root(){
        let s=Situation{free:1000,working_income:true,core_danger:false,measured_rate:None};
        let items=[c(p(1,400,100,Intent::Force,false,false,None),1,1),
            c(p(2,400,100,Intent::Force,false,false,None),2,1),
            c(p(3,500,100,Intent::Force,false,false,None),1,2),
            c(p(4,500,100,Intent::Force,false,false,None),4,2),
            c(p(5,300,100,Intent::Force,false,false,None),5,3)];
        let b=select_batch(s,&items,Commitment::default(),6);
        assert_eq!(b.first_cost,700);
        assert_eq!(b.indices,vec![4,0]);
        assert_eq!(b.rejected[1],Some(BatchReject::Conflict));
        assert_eq!(b.rejected[2],Some(BatchReject::Conflict));
        assert_eq!(b.rejected[3],Some(BatchReject::CurrentCash));
    }
    #[test]
    fn future_income_is_not_multiplied_and_hold_is_not_cash(){
        let s=Situation{free:1000,working_income:true,core_danger:false,measured_rate:Some((1000,600))};
        let mut a=p(1,400,600,Intent::Force,false,false,None);a.total_cost=1000;
        let b=Project{first:2,..a};
        let r=select_batch(s,&[c(a,1,1),c(b,2,2)],Commitment::default(),6);
        assert_eq!(r.indices.len(),1);
        assert_eq!(r.rejected[1],Some(BatchReject::ChainCash));
        assert_eq!(select_batch(s,&[c(a,1,1)],Commitment{tail:700,recovery_in_flight:false},6).indices.len(),0);
    }
    #[test]
    fn no_income_batch_protects_independent_fallback(){
        let s=Situation{free:3000,working_income:false,core_danger:false,measured_rate:None};
        let items=[c(p(1,2000,1200,Intent::RestoreIncome,true,false,None),1,1),
            c(p(2,600,100,Intent::Information,false,false,None),2,2),
            c(p(3,600,100,Intent::Information,false,false,None),3,3)];
        let r=select_batch(s,&items,Commitment::default(),6);
        assert_eq!(r.indices,vec![1,0]);
        assert_eq!(r.rejected[2],Some(BatchReject::RecoveryReserve));
    }
    #[test]
    fn last_income_contingency_is_aggregate_and_not_extra_cash(){
        let s=Situation{free:1000,working_income:true,core_danger:false,measured_rate:Some((1000,900))};
        let a=c(p(1,300,100,Intent::Force,false,false,None),1,1);
        let b=c(p(2,300,100,Intent::Force,false,false,None),2,2);
        let result=select_batch_with_contingency(s,&[a,b],Commitment::default(),500,6);
        assert_eq!(result.indices.len(),1);
        assert_eq!(result.rejected[1],Some(BatchReject::IncomeContingency));
    }
    #[test]
    fn protection_and_income_creation_can_use_contingency(){
        let s=Situation{free:1000,working_income:true,core_danger:false,measured_rate:None};
        let a=c(p(1,600,100,Intent::Protect,false,false,None),1,1);
        let b=c(p(2,100,30,Intent::Force,false,false,None),2,2);
        let result=select_batch_with_contingency(s,&[b,a],Commitment::default(),500,6);
        assert_eq!(result.indices,vec![1]);
        assert_eq!(result.rejected[0],Some(BatchReject::IncomeContingency));
    }
    #[test]
    fn active_protected_recovery_can_use_other_lines_without_forecasting_cash(){
        let s=Situation{free:1000,working_income:false,core_danger:false,measured_rate:Some((1000,1))};
        let x=c(p(1,500,100,Intent::Information,false,false,None),1,1);
        let r=select_batch(s,&[x],Commitment{tail:500,recovery_in_flight:true},6);
        assert_eq!(r.indices,vec![0]);assert!(r.recovery_protected);assert_eq!(r.forecast,0);
        let r=select_batch(s,&[x],Commitment{tail:600,recovery_in_flight:true},6);
        assert!(r.indices.is_empty());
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
