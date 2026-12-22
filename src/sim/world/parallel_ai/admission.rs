// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! A worker owns a bounded slice of turn order or one resident region.
//! Publish active plans in original turn order. A blocked mover
//! only needs its route registration and local counters.

use super::{EntitySlot, EntityStore, PreMovePlan, SharedCellDummy};
use crate::sim::entity_store::RegionPlanningStats;
use crate::map::entities::EntityCategory;
use std::collections::BTreeMap;
use crate::sim::movement::path_batch::{PathBatch, WaitingRequest};
use crate::sim::world::techno_ai::ScanAnswer;

const WIDTH: usize = 128;

#[derive(Default)]
pub(in crate::sim::world) struct Batch {
    pages: Vec<WorkPage>,
    regional_jobs: Vec<RegionJob>,
    planned_regions: usize,
}

const _: () = assert!(WIDTH <= u8::MAX as usize + 1);

struct Waiting {
    offset: u8,
    slot: EntitySlot,
    request: WaitingRequest,
}

/// Each job produces its own AI decisions and only the scans it
/// actually answered. Scan results are still consumed exactly once by
/// the authority responsible for mission and RNG commits.
pub(in crate::sim::world) struct WorkPage {
    chunk: usize,
    plans: Vec<(u8, PreMovePlan)>,
    waiting: Vec<Waiting>,
    answers: Vec<ScanAnswer>,
    // Empty on the ordinary Logic-page path.
    answer_offsets: Vec<u8>,
}

impl WorkPage {
    fn new(chunk: usize) -> Self {
        Self {
            chunk,
            plans: Vec::with_capacity(WIDTH),
            waiting: Vec::new(),
            answers: Vec::new(),
            answer_offsets: Vec::new(),
        }
    }

    fn clear(&mut self) {
        self.plans.clear();
        self.waiting.clear();
        self.answers.clear();
        self.answer_offsets.clear();
    }

    pub(in crate::sim::world) fn count(len: usize) -> usize {
        len.div_ceil(WIDTH)
    }

    /// The route poll, target scan and mission share one resolved slot.
    /// A serial object pass only asks for the scan.
    pub(in crate::sim::world) fn compute_in_place(
        &mut self,
        len: usize,
        record_offsets: bool,
        actor: impl Fn(usize) -> (u64, Option<EntitySlot>),
        wait: impl Fn(EntitySlot, u64) -> Option<WaitingRequest>,
        scan: impl Fn(EntitySlot) -> Option<ScanAnswer>,
        plan: Option<&(
            &SharedCellDummy,
            impl Fn(u64, EntitySlot, Option<&ScanAnswer>) -> PreMovePlan,
        )>,
    ) {
        self.clear();
        let first = self.chunk * WIDTH;
        let mut mission = plan.map(|(dummy, act)| (dummy.detach(), act));
        for index in first..(first + WIDTH).min(len) {
            let offset = (index - first) as u8;
            let (id, slot) = actor(index);
            let Some(slot) = slot else {
                if mission.is_some() {
                    self.plans.push((offset, PreMovePlan::NonEntity));
                }
                continue;
            };
            if let Some(request) = wait(slot, id) {
                self.waiting.push(Waiting {
                    offset,
                    slot,
                    request,
                });
                continue;
            }
            // Stamps during a scan and during the mission are independent.
            let answer = scan(slot);
            if let Some((detached, act)) = &mut mission {
                let (decision, stamped) = detached.scope_stamps(|| act(id, slot, answer.as_ref()));
                self.plans.push((
                    offset,
                    if stamped {
                        PreMovePlan::Deferred
                    } else {
                        decision
                    },
                ));
            }
            if let Some(answer) = answer {
                if record_offsets {
                    self.answer_offsets.push(offset);
                }
                self.answers.push(answer);
            }
        }
    }
}

