//! L2: resource, quantity, and actor coordination.
use crate::contracts::{ActorId, Tick, Quote};
use std::collections::{BTreeMap, BTreeSet};

/// L2: distinguish a confirmed request from observation of the distinct
/// product, and product delivery from tactical success.
#[derive(Debug)]
pub struct DeliveryProgress {
    requested: usize,
    held: BTreeSet<ActorId>,
    delivered: BTreeSet<ActorId>,
}
impl DeliveryProgress {
    pub fn new(requested: usize) -> Self {
        Self { requested, held: BTreeSet::new(), delivered: BTreeSet::new() }
    }
    pub fn remaining(&self) -> usize {
        self.requested.saturating_sub(self.delivered.len())
    }
    pub fn delivered(&self) -> usize { self.delivered.len() }
    pub fn delivered_actors(&self)->impl Iterator<Item=ActorId>+'_ {self.delivered.iter().copied()}
    pub fn observe_holder(&mut self, actor: ActorId) -> bool {
        if self.held.len() >= self.remaining() || self.delivered.contains(&actor) {
            return false;
        }
        self.held.insert(actor)
    }
    pub fn lose_holder(&mut self, actor: ActorId) { self.held.remove(&actor); }
    pub fn observe_delivery(&mut self, actor: ActorId) -> bool {
        self.held.remove(&actor) && self.delivered.insert(actor)
    }
}

/// L2: explicit recurring-work gate. No wall-clock or repeated renewal.
#[derive(Debug, Default)]
pub struct ReviewClock {
    next: Tick,
}
impl ReviewClock {
    pub fn due(&mut self, now: Tick, period: Tick) -> bool {
        if now < self.next { return false; }
        self.next = now.saturating_add(period.max(1));
        true
    }
    pub fn invalidate(&mut self) { self.next = 0; }
}

/// L2: exactly one *advisory* discretionary funding lease. It does not
/// own cash or native production. The host's shared allocator applies Hold
/// once or executes Purchase after revalidation. Rest is global so rotating
/// candidates cannot turn a finite lease into an infinite production embargo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Funding<K> {
    Idle,
    Hold { quote: Quote<K>, amount: i32 },
    Purchase(Quote<K>),
}
#[derive(Debug)]
pub struct FundingLease<K> {
    active: Option<(Quote<K>, Tick)>,
    rest_until: Tick,
}
impl<K> Default for FundingLease<K> {
    fn default() -> Self { Self { active: None, rest_until: 0 } }
}
impl<K: Copy + Ord> FundingLease<K> {
    pub const TERM: Tick = 900;
    pub const REST: Tick = 450;

    /// Quotes must be freshly validated by the host. A missing candidate
    /// releases its lease immediately. Greater priority can preempt, but may
    /// not renew the original term. Funding target includes real operating
    /// cushion; projected income can justify waiting, never a purchase.
    pub fn decide(&mut self, now: Tick, free: i32, income: Option<i32>,
                  quotes: &[Quote<K>]) -> Funding<K> {
        if now < self.rest_until { return Funding::Idle; }
        let candidate = quotes.iter().copied()
            .filter(|q| q.price > 0 && q.operating_floor >= 0
                && (free>=q.funding_target() || income.is_some_and(|rate|rate>0)))
            .max_by_key(|q| (q.priority, std::cmp::Reverse(q.funding_target()),
                             std::cmp::Reverse(q.kind), std::cmp::Reverse(q.key)));
        let Some(best) = candidate else {
            self.interrupt(now);
            return Funding::Idle;
        };
        let (quote, until) = if let Some((old, until)) = self.active {
            if now >= until {
                self.interrupt(now);
                return Funding::Idle;
            }
            let same = quotes.iter().copied().find(|q|
                q.kind == old.kind && q.key == old.key && q.price > 0 && q.operating_floor >= 0);
            let Some(current) = same else {
                self.interrupt(now);
                return Funding::Idle;
            };
            (if best.priority > current.priority { best } else { current }, until)
        } else {
            (best, now.saturating_add(Self::TERM))
        };
        if free >= quote.funding_target() {
            self.active = Some((quote, until));
            return Funding::Purchase(quote);
        }
        if !income.is_some_and(|rate| rate > 0) {
            self.interrupt(now);
            return Funding::Idle;
        }
        self.active = Some((quote, until));
        Funding::Hold { quote, amount: free.max(0).min(quote.funding_target()) }
    }

    pub fn interrupt(&mut self, now: Tick) {
        if self.active.take().is_some() {
            self.rest_until = now.saturating_add(Self::REST);
        }
    }
    /// A proposal, refusal or invalidated quote all end the current lease.
    /// The host separately tracks native receipt/product/effect.
    pub fn finish_attempt(&mut self, now: Tick) {
        self.active = None;
        self.rest_until = now.saturating_add(Self::REST);
    }
}

/// An already-owned defender, not a new actor claim. Only the host can
/// establish current orderability and membership in the ordinary partition.
#[derive(Debug, Clone, Copy)]
pub struct DefenderFact {
    pub actor: ActorId,
    pub points: i32,
    pub local: bool,
    pub loanable: bool,
    pub previous_loan: bool,
}

