//! State that `world::substrate` owns.

use crate::sim::entity_store::EntityStore;
use serde::{Deserialize, Serialize};
use std::hash::Hash;

/// Monotonic per-instance id source (never reused). Each spawned object draws
/// the next value, so a stale reference degrades to `None` rather than
/// aliasing a reused slot. The sole mutator is `allocate`. Serialized + hashed
/// at its `ObjectSubstrate` field like `EnterOrderCounter`: the transparent
/// newtype is byte- and hash-identical to the bare `u64` it replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StableIdCursor(u64);

// Only the cursor, not any object ID, bears this marker. Ordinary saves and
// hashes retain their original transparent u64 representation. Native
// presentation IDs begin at 1<<55; lane IDs always stay below 1<<53.
const FEDERATION_CURSOR_TAG: u64 = 1 << 63;
#[cfg(feature = "region-authority")]
const ORDINAL_BITS: u32 = 43;
#[cfg(feature = "region-authority")]
const ORDINAL_MASK: u64 = (1 << ORDINAL_BITS) - 1;

/// A fixed creation lane (NOT a current spatial owner or an OS thread).
/// A match admits one cursor per lane. Blocks of 256 IDs interleave across
/// lanes, avoiding a giant high-bit jump into PagedIndex's sparse fallback.
/// Every lane's IDs increase monotonically and allocation has no shared lock.
/// The lane count is immutable for the match, including after migration.
#[cfg(feature = "region-authority")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StableIdLane {
    owner: u16,
    lanes: u16,
}

#[cfg(feature = "region-authority")]
impl StableIdLane {
    pub const MAX_LANES: u16 = 1024;
    pub const BLOCK: u64 = 256;
    pub const fn new(owner: u16, lanes: u16) -> Option<Self> {
        if lanes == 0 || lanes > Self::MAX_LANES || owner >= lanes {
            None
        } else {
            Some(Self { owner, lanes })
        }
    }
    pub const fn owner(self) -> u16 { self.owner }
    pub const fn count(self) -> u16 { self.lanes }
    /// 1-based creation ordinal. The final encoded ordinal is reserved as an
    /// exhausted-cursor sentinel; it is never issued to an object.
    pub fn id_at(self, ordinal: u64) -> Option<u64> {
        if ordinal == 0 || ordinal >= ORDINAL_MASK { return None; }
        Some(self.project(ordinal))
    }
    const fn project(self, ordinal: u64) -> u64 {
        let n = ordinal - 1;
        ((n / Self::BLOCK * self.lanes as u64 + self.owner as u64) * Self::BLOCK)
            + n % Self::BLOCK + 1
    }
    /// Decode a stable ID without consulting any live Directory or owner.
    /// The result identifies its creation lane, never its current residency.
    pub fn decode(lanes: u16, id: u64) -> Option<(Self, u64)> {
        if lanes == 0 || lanes > Self::MAX_LANES || id == 0 || id >= (1 << 53) {
            return None;
        }
        let n = id - 1;
        let block = n / Self::BLOCK;
        let lane = Self::new((block % u64::from(lanes)) as u16, lanes)?;
        let ordinal = block / u64::from(lanes) * Self::BLOCK + n % Self::BLOCK + 1;
        (lane.id_at(ordinal) == Some(id)).then_some((lane, ordinal))
    }
}


impl StableIdCursor {
    /// Fresh cursor. Starts at 1; 0 is the reserved sentinel.
    pub const fn new() -> Self {
        Self(1)
    }

    /// Next value `allocate` hands out.
    pub const fn peek(self) -> u64 {
        #[cfg(feature = "region-authority")]
        if let Some(lane) = self.federation_lane() {
            return lane.project(self.0 & ORDINAL_MASK);
        }
        self.0
    }

    /// Reject experimental cursor state at ordinary snapshot admission, even
    /// when the receiving binary was built without region-authority.
    pub const fn has_federation_marker(self) -> bool {
        self.0 & FEDERATION_CURSOR_TAG != 0
    }

