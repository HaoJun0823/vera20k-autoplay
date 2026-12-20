//! A local movement step can write its own pose and speed. It cannot
//! inspect another actor, change ownership or publish a cell claim.
//! Issue the dirty notifications in candidate order. The actual writes
//! then touch disjoint chunks of the store, before post-movement reads.

use super::{EntitySlot, EntityStore, GameEntity};
use crate::sim::components::{FootPathRuntime, FootSpeedState, Position};
use crate::sim::movement::FacingClass;
use crate::sim::movement::locomotor::LocomotorState;

pub struct GroundPoseMut<'a> {
    pub position: &'a mut Position,
    pub facing: &'a mut FacingClass,
    pub speed: &'a mut FootSpeedState,
    pub path: &'a mut FootPathRuntime,
    pub locomotor: Option<&'a mut LocomotorState>,
}

impl<'a> GroundPoseMut<'a> {
    #[inline]
    pub fn borrow(actor: &'a mut GameEntity, facing: &'a mut FacingClass) -> Self {
        Self {
            position: &mut actor.position,
            facing,
            speed: &mut actor.foot_speed,
            path: actor.navigation.path_runtime_mut(),
            locomotor: actor.locomotor.as_mut(),
        }
    }
}

const EMPTY_EDIT: u32 = u32::MAX;

struct Chunk<'a> {
    actors: &'a mut [Option<GameEntity>],
    cores: &'a mut [super::HotCore],
    edits: &'a mut [u32],
}

pub struct GroundSteps<'a> {
    edits: &'a mut Vec<u32>,
    slot_count: usize,
    layout_version: u64,
    count: usize,
    #[cfg(feature = "region-authority")]
    sparse: Option<Vec<(usize, u32)>>,
}

impl Drop for GroundSteps<'_> {
    fn drop(&mut self) {
        #[cfg(feature = "region-authority")]
        if self.sparse.is_some() { return; }
        if self.count != 0 {
            self.edits[..self.slot_count].fill(EMPTY_EDIT);
            self.count = 0;
        }
    }
}

impl<'a> GroundSteps<'a> {
    /// A sparse set of movers is cheaper to commit inline.
    pub fn for_batch(
        entities: &EntityStore,
        candidates: usize,
        edits: &'a mut Vec<u32>,
    ) -> Option<Self> {
        Self::for_active_batch(entities, candidates, 0, edits)
    }

    /// A sparse batch is safe only when the caller certifies there are no
    /// ordered world writes or reads between local steps. Large batches
    /// already defer these same local writes on the existing path.
    pub fn for_active_batch(
        entities: &EntityStore,
        candidates: usize,
        _isolated_local_steps: usize,
        edits: &'a mut Vec<u32>,
    ) -> Option<Self> {
        let slot_count = entities.slot_count();
        #[cfg(feature = "region-authority")]
        if entities.region_active_enabled()
            && (_isolated_local_steps >= 128
                || (candidates >= 2048 && candidates >= slot_count / 4))
        {
            return Some(Self {
                edits, slot_count, layout_version: entities.slot_layout_version(),
                count: 0, sparse: Some(Vec::new()),
            });
        }
        (candidates >= 2048 && candidates >= slot_count / 4).then(|| {
            if edits.len() < slot_count {
                edits.resize(slot_count, EMPTY_EDIT);
            }
            debug_assert!(edits[..slot_count].iter().all(|&entry| entry == EMPTY_EDIT));
            Self {
                edits,
                slot_count,
                layout_version: entities.slot_layout_version(),
                count: 0,
                #[cfg(feature = "region-authority")]
                sparse: None,
            }
        })
    }

    /// The logic list has at most one visit per object. A local step never
    /// allocates or removes an object. Keep all invalidation in issue order
    /// so readers of either journal see the same IDs as for serial steps.
    #[inline]
    pub fn stage(&mut self, entities: &mut EntityStore, slot: EntitySlot, id: u64, step: u32) {
        debug_assert_ne!(step, EMPTY_EDIT);
        let index = slot.index();
        debug_assert!(entities.slot_matches(slot));
        debug_assert_eq!(entities.cols.slots.ids()[index], id);
        #[cfg(feature = "region-authority")]
        if let Some(sparse) = self.sparse.as_mut() {
            assert!(entities.slot_matches(slot) && entities.cols.slots.ids()[index] == id);
            entities.note_hand_out_without_expiry(id, index);
            entities.cols.rest.wake_preserving_steady(index);
            sparse.push((index, step));
            self.count += 1;
            return;
        }
        debug_assert_eq!(self.edits[index], EMPTY_EDIT);
        entities.note_hand_out_without_expiry(id, index);
        entities.cols.rest.wake_preserving_steady(index);
        self.edits[index] = step;
        self.count += 1;
    }

