// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Experimental spatial leases over the authoritative projectile rows.
//! No projectile is copied into a second store. Each 64x64-cell region owns
//! exclusive mutable access to its active rows during the flight phase.
//! Cross-region flight is legal against the same read-only world, and the
//! next phase rebuilds leases from the resulting coordinates.

use std::collections::BTreeMap;

use super::{Projectile, ProjectileCoord, ProjectileStore};
use crate::sim::intern::InternedId;

const REGION_LEPTONS: i32 = 64 * 256;

fn region(position: ProjectileCoord) -> (i32, i32) {
    // Signed floor division keeps negative/outside-map positions distinct.
    (position.x.div_euclid(REGION_LEPTONS), position.y.div_euclid(REGION_LEPTONS))
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RegionFlightStats {
    pub batches: u64,
    pub region_jobs: u64,
    pub max_regions: usize,
    pub pure_commits: u64,
    pub crossings: u64,
    pub duplicate_fallbacks: u64,
}

#[derive(Debug, Default, Clone)]
pub(super) struct RegionFlightControl {
    enabled: bool,
    stats: RegionFlightStats,
}

/// A worker may read its authoritative record and commit a pure flight only.
/// The coordinator automatically records expiry-name changes after the join.
pub struct RegionFlightSlot<'a> {
    order: usize,
    id: u64,
    projectile: &'a mut Projectile,
    committed: bool,
    renamed: bool,
    crossed: bool,
}

impl RegionFlightSlot<'_> {
    pub fn order(&self) -> usize { self.order }
    pub fn id(&self) -> u64 { self.id }
    pub fn projectile(&self) -> &Projectile { self.projectile }

    pub fn commit_pure_flight(&mut self, updated: Projectile) {
        assert!(!self.committed, "one pure flight per region lease");
        assert_eq!(updated.id(), self.id, "a lease cannot replace another identity");
        self.renamed = self.projectile.expiry_names() != updated.expiry_names();
        self.crossed = region(self.projectile.position()) != region(updated.position());
        *self.projectile = updated;
        self.committed = true;
    }
}

/// Region job: its rows are disjoint from every other job. The global store
/// cannot be consulted or structurally changed while these leases are live.
pub struct RegionFlightBatch<'a> {
    slots: Vec<RegionFlightSlot<'a>>,
}

impl<'a> RegionFlightBatch<'a> {
    pub fn slots_mut(&mut self) -> &mut [RegionFlightSlot<'a>] {
        &mut self.slots
    }
}

impl ProjectileStore {
    pub fn enable_region_flights(&mut self, enabled: bool) {
        self.region_flights.enabled = enabled;
        self.region_flights.stats = RegionFlightStats::default();
    }

    pub fn region_flights_enabled(&self) -> bool {
        self.region_flights.enabled
    }

    pub fn region_flight_stats(&self) -> RegionFlightStats {
        self.region_flights.stats
    }

    /// Lease the actual stored rows once, grouped by start-of-phase position.
    /// The closure runs the jobs and joins before returning; any terminal
    /// or deferred work is returned as typed messages, not applied here.
    ///
    /// None selects the ordinary planner for a duplicate Logic ID or a
    /// disabled policy. Missing IDs are returned with their original order.
    pub fn with_region_flights<R>(
        &mut self,
        bullet_ids: &[u64],
        work: impl FnOnce(
            &mut [RegionFlightBatch<'_>],
            &BTreeMap<InternedId, i32>,
            &[(usize, u64)],
        ) -> R,
    ) -> Option<R> {
        if !self.region_flights.enabled {
            return None;
        }
        let mut requested = BTreeMap::new();
        for (order, &id) in bullet_ids.iter().enumerate() {
            if requested.insert(id, order).is_some() {
                self.region_flights.stats.duplicate_fallbacks += 1;
                return None;
            }
        }
        let stored = self.projectiles.len();
        let mut groups = BTreeMap::<_, Vec<RegionFlightSlot<'_>>>::new();
        for (&id, projectile) in self.projectiles.iter_mut() {
            if let Some(order) = requested.remove(&id) {
                groups.entry(region(projectile.position())).or_default().push(
                    RegionFlightSlot {
                        order, id, projectile, committed: false, renamed: false, crossed: false,
                    },
                );
            }
        }
        let missing: Vec<_> = requested.into_iter().map(|(id, order)| (order, id)).collect();
        let mut batches: Vec<_> = groups.into_values().map(|mut slots| {
            slots.sort_unstable_by_key(|slot| slot.order);
            RegionFlightBatch { slots }
        }).collect();
        let result = work(&mut batches, &self.scaled_spawn_delays, &missing);
        let stats = &mut self.region_flights.stats;
        stats.batches += 1;
        stats.region_jobs += batches.len() as u64;
        stats.max_regions = stats.max_regions.max(batches.len());
        let mut renamed = Vec::new();
        for batch in batches {
            for slot in batch.slots {
                stats.pure_commits += u64::from(slot.committed);
                stats.crossings += u64::from(slot.crossed);
                if slot.renamed {
                    renamed.push((slot.order, slot.id));
                }
            }
        }
        // Preserve the legacy touch-log order independently of region order.
        renamed.sort_unstable_by_key(|&(order, _)| order);
        for (_, id) in renamed {
            self.touched.note(id, stored);
        }
        Some(result)
    }
}
