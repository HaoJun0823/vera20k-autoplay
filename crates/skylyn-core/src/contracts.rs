//! L0: portable identity and proposal vocabulary.

pub type ActorId = u64;
pub type Tick = u64;

/// Purpose of an optional capital investment. Recovery steps remain
/// independently essential and may preempt all of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProjectKind {
    ContinuitySupport,
    BackupYard,
    CrossUnit,
    CrossFacility,
}

/// A quote is not a command. The key is deliberately generic (a portable
/// catalog key on another host); neither product price nor feasibility is
/// inferred by the kernel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quote<K> {
    pub kind: ProjectKind,
    pub key: K,
    pub price: i32,
    pub operating_floor: i32,
    pub priority: u16,
}
impl<K> Quote<K> {
    pub fn funding_target(&self) -> i32 {
        self.price.saturating_add(self.operating_floor.max(0))
    }
}

/// These identities are local to one organization lifetime. A host restores
/// the organization together with its counters, or starts a new lifetime.
/// Native actor identity is host-projected, never obtained by this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DecisionId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DecisionRef {
    pub id: DecisionId,
    pub revision: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DemandRef {
    pub decision: DecisionRef,
    pub slot: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TaskId(pub u64);

/// Local actor work lineage, distinct from the exact revocable Duty binding.
/// This is not an organization Task or an authority token. Allocated from
/// the first unique binding identity; never used to admit native actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MissionId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PurchaseId(pub u64);

/// Never wrap or reuse a task identity, including a rejected proposal.
#[derive(Debug)]
pub struct TaskIds {
    next: u64,
}

impl Default for TaskIds {
    fn default() -> Self { Self { next: 1 } }
}

impl TaskIds {
    pub fn allocate(&mut self) -> Option<TaskId> {
        let id = TaskId(self.next);
        self.next = self.next.checked_add(1)?;
        Some(id)
    }
}

/// Observations are not proof of actor causality.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    EffectObserved,
    ActorUnavailable,
    ScopeReleased,
    TargetChanged,
    Unconfirmed,
    NoProgress,
    RefusalsExhausted,
    SafetyBlocked,
    /// Explicit old-owner release with no more specific observation.
    Released,
    Superseded,
    Transferred,
}
