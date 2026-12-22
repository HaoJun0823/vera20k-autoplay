//! L1 mandates and L2 procurement are separate owners. L2 receives only a
//! shared reference to L1's register. A demand does not authorize production
//! unless its explicit allowance says so. No host types or native commands.
use std::collections::{BTreeMap, BTreeSet};

use crate::{ActorId, Tick, budget::Budget, contracts::{DecisionId, DecisionRef, DemandRef, PurchaseId}, history::History};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    ImmediateTask,
    Economy,
    AssetControl,
    Defense,
    StrategicReserve,
    Recovery,
}

/// Maximum number and total quoted cost of new purchase approvals in this
/// revision. Not a reserve of real cash. Includes failed approvals until L1
/// revises its mandate; never silently extend authorization on a retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PurchaseAllowance {
    pub quantity: u32,
    pub total_cost: u64,
}

/// K is a host-projected requirement key (e.g. exact product + theater).
/// Host qualification, location, timing and availability must be checked
/// before reporting any stock as usable. This is a discrete delivery model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Requirement<K> {
    pub slot: u32,
    pub key: K,
    pub threshold: u32,
    pub deadline: Option<Tick>,
    pub purpose: Purpose,
    pub production: Option<PurchaseAllowance>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionCause {
    PlayerIntent,
    StrategicChoice,
    ChangedEvidence,
    ResourceConflict,
    AuthorizationChanged,
    GoalSatisfied,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecisionEvent<K> {
    Published { decision: DecisionRef, predecessor: Option<DecisionRef>,
        cause: DecisionCause, requirements: Vec<Requirement<K>> },
    Revoked { decision: DecisionRef, cause: DecisionCause },
    /// A current L1 portfolio can suspend or resume the *unused* ceiling
    /// without revoking the independent stock obligation.
    PurchaseAvailability { demand: DemandRef, enabled: bool },
}

#[derive(Debug)]
struct Decision<K> {
    id: DecisionRef,
    requirements: BTreeMap<u32, Requirement<K>>,
    // The published ceiling and L2 approval usage remain revision-bound.
    // Suspension masks spending rights; it never resets those counters.
    purchase_suspended: BTreeSet<u32>,
    // Only the immediate predecessor and unchanged stock semantics. Not a
    // live mandate, an allocation, or permission to execute under old rights.
    stock_continuity: Option<(DecisionRef, BTreeSet<u32>)>,
    quota_work: BTreeMap<u32, crate::operation::QuotaWork>,
}

/// Owned by L1. Give L2 &Mandates, never &mut Mandates. Decision IDs are
/// allocated here; removal cannot make a stale revision valid again.
#[derive(Debug)]
pub struct Mandates<K> {
    next: u64,
    active: BTreeMap<DecisionId, Decision<K>>,
    history: History<DecisionEvent<K>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidRequirement,
    StaleDecision,
    Exhausted,
    Unauthorized,
    WrongProduct,
    AlreadyReserved,
    NotNeeded,
    UnallocatedSupply,
    AllowanceExceeded,
    NoFunds,
    UnknownPurchase,
    WrongState,
    WrongReceipt,
}

impl<K: Copy + Ord> Mandates<K> {
    pub fn new(history_capacity: usize) -> Self {
        Self { next: 1, active: BTreeMap::new(), history: History::new(history_capacity) }
    }

    fn validate(now: Tick, requirements: &[Requirement<K>]) -> Result<BTreeMap<u32, Requirement<K>>, Error> {
        if requirements.is_empty() { return Err(Error::InvalidRequirement); }
        let mut rows = BTreeMap::new();
        for row in requirements {
            if row.threshold == 0 || row.deadline.is_some_and(|at| at <= now)
                || row.production.is_some_and(|p| p.quantity == 0)
                || rows.insert(row.slot, *row).is_some() {
                return Err(Error::InvalidRequirement);
            }
        }
        Ok(rows)
    }

    pub fn publish(&mut self, now: Tick, cause: DecisionCause,
                   requirements: &[Requirement<K>]) -> Result<DecisionRef, Error> {
        let rows = Self::validate(now, requirements)?;
        let id = DecisionRef { id: DecisionId(self.next), revision: 1 };
        self.next = self.next.checked_add(1).ok_or(Error::Exhausted)?;
        self.active.insert(id.id, Decision { id, requirements: rows, purchase_suspended: BTreeSet::new(), stock_continuity: None, quota_work:BTreeMap::new() });
        self.history.record(now, DecisionEvent::Published { decision: id, predecessor: None,
            cause, requirements: requirements.to_vec() });
        Ok(id)
    }

    pub fn revise(&mut self, now: Tick, previous: DecisionRef, cause: DecisionCause,
                  requirements: &[Requirement<K>]) -> Result<DecisionRef, Error> {
        let old = self.active.get(&previous.id).filter(|d| d.id == previous)
            .ok_or(Error::StaleDecision)?;
        let rows = Self::validate(now, requirements)?;
        let id = DecisionRef { revision: previous.revision.checked_add(1).ok_or(Error::Exhausted)?, ..previous };
        // An explicit evidence revision may change the required count or
        // purchasing tranche while leaving the existing stock work compatible.
        // Never infer continuity after authority/conflict/strategic changes.
        let stock_continuity = (cause == DecisionCause::ChangedEvidence).then(|| {
            let slots = rows.iter().filter_map(|(&slot, next)| {
                let prior = old.requirements.get(&slot)?;
                (prior.key == next.key && prior.purpose == next.purpose
                    && prior.deadline == next.deadline
                    && prior.deadline.is_none_or(|until| now < until)).then_some(slot)
            }).collect();
            (previous, slots)
        });
        self.active.insert(id.id, Decision { id, requirements: rows, purchase_suspended: BTreeSet::new(), stock_continuity, quota_work:BTreeMap::new() });
        self.history.record(now, DecisionEvent::Published { decision: id, predecessor: Some(previous),
            cause, requirements: requirements.to_vec() });
        Ok(id)
    }

    pub fn revoke(&mut self, now: Tick, expected: DecisionRef, cause: DecisionCause) -> Result<(), Error> {
        if !self.active.get(&expected.id).is_some_and(|d| d.id == expected) {
            return Err(Error::StaleDecision);
        }
        self.active.remove(&expected.id);
        self.history.record(now, DecisionEvent::Revoked { decision: expected, cause });
        Ok(())
    }

    pub fn requirement(&self, now: Tick, demand: DemandRef) -> Option<Requirement<K>> {
        let decision = self.active.get(&demand.decision.id)?;
        if decision.id != demand.decision { return None; }
        let mut row = *decision.requirements.get(&demand.slot)?;
        if decision.purchase_suspended.contains(&demand.slot) { row.production = None; }
        row.deadline.is_none_or(|until| now < until).then_some(row)
    }

    /// L1 only: gate the existing exact purchase ceiling on the latest
    /// portfolio selection. No new authorization, lease, deadline or
    /// approval counter is created. Already admitted work remains settleable.
    pub(crate) fn set_purchase_enabled(&mut self, now: Tick, demand: DemandRef,
                                       enabled: bool) -> Result<(), Error> {
        let decision = self.active.get_mut(&demand.decision.id)
            .filter(|d| d.id == demand.decision).ok_or(Error::StaleDecision)?;
        let row = decision.requirements.get(&demand.slot).ok_or(Error::InvalidRequirement)?;
        if row.deadline.is_some_and(|until| now >= until) { return Err(Error::StaleDecision); }
        if row.production.is_none() { return Ok(()); }
        let changed = if enabled { decision.purchase_suspended.remove(&demand.slot) }
            else { decision.purchase_suspended.insert(demand.slot) };
        if changed { self.history.record(now, DecisionEvent::PurchaseAvailability { demand, enabled }); }
        Ok(())
    }

    /// A narrow, direct lineage witness for stock continuity, never old
    /// authorization. Consumers must separately qualify actors, allocate
    /// stock and enforce the exact new lease. Missing/skipped/revoked
    /// revisions and changed deadline/key/purpose fail closed.
    pub fn stock_continues(&self, now: Tick, previous: DemandRef, next: DemandRef) -> bool {
        previous.slot == next.slot && self.requirement(now, next).is_some()
            && self.active.get(&next.decision.id).and_then(|d| d.stock_continuity.as_ref())
                .is_some_and(|(prior, slots)| *prior == previous.decision && slots.contains(&next.slot))
    }

    /// L1's differential roster decision, never a permission to use a stale lease.
    pub(crate) fn mark_quota_work(&mut self,now:Tick,previous:DemandRef,next:DemandRef,
        work:crate::operation::QuotaWork){
        if work.prefers_delta()&&self.stock_continues(now,previous,next){
            if let Some(d)=self.active.get_mut(&next.decision.id){d.quota_work.insert(next.slot,work);}
        }
    }
    pub fn quota_work(&self,now:Tick,previous:DemandRef,next:DemandRef)
        ->Option<crate::operation::QuotaWork>{
        if !self.stock_continues(now,previous,next){return None;}
        self.active.get(&next.decision.id)?.quota_work.get(&next.slot).copied()
    }

    pub fn history(&self) -> &History<DecisionEvent<K>> { &self.history }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub threshold: u32,
    pub usable: u32,
    /// Qualified, currently free actors not yet reserved to this demand.
    /// These can reduce a gap only after actual allocation.
    pub unallocated: u32,
    /// Pending proposals / admitted / executing purchases. Never actual stock.
    pub pending: u32,
}
impl Progress {
    pub fn actual_gap(self) -> u32 { self.threshold.saturating_sub(self.usable) }
    pub fn procurement_gap(self) -> u32 { self.actual_gap().saturating_sub(self.pending) }
    pub fn surplus(self) -> u32 { self.usable.saturating_sub(self.threshold) }
}

/// Host receipt token, scoped to this organization's lifetime. The adapter
/// binds the exact proposal and issue tick, not just a matching product type.
/// Admission IDs must increase in admission order; later execution/terminal
/// messages may be out of order. This avoids an unbounded receipt tombstone set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Attempt {
    pub id: u64,
    pub issued_at: Tick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PurchaseState {
    Proposed,
    Admitted(Attempt),
    Executing(Attempt),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Purchase<K> {
    pub id: PurchaseId,
    pub origin: DemandRef,
    pub beneficiary: DemandRef,
    pub key: K,
    pub quoted_cost: i32,
    pub proposed_at: Tick,
    pub state: PurchaseState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PurchaseOutcome {
    ProposalRefused,
    NativeRefused,
    Delivered(ActorId),
    Canceled,
    Unconfirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StockRelease {
    Reassigned,
    NoLongerUsable,
    MandateEnded,
    ScopeReleased,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StockLease {
    pub id: u64,
    pub actor: ActorId,
    pub demand: DemandRef,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event<K> {
    StockReserved(StockLease),
    StockReleased { lease: StockLease, reason: StockRelease },
    Proposed(Purchase<K>),
    Admitted(Purchase<K>),
    Executing(Purchase<K>),
    Transferred { purchase: Purchase<K>, from: DemandRef },
    Ended { purchase: Purchase<K>, outcome: PurchaseOutcome },
}

/// One L2 owner. Native wallets and production lines are not replicated.
/// Tickets represent organizational commitments, not native queue state.
/// An old revision's pending purchase remains settleable even when it can no
/// longer satisfy the current demand. Host confirms cancellations explicitly.
#[derive(Debug)]
pub struct DemandBook<K> {
    next: u64,
    next_stock: u64,
    stock: BTreeMap<ActorId, StockLease>,
    purchases: BTreeMap<PurchaseId, Purchase<K>>,
    pending: BTreeMap<DemandRef, u32>,
    // The adapter supplies admissions in allocation order, as the native
    // board does. Executions and terminal outcomes may arrive out of order.
    last_admission: Option<u64>,
    approved: BTreeMap<DemandRef, (u32, u64)>,
    history: History<Event<K>>,
}

impl<K: Copy + Ord> DemandBook<K> {
    pub fn new(history_capacity: usize) -> Self {
        Self { next: 1, next_stock: 1, stock: BTreeMap::new(), purchases: BTreeMap::new(),
            pending: BTreeMap::new(), last_admission: None, approved: BTreeMap::new(),
            history: History::new(history_capacity) }
    }

    pub fn history(&self) -> &History<Event<K>> { &self.history }
    pub fn stock_leases(&self) -> impl Iterator<Item = StockLease> + '_ { self.stock.values().copied() }
    pub fn approved_usage(&self, demand: DemandRef) -> (u32,u64) {
        self.approved.get(&demand).copied().unwrap_or_default()
    }
    pub fn stock_lease(&self, actor: ActorId) -> Option<StockLease> { self.stock.get(&actor).copied() }
    pub fn stock_owner(&self, actor: ActorId) -> Option<DemandRef> { self.stock_lease(actor).map(|l| l.demand) }
    /// Recovery stock is neither ready stock nor pending production.
    /// Count only exact still-owned lease identities from the host's
    /// current recovery observations. A recall/rebind invalidates the
    /// old donor's held contribution immediately.
    pub fn held_count(&self,demand:DemandRef,held:&BTreeMap<ActorId,StockLease>)->u32{
        held.iter().filter(|(actor,lease)|**actor==lease.actor&&lease.demand==demand
            &&self.stock_lease(**actor)==Some(**lease)).count().min(u32::MAX as usize) as u32
    }

    pub fn purchase(&self, id: PurchaseId) -> Option<Purchase<K>> { self.purchases.get(&id).copied() }
    pub fn outstanding(&self) -> impl Iterator<Item = Purchase<K>> + '_ {
        self.purchases.values().copied()
    }

    /// Invoke on actual mandate/scope changes, not for every L3 step. The
    /// caller separately releases stock when host observations invalidate it.
    /// Expired or superseded purchases intentionally remain unsettled.
    pub fn reconcile_mandates(&mut self, now: Tick, mandates: &Mandates<K>) {
        let old: Vec<_> = self.stock.values().copied().filter(|lease|
            mandates.requirement(now, lease.demand).is_none()).collect();
        for lease in old { self.release_stock(now, lease, StockRelease::MandateEnded); }
        self.approved.retain(|demand, _| mandates.requirement(now, *demand).is_some());
    }

    /// The host provides the actual qualified product key, orderable scope
    /// and usability. No other task may claim the same actor as its stock.
    pub fn reserve_stock(&mut self, now: Tick, mandates: &Mandates<K>, demand: DemandRef,
                         actor: ActorId, key: K, usable: bool) -> Result<StockLease, Error> {
        let row = mandates.requirement(now, demand).ok_or(Error::Unauthorized)?;
        if !usable { return Err(Error::Unauthorized); }
        if key != row.key { return Err(Error::WrongProduct); }
        if let Some(old) = self.stock_lease(actor) {
            return if old.demand == demand { Ok(old) } else { Err(Error::AlreadyReserved) };
        }
        let lease = StockLease { id: self.next_stock, actor, demand };
        self.next_stock = self.next_stock.checked_add(1).ok_or(Error::Exhausted)?;
        self.stock.insert(actor, lease);
        self.history.record(now, Event::StockReserved(lease));
        Ok(lease)
    }

    /// L2 commits an authorized change of physical ownership atomically.
    /// Host is responsible for recall permission and interruptibility.
    /// Invalid/stale target, old lease or counter exhaustion never drops
    /// the donor. No native command or purchase is implied.
    pub fn reassign_stock(&mut self,now:Tick,mandates:&Mandates<K>,expected:StockLease,
        to:DemandRef,key:K,qualified:bool)->Result<StockLease,Error>{
        if !qualified||mandates.requirement(now,expected.demand).is_none(){return Err(Error::Unauthorized);}
        let row=mandates.requirement(now,to).ok_or(Error::Unauthorized)?;
        if row.key!=key{return Err(Error::WrongProduct);}
        if self.stock_lease(expected.actor)!=Some(expected){return Err(Error::WrongReceipt);}
        if to==expected.demand{return Ok(expected);}
        let lease=StockLease{id:self.next_stock,actor:expected.actor,demand:to};
        let next=self.next_stock.checked_add(1).ok_or(Error::Exhausted)?;
        self.stock.insert(expected.actor,lease);
        self.next_stock=next;
        self.history.record(now,Event::StockReleased{lease:expected,reason:StockRelease::Reassigned});
        self.history.record(now,Event::StockReserved(lease));
        Ok(lease)
    }

    pub fn release_stock(&mut self, now: Tick, expected: StockLease, reason: StockRelease) -> bool {
        if self.stock_lease(expected.actor) != Some(expected) { return false; }
        self.stock.remove(&expected.actor);
        self.history.record(now, Event::StockReleased { lease: expected, reason });
        true
    }

    /// The complete set of currently eligible actor IDs from the owner/host
    /// for this requirement, including free candidates. Intersect with
    /// reservations; a vanished, reserved elsewhere or unready unit cannot
    /// count as delivered stock.
    pub fn progress(&self, now: Tick, mandates: &Mandates<K>, demand: DemandRef,
                    usable: &BTreeSet<ActorId>) -> Result<Progress, Error> {
        let row = mandates.requirement(now, demand).ok_or(Error::Unauthorized)?;
        let (mut count,mut free)=(0u32,0u32);
        for &actor in usable {
            match self.stock_owner(actor) {
                Some(owner) if owner==demand => count=count.saturating_add(1),
                None => free=free.saturating_add(1),
                _ => {}
            }
        }
        Ok(Progress { threshold: row.threshold, usable: count, unallocated: free,
            pending: self.pending.get(&demand).copied().unwrap_or(0) })
    }

    /// Exactly one purchase approval. The shared per-think budget must be
    /// passed before submitting the native command. No projected income is
    /// spendable. A failed native request is not a delivery; the next think
    /// rebuilds its budget from the authoritative native debt and balance.
    pub fn propose_purchase(&mut self, now: Tick, mandates: &Mandates<K>, demand: DemandRef,
                            usable: &BTreeSet<ActorId>, key: K, cost: i32,
                            production_scoped: bool, budget: &mut Budget) -> Result<PurchaseId, Error> {
        let row = mandates.requirement(now, demand).ok_or(Error::Unauthorized)?;
        if !production_scoped { return Err(Error::Unauthorized); }
        let allowance = row.production.ok_or(Error::Unauthorized)?;
        if row.key != key { return Err(Error::WrongProduct); }
        if cost < 0 { return Err(Error::InvalidRequirement); }
        let progress=self.progress(now, mandates, demand, usable)?;
        if progress.procurement_gap() == 0 { return Err(Error::NotNeeded); }
        // Resolve genuinely available stock before spending. Stock reserved
        // elsewhere cannot be appropriated to satisfy this check.
        if progress.unallocated > 0 { return Err(Error::UnallocatedSupply); }
        let (quantity, spent) = self.approved.get(&demand).copied().unwrap_or_default();
        let quantity = quantity.checked_add(1).ok_or(Error::AllowanceExceeded)?;
        let spent = spent.checked_add(cost as u64).ok_or(Error::AllowanceExceeded)?;
        if quantity > allowance.quantity || spent > allowance.total_cost {
            return Err(Error::AllowanceExceeded);
        }
        let id = PurchaseId(self.next);
        let next = self.next.checked_add(1).ok_or(Error::Exhausted)?;
        if !budget.try_commit(cost) { return Err(Error::NoFunds); }
        self.next = next;
        self.approved.insert(demand, (quantity, spent));
        let purchase = Purchase { id, origin: demand, beneficiary: demand, key, quoted_cost: cost,
            proposed_at: now, state: PurchaseState::Proposed };
        self.purchases.insert(id, purchase);
        *self.pending.entry(demand).or_default() += 1;
        self.history.record(now, Event::Proposed(purchase));
        Ok(id)
    }

    pub fn admit(&mut self, now: Tick, id: PurchaseId, attempt: Attempt) -> Result<(), Error> {
        let purchase = self.purchases.get_mut(&id).ok_or(Error::UnknownPurchase)?;
        if purchase.state != PurchaseState::Proposed { return Err(Error::WrongState); }
        if attempt.issued_at != purchase.proposed_at || now < attempt.issued_at
            || self.last_admission.is_some_and(|last| attempt.id <= last) { return Err(Error::WrongReceipt); }
        purchase.state = PurchaseState::Admitted(attempt);
        self.last_admission = Some(attempt.id);
        self.history.record(now, Event::Admitted(*purchase));
        Ok(())
    }

    pub fn executed(&mut self, now: Tick, id: PurchaseId, attempt: Attempt) -> Result<(), Error> {
        let purchase = self.purchases.get_mut(&id).ok_or(Error::UnknownPurchase)?;
        if purchase.state != PurchaseState::Admitted(attempt) || now < attempt.issued_at {
            return Err(Error::WrongReceipt);
        }
        purchase.state = PurchaseState::Executing(attempt);
        self.history.record(now, Event::Executing(*purchase));
        Ok(())
    }

    fn remove_pending(&mut self, demand: DemandRef) {
        if let Some(count) = self.pending.get_mut(&demand) {
            *count -= 1;
            if *count == 0 { self.pending.remove(&demand); }
        }
    }

    /// Move an actual in-flight product to a compatible active requirement.
    /// The old purchase origin and cost are unchanged. No new money spent.
    /// A new revision never implicitly inherits resources or changes history.
    pub fn transfer(&mut self, now: Tick, mandates: &Mandates<K>, id: PurchaseId,
                    to: DemandRef, usable: &BTreeSet<ActorId>, transfer_scoped: bool) -> Result<(), Error> {
        if !transfer_scoped { return Err(Error::Unauthorized); }
        let purchase = self.purchase(id).ok_or(Error::UnknownPurchase)?;
        if !matches!(purchase.state, PurchaseState::Executing(_)) { return Err(Error::WrongState); }
        let row = mandates.requirement(now, to).ok_or(Error::Unauthorized)?;
        if row.key != purchase.key { return Err(Error::WrongProduct); }
        if purchase.beneficiary == to { return Ok(()); }
        // Do not take resources from a still-valid commitment. L1 must revise
        // or revoke it first (future delegated transfer policy can extend this).
        if mandates.requirement(now, purchase.beneficiary).is_some() { return Err(Error::AlreadyReserved); }
        if self.progress(now, mandates, to, usable)?.procurement_gap() == 0 { return Err(Error::NotNeeded); }
        self.remove_pending(purchase.beneficiary);
        *self.pending.entry(to).or_default() += 1;
        let updated = Purchase { beneficiary: to, ..purchase };
        self.purchases.insert(id, updated);
        self.history.record(now, Event::Transferred { purchase: updated, from: purchase.beneficiary });
        Ok(())
    }

    /// Exact terminal settlement. Never turn a request/receipt into usable
    /// stock. A delivered actor must separately be qualified, visible and
    /// reserved against a still-active requirement. Late results only close
    /// their old ticket, not revive its decision or create a new mandate.
    pub fn finish(&mut self, now: Tick, id: PurchaseId, attempt: Option<Attempt>,
                  outcome: PurchaseOutcome) -> Result<Purchase<K>, Error> {
        let purchase = self.purchase(id).ok_or(Error::UnknownPurchase)?;
        if now < purchase.proposed_at { return Err(Error::WrongReceipt); }
        let valid = match (purchase.state, outcome) {
            (PurchaseState::Proposed, PurchaseOutcome::ProposalRefused | PurchaseOutcome::Unconfirmed) => attempt.is_none(),
            (PurchaseState::Admitted(a), PurchaseOutcome::NativeRefused | PurchaseOutcome::Canceled | PurchaseOutcome::Unconfirmed) => attempt == Some(a),
            (PurchaseState::Executing(a), PurchaseOutcome::Delivered(_) | PurchaseOutcome::Canceled | PurchaseOutcome::Unconfirmed) => attempt == Some(a),
            _ => false,
        };
        if !valid { return Err(Error::WrongReceipt); }
        self.purchases.remove(&id);
        self.remove_pending(purchase.beneficiary);
        self.history.record(now, Event::Ended { purchase, outcome });
        Ok(purchase)
    }
}