/// A bounded job on one resident mission page. The original Logic index
/// travels with each actor, including non-entities, so publication never
/// depends on the ordering of region page numbers or worker completion.
#[derive(Clone, Copy)]
struct RegionActor {
    index: usize,
    id: u64,
    slot: Option<EntitySlot>,
    building: bool,
}

pub(in crate::sim::world) struct RegionJob {
    actors: Vec<RegionActor>,
    work: WorkPage,
    #[cfg(feature = "region-authority")]
    canonical_owner: Option<u16>,
}

impl RegionJob {
    fn new() -> Self {
        Self {
            actors: Vec::with_capacity(WIDTH), work: WorkPage::new(0),
            #[cfg(feature = "region-authority")]
            canonical_owner: None,
        }
    }
    pub(in crate::sim::world) fn compute(
        &mut self,
        wait: impl Fn(EntitySlot, u64) -> Option<WaitingRequest>,
        scan: impl Fn(EntitySlot) -> Option<ScanAnswer>,
        plan: Option<&(
            &SharedCellDummy,
            impl Fn(u64, EntitySlot, Option<&ScanAnswer>) -> PreMovePlan,
        )>,
    ) {
        let actors = &self.actors;
        self.work.compute_in_place(actors.len(), true, |local| {
            let actor = actors[local];
            (actor.id, actor.slot)
        }, wait, scan, plan);
    }
}

impl Batch {
    /// Use the real resident mission page directory, refreshed before the
    /// pass, not an independent spatial index. Do not schedule tiny worlds
    /// or single-region runs; they retain the existing Logic-page path.
    pub(in crate::sim::world) fn prepare_region_jobs(
        &mut self, len: usize, entities: &EntityStore,
        actor: impl Fn(usize) -> (u64, Option<EntitySlot>),
    ) -> bool {
        if len < 2 * WIDTH || !entities.region_planning_enabled() {
            return false;
        }
        let mut by_page = BTreeMap::<Option<usize>, Vec<RegionActor>>::new();
        let mut live = 0usize;
        for index in 0..len {
            let (id, slot) = actor(index);
            let page = slot.and_then(|slot| entities.region_planning_page_at(slot));
            if page.is_some() { live += 1; }
            let building = slot.is_some_and(|slot| entities.category_at(slot) == EntityCategory::Structure);
            by_page.entry(page).or_default().push(RegionActor { index, id, slot, building });
        }
        let regions = by_page.keys().filter(|key| key.is_some()).count();
        if live < 2 * WIDTH || regions < 2 {
            return false;
        }
        self.planned_regions = regions;
        let count = by_page.values().map(|actors| actors.len().div_ceil(WIDTH)).sum();
        self.regional_jobs.resize_with(count, RegionJob::new);
        let mut jobs = self.regional_jobs.iter_mut();
        for actors in by_page.values() {
            for chunk in actors.chunks(WIDTH) {
                let job = jobs.next().expect("counted region jobs");
                job.actors.clear();
                job.actors.extend_from_slice(chunk);
            }
        }
        true
    }

    /// Federated admission uses the canonical allocated Cell owner, not
    /// the optional resident mission-page cache or its size threshold.
    #[cfg(feature = "region-authority")]
    pub(in crate::sim::world) fn prepare_canonical_region_jobs(
        &mut self, len: usize, entities: &EntityStore,
        actor: impl Fn(usize) -> (u64, Option<EntitySlot>),
        owner: &dyn Fn(u16, u16) -> Option<u16>,
    ) {
        let mut grouped = BTreeMap::<Option<u16>, Vec<RegionActor>>::new();
        for index in 0..len {
            let (id, slot) = actor(index);
            let region = slot.and_then(|slot| entities.get_at_slot(slot, id))
                .and_then(|(_, entity)| owner(entity.position.rx(), entity.position.ry()));
            let building = slot.is_some_and(|slot| entities.category_at(slot) == EntityCategory::Structure);
            grouped.entry(region).or_default().push(RegionActor { index, id, slot, building });
        }
        self.planned_regions = grouped.keys().filter(|key| key.is_some()).count();
        let count = grouped.values().map(|actors| actors.len().div_ceil(WIDTH)).sum();
        self.regional_jobs.resize_with(count, RegionJob::new);
        let mut jobs = self.regional_jobs.iter_mut();
        for (owner, actors) in grouped {
            for chunk in actors.chunks(WIDTH) {
                let job = jobs.next().expect("counted canonical region jobs");
                job.actors.clear();
                job.actors.extend_from_slice(chunk);
                job.canonical_owner = owner;
            }
        }
    }

