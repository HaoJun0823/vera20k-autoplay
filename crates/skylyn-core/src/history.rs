//! Bounded, ordered organization memory. Not a scheduler or source of truth.
//! No IO or wall clock; callers may drain/export events through their host.
use std::collections::VecDeque;

use crate::Tick;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry<E> {
    pub sequence: u64,
    pub tick: Tick,
    pub event: E,
}

#[derive(Debug)]
pub struct History<E> {
    entries: VecDeque<Entry<E>>,
    capacity: usize,
    sequence: u64,
    discarded: u64,
}

impl<E> History<E> {
    pub fn new(capacity: usize) -> Self {
        Self { entries: VecDeque::new(), capacity, sequence: 0, discarded: 0 }
    }

    /// False only on sequence exhaustion. Never recycle an event identity.
    /// Capacity zero is a valid counters-only history.
    pub fn record(&mut self, tick: Tick, event: E) -> bool {
        let Some(sequence) = self.sequence.checked_add(1) else { return false; };
        self.sequence = sequence;
        if self.capacity == 0 {
            self.discarded += 1;
            return true;
        }
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
            self.discarded += 1;
        }
        self.entries.push_back(Entry { sequence, tick, event });
        true
    }

    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &Entry<E>> {
        self.entries.iter()
    }

    /// Consumers compare their last sequence with this offset to detect lost
    /// history rather than interpreting the surviving suffix as a full trace.
    pub fn discarded(&self) -> u64 { self.discarded }
    pub fn sequence(&self) -> u64 { self.sequence }
    pub fn len(&self) -> usize { self.entries.len() }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
}
