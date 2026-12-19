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