    /// Inspect the actual compute answers before the existing scatter
    /// drains them. Admission emits one plan OR waiting record per Logic
    /// entry (including the explicit NonEntity plan).
    #[cfg(feature = "region-authority")]
    pub(in crate::sim::world) fn canonical_receipt(&self, len: usize)
        -> crate::sim::world::native_region_phase::NativeRegionAdmissionReceipt
    {
        use crate::sim::world::native_region_phase::{NativeRegionAdmissionBatchReceipt, NativeRegionAdmissionReceipt};
        let mut covered = vec![false; len];
        let mut batches = Vec::new();
        for job in &self.regional_jobs {
            let mut local = vec![false; job.actors.len()];
            let offsets = job.work.plans.iter().map(|(offset,_)| *offset)
                .chain(job.work.waiting.iter().map(|waiting| waiting.offset));
            for offset in offsets {
                let offset = usize::from(offset);
                assert!(!std::mem::replace(&mut local[offset], true), "duplicate admission decision");
                let index = job.actors[offset].index;
                assert!(!std::mem::replace(&mut covered[index], true), "duplicate canonical Logic entry");
            }
            assert!(local.iter().all(|&seen| seen), "missing admission decision");
            batches.push(NativeRegionAdmissionBatchReceipt {
                owner: job.canonical_owner,
                planned_or_waiting: job.work.plans.len() + job.work.waiting.len(),
                scans: job.work.answers.len(),
            });
        }
        assert!(covered.iter().all(|&seen| seen), "missing canonical Logic entry");
        NativeRegionAdmissionReceipt { logic_entries: len, batches }
    }

    pub(in crate::sim::world) fn regional_jobs_mut(&mut self) -> &mut [RegionJob] {
        &mut self.regional_jobs
    }

    /// Scatter into the existing bounded Logic pages before path restarts,
    /// wait registration, scan installation or a single live actor turn.
    /// Every later owner uses the same interfaces as the ordinary batch.
    pub(in crate::sim::world) fn finish_region_jobs(&mut self, len: usize) -> RegionPlanningStats {
        let mut stats = RegionPlanningStats {
            batches: 1, regions: self.planned_regions as u64,
            jobs: self.regional_jobs.len() as u64, ..Default::default()
        };
        self.prepare_pages(WorkPage::count(len));
        for page in &mut self.pages { page.clear(); }
        let mut scans = Vec::<(usize, ScanAnswer)>::new();
        for job in &mut self.regional_jobs {
            stats.actors += job.actors.iter().filter(|actor| actor.slot.is_some()).count() as u64;
            for (offset, plan) in job.work.plans.drain(..) {
                let index = job.actors[usize::from(offset)].index;
                self.pages[index / WIDTH].plans.push(((index % WIDTH) as u8, plan));
            }
            for mut waiting in job.work.waiting.drain(..) {
                let index = job.actors[usize::from(waiting.offset)].index;
                waiting.offset = (index % WIDTH) as u8;
                self.pages[index / WIDTH].waiting.push(waiting);
            }
            assert_eq!(job.work.answer_offsets.len(), job.work.answers.len());
            for (offset, answer) in job.work.answer_offsets.drain(..).zip(job.work.answers.drain(..)) {
                let actor = job.actors[usize::from(offset)];
                debug_assert_eq!(actor.id, answer.0);
                stats.scans += 1;
                stats.building_scans += u64::from(actor.building);
                scans.push((actor.index, answer));
            }
        }
        for page in &mut self.pages {
            page.plans.sort_unstable_by_key(|(offset, _)| *offset);
            page.waiting.sort_unstable_by_key(|waiting| waiting.offset);
        }
        scans.sort_unstable_by_key(|(index, _)| *index);
        for (index, answer) in scans {
            self.pages[index / WIDTH].answers.push(answer);
        }
        stats
    }

