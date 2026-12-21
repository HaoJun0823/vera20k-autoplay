// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Row lifecycle. Loading and construction apply one placement to every
//! column, including the indexes readers need before the next tick.

use std::collections::BTreeMap;

use super::{Columns, EntityStore, GameEntity, HotRow};
use crate::sim::game_entity_state::{GameEntityWire, GameEntityWireRef};

impl Columns {
    fn reserve(&mut self, additional: usize) {
        self.slots.reserve(additional);
        self.entities.reserve(additional);
        self.owners.reserve(additional);
        self.classes.reserve(additional);
        self.rest.reserve(additional);
        self.hot.reserve(additional);
    }

    /// The map key is authoritative for ordering even while loading a save
    /// that has yet to pass identity validation.
    fn put(&mut self, id: u64, entity: GameEntity, hot: HotRow) -> (usize, bool) {
        let edit = self.slots.place(id);
        let i = edit.index();
        let mut changed_owner = false;
        if edit.reuses_row()
            && let Some(old) = &self.entities[i]
        {
            changed_owner = old.owner() != entity.owner();
            self.indexes.remove(id, old);
        }
        self.indexes.add(id, &entity);
        edit.write(&mut self.owners, entity.owner());
        self.classes.write(edit, entity.category());
        self.rest.write(edit);
        self.hot.write(edit, hot, super::region_missions::RegionId::at(&entity.position));
        edit.write(&mut self.entities, Some(entity));
        (i, changed_owner)
    }
}

/// Exclusive, move-only native row lease. No mutable actor reference escapes.
#[cfg(feature = "region-authority")]
pub struct NativeRowLease<'a> {
    cell: &'a mut Option<GameEntity>,
    hot: HotRow,
    source: Option<GameEntity>,
    // A real, isolated native EntityStore, never attached to a Simulation.
    quarantine: Option<EntityStore>,
}

#[cfg(feature = "region-authority")]
impl NativeRowLease<'_> {
    pub fn stage(&mut self) -> Result<(&GameEntity, HotRow), &'static str> {
        if self.quarantine.is_some() { return Err("native row already staged"); }
        let actor = self.source.take().ok_or("native row unavailable")?;
        let id = actor.stable_id();
        let mut dest = EntityStore::new();
        // Native column/index insertion without constructor/name/lifecycle
        // writers. Keep the quarantine store under this guard for rollback.
        dest.cols.put(id, actor, self.hot);
        self.quarantine = Some(dest);
        self.quarantine.as_ref().and_then(|s| s.get_with_hot(id))
            .ok_or("quarantine native row missing")
    }
    /// Exercise the storage-only transfer on actual native columns. The source
    /// Simulation's row is still exclusively leased; neither isolated store
    /// can execute a gameplay turn. On every returned error Drop restores it.
    pub fn stage_relocated_foot(&mut self) -> Result<(&GameEntity, HotRow), &'static str> {
        if self.quarantine.is_some() { return Err("native row already staged"); }
        let actor = self.source.take().ok_or("native row unavailable")?;
        let id = actor.stable_id();
        let mut origin = EntityStore::new();
        origin.cols.put(id, actor, self.hot);
        self.quarantine = Some(origin);
        let mut destination = EntityStore::new();
        self.quarantine.as_mut().expect("origin retained")
            .relocate_foot_storage(&mut destination, &[id])?;
        self.quarantine = Some(destination);
        self.quarantine.as_ref().and_then(|store| store.get_with_hot(id))
            .ok_or("relocated native foot missing")
    }

    pub fn rollback(&mut self) -> Result<(), &'static str> {
        if self.source.is_some() { return Err("native row already restored"); }
        self.source = Some(self.take_quarantine()?);
        Ok(())
    }

    /// Temporarily install the actual row into a separately borrowed empty
    /// receiver store. Rollback restores the original receiver store (including
    /// slot/index epochs) on success, validation error, or unwinding.
    pub fn inspect_in_receiver<R>(&mut self, receiver: &mut EntityStore,
        inspect: impl FnOnce(&GameEntity, HotRow) -> Result<R, &'static str>)
        -> Result<R, &'static str>
    {
        if self.quarantine.is_some() || !receiver.is_empty() {
            return Err("receiver row store must be empty and unstaged");
        }
        let actor = self.source.take().ok_or("native source unavailable")?;
        let id = actor.stable_id();
        struct ReturnRow<'a> {
            source: &'a mut Option<GameEntity>,
            receiver: &'a mut EntityStore,
            original: Option<EntityStore>,
        }
        impl Drop for ReturnRow<'_> {
            fn drop(&mut self) {
                *self.source = Some(self.receiver.cols.entities.first_mut().and_then(Option::take)
                    .expect("receiver must retain staged native row"));
                *self.receiver = self.original.take().expect("receiver original store retained");
            }
        }
        // Allocate/index the quarantined row before replacing the actual
        // receiver store. No ordinary placement or pointer expiry runs.
        let mut staged = EntityStore::new();
        staged.cols.put(id, actor, self.hot);
        let original = std::mem::replace(receiver, staged);
        let guard = ReturnRow { source: &mut self.source, receiver, original: Some(original) };
        let (actor, hot) = guard.receiver.get_with_hot(id).ok_or("receiver native row missing")?;
        inspect(actor, hot)
    }

    fn take_quarantine(&mut self) -> Result<GameEntity, &'static str> {
        let mut dest = self.quarantine.take().ok_or("native row not staged")?;
        // The isolated store contains exactly one row and is discarded: no
        // game-layer removal or pointer-expiry side effects run.
        dest.cols.entities.first_mut().and_then(Option::take)
            .ok_or("quarantine cold row absent")
    }
}
#[cfg(feature = "region-authority")]
impl Drop for NativeRowLease<'_> {
    fn drop(&mut self) {
        let actor = match self.source.take() {
            Some(actor) => actor,
            None => self.take_quarantine().expect("native row lease retains exactly one actor"),
        };
        *self.cell = Some(actor);
    }
}