    pub fn publish(
        mut self,
        entities: &mut EntityStore,
        apply: impl Fn(GroundPoseMut<'_>, u32) + Sync,
    ) {
        if self.count == 0 {
            return;
        }
        assert_eq!(entities.slot_layout_version(), self.layout_version);
        #[cfg(feature = "region-authority")]
        if let Some(mut staged) = self.sparse.take() {
            // Do not walk or allocate an edit slot for every inactive actor.
            // Sort only the selected slots, then split the real store slices
            // monotonically. This cannot alias mutable component rows.
            let count = std::mem::take(&mut self.count);
            staged.sort_unstable_by_key(|&(slot, _)| slot);
            assert!(staged.windows(2).all(|w| w[0].0 < w[1].0), "duplicate active pose slot");
            let cols = &mut entities.cols;
            let mut actors = cols.entities.as_mut_slice();
            let mut cores = cols.hot.ground_cores_mut();
            let mut base = 0;
            type Row<'a> = (GroundPoseMut<'a>, u32);
            let mut groups = std::collections::BTreeMap::<
                super::region_missions::RegionId, Vec<Vec<Row<'_>>>
            >::new();
            for (idx, step) in staged {
                let (_, tail) = actors.split_at_mut(idx - base);
                let (actor, rest) = tail.split_first_mut().expect("staged actor slot");
                actors = rest;
                let (_, tail) = cores.split_at_mut(idx - base);
                let (core, rest) = tail.split_first_mut().expect("staged hot slot");
                cores = rest;
                base = idx + 1;
                let actor = actor.as_mut().expect("staged actor is live");
                let jobs = groups.entry(super::region_missions::RegionId::at(&actor.position)).or_default();
                if jobs.last().is_none_or(|job| job.len() == 128) {
                    jobs.push(Vec::new());
                }
                jobs.last_mut().unwrap().push((GroundPoseMut::borrow(actor, core.ground_facing_mut()), step));
            }
            let regions = groups.len();
            let mut jobs: Vec<_> = groups.into_values().flatten().collect();
            let job_count = jobs.len();
            let work = |job: &mut Vec<Row<'_>>| {
                for (pose, step) in job.drain(..) { apply(pose, step); }
            };
            let workers = job_count > 1 && count >= 128;
            if workers {
                crate::sim::parallel::for_each_mut(&mut jobs, work);
            } else {
                jobs.iter_mut().for_each(work);
            }
            drop(jobs);
            let stats = &mut entities.region_ground_stats;
            stats.ground_batches += 1;
            stats.ground_jobs += job_count as u64;
            stats.ground_steps += count as u64;
            stats.active_pose.batches += 1;
            stats.active_pose.worker_batches += u64::from(workers);
            stats.active_pose.rows += count as u64;
            stats.active_pose.jobs += job_count as u64;
            stats.active_pose.regions += regions as u64;
            stats.active_pose.slot_domain += self.slot_count as u64;
            self.count = 0;
            return;
        }
        #[cfg(feature = "region-authority")]
        if entities.region_actors_enabled() {
            let cols = &mut entities.cols;
            let mut by_region = std::collections::BTreeMap::<
                super::region_missions::RegionId, Vec<(GroundPoseMut<'_>, u32)>
            >::new();
            for ((actor, core), edit) in cols.entities.iter_mut()
                .zip(cols.hot.ground_cores_mut()).zip(&mut self.edits[..self.slot_count])
            {
                if *edit == EMPTY_EDIT {
                    continue;
                }
                let step = std::mem::replace(edit, EMPTY_EDIT);
                let actor = actor.as_mut().expect("a planned mover is live");
                let region = super::region_missions::RegionId::at(&actor.position);
                by_region.entry(region).or_default()
                    .push((GroundPoseMut::borrow(actor, core.ground_facing_mut()), step));
            }
            let mut jobs: Vec<_> = by_region.into_values().collect();
            let job_count = jobs.len();
            let work = |job: &mut Vec<(GroundPoseMut<'_>, u32)>| {
                for (pose, step) in job.drain(..) {
                    apply(pose, step);
                }
            };
            if job_count > 1 && self.count >= 256 {
                crate::sim::parallel::for_each_mut(&mut jobs, work);
            } else {
                jobs.iter_mut().for_each(work);
            }
            entities.region_ground_stats.ground_batches += 1;
            entities.region_ground_stats.ground_jobs += job_count as u64;
            entities.region_ground_stats.ground_steps += self.count as u64;
            self.count = 0;
            return;
        }
        let cols = &mut entities.cols;
        debug_assert_eq!(self.slot_count, cols.entities.len());
        const CHUNK: usize = 192;
        let mut chunks: Vec<_> = cols
            .entities
            .chunks_mut(CHUNK)
            .zip(cols.hot.ground_cores_mut().chunks_mut(CHUNK))
            .zip(self.edits[..self.slot_count].chunks_mut(CHUNK))
            .map(|((actors, cores), edits)| Chunk {
                actors,
                cores,
                edits,
            })
            .collect();
        let write = |chunk: &mut Chunk<'_>| {
            for (index, edit) in chunk.edits.iter_mut().enumerate() {
                let step = *edit;
                if step == EMPTY_EDIT {
                    continue;
                }
                *edit = EMPTY_EDIT;
                let actor = chunk.actors[index]
                    .as_mut()
                    .expect("a planned mover is live");
                let core = &mut chunk.cores[index];
                let pose = GroundPoseMut::borrow(actor, core.ground_facing_mut());
                apply(pose, step);
            }
        };
        if self.count < 768 {
            chunks.iter_mut().for_each(write);
        } else {
            crate::sim::parallel::for_each_mut(&mut chunks, write);
        }
        self.count = 0;
    }
}