    #[cfg(feature = "region-authority")]
    pub const fn for_federation(lane: StableIdLane) -> Self {
        Self(FEDERATION_CURSOR_TAG | ((lane.lanes as u64 - 1) << 53)
            | ((lane.owner as u64) << ORDINAL_BITS) | 1)
    }

    #[cfg(feature = "region-authority")]
    pub const fn federation_lane(self) -> Option<StableIdLane> {
        if !self.has_federation_marker() || self.0 & ORDINAL_MASK == 0 { return None; }
        StableIdLane::new(((self.0 >> ORDINAL_BITS) & 1023) as u16,
            (((self.0 >> 53) & 1023) + 1) as u16)
    }

    #[cfg(feature = "region-authority")]
    pub fn federation_next_ordinal(self) -> Option<u64> {
        self.federation_lane().map(|_| self.0 & ORDINAL_MASK)
    }

    /// Sole stable-ID allocator, also used while a constructor borrows the
    /// map and other disjoint substrate fields. Native numeric IDs have their
    /// separate Scenario cursor; every Rust object shares this namespace.
    pub fn allocate(&mut self, entities: &EntityStore) -> u64 {
        #[cfg(feature = "region-authority")]
        if self.has_federation_marker() {
            let lane = self.federation_lane().expect("invalid federation creation lane");
            loop {
                let ordinal = self.0 & ORDINAL_MASK;
                let id = lane.id_at(ordinal).expect("federation stable ID lane exhausted");
                self.0 += 1; // never carries into the lane bits
                #[cfg(any(test, feature = "test-support"))]
                if entities.contains(id) { continue; }
                assert!(!entities.contains(id), "federation stable ID already live");
                return id;
            }
        }
        let id = self.0;
        // Fixtures may insert entities directly without advancing the cursor.
        #[cfg(any(test, feature = "test-support"))]
        let id = {
            let mut id = id;
            while entities.contains(id) {
                id += 1;
            }
            id
        };
        #[cfg(not(any(test, feature = "test-support")))]
        debug_assert!(!entities.contains(id), "stable id {id} is already live");
        self.0 = id.saturating_add(1);
        id
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, next: u64) {
        self.0 = next;
    }
}

#[cfg(all(test, feature = "region-authority"))]
mod federation_tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn deterministic_lanes_remain_disjoint_across_blocks() {
        let entities = EntityStore::new();
        let mut cursors: Vec<_> = (0..8).map(|i|StableIdCursor::for_federation(StableIdLane::new(i,8).unwrap())).collect();
        let mut ids = BTreeSet::new();
        for ordinal in 1..=777 {
            for lane in (0..8).rev() {
                let cursor=&mut cursors[lane as usize];
                let id=cursor.allocate(&entities);
                assert!(ids.insert(id));
                assert_eq!(StableIdLane::decode(8,id),Some((StableIdLane::new(lane,8).unwrap(),ordinal)));
                assert_eq!(cursor.federation_next_ordinal(),Some(ordinal+1));
            }
        }
        assert_eq!(ids.len(),8*777);
        let mut stock=StableIdCursor::new();
        assert_eq!(stock.allocate(&entities),1);
        assert_eq!(stock.allocate(&entities),2);
        assert!(!stock.has_federation_marker());
    }

    #[test]
    fn maximum_lane_count_and_exhaustion_are_bounded() {
        let lane=StableIdLane::new(1023,1024).unwrap();
        let last=lane.id_at(ORDINAL_MASK-1).unwrap();
        assert!(last<(1<<53));
        assert_eq!(StableIdLane::decode(1024,last),Some((lane,ORDINAL_MASK-1)));
        assert_eq!(lane.id_at(ORDINAL_MASK),None);
        assert!(StableIdLane::new(1,1).is_none());
        assert!(StableIdLane::decode(1024,1<<55).is_none());
    }
}