impl EntityStore {
    /// Exclusive zero-turn residency lease. No slot map, native order,
    /// indexes, dirty logs, rest marks or hot columns are changed. The
    /// move-only guard always restores the exact cold value on Drop.
    #[cfg(feature = "region-authority")]
    pub fn residency_row(&mut self, id: u64) -> Option<NativeRowLease<'_>> {
        let index = self.slot(id)?;
        let hot = self.cols.hot.row(index);
        let cell = self.cols.entities.get_mut(index)?;
        if cell.as_ref()?.stable_id() != id { return None; }
        let actor = cell.take()?;
        Some(NativeRowLease { cell, hot, source: Some(actor), quarantine: None })
    }

    /// Move complete native Foot rows (including all HotRow columns) between
    /// **isolated** stores after whole-batch preflight. No constructor, Limbo,
    /// UnInit or gameplay event. Storage-local index/dirty bookkeeping applies;
    /// this must never be used on live Simulation stores until world membership
    /// and references are committed by the coordinator.
    #[cfg(feature = "region-authority")]
    pub fn relocate_foot_storage(&mut self, destination: &mut EntityStore, ids: &[u64])
        -> Result<(), &'static str>
    {
        if ids.is_empty() || ids.windows(2).any(|w| w[0] >= w[1]) {
            return Err("Foot relocation requires sorted unique IDs");
        }
        let rows = ids.iter().map(|&id| {
            if destination.get(id).is_some() { return Err("destination already owns Foot"); }
            let (actor, hot) = self.get_with_hot(id).ok_or("source Foot absent")?;
            if !actor.category().is_foot() { return Err("non-Foot storage row"); }
            Ok((id, hot))
        }).collect::<Result<Vec<_>, _>>()?;
        // All validation completed. Preserve the actual cold value and raw
        // hot row; do not call insert_with_hot's note_names on the actor.
        destination.cols.reserve(rows.len());
        for (id, hot) in rows {
            let actor = self.remove(id).expect("preflighted source row");
            let stored = destination.len();
            destination.touched.note(id, stored);
            destination.looks.note(id, stored);
            destination.note_federation_lifecycle(id);
            let (index, changed_owner) = destination.cols.put(id, actor, hot);
            if changed_owner { destination.owner_changes = destination.owner_changes.wrapping_add(1); }
            destination.blocker_changes.mark(index);
        }
        Ok(())
    }

    /// Insert or replace a constructed actor. The pointer-expiry index reads
    /// all its names, including any written before it entered this store.
    pub fn insert_with_hot(&mut self, mut entity: GameEntity, hot: HotRow) -> u64 {
        let id = entity.stable_id();
        let _ = entity.note_names();
        let stored = self.len();
        self.touched.note(id, stored);
        self.looks.note(id, stored);
        #[cfg(feature = "region-authority")]
        self.note_federation_lifecycle(id);
        let (index, changed_owner) = self.cols.put(id, entity, hot);
        if changed_owner {
            self.owner_changes = self.owner_changes.wrapping_add(1);
        }
        self.blocker_changes.mark(index);
        id
    }

    /// Remove one live actor. Leave its row in place until compaction.
    pub fn remove(&mut self, stable_id: u64) -> Option<GameEntity> {
        let slot = self.cols.slots.remove(stable_id)?;
        #[cfg(feature = "region-authority")]
        self.note_federation_lifecycle(stable_id);
        self.removals = self.removals.wrapping_add(1);
        self.cols.rest.wake(slot);
        self.blocker_changes.mark(slot);
        let cols = &mut self.cols;
        let removed = cols.entities[slot]
            .take()
            .expect("a live slot has an entity");
        cols.indexes.remove(stable_id, &removed);
        cols.classes.remove(slot);
        cols.hot.clear_selection(slot);
        self.touched.note(stable_id, cols.slots.len());
        if !self.defer_compaction {
            self.compact_if_needed();
        }
        Some(removed)
    }

    pub fn compact_if_needed(&mut self) {
        let rows = self.cols.slots.ids().len();
        let empty = rows - self.cols.slots.len();
        if empty >= 64 && empty >= rows.div_ceil(4) {
            self.compact();
        }
    }

    /// Copy the small parallel columns together. Retain the large records
    /// in place in the same order, avoiding full actor swaps.
    pub(super) fn compact(&mut self) {
        let cols = &mut self.cols;
        cols.slots.compact(|src, dest| {
            cols.owners[dest] = cols.owners[src];
            cols.rest.move_row(src, dest);
            cols.hot.move_row(src, dest);
        });
        let kept = cols.slots.len();
        cols.entities.retain(Option::is_some);
        debug_assert_eq!(cols.entities.len(), kept);
        cols.owners.truncate(kept);
        cols.classes.compact();
        cols.rest.truncate(kept);
        cols.hot.truncate(kept);
    }
}