    pub(in crate::sim::world) fn prepare_pages(&mut self, count: usize) -> &mut [WorkPage] {
        self.pages.truncate(count);
        self.pages
            .extend((self.pages.len()..count).map(WorkPage::new));
        &mut self.pages
    }

    pub(in crate::sim::world) fn drain_scan_answers_into(&mut self, out: &mut Vec<ScanAnswer>) {
        let total: usize = self.pages.iter().map(|work| work.answers.len()).sum();
        out.reserve(total);
        for work in &mut self.pages {
            out.extend(work.answers.drain(..));
        }
    }

    /// Keep a restarted mover in place, but discard its stale decision.
    pub(in crate::sim::world) fn defer(&mut self, index: usize) {
        let plans = &mut self.pages[index / WIDTH].plans;
        let at = plans
            .binary_search_by_key(&((index % WIDTH) as u8), |&(offset, _)| offset)
            .expect("a restarted actor participated in the route search");
        plans[at].1 = PreMovePlan::Deferred;
    }

    #[cfg(test)]
    pub(super) fn plan(
        len: usize,
        dummy: &SharedCellDummy,
        compute: impl Fn(usize) -> PreMovePlan + Sync,
    ) -> Self {
        let mut batch = Self::default();
        let pages = batch.prepare_pages(len.div_ceil(WIDTH));
        crate::sim::parallel::for_each_mut(pages, |work| {
            work.clear();
            let first = work.chunk * WIDTH;
            let end = (first + WIDTH).min(len);
            let mut detached = dummy.detach();
            for index in first..end {
                let (plan, stamped) = detached.scope_stamps(|| compute(index));
                work.plans.push((
                    (index - first) as u8,
                    if stamped { PreMovePlan::Deferred } else { plan },
                ));
            }
        });
        batch
    }

    /// The workers read a frozen queue. Re-enrol waiting actors in logic
    /// order, and run their local visit and animation clocks exactly once.
    pub(in crate::sim::world) fn continue_waits(
        &self,
        ids: &[u64],
        entities: &mut EntityStore,
        paths: &mut PathBatch,
        frame: u32,
        voice_interest: bool,
        mut voice: impl FnMut(u64),
    ) {
        let waiting: usize = self.pages.iter().map(|work| work.waiting.len()).sum();
        paths.reserve_pending(waiting);
        for work in &self.pages {
            for &Waiting {
                offset,
                slot,
                request,
            } in &work.waiting
            {
                let id = ids[work.chunk * WIDTH + usize::from(offset)];
                paths.register_at_slot(slot, id, request);
                if voice_interest {
                    voice(id);
                }
                entities.count_held_move_at(
                    slot,
                    frame,
                    matches!(request, WaitingRequest::Code2Ladder { .. }),
                );
            }
        }
    }

    pub(in crate::sim::world) fn visits(&self) -> impl Iterator<Item = (usize, &PreMovePlan)> {
        self.pages.iter().flat_map(|work| {
            let base = work.chunk * WIDTH;
            work.plans
                .iter()
                .map(move |(offset, plan)| (base + usize::from(*offset), plan))
        })
    }