/// L2: permit a bounded number of spare defenders to join existing fronts.
/// Retain the *local* floor in both actors and observed fighting points.
/// Prefer previously selected loans and remote idle units, so reevaluation
/// cannot continually uproot a standing screen. No duplicate actor claims.
pub fn reserve_loans(facts:&[DefenderFact], minimum:usize, required:i32,
                     limit:usize)->BTreeSet<ActorId> {
    let mut rows:BTreeMap<ActorId,DefenderFact>=BTreeMap::new();
    for fact in facts {
        // Duplicated or contradictory projection invalidates that ID.
        // Host should supply unique identities; fail closed for all loans.
        if rows.insert(fact.actor,*fact).is_some(){return BTreeSet::new();}
    }
    let mut count=rows.values().filter(|f|f.local).count();
    let mut points=rows.values().filter(|f|f.local)
        .map(|f|f.points.max(0)).fold(0i32,i32::saturating_add);
    if count<minimum || points<required.max(0){return BTreeSet::new();}
    let mut candidates:Vec<_>=rows.values().filter(|f|f.loanable&&f.points>0).collect();
    candidates.sort_by_key(|f|(!f.previous_loan,f.local,std::cmp::Reverse(f.points),f.actor));
    let mut loans=BTreeSet::new();
    for f in candidates {
        if loans.len()>=limit {break;}
        if f.local {
            if count.saturating_sub(1)<minimum || points.saturating_sub(f.points)<required.max(0){continue;}
            count-=1;
            points=points.saturating_sub(f.points);
        }
        loans.insert(f.actor);
    }
    loans
}

/// One already-authorized demand's remaining need for currently free stock.
/// Candidates are independently host-qualified, ordered by the caller's
/// existing preference. Fixed members may not be displaced once selected
/// (e.g. an explicitly quoted participant or compatible incumbent).
/// This has no lease, purchase, recall or native command authority.
#[derive(Debug)]
pub struct StockRequest {
    pub demand:crate::contracts::DemandRef,
    pub missing:u32,
    pub candidates:Vec<ActorId>,
    pub fixed:BTreeSet<ActorId>,
}

#[derive(Debug,Default)]
pub struct StockPlan {
    pub assignments:BTreeMap<crate::contracts::DemandRef,BTreeSet<ActorId>>,
    pub examined:u32,
    pub relocated:u32,
    pub incomplete:bool,
}

/// Find a compatible assignment for one more slot. A lower priority row
/// may relocate a provisional higher-row choice to another qualified FREE
/// actor, never reduce its assigned count or move a fixed member. Try free
/// choices first to avoid changing an earlier preference without need.
fn augment_stock(rows:&[StockRequest],row:usize,
    assigned:&mut BTreeMap<ActorId,usize>,visited:&mut BTreeSet<usize>,
    plan:&mut StockPlan,budget:u32)->bool{
    if !visited.insert(row){return false;}
    for &id in &rows[row].candidates{
        if plan.examined>=budget{plan.incomplete=true;return false;}
        plan.examined+=1;
        if let std::collections::btree_map::Entry::Vacant(entry)=assigned.entry(id){
            entry.insert(row);return true;
        }
    }
    for &id in &rows[row].candidates{
        if plan.examined>=budget{plan.incomplete=true;return false;}
        plan.examined+=1;
        let Some(&owner)=assigned.get(&id)else{continue;};
        if owner==row||rows[owner].fixed.contains(&id){continue;}
        if augment_stock(rows,owner,assigned,visited,plan,budget){
            assigned.insert(id,row);
            plan.relocated=plan.relocated.saturating_add(1);
            return true;
        }
        if plan.incomplete{return false;}
    }
    false
}

/// Joint advisory allocation of free stock in the supplied priority order.
/// Explicit bounds make partial planning safe; the caller still performs
/// individual authoritative allocation and can fall back for unplanned
/// demand. No unassigned/anticipated stock is represented as an actual lease.
pub fn plan_free_stock(rows:&[StockRequest],budget:u32)->StockPlan{
    const MAX_ROWS:usize=64;
    const MAX_SLOTS:usize=128;
    let mut plan=StockPlan::default();
    // An ambiguous demand cannot carry a meaningful provisional assignment.
    let mut demands=BTreeSet::new();
    if rows.iter().any(|r|!demands.insert(r.demand)){
        plan.incomplete=true;return plan;
    }
    let rows=&rows[..rows.len().min(MAX_ROWS)];
    let mut assigned=BTreeMap::new();
    for (index,r) in rows.iter().enumerate(){
        for _ in 0..r.missing.min(MAX_SLOTS as u32){
            if assigned.len()>=MAX_SLOTS{plan.incomplete=true;break;}
            if !augment_stock(rows,index,&mut assigned,&mut BTreeSet::new(),&mut plan,budget){break;}
        }
        if r.missing>MAX_SLOTS as u32&&assigned.len()>=MAX_SLOTS{plan.incomplete=true;}
        if plan.incomplete{break;}
    }
    if demands.len()>MAX_ROWS{plan.incomplete=true;}
    for (id,row) in assigned{
        plan.assignments.entry(rows[row].demand).or_default().insert(id);
    }
    plan
}

