// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Phase-scoped spatial leases of actual shared animation rows.
//! Only clock fields can be changed; all world callbacks remain ordered.

use super::{AnimId, AnimObject, AnimStore, is_local_anim_id};
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::parallel_anim::{AnimPlan, DeferredAnim, plan_shared_clock};
use crate::sim::intern::StringInterner;
use crate::sim::world::DeferredDeleteQueue;
use std::collections::BTreeMap;

const REGION_LEPTONS: i32 = 64 * 256;
const JOB_ROWS: usize = 128;
type Region = (i32, i32);
type Row<'a> = (usize, AnimId, &'a mut AnimObject);

fn region(anim: &AnimObject) -> Region {
    let p = anim.world_coord();
    (p.x.div_euclid(REGION_LEPTONS), p.y.div_euclid(REGION_LEPTONS))
}

#[derive(Default)]
struct ResultQueue {
    deferred: Vec<(usize, DeferredAnim)>,
    updates: u64,
    noops: u64,
}

impl AnimStore {
    /// Returns None before any mutation when the ordinary planner is needed.
    /// Missing shared IDs are NoOp, exactly like ParallelAnimView::plan.
    pub(crate) fn advance_region_clocks(
        &mut self,
        ids: &[AnimId],
        pending_delete: &DeferredDeleteQueue,
        interner: &StringInterner,
        rules: &RuleSet,
        binary_frame: u32,
        has_overlay_registry: bool,
    ) -> Option<Vec<DeferredAnim>> {
        if !self.region_clocks_enabled {
            return None;
        }
        if ids.len() < JOB_ROWS || ids.len() < self.anims.len() / 8 {
            self.region_clocks_stats.small_fallbacks += 1;
            return None;
        }
        let mut requested = BTreeMap::new();
        for (order, &id) in ids.iter().enumerate() {
            // Local picture-only anims have a different lifecycle/owner lane.
            if is_local_anim_id(id) {
                self.region_clocks_stats.local_fallbacks += 1;
                return None;
            }
            if requested.insert(id, order).is_some() {
                self.region_clocks_stats.duplicate_fallbacks += 1;
                return None;
            }
        }

        // iter_mut supplies disjoint actual rows, not copied plan records.
        let mut groups = BTreeMap::<Region, Vec<Row<'_>>>::new();
        for (&id, anim) in self.anims.iter_mut() {
            if let Some(order) = requested.remove(&id) {
                groups.entry(region(anim)).or_default().push((order, id, anim));
            }
        }
        let regions = groups.len();
        let mut jobs: Vec<_> = groups.values_mut()
            .flat_map(|rows| rows.chunks_mut(JOB_ROWS)).collect();
        let job_count = jobs.len();
        let worker = job_count > 1;
        let run = |rows: &mut &mut [Row<'_>]| {
            let mut result = ResultQueue::default();
            for (order, id, anim) in rows.iter_mut() {
                let plan = plan_shared_clock(
                    anim, *id, pending_delete, interner, rules, binary_frame, has_overlay_registry,
                );
                match &plan {
                    AnimPlan::NoOp => result.noops += 1,
                    AnimPlan::CompletePlain(_) | AnimPlan::Deferred => {
                        result.deferred.push((*order, DeferredAnim {
                            id: *id,
                            completes_plainly: matches!(&plan, AnimPlan::CompletePlain(_)),
                        }));
                    }
                    _ => {
                        // Like AnimStore::apply_clock, this touches no owner,
                        // expiry, presentation or lifecycle log.
                        assert!(plan.apply_clock(&mut anim.runtime));
                        result.updates += 1;
                    }
                }
            }
            result
        };
        let results: Vec<_> = if worker {
            crate::sim::parallel::map_mut(&mut jobs, run)
        } else {
            jobs.iter_mut().map(run).collect()
        };
        drop(jobs);
        drop(groups);

        let mut deferred = Vec::new();
        let stats = &mut self.region_clocks_stats;
        stats.batches += 1;
        stats.worker_batches += u64::from(worker);
        stats.requests += ids.len() as u64;
        stats.jobs += job_count as u64;
        stats.max_regions = stats.max_regions.max(regions);
        stats.missing += requested.len() as u64;
        for result in results {
            stats.updates += result.updates;
            stats.noops += result.noops;
            stats.deferred += result.deferred.len() as u64;
            deferred.extend(result.deferred);
        }
        // Restore original LogicVector order; the worker cannot retire an anim.
        deferred.sort_unstable_by_key(|&(order, _)| order);
        Some(deferred.into_iter().map(|(_, anim)| anim).collect())
    }
}