#[cfg(feature = "region-authority")]
impl EntityStore {
    /// Validate the entire run before issuing a single dirty/wake mark.
    /// Return disjoint real rows in original issue order; no lifecycle or
    /// index mutation is possible while these borrows are outstanding.
    pub fn lease_region_movement_rows(
        &mut self,
        requests: &[(EntitySlot, u64, bool)],
    ) -> Option<Vec<(&mut GameEntity, super::MovementHotMut<'_>)>> {
        self.lease_region_movement_rows_impl(requests, true)
    }

    /// Admission is not yet known. Workers may edit accepted rows only;
    /// the caller MUST publish their marks in original order at the barrier.
    pub fn lease_unadmitted_region_movement_rows(
        &mut self, requests: &[(EntitySlot, u64, bool)],
    ) -> Option<Vec<(&mut GameEntity, super::MovementHotMut<'_>)>> {
        self.lease_region_movement_rows_impl(requests, false)
    }

    pub fn publish_admitted_region_movement_row(&mut self, slot: EntitySlot, id: u64) {
        assert!(self.slot_matches(slot) && self.cols.slots.ids()[slot.index()] == id);
        self.note_hand_out_without_expiry(id, slot.index());
        self.cols.rest.wake_preserving_steady(slot.index());
    }

    fn lease_region_movement_rows_impl(
        &mut self, requests: &[(EntitySlot, u64, bool)], mark: bool,
    ) -> Option<Vec<(&mut GameEntity, super::MovementHotMut<'_>)>> {
        let mut order: Vec<_> = requests.iter().enumerate().map(|(i, &(slot, _, _))| (slot.index(), i)).collect();
        order.sort_unstable();
        if order.windows(2).any(|w| w[0].0 == w[1].0)
            || requests.iter().any(|&(slot, id, _)| {
                !self.slot_matches(slot) || self.cols.slots.ids()[slot.index()] != id
            })
        { return None; }
        if mark {
            for &(slot, id, preserve_steady) in requests {
                let idx = slot.index();
                self.note_hand_out_without_expiry(id, idx);
                if preserve_steady { self.cols.rest.wake_preserving_steady(idx); }
                else { self.cols.rest.wake(idx); }
            }
        }
        let mut actors = self.cols.entities.as_mut_slice();
        let mut cores = self.cols.hot.ground_cores_mut();
        let mut base = 0;
        let mut rows = Vec::with_capacity(order.len());
        for (idx, original) in order {
            let (_, tail) = actors.split_at_mut(idx - base);
            let (row, tail) = tail.split_first_mut().expect("live actor slot");
            actors = tail;
            let (_, tail) = cores.split_at_mut(idx - base);
            let (core, tail) = tail.split_first_mut().expect("live movement core");
            cores = tail;
            base = idx + 1;
            rows.push((original, (row.as_mut().expect("live actor"), super::MovementHotMut::from_core(core))));
        }
        rows.sort_unstable_by_key(|r| r.0);
        Some(rows.into_iter().map(|(_, row)| row).collect())
    }
}
