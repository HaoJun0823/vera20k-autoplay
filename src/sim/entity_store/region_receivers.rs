// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Observed recipient anchors, NOT an exhaustive read/write footprint.
//! Each synchronous AoE (including recursive AoEs) owns its own trace.

use super::EntityStore;
#[cfg(feature = "region-authority")]
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RegionReceiverStats {
    pub batches: u64,
    pub queued: u64,
    pub dispatched: u64,
    pub skipped: u64,
    pub entities: u64,
    pub terrain: u64,
    pub unknown: u64,
    pub repeated: u64,
    pub region_visits: u64,
    pub multi_region_batches: u64,
    pub max_regions: u64,
    pub max_records: u64,
}

#[cfg(feature = "region-authority")]
pub struct RegionReceiverTrace {
    stats: RegionReceiverStats,
    regions: BTreeSet<(u16, u16)>,
    recipients: BTreeSet<(bool, u64)>,
}

#[cfg(feature = "region-authority")]
impl RegionReceiverTrace {
    pub fn new(queued: usize) -> Self {
        Self {
            stats: RegionReceiverStats { batches: 1, queued: queued as u64, ..Default::default() },
            regions: BTreeSet::new(),
            recipients: BTreeSet::new(),
        }
    }

    pub fn record(&mut self, terrain: bool, id: u64, anchor: Option<(u16, u16)>) {
        self.stats.dispatched += 1;
        if terrain { self.stats.terrain += 1; } else { self.stats.entities += 1; }
        if !self.recipients.insert((terrain, id)) { self.stats.repeated += 1; }
        if let Some((rx, ry)) = anchor {
            // Same unsigned cell-coordinate ownership as resident mission pages.
            self.regions.insert((rx / 64, ry / 64));
        } else {
            self.stats.unknown += 1;
        }
    }