    /// Keep publication before the approach searches. An earlier deferred
    /// turn can then wake a newly steady object and invalidate its plan.
    pub(in crate::sim::world) fn publish(
        &self,
        ids: &[u64],
        entities: &mut EntityStore,
        non_entities: &mut Vec<usize>,
        deferred: &mut Vec<usize>,
    ) {
        for (index, plan) in self.visits() {
            match *plan {
                PreMovePlan::NonEntity => non_entities.push(index),
                PreMovePlan::Deferred | PreMovePlan::DeferredFullAi => deferred.push(index),
                PreMovePlan::SteadyFoot(visit) => {
                    if visit.newly_steady {
                        entities.publish_resting_marks_at_slot(
                            visit.slot,
                            ids[index],
                            crate::sim::entity_store::RestDecision::STEADY,
                        );
                    }
                }
                PreMovePlan::SleepCounted { .. } | PreMovePlan::RegionalBuildingGuard { .. } => {}
            }
        }
    }

    #[cfg(test)]
    pub(in crate::sim::world) fn ordered(&self) -> impl Iterator<Item = PreMovePlan> + '_ {
        self.visits().map(|(_, plan)| *plan)
    }
}

#[cfg(all(test, tests_sim_world_p_s))]
mod tests {
    use super::super::{FootVisit, SteadyHandler};
    use super::*;

    #[cfg(feature = "region-authority")]
    #[test]
    fn region_jobs_restore_interleaved_logic_order_and_waits() {
        let mut store = EntityStore::new();
        for id in 1u64..=300 {
            store.insert(crate::sim::game_entity::GameEntity::test_default(
                id, "MTNK", "Americans", (5 + (id % 3) * 64) as u16, 5,
            ));
        }
        let mut ids: Vec<u64> = (1..=300).collect();
        ids.insert(70, 9001);
        ids.insert(229, 9002);
        let actor = |index: usize| (ids[index], store.slot_of(ids[index]));
        let wait = |_: EntitySlot, id: u64| {
            (id % 7 == 0).then_some(WaitingRequest::NoQueue)
        };
        let scan = |_: EntitySlot| -> Option<ScanAnswer> { None };
        let dummy = SharedCellDummy::default();
        let plan = (&dummy, |id: u64, _: EntitySlot, _: Option<&ScanAnswer>| {
            if id % 2 == 0 { PreMovePlan::DeferredFullAi } else { PreMovePlan::Deferred }
        });
        let len = ids.len();
        let mut regional = Batch::default();
        assert!(!regional.prepare_region_jobs(len, &store, actor));
        store.enable_region_actors(true);
        store.enable_region_planning(true);
        let actor = |index: usize| (ids[index], store.slot_of(ids[index]));
        assert!(!regional.prepare_region_jobs(100, &store, actor));
        assert!(regional.prepare_region_jobs(len, &store, actor));
        for job in regional.regional_jobs_mut() {
            assert!(job.actors.len() <= WIDTH);
            let page = job.actors[0].slot.and_then(|slot| store.region_planning_page_at(slot));
            assert!(job.actors.iter().all(|actor| {
                actor.slot.and_then(|slot| store.region_planning_page_at(slot)) == page
            }));
        }
        crate::sim::parallel::for_each_mut(regional.regional_jobs_mut(), |job| {
            job.compute(wait, scan, Some(&plan));
        });
        let stats = regional.finish_region_jobs(len);
        assert_eq!((stats.batches, stats.regions, stats.jobs, stats.actors), (1, 3, 4, 300));
        let mut dense = Batch::default();
        for page in dense.prepare_pages(WorkPage::count(len)) {
            page.compute_in_place(len, false, actor, wait, scan, Some(&plan));
        }
        assert_eq!(regional.visits().collect::<Vec<_>>(), dense.visits().collect::<Vec<_>>());
        let waits = |batch: &Batch| -> Vec<_> {
            batch.pages.iter().flat_map(|page| page.waiting.iter().map(move |w| {
                (page.chunk * WIDTH + usize::from(w.offset), w.slot)
            })).collect()
        };
        assert_eq!(waits(&regional), waits(&dense));
        regional.defer(1);
        dense.defer(1);
        assert_eq!(regional.visits().collect::<Vec<_>>(), dense.visits().collect::<Vec<_>>());
    }

