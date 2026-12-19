//! Shared task identity and organization history, independent of the native
//! execution/proposal protocol. Only the owner commits these transitions.
use crate::{ActorId, Tick, contracts::{DemandRef, EndReason, TaskId}};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Explicit L1 mandate. AP029 does not manufacture these for old policy.
    Demand(DemandRef),
    LegacyUnattributed,
}

/// T carries small host-projected facts identifying the task, not a native
/// object pointer or a command. History retains the before/after identities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskRecord<T> {
    pub id: TaskId,
    pub actor: ActorId,
    pub origin: Origin,
    pub assigned_at: Tick,
    pub detail: T,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskEvent<T> {
    Assigned(TaskRecord<T>),
    Replaced { previous: TaskRecord<T>, successor: TaskRecord<T> },
    /// An explicit local adjustment under the same assignment identity.
    Adjusted { previous: TaskRecord<T>, current: TaskRecord<T> },
    Retired { task: TaskRecord<T>, reason: EndReason },
    /// A staged replacement was not accepted. The preceding commitment, if
    /// any, did not end on account of this provisional native proposal.
    ProposalRejected { previous: Option<TaskRecord<T>>, proposed: Option<TaskRecord<T>> },
}

impl<T: Copy + PartialEq> TaskEvent<T> {
    /// Only committed changes create lifecycle events. A reissued native
    /// request is not a new assignment. An explicit local adjustment is
    /// distinguishable from a replacement.
    pub fn committed(previous: Option<TaskRecord<T>>, next: Option<TaskRecord<T>>,
                     removal: EndReason) -> Option<Self> {
        match (previous, next) {
            (None, Some(task)) => Some(Self::Assigned(task)),
            (Some(task), None) => Some(Self::Retired { task, reason: removal }),
            (Some(previous), Some(successor)) if previous.id != successor.id =>
                Some(Self::Replaced { previous, successor }),
            (Some(previous), Some(current)) if previous.detail != current.detail =>
                Some(Self::Adjusted { previous, current }),
            _ => None,
        }
    }
}