    pub fn finish(mut self) -> RegionReceiverStats {
        let count = self.regions.len() as u64;
        self.stats.skipped = self.stats.queued - self.stats.dispatched;
        self.stats.region_visits = count;
        self.stats.multi_region_batches = u64::from(count > 1);
        self.stats.max_regions = count;
        self.stats.max_records = self.stats.queued;
        self.stats
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RegionDamageStats {
    pub batches: u64,
    pub regions: u64,
    pub jobs: u64,
    pub prepared: u64,
    pub attempted: u64,
    pub divides_reused: u64,
    pub kernel_reused: u64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RegionVolleyStats {
    pub batches: u64,
    pub candidates: u64,
    pub recipes: u64,
    pub divide_keys: u64,
    pub jobs: u64,
    pub worker_batches: u64,
    pub queries: u64,
    pub hits: u64,
    pub divides_reused: u64,
    pub kernel_reused: u64,
}

/// Exact arithmetic operand keys shared with the runtime's receiver math.
/// Only primitive bit patterns cross the world/runtime crate boundary.
pub type DamageDivideKey = (i32, u32, u64, u64, Option<u64>);
pub type DamageRecipeKey = (DamageDivideKey, u64, u64, u64, i32, bool, i32);

/// Transient frame-local numeric storage. The runtime alone prepares recipes
/// and validates live operands; this lower crate does not perform damage math.
#[cfg(feature = "region-authority")]
#[derive(Debug, Default)]
pub struct RegionVolleyCache {
    divides: BTreeMap<DamageDivideKey, i32>,
    kernels: BTreeMap<DamageRecipeKey, i32>,
}

#[cfg(feature = "region-authority")]
impl RegionVolleyCache {
    pub fn insert(&mut self, key: DamageRecipeKey, defended: i32, delta: i32) {
        self.divides.insert(key.0, defended);
        self.kernels.insert(key, delta);
    }

    pub fn divide_key_count(&self) -> usize { self.divides.len() }

    /// A divide can be reused even if the exact kernel recipe is missing.
    pub fn lookup(&self, key: DamageRecipeKey) -> Option<(i32, Option<i32>)> {
        let defended = *self.divides.get(&key.0)?;
        Some((defended, self.kernels.get(&key).copied()))
    }
}

impl EntityStore {
    pub fn enable_region_volley(&mut self, enabled: bool) {
        #[cfg(feature = "region-authority")]
        {
            self.region_volley_enabled = enabled;
            self.region_volley_stats = RegionVolleyStats::default();
            self.region_volley = None;
        }
        #[cfg(not(feature = "region-authority"))]
        assert!(!enabled, "regional volley requires region-authority");
    }

    #[cfg(feature = "region-authority")]
    pub fn region_volley_enabled(&self) -> bool { self.region_volley_enabled }

    #[cfg(feature = "region-authority")]
    pub fn region_volley_active(&self) -> bool { self.region_volley.is_some() }

    #[cfg(feature = "region-authority")]
    pub fn install_region_volley(
        &mut self, cache: RegionVolleyCache, batch: RegionVolleyStats,
    ) {
        debug_assert!(self.region_volley.is_none());
        self.region_volley = Some(cache);
        let total = &mut self.region_volley_stats;
        total.batches += batch.batches;
        total.candidates += batch.candidates;
        total.recipes += batch.recipes;
        total.divide_keys += batch.divide_keys;
        total.jobs += batch.jobs;
        total.worker_batches += batch.worker_batches;
    }

    #[cfg(feature = "region-authority")]
    pub fn clear_region_volley(&mut self) { self.region_volley = None; }

    #[cfg(feature = "region-authority")]
    pub fn region_volley_cache(&self) -> Option<&RegionVolleyCache> {
        self.region_volley.as_ref()
    }

    #[cfg(feature = "region-authority")]
    pub fn note_region_volley_query(&mut self, hit: bool, divides: bool, kernel: bool) {
        let total = &mut self.region_volley_stats;
        total.queries += 1;
        total.hits += u64::from(hit);
        total.divides_reused += u64::from(divides);
        total.kernel_reused += u64::from(kernel);
    }

    pub fn enable_region_damage(&mut self, enabled: bool) {
        #[cfg(feature = "region-authority")]
        {
            self.region_damage_enabled = enabled;
            self.region_damage_stats = RegionDamageStats::default();
        }
        #[cfg(not(feature = "region-authority"))]
        assert!(!enabled, "regional damage requires region-authority");
    }

    pub fn region_damage_enabled(&self) -> bool {
        #[cfg(feature = "region-authority")]
        { self.region_damage_enabled }
        #[cfg(not(feature = "region-authority"))]
        { false }
    }

    #[cfg(feature = "region-authority")]
    pub fn note_region_damage(&mut self, batch: RegionDamageStats) {
        let total = &mut self.region_damage_stats;
        total.batches += batch.batches;
        total.regions += batch.regions;
        total.jobs += batch.jobs;
        total.prepared += batch.prepared;
        total.attempted += batch.attempted;
        total.divides_reused += batch.divides_reused;
        total.kernel_reused += batch.kernel_reused;
    }

    pub fn enable_region_receivers(&mut self, enabled: bool) {
        #[cfg(feature = "region-authority")]
        {
            self.region_receivers_enabled = enabled;
            self.region_receiver_stats = RegionReceiverStats::default();
        }
        #[cfg(not(feature = "region-authority"))]
        assert!(!enabled, "regional receivers require region-authority");
    }

    pub fn region_receivers_enabled(&self) -> bool {
        #[cfg(feature = "region-authority")]
        { self.region_receivers_enabled }
        #[cfg(not(feature = "region-authority"))]
        { false }
    }

    #[cfg(feature = "region-authority")]
    pub fn note_region_receivers(&mut self, batch: RegionReceiverStats) {
        let total = &mut self.region_receiver_stats;
        total.batches += batch.batches;
        total.queued += batch.queued;
        total.dispatched += batch.dispatched;
        total.skipped += batch.skipped;
        total.entities += batch.entities;
        total.terrain += batch.terrain;
        total.unknown += batch.unknown;
        total.repeated += batch.repeated;
        total.region_visits += batch.region_visits;
        total.multi_region_batches += batch.multi_region_batches;
        total.max_regions = total.max_regions.max(batch.max_regions);
        total.max_records = total.max_records.max(batch.max_records);
    }
}

#[cfg(all(test, tests_sim_world, feature = "region-authority"))]
mod tests {
    use super::*;

    #[test]
    fn numeric_cache_keeps_divides_and_exact_recipes_distinct() {
        let divide = (100, 1.0f32.to_bits(), 1.0f64.to_bits(), 1.0f64.to_bits(), None);
        let recipe = (divide, 2.0f64.to_bits(), 0.5f64.to_bits(), 1.0f64.to_bits(), 0, false, 10000);
        let mut changed = recipe;
        changed.4 = 77;
        let mut cache = RegionVolleyCache::default();
        assert_eq!(cache.lookup(recipe), None);
        cache.insert(recipe, 100, 80);
        assert_eq!(cache.lookup(recipe), Some((100, Some(80))));
        assert_eq!(cache.lookup(changed), Some((100, None)));
        cache.insert(changed, 100, 50);
        assert_eq!(cache.lookup(changed), Some((100, Some(50))));
        assert_eq!(cache.divide_key_count(), 1);
        changed.0.3 = (-0.0f64).to_bits();
        assert_eq!(cache.lookup(changed), None);
    }

    #[test]
    fn receiver_anchor_trace_distinguishes_identity_kind_and_boundary() {
        let mut trace = RegionReceiverTrace::new(6);
        trace.record(false, 7, Some((63, 0)));
        trace.record(false, 7, Some((64, 0)));
        trace.record(true, 7, Some((64, 0)));
        trace.record(false, 8, None);
        let stats = trace.finish();
        assert_eq!((stats.queued, stats.dispatched, stats.skipped), (6, 4, 2));
        assert_eq!((stats.entities, stats.terrain, stats.repeated, stats.unknown), (3, 1, 1, 1));
        assert_eq!((stats.region_visits, stats.multi_region_batches), (2, 1));
        let mut store = EntityStore::default();
        store.enable_region_receivers(true);
        store.note_region_receivers(stats);
        store.note_region_receivers(stats);
        let total = store.actor_region_stats().receivers;
        assert_eq!((total.batches, total.dispatched, total.max_regions), (2, 8, 2));
        store.enable_region_receivers(false);
        assert_eq!(store.actor_region_stats().receivers, RegionReceiverStats::default());
    }
}
