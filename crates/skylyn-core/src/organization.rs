//! Small, active organization primitives, not a second task ledger.
//! The host supplies exact observed actor identities and owns task transitions,
//! authorization, resource routing and native handoff. Identity namespaces
//! are local to their respective organization lifetimes.
use alloc::collections::BTreeSet;

/// Identity of an existing task instance within one owning ledger lifetime.
/// Not a native actor ID, a command attempt, or an authorization token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TaskId(pub u64);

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

/// Counts distinct physical deliveries for a single existing commitment.
/// The caller verifies native product lineage and completed handoff before
/// recording delivery. This book cannot create orders or allocate actors.
/// A lost undelivered holder frees capacity; it never counts as delivery.
#[derive(Debug)]
pub struct DeliveryProgress {
    requested: usize,
    held: BTreeSet<u64>,
    delivered: BTreeSet<u64>,
}
impl DeliveryProgress {
    pub fn new(requested: usize) -> Self {
        Self { requested, held: BTreeSet::new(), delivered: BTreeSet::new() }
    }
    pub fn remaining(&self) -> usize { self.requested.saturating_sub(self.delivered.len()) }
    pub fn delivered(&self) -> usize { self.delivered.len() }
    pub fn observe_holder(&mut self, actor: u64) -> bool {
        if self.held.len() >= self.remaining() || self.delivered.contains(&actor) { return false; }
        self.held.insert(actor)
    }
    pub fn lose_holder(&mut self, actor: u64) { self.held.remove(&actor); }
    pub fn observe_delivery(&mut self, actor: u64) -> bool {
        self.held.remove(&actor) && self.delivered.insert(actor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_identity_never_reuses_rejected_or_exhausted_allocations() {
        let mut ids = TaskIds::default();
        assert_eq!(ids.allocate(), Some(TaskId(1)));
        let rejected = ids.allocate();
        assert_eq!(rejected, Some(TaskId(2)));
        assert_eq!(ids.allocate(), Some(TaskId(3)));
        let mut near_end = TaskIds { next: u64::MAX - 1 };
        assert_eq!(near_end.allocate(), Some(TaskId(u64::MAX - 1)));
        assert_eq!(near_end.allocate(), None);
        assert_eq!(near_end.allocate(), None);
    }

    #[test]
    fn lost_holder_frees_capacity_without_counting_as_delivery() {
        let mut book = DeliveryProgress::new(2);
        assert!(book.observe_holder(7));
        assert!(book.observe_holder(8));
        assert!(!book.observe_holder(9));
        book.lose_holder(7);
        assert_eq!(book.remaining(), 2);
        assert_eq!(book.delivered(), 0);
        assert!(!book.observe_delivery(7));
        assert!(book.observe_holder(9));
        assert!(book.observe_delivery(8));
        assert!(!book.observe_delivery(8));
        assert!(!book.observe_holder(8));
        assert!(book.observe_delivery(9));
        assert_eq!(book.delivered(), 2);
        assert_eq!(book.remaining(), 0);
        assert!(!book.observe_holder(7));
    }

    #[test]
    fn zero_quantity_and_unknown_deliveries_cannot_create_credit() {
        let mut book = DeliveryProgress::new(0);
        assert!(!book.observe_holder(1));
        assert!(!book.observe_delivery(1));
        book.lose_holder(1);
        assert_eq!(book.remaining(), 0);
        assert_eq!(book.delivered(), 0);
    }

    // Exhaustively enumerate short sequences against an independent
    // three-state model (unheld / held / delivered). This tests conservation
    // under interleaved duplicate observations and cancellations.
    #[test]
    fn delivery_accounting_matches_small_state_model() {
        for requested in 0..=3 {
            for mut sequence in 0..9usize.pow(5) {
                let mut book = DeliveryProgress::new(requested);
                let mut state = [0u8; 3];
                for _ in 0..5 {
                    let event = sequence % 9;
                    sequence /= 9;
                    let actor = event % 3;
                    let id = actor as u64;
                    let held = state.iter().filter(|&&v| v == 1).count();
                    let delivered = state.iter().filter(|&&v| v == 2).count();
                    match event / 3 {
                        0 => {
                            let accepted = state[actor] == 0
                                && held + delivered < requested;
                            assert_eq!(book.observe_holder(id), accepted);
                            if accepted { state[actor] = 1; }
                        }
                        1 => {
                            book.lose_holder(id);
                            if state[actor] == 1 { state[actor] = 0; }
                        }
                        _ => {
                            let accepted = state[actor] == 1;
                            assert_eq!(book.observe_delivery(id), accepted);
                            if accepted { state[actor] = 2; }
                        }
                    }
                    let delivered = state.iter().filter(|&&v| v == 2).count();
                    assert_eq!(book.delivered(), delivered);
                    assert_eq!(book.remaining(), requested - delivered);
                    assert_eq!(book.held.len(), state.iter().filter(|&&v| v == 1).count());
                }
            }
        }
    }
}
