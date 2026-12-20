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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegionPostStats {
    pub batches: u64,
    pub worker_batches: u64,
    pub jobs: u64,
    pub infantry: u64,
    pub facing: u64,
}

impl EntityStore {
    pub fn enable_region_post(&mut self, enabled: bool) {
        assert!(!enabled || self.region_actors_enabled(), "regional post requires regional actors");
        #[cfg(feature = "region-authority")]
        { self.region_post_enabled = enabled; }
    }
    pub fn region_post_enabled(&self) -> bool {
        #[cfg(feature = "region-authority")]
        { self.region_post_enabled && self.region_actors_enabled() }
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
        Some(Self { edits: vec![None; seen.len()], layout: entities.slot_layout_version(), count: 0 })
    }
    pub fn stage(&mut self, entities: &mut EntityStore, slot: EntitySlot, id: u64, edit: RegionPostEdit) {
        if let Some(idx) = entities.prepare_post_edit(slot, id, edit) {
            assert!(self.edits[idx].replace(edit).is_none(), "duplicate resolved post edit");
            self.count += 1;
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
            let mut regions = BTreeMap::<RegionId, Vec<(PostRow<'_>, &mut super::GameEntity, RegionPostEdit)>>::new();
            for ((actor, row), edit) in cols.entities.iter_mut().zip(cols.hot.post_rows()).zip(self.edits) {
                let Some(edit) = edit else { continue; };
                let actor = actor.as_mut().expect("staged live post actor");
                match edit {
                    RegionPostEdit::Infantry { .. } => stats.infantry += 1,
                    RegionPostEdit::Facing(_) => stats.facing += 1,
                }
                regions.entry(RegionId::at(&actor.position)).or_default().push((row, actor, edit));
            }
            let mut jobs: Vec<_> = regions.into_values().collect();
            stats.jobs = jobs.len() as u64;
            let apply = |job: &mut Vec<(PostRow<'_>, &mut super::GameEntity, RegionPostEdit)>| {
                for (row, actor, edit) in job.drain(..) { row.apply(Some(actor), edit); }
            };
            if jobs.len() > 1 && self.count >= 128 {
                stats.worker_batches = 1;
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
        }
        #[cfg(not(feature = "region-authority"))]
        unreachable!("region post batch cannot be constructed without the feature");
    }
}
