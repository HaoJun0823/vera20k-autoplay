//! Dispatch feedback contracts, adapted from the existing native attempt ledger.
//! A successful dispatch is not completion of a task, delivery of a product,
//! or proof of a lasting effect. The host owns all identity allocation.
use crate::Tick;

/// Opaque attempt identifier allocated by the host for one feedback lifetime.
/// Not an actor, task, or authority token; not globally unique across sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct AttemptId(pub u64);

/// Actual native dispatch outcome, not a queue admission result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionStatus {
    Applied,
    Refused,
}

/// Read-only dispatch projection within an already established owner/session
/// scope. Product identifiers are opaque and valid only in that scope.
/// Neither this value nor any of its fields grants action authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DispatchObservation {
    pub attempt: AttemptId,
    pub issued_at: Tick,
    pub executed_at: Tick,
    pub authority_generation: u64,
    pub status: ExecutionStatus,
    pub product: Option<u64>,
}

impl DispatchObservation {
    /// The caller must have already scoped the receipt to its owner and
    /// feedback lifetime. This compares generations, not identities or epochs.
    pub fn is_current_authority(&self, generation: u64) -> bool {
        self.authority_generation == generation
    }

    /// The exact product reported by an applied dispatch, if known.
    /// This is a binding to a native product, not evidence of delivery.
    pub fn applied_product(&self) -> Option<u64> {
        match self.status {
            ExecutionStatus::Applied => self.product,
            ExecutionStatus::Refused => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(status: ExecutionStatus, product: Option<u64>) -> DispatchObservation {
        DispatchObservation {
            attempt: AttemptId(7),
            issued_at: 10,
            executed_at: 11,
            authority_generation: 3,
            status,
            product,
        }
    }

    #[test]
    fn product_binding_requires_applied_dispatch_and_exact_product() {
        for status in [ExecutionStatus::Applied, ExecutionStatus::Refused] {
            for product in [None, Some(0), Some(9), Some(u64::MAX)] {
                let receipt = sample(status, product);
                let expected = if status == ExecutionStatus::Applied { product } else { None };
                assert_eq!(receipt.applied_product(), expected);
            }
        }
    }

    #[test]
    fn authority_generation_is_exact_not_a_freshness_heuristic() {
        for generation in [0, 2, 3, 4, u64::MAX] {
            assert_eq!(
                sample(ExecutionStatus::Applied, Some(9)).is_current_authority(generation),
                generation == 3,
            );
        }
    }
}