#[cfg(test)]
mod joint_stock_tests{
    use super::*;
    use crate::contracts::{DecisionId,DecisionRef,DemandRef};
    fn req(id:u64,missing:u32,candidates:&[ActorId],fixed:&[ActorId])->StockRequest{
        StockRequest{demand:DemandRef{decision:DecisionRef{id:DecisionId(id),revision:1},slot:0},
            missing,candidates:candidates.to_vec(),fixed:fixed.iter().copied().collect()}
    }
    #[test]
    fn narrow_lower_task_does_not_lose_its_only_actor_to_flexible_higher_task(){
        let rows=[req(1,1,&[10,11],&[]),req(2,1,&[10],&[])];
        let p=plan_free_stock(&rows,100);
        assert_eq!(p.assignments[&rows[0].demand],BTreeSet::from([11]));
        assert_eq!(p.assignments[&rows[1].demand],BTreeSet::from([10]));
        assert_eq!(p.relocated,1);
        assert!(!p.incomplete);
    }
    #[test]
    fn chained_relocation_never_reduces_an_earlier_task(){
        let rows=[req(1,1,&[10,11],&[]),req(2,1,&[11,12],&[]),req(3,1,&[10],&[])];
        let p=plan_free_stock(&rows,100);
        assert_eq!(p.assignments[&rows[0].demand],BTreeSet::from([11]));
        assert_eq!(p.assignments[&rows[1].demand],BTreeSet::from([12]));
        assert_eq!(p.assignments[&rows[2].demand],BTreeSet::from([10]));
        assert_eq!(p.relocated,2);
    }
    #[test]
    fn fixed_and_priority_are_not_overridden(){
        let rows=[req(1,2,&[10,11,12],&[10]),req(2,1,&[10],&[]),req(3,1,&[11],&[])];
        let p=plan_free_stock(&rows,100);
        assert_eq!(p.assignments[&rows[0].demand],BTreeSet::from([10,12]));
        assert!(!p.assignments.contains_key(&rows[1].demand));
        assert_eq!(p.assignments[&rows[2].demand],BTreeSet::from([11]));
        let impossible=[req(1,1,&[10],&[]),req(2,1,&[10],&[])];
        let p=plan_free_stock(&impossible,100);
        assert_eq!(p.assignments[&impossible[0].demand],BTreeSet::from([10]));
        assert!(!p.assignments.contains_key(&impossible[1].demand));
    }
    #[test]
    fn budget_or_duplicate_demands_never_create_ambiguous_assignments(){
        let rows=[req(1,1,&[10,11],&[]),req(2,1,&[10],&[])];
        let p=plan_free_stock(&rows,1);
        assert!(p.incomplete);
        assert_eq!(p.examined,1);
        assert_eq!(p.assignments[&rows[0].demand],BTreeSet::from([10]));
        assert!(plan_free_stock(&[req(1,1,&[10],&[]),req(1,1,&[11],&[])],100).assignments.is_empty());
    }
    #[test]
    fn bounded_and_deterministic_on_large_stock(){
        let ids:Vec<_>=(1..=200).collect();
        let rows=[req(1,200,&ids,&[])];
        let a=plan_free_stock(&rows,100_000);
        let b=plan_free_stock(&rows,100_000);
        assert_eq!(a.assignments,b.assignments);
        assert_eq!(a.examined,b.examined);
        assert!(a.incomplete);
        assert_eq!(a.assignments[&rows[0].demand].len(),128);
        let many:Vec<_>=(1..=65).map(|id|req(id,1,&[id],&[])).collect();
        let plan=plan_free_stock(&many,100_000);
        assert!(plan.incomplete);
        assert_eq!(plan.assignments.len(),64);
    }
    #[test]
    fn prefer_an_unclaimed_actor_before_relocating_another_row(){
        let rows=[req(1,1,&[10,11],&[]),req(2,1,&[10,12],&[])];
        let p=plan_free_stock(&rows,100);
        assert_eq!(p.assignments[&rows[0].demand],BTreeSet::from([10]));
        assert_eq!(p.assignments[&rows[1].demand],BTreeSet::from([12]));
        assert_eq!(p.relocated,0);
    }
}

/// Exact strategic selection supersedes a previous member even if its old
/// lease is still present. Only an explicitly open delivered-stock choice
/// may use current exact commitment or a matching paid-arrival witness.
pub fn selected_or_delivered(actor:ActorId,selected:Option<ActorId>,current:bool,arrival:bool)->bool{
    selected.map_or(current||arrival,|id|id==actor)
}

#[test]
fn exact_selected_actor_cannot_be_replaced_by_recovering_stock(){
    assert!(selected_or_delivered(9,Some(9),false,false));
    assert!(!selected_or_delivered(8,Some(9),true,true));
    assert!(selected_or_delivered(8,None,true,false));
    assert!(selected_or_delivered(8,None,false,true));
    assert!(!selected_or_delivered(8,None,false,false));
}
