//! L3 contract vocabulary. The host supplies legal, visible alternatives.
//! This module neither issues actions nor assigns other actors.
use std::collections::BTreeSet;
use crate::{ActorId, Tick, contracts::{DemandRef, EndReason, TaskId}};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    Minimal,
    Low,
    Moderate,
    High,
}

/// Keys may be rule-defined capabilities / objective categories, not just
/// pre-enumerated native target IDs. For example, a delegated local goal can
/// be "eligible public income asset in region", resolved via fresh facts.
/// The host still verifies that the concrete candidate is in that category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice<K: Ord> {
    Forbidden,
    Fixed(K),
    OneOf(BTreeSet<K>),
}

impl<K: Ord> Choice<K> {
    pub fn allows(&self, key: &K) -> bool {
        match self {
            Self::Forbidden => false,
            Self::Fixed(fixed) => fixed == key,
            Self::OneOf(keys) => keys.contains(key),
        }
    }
}

/// Every dimension is independent. Resource spending is a ceiling for the
/// entire assignment, NOT a grant of cash / other actors or a per-step budget.
/// A host must also validate the live scope, reservation and native legality.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delegation<A: Ord, M: Ord, G: Ord> {
    pub actions: Choice<A>,
    pub methods: Choice<M>,
    pub local_goals: Choice<G>,
    pub resource_limit: u64,
    pub risk_limit: Risk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    Action,
    Method,
    LocalGoal,
    Resource,
    Risk,
    Expired,
    WrongTask,
    StaleDemand,
    OutsideHostScope,
}

#[derive(Debug, Clone, Copy)]
pub struct Step<A, M, G> {
    pub action: A,
    pub method: M,
    pub local_goal: G,
    pub extra_cost: u64,
    pub risk: Risk,
}

impl<A: Ord, M: Ord, G: Ord> Delegation<A, M, G> {
    pub fn check(&self, step: &Step<A, M, G>, already_committed: u64) -> Result<(), Denial> {
        if !self.actions.allows(&step.action) { return Err(Denial::Action); }
        if !self.methods.allows(&step.method) { return Err(Denial::Method); }
        if !self.local_goals.allows(&step.local_goal) { return Err(Denial::LocalGoal); }
        if already_committed.checked_add(step.extra_cost)
            .is_none_or(|total| total > self.resource_limit) { return Err(Denial::Resource); }
        if step.risk > self.risk_limit { return Err(Denial::Risk); }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackTrigger {
    Satisfied,
    TargetChanged,
    Blocked,
    Unconfirmed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fallback<G> {
    pub trigger: FallbackTrigger,
    pub local_goal: G,
}

/// The generic goal is the upper layer's success criterion, not a native
/// click. A step plan is internal to this one active assignment.
#[derive(Debug, Clone)]
pub struct TaskContract<A: Ord, M: Ord, G: Ord> {
    pub id: TaskId,
    pub demand: DemandRef,
    pub actor: ActorId,
    pub objective: G,
    pub expires_at: Option<Tick>,
    pub delegation: Delegation<A, M, G>,
    pub fallback: Vec<Fallback<G>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Continuation<'a, G> {
    Candidate(&'a G),
    /// Host decides the standard default (guard, safe wait, etc.).
    DefaultDuty,
    ReportBlocked,
    RetireActor,
}

impl<A: Ord, M: Ord, G: Ord> TaskContract<A, M, G> {
    pub fn check_step(&self, now: Tick, active: TaskId, current_demand: Option<DemandRef>,
                      scoped: bool, step: &Step<A, M, G>, committed: u64) -> Result<(), Denial> {
        if active != self.id { return Err(Denial::WrongTask); }
        if current_demand != Some(self.demand) { return Err(Denial::StaleDemand); }
        if !scoped { return Err(Denial::OutsideHostScope); }
        if self.expires_at.is_some_and(|until| now >= until) { return Err(Denial::Expired); }
        self.delegation.check(step, committed)
    }

    /// A suggestion for L2 to validate/reserve, never a new assignment.
    /// An unobserved outcome is not promoted to success. Scope release is
    /// not permission to move a unit back to base.
    pub fn continuation(&self, now: Tick, reason: EndReason, alive_and_scoped: bool,
                        current_demand: Option<DemandRef>, mut eligible: impl FnMut(&G) -> bool) -> Continuation<'_, G> {
        if !alive_and_scoped || matches!(reason, EndReason::ActorUnavailable | EndReason::ScopeReleased) {
            return Continuation::RetireActor;
        }
        if current_demand != Some(self.demand) || self.expires_at.is_some_and(|until| now >= until) {
            return Continuation::DefaultDuty;
        }
        let trigger = match reason {
            EndReason::EffectObserved => FallbackTrigger::Satisfied,
            EndReason::TargetChanged => FallbackTrigger::TargetChanged,
            EndReason::NoProgress | EndReason::RefusalsExhausted | EndReason::SafetyBlocked => FallbackTrigger::Blocked,
            EndReason::Unconfirmed => FallbackTrigger::Unconfirmed,
            EndReason::Released | EndReason::Superseded | EndReason::Transferred => return Continuation::DefaultDuty,
            EndReason::ActorUnavailable | EndReason::ScopeReleased => return Continuation::RetireActor,
        };
        if let Some(fallback) = self.fallback.iter().find(|f|
            f.trigger == trigger && self.delegation.local_goals.allows(&f.local_goal) && eligible(&f.local_goal))
        {
            return Continuation::Candidate(&fallback.local_goal);
        }
        match trigger {
            FallbackTrigger::Blocked | FallbackTrigger::Unconfirmed => Continuation::ReportBlocked,
            _ => Continuation::DefaultDuty,
        }
    }
}

/// An individual expresses its missing capability, not a list of actors it
/// will commandeer. The parent task ID is used to reject stale solicitations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssistanceRequest<K, R> {
    pub actor: ActorId,
    pub task: TaskId,
    pub demand: DemandRef,
    pub capability: K,
    pub quantity: u32,
    pub reason: R,
    pub estimated_cost: u64,
    pub needed_by: Option<Tick>,
}

/// Resolution is made by L2 using existing policy, never by the asking actor.
/// Missing information is not authority to steal a reserved actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssistanceBoundary {
    WithinDelegation,
    NeedStrategicChoice,
    NeedPlayerAuthorization,
    UnknownAuthority,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssistanceResolution {
    Coordinate,
    DeferAndReport,
    AskL1,
    AskPlayer,
}

pub fn resolve_assistance(boundary: AssistanceBoundary, resources_available: bool) -> AssistanceResolution {
    match boundary {
        AssistanceBoundary::WithinDelegation if resources_available => AssistanceResolution::Coordinate,
        AssistanceBoundary::WithinDelegation => AssistanceResolution::DeferAndReport,
        AssistanceBoundary::NeedStrategicChoice | AssistanceBoundary::UnknownAuthority => AssistanceResolution::AskL1,
        AssistanceBoundary::NeedPlayerAuthorization => AssistanceResolution::AskPlayer,
    }
}