    #[test]
    fn mixed_pages_preserve_flags_slots_and_turn_positions() {
        let mut store = EntityStore::new();
        store.insert(crate::sim::game_entity::GameEntity::test_default(
            1,
            "MTNK",
            "Americans",
            5,
            5,
        ));
        let slot = store.slot_of(1).unwrap();
        let plans: Vec<_> = (0..3 * WIDTH + 7)
            .map(|pos| {
                if pos == WIDTH - 1 || pos == 2 * WIDTH {
                    PreMovePlan::DeferredFullAi
                } else if (WIDTH..2 * WIDTH).contains(&pos) {
                    PreMovePlan::NonEntity
                } else {
                    PreMovePlan::SteadyFoot(FootVisit {
                        slot,
                        entered_quiet: pos % 2 == 0,
                        advance_stage: pos % 3 == 0,
                        target_check_counted: pos % 5 == 0,
                        plan_deps: (pos % 16) as u8,
                        newly_steady: false,
                        recover_health: false,
                        gattling: false,
                        due_handler: SteadyHandler::None,
                        watch_target_slot: None,
                        passive_scan: None,
                        local_ticks: 0,
                    })
                }
            })
            .collect();
        let mut batch = Batch::default();
        let work_pages = batch.prepare_pages(plans.len().div_ceil(WIDTH));
        for (work, chunk) in work_pages.iter_mut().zip(plans.chunks(WIDTH)) {
            work.clear();
            work.plans.extend(
                chunk
                    .iter()
                    .copied()
                    .enumerate()
                    .map(|(i, plan)| (i as u8, plan)),
            );
        }
        assert_eq!(batch.ordered().collect::<Vec<_>>(), plans);
        let mut deferred = Vec::new();
        let mut other = Vec::new();
        batch.publish(&vec![1; plans.len()], &mut store, &mut other, &mut deferred);
        assert_eq!(deferred, [WIDTH - 1, 2 * WIDTH]);
        assert_eq!(other, (WIDTH..2 * WIDTH).collect::<Vec<_>>());
        let mut changed = batch;
        for i in [3 * WIDTH, 6, 1, WIDTH + 1, 6] {
            changed.defer(i);
        }
        other.clear();
        deferred.clear();
        changed.publish(&vec![1; plans.len()], &mut store, &mut other, &mut deferred);
        assert_eq!(deferred, [1, 6, WIDTH - 1, WIDTH + 1, 2 * WIDTH, 3 * WIDTH]);
        assert!(!other.contains(&(WIDTH + 1)));
        for (i, plan) in changed.ordered().enumerate() {
            if [1, 6, WIDTH + 1, 3 * WIDTH].contains(&i) {
                assert_eq!(plan, PreMovePlan::Deferred);
            } else {
                assert_eq!(plan, plans[i]);
            }
        }
        // Reusing `changed` for a smaller batch keeps page capacity and hides old pages.
        let prev_cap = changed.pages.capacity();
        let small = changed.prepare_pages(1);
        small[0].clear();
        small[0].plans.push((0, PreMovePlan::NonEntity));
        small[0].waiting.push(Waiting {
            offset: 1,
            slot,
            request: WaitingRequest::NoQueue,
        });
        small[0].plans.push((2, PreMovePlan::DeferredFullAi));
        changed.defer(2);
        assert!(changed.pages.capacity() >= prev_cap);
        assert_eq!(
            changed.ordered().collect::<Vec<_>>(),
            vec![PreMovePlan::NonEntity, PreMovePlan::Deferred]
        );
        assert!(changed.visits().map(|(i, _)| i).eq([0, 2]));
        changed.prepare_pages(0);
        assert!(changed.visits().next().is_none());
    }
}
