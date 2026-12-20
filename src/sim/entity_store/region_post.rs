// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Pure Phase 3 writes. The coordinator records invalidations in the old
//! page/actor order. Region jobs exclusively borrow real component rows;
//! no callbacks, allocations of entities, targeting or RNG run in a job.
use super::{EntitySlot, EntityStore};
use crate::sim::world::unit_post_state::PureFacingWrite;

#[derive(Clone, Copy, Debug)]
pub enum RegionPostEdit {
    Facing(PureFacingWrite),
    Infantry {
        frame: u32,
        decrement_fear: bool,
        clear_firing_latch: bool,
        snap_facing: Option<u8>,
        action: Option<(i32, i32)>,
    },
}
impl RegionPostEdit {
    fn touches(self) -> (bool, bool) {
        match self {
            Self::Facing(write) => (write.facing_changed(), write.latch_changed()),
            Self::Infantry { decrement_fear, clear_firing_latch, snap_facing, action, .. } =>
                (decrement_fear || clear_firing_latch || snap_facing.is_some() || action.is_some(), false),
        }
    }
}

/// Local writes whose originals never publish world effects. Sound
/// Start/Release are deliberately not representable.
#[derive(Clone, Copy, Debug)]
pub enum RegionClockEdit {
    BodyFrame,
    MoveCountdown(i32),
    TurretFrame,
    ClearLift,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct RegionClocks {
    pub(super) body: bool,
    pub(super) countdown: Option<i32>,
    pub(super) turret: bool,
    pub(super) clear_lift: bool,
}
impl RegionClocks {
    fn empty(self) -> bool {
        !self.body && self.countdown.is_none() && !self.turret && !self.clear_lift
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegionFusionStats {
    pub batches: u64,
    pub worker_batches: u64,
    pub full_batches: u64,
    pub full_worker_batches: u64,
    pub body_frames: u64,
    pub countdowns: u64,
    pub turret_frames: u64,
    pub lift_clears: u64,
    pub mixed_rows: u64,
    pub regions: u64,
    pub jobs: u64,
    pub largest_job: usize,
    pub sound_barriers: u64,
    pub jumpjet_barriers: u64,
    pub admission_fallbacks: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegionPostStats {
    pub batches: u64,
    pub worker_batches: u64,
    pub jobs: u64,
    pub infantry: u64,
    pub facing: u64,
    pub fused: RegionFusionStats,
}

/// Why the full motion/post commit could not legally join the phases.
#[derive(Clone, Copy, Debug)]
pub enum RegionFusionBarrier {
    Sound,
    Jumpjet,
    Admission,
}

impl EntityStore {
    pub fn note_region_fusion_barrier(&mut self, _barrier: RegionFusionBarrier) {
        #[cfg(feature = "region-authority")]
        if self.region_fused_enabled() {
            let stats = &mut self.region_ground_stats.post.fused;
            match _barrier {
                RegionFusionBarrier::Sound => stats.sound_barriers += 1,
                RegionFusionBarrier::Jumpjet => stats.jumpjet_barriers += 1,
                RegionFusionBarrier::Admission => stats.admission_fallbacks += 1,
            }
        }
    }

    pub fn enable_region_post(&mut self, enabled: bool) {
        assert!(!enabled || self.region_actors_enabled(), "regional post requires regional actors");
        #[cfg(feature = "region-authority")]
        {
            self.region_post_enabled = enabled;
            if !enabled { self.region_fused_enabled = false; }
        }
    }
    pub fn region_post_enabled(&self) -> bool {
        #[cfg(feature = "region-authority")]
        { self.region_post_enabled && self.region_actors_enabled() }
        #[cfg(not(feature = "region-authority"))]
        { false }
    }

    pub fn enable_region_fused(&mut self, enabled: bool) {
        assert!(!enabled || self.region_post_enabled(), "fused region commits require regional post");
        #[cfg(feature = "region-authority")]
        { self.region_fused_enabled = enabled; }
    }
    pub fn region_fused_enabled(&self) -> bool {
        #[cfg(feature = "region-authority")]
        { self.region_fused_enabled && self.region_post_enabled() }
        #[cfg(not(feature = "region-authority"))]
        { false }
    }

    // The exact hand-out and rest semantics of the original serial methods.
    // Facing may wake twice when both latches change. Preserve that order.
    fn prepare_post_edit(&mut self, slot: EntitySlot, id: u64, edit: RegionPostEdit) -> Option<usize> {
        let (handout, latch) = edit.touches();
        if !handout && !latch { return None; }
        let idx = self.resolve_slot(Some(slot), id)?.index();
        if handout {
            self.note_hand_out_without_expiry(id, idx);
            self.cols.rest.wake_preserving_steady(idx);
        }
        if latch { self.cols.rest.wake_preserving_steady(idx); }
        Some(idx)
    }
    pub(super) fn apply_post_edit(&mut self, slot: EntitySlot, id: u64, edit: RegionPostEdit) {
        if let Some(idx) = self.prepare_post_edit(slot, id, edit) {
            self.cols.hot.post_row(idx).apply(self.cols.entities[idx].as_mut(), edit);
        }
    }
}

/// Phase-local staging. Repeated resolved slots must use the old ordered
/// path, since one actor could otherwise observe a previous visit's edit.
pub struct RegionPostBatch {
    edits: Vec<Option<RegionPostEdit>>,
    clocks: Option<Vec<RegionClocks>>,
    full: bool,
    layout: u64,
    count: usize,
}
impl RegionPostBatch {
    pub fn new(
        entities: &EntityStore, eligible: usize,
        candidates: impl Iterator<Item = (EntitySlot, u64)>,
    ) -> Option<Self> {
        // Dense row leasing should not sweep a giant mostly idle store
        // for a few changed actors.
        if !entities.region_post_enabled() || eligible < 128
            || eligible < entities.slot_count() / 8
        { return None; }
        let mut seen = vec![false; entities.slot_count()];
        for (slot, id) in candidates {
            if let Some(slot) = entities.resolve_slot(Some(slot), id) {
                if std::mem::replace(&mut seen[slot.index()], true) { return None; }
            }
        }
        Some(Self { edits: vec![None; seen.len()], clocks: None, full: false,
            layout: entities.slot_layout_version(), count: 0 })
    }
    /// Fusion requires every candidate to have its original live slot:
    /// legacy direct-slot fallbacks have different wake semantics. No world
    /// callbacks may occur between staging and publication.
    pub fn new_fused(
        entities: &EntityStore, eligible: usize, full: bool,
        candidates: impl Iterator<Item = (EntitySlot, u64)>,
    ) -> Option<Self> {
        if !entities.region_fused_enabled() { return None; }
        let mut exact = true;
        let mut batch = Self::new(entities, eligible, candidates.inspect(|&(slot, id)| {
            exact &= entities.slot_matches(slot) && entities.cols.slots.ids()[slot.index()] == id;
        }))?;
        if !exact { return None; }
        batch.clocks = Some(vec![RegionClocks::default(); batch.edits.len()]);
        batch.full = full;
        Some(batch)
    }

    pub fn fuses_clocks(&self) -> bool { self.clocks.is_some() }

    /// Keep wake stamps in their original ordered phase, but let the
    /// region borrow perform the actual clock write with the post edit.
    pub fn stage_clock(&mut self, entities: &mut EntityStore, slot: EntitySlot, id: u64, edit: RegionClockEdit) {
        assert!(entities.slot_matches(slot) && entities.cols.slots.ids()[slot.index()] == id, "validated fusion slot");
        let idx = slot.index();
        if matches!(edit, RegionClockEdit::ClearLift) && entities.cols.hot.ion_blast_lift(idx) == 0 {
            return;
        }
        let clocks = &mut self.clocks.as_mut().expect("fused batch")[idx];
        if clocks.empty() && self.edits[idx].is_none() { self.count += 1; }
        entities.cols.rest.wake_preserving_steady(idx);
        match edit {
            RegionClockEdit::BodyFrame => assert!(!std::mem::replace(&mut clocks.body, true)),
            RegionClockEdit::MoveCountdown(count) => assert!(clocks.countdown.replace(count).is_none()),
            RegionClockEdit::TurretFrame => assert!(!std::mem::replace(&mut clocks.turret, true)),
            RegionClockEdit::ClearLift => assert!(!std::mem::replace(&mut clocks.clear_lift, true)),
        }
    }

    pub fn stage(&mut self, entities: &mut EntityStore, slot: EntitySlot, id: u64, edit: RegionPostEdit) {
        if let Some(idx) = entities.prepare_post_edit(slot, id, edit) {
            assert!(self.edits[idx].replace(edit).is_none(), "duplicate resolved post edit");
            if self.clocks.as_ref().is_none_or(|clocks| clocks[idx].empty()) { self.count += 1; }
        }
    }
    pub fn publish(self, entities: &mut EntityStore) {
        if self.count == 0 { return; }
        assert_eq!(entities.slot_layout_version(), self.layout);
        #[cfg(feature = "region-authority")]
        {
            use super::components::PostRow;
            use super::region_missions::RegionId;
            use std::collections::BTreeMap;
            let mut stats = RegionPostStats { batches: 1, ..Default::default() };
            // Use current positions (Phase 2 already moved actors), rather
            // than a mission page address last refreshed before movement.
            let cols = &mut entities.cols;
            let fused = self.clocks.is_some();
            if fused {
                stats.fused.batches = 1;
                stats.fused.full_batches = u64::from(self.full);
            }
            type Write<'a> = (PostRow<'a>, &'a mut super::GameEntity, Option<RegionPostEdit>, RegionClocks);
            let mut regions = BTreeMap::<RegionId, Vec<Write<'_>>>::new();
            for (idx, ((actor, row), edit)) in cols.entities.iter_mut().zip(cols.hot.post_rows()).zip(self.edits).enumerate() {
                let clocks = self.clocks.as_ref().map_or(RegionClocks::default(), |clocks| clocks[idx]);
                if edit.is_none() && clocks.empty() { continue; }
                let actor = actor.as_mut().expect("staged live post actor");
                match edit {
                    Some(RegionPostEdit::Infantry { .. }) => stats.infantry += 1,
                    Some(RegionPostEdit::Facing(_)) => stats.facing += 1,
                    None => {}
                }
                stats.fused.body_frames += u64::from(clocks.body);
                stats.fused.countdowns += u64::from(clocks.countdown.is_some());
                stats.fused.turret_frames += u64::from(clocks.turret);
                stats.fused.lift_clears += u64::from(clocks.clear_lift);
                stats.fused.mixed_rows += u64::from(!clocks.empty() && edit.is_some());
                regions.entry(RegionId::at(&actor.position)).or_default().push((row, actor, edit, clocks));
            }
            let region_count = regions.len();
            let mut jobs: Vec<_> = regions.into_values().collect();
            if fused {
                // One crowded region must not monopolize a single worker.
                // Split only within a region: every leased row is independent.
                const WIDTH: usize = 128;
                let mut extra = Vec::new();
                for job in &mut jobs {
                    while job.len() > WIDTH {
                        extra.push(job.split_off(job.len() - WIDTH));
                    }
                }
                jobs.extend(extra);
                stats.fused.regions = region_count as u64;
                stats.fused.jobs = jobs.len() as u64;
                stats.fused.largest_job = jobs.iter().map(Vec::len).max().unwrap_or(0);
            }
            stats.jobs = jobs.len() as u64;
            debug_assert_eq!(jobs.iter().map(Vec::len).sum::<usize>(), self.count);
            let apply = |job: &mut Vec<Write<'_>>| {
                for (mut row, actor, edit, clocks) in job.drain(..) {
                    row.apply_clocks(clocks);
                    if let Some(edit) = edit { row.apply(Some(actor), edit); }
                }
            };
            if region_count > 1 && self.count >= 128 {
                stats.worker_batches = 1;
                if fused {
                    stats.fused.worker_batches = 1;
                    stats.fused.full_worker_batches = u64::from(self.full);
                }
                crate::sim::parallel::for_each_mut(&mut jobs, apply);
            } else {
                jobs.iter_mut().for_each(apply);
            }
            let total = &mut entities.region_ground_stats.post;
            total.batches += stats.batches;
            total.worker_batches += stats.worker_batches;
            total.jobs += stats.jobs;
            total.infantry += stats.infantry;
            total.facing += stats.facing;
            total.fused.batches += stats.fused.batches;
            total.fused.worker_batches += stats.fused.worker_batches;
            total.fused.full_batches += stats.fused.full_batches;
            total.fused.full_worker_batches += stats.fused.full_worker_batches;
            total.fused.body_frames += stats.fused.body_frames;
            total.fused.countdowns += stats.fused.countdowns;
            total.fused.turret_frames += stats.fused.turret_frames;
            total.fused.lift_clears += stats.fused.lift_clears;
            total.fused.mixed_rows += stats.fused.mixed_rows;
            total.fused.regions += stats.fused.regions;
            total.fused.jobs += stats.fused.jobs;
            total.fused.largest_job = total.fused.largest_job.max(stats.fused.largest_job);
        }
        #[cfg(not(feature = "region-authority"))]
        unreachable!("region post batch cannot be constructed without the feature");
    }
}
