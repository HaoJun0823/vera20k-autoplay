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

    /// Seek directly to the retained suffix strictly newer than a consumer's
    /// cursor. Entries have contiguous sequence numbers after discarded;
    /// VecDeque::range avoids walking the already-exported prefix, including
    /// after ring wrap. Consumers still check discarded() for a gap.
    pub fn entries_after(&self, cursor: u64) -> impl DoubleEndedIterator<Item = &Entry<E>> + ExactSizeIterator {
        let offset = cursor.saturating_sub(self.discarded)
            .min(self.entries.len() as u64) as usize;
        self.entries.range(offset..)
    }

    /// Consumers compare their last sequence with this offset to detect lost
    /// history rather than interpreting the surviving suffix as a full trace.
    pub fn discarded(&self) -> u64 { self.discarded }
    pub fn sequence(&self) -> u64 { self.sequence }
    pub fn len(&self) -> usize { self.entries.len() }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ap115_suffix_matches_filter_for_empty_partial_wrapped_and_zero_capacity(){
        for capacity in [0,1,2,7,16]{
            let mut h=History::new(capacity);
            for tick in 0..40{
                if tick>0{assert!(h.record(tick,tick));}
                for cursor in [0,h.discarded().saturating_sub(1),h.discarded(),
                    h.discarded().saturating_add(1),h.sequence().saturating_sub(1),
                    h.sequence(),h.sequence().saturating_add(1),u64::MAX]{
                    let old:Vec<_>=h.entries().filter(|e|e.sequence>cursor).collect();
                    let suffix=h.entries_after(cursor);
                    assert_eq!(suffix.len(),old.len());
                    assert_eq!(suffix.collect::<Vec<_>>(),old);
                    let reversed:Vec<_>=old.into_iter().rev().collect();
                    assert_eq!(h.entries_after(cursor).rev().collect::<Vec<_>>(),reversed);
                }
            }
        }
    }
    #[test]
    fn ap115_single_new_event_in_full_history_keeps_exact_identity_and_gap(){
        let mut h=History::new(2048);
        for tick in 1..=4096{assert!(h.record(tick,tick));}
        assert_eq!(h.discarded(),2048);
        assert_eq!(h.entries_after(4095).map(|e|e.sequence).collect::<Vec<_>>(),vec![4096]);
        assert_eq!(h.entries_after(100).len(),2048);
        assert_eq!(h.entries_after(2048).next().unwrap().sequence,2049);
        assert!(h.entries_after(4096).next().is_none());
    }
}