impl serde::Serialize for EntityStore {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (id, entity, row) in self.iter_with_hot() {
            map.serialize_entry(&id, &GameEntityWireRef::from_parts(entity, row))?;
        }
        map.end()
    }
}

impl<'de> serde::Deserialize<'de> for EntityStore {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entities = BTreeMap::<u64, Box<GameEntityWire>>::deserialize(deserializer)?;
        let mut store = Self::new();
        store.cols.reserve(entities.len());
        for (id, wire) in entities {
            let (entity, hot) = wire.into_parts();
            store.cols.put(id, entity, hot);
        }
        Ok(store)
    }
}

#[cfg(all(test, feature = "region-authority"))]
mod residency_tests {
    use super::*;

    #[test]
    fn isolated_foot_storage_moves_rows_atomically_without_reconstruction() {
        use crate::map::entities::EntityCategory;
        let mut source = EntityStore::new();
        let mut destination = EntityStore::new();
        for (id, category) in [(7,EntityCategory::Unit),(9,EntityCategory::Infantry),(11,EntityCategory::Aircraft)] {
            source.insert_with_hot(GameEntity::test_default_of_category(id,"TEST","Local",10,10,category),
                HotRow::constructed_with_facing(9,313,id as u8));
        }
        destination.insert_with_hot(GameEntity::test_default(9,"OTHER","Local",1,1),HotRow::default());
        let hot = source.get_with_hot(7).unwrap().1;
        let cold = format!("{:?}",source.get(7).unwrap());
        assert!(source.relocate_foot_storage(&mut destination,&[7,9]).is_err());
        assert!(source.get(7).is_some() && destination.get(7).is_none());
        source.relocate_foot_storage(&mut destination,&[7,11]).unwrap();
        assert!(source.get(7).is_none() && source.get(11).is_none());
        assert_eq!(destination.get_with_hot(7).unwrap().1,hot);
        assert_eq!(format!("{:?}",destination.get(7).unwrap()),cold);
        assert_eq!(destination.get(11).unwrap().category(),EntityCategory::Aircraft);
        assert_eq!(destination.len(),3);
    }

    #[test]
    fn nonfoot_relocation_rejected_and_lease_restored() {
        use crate::map::entities::EntityCategory;
        let mut store=EntityStore::new();
        store.insert_with_hot(GameEntity::test_default_of_category(7,"TEST","Local",1,1,EntityCategory::Structure),HotRow::default());
        {
            let mut lease=store.residency_row(7).unwrap();
            assert!(lease.stage_relocated_foot().is_err());
        }
        assert_eq!(store.get(7).unwrap().category(),EntityCategory::Structure);
    }

    #[test]
    fn staged_native_row_is_restored_by_drop() {
        let mut store = EntityStore::new();
        let entity = GameEntity::test_default(7, "MTNK", "Local", 10, 10);
        store.insert_with_hot(entity, HotRow::constructed_with_facing(9, 313, 32));
        let version = store.slot_layout_version();
        let hot = store.get_with_hot(7).unwrap().1;
        {
            let mut lease = store.residency_row(7).unwrap();
            let (actor, staged) = lease.stage().unwrap();
            assert_eq!(actor.stable_id(), 7);
            assert_eq!(staged, hot);
            // Intentionally no explicit rollback; guard owns restoration.
        }
        assert_eq!(store.get_with_hot(7).unwrap().1, hot);
        assert_eq!(store.slot_layout_version(), version);
    }
}
