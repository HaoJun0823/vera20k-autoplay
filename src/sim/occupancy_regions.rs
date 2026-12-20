// SPDX-License-Identifier: GPL-3.0-only
//! Experimental region-owned ordered CellClass lists. The dense index contains
//! only presence bits, never copies of the authoritative occupant records.

use super::{CellListInsertion, CellOccupancy, CellOccupant, CellMap, EntitySlot, MovementLayer};
use std::collections::BTreeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeMap};

#[path = "occupancy_raw_claims.rs"]
pub(super) mod raw_claims;

type Cell = (u16, u16);
type Region = (u16, u16);
type Page<V = CellOccupancy> = BTreeMap<Cell, V>;

fn region((x, y): Cell) -> Region { (x >> 6, y >> 6) }

#[derive(Clone, Copy, Debug, Default)]
pub struct RegionOccupancyStats {
    pub regions: usize,
    pub cells: usize,
    pub batches: u64,
    pub worker_batches: u64,
    pub jobs: u64,
    pub crossings: u64,
    pub serial_crossings: u64,
    pub boundary_crossings: u64,
    pub joint_batches: u64,
    pub joint_worker_batches: u64,
    pub joint_rows: u64,
    pub joint_jobs: u64,
}

/// An already-admitted list migration; no raw occupation claim is implied.
#[derive(Clone, Copy)]
pub struct RegionCrossing {
    pub old_cell: Cell,
    pub old_layer: MovementLayer,
    pub new_cell: Cell,
    pub new_layer: MovementLayer,
    pub id: u64,
    pub slot: EntitySlot,
    pub new_sub_cell: u8,
}

impl RegionCrossing {
    pub fn is_local(self) -> bool { region(self.old_cell) == region(self.new_cell) }
}

#[derive(Clone)]
pub(super) struct RegionCells<V> {
    pages: BTreeMap<Region, Page<V>>,
    presence: CellMap<()>,
    stats: RegionOccupancyStats,
}

#[derive(Clone)]
pub(super) enum OccupancyCells<V = CellOccupancy> {
    Dense(CellMap<V>),
    Regional(RegionCells<V>),
}

impl<V: Clone + Default> OccupancyCells<V> {
    pub(super) fn new() -> Self { Self::Dense(CellMap::new()) }

    pub(super) fn enabled(&self) -> bool { matches!(self, Self::Regional(_)) }

    pub(super) fn region_count(&self) -> usize {
        match self { Self::Dense(_) => 0, Self::Regional(r) => r.pages.len() }
    }

    pub(super) fn enable(&mut self, enabled: bool) {
        if enabled == self.enabled() { return; }
        let old = std::mem::replace(self, Self::new());
        *self = match old {
            Self::Dense(dense) => {
                let mut regional = RegionCells {
                    pages: BTreeMap::new(), presence: CellMap::new(), stats: Default::default(),
                };
                for (key, value) in dense.iter() {
                    regional.presence.insert(key, ());
                    regional.pages.entry(region(key)).or_default().insert(key, value.clone());
                }
                Self::Regional(regional)
            }
            Self::Regional(regional) => {
                let mut dense = CellMap::new();
                for page in regional.pages.into_values() {
                    for (key, value) in page { dense.insert(key, value); }
                }
                Self::Dense(dense)
            }
        };
    }

    pub(super) fn len(&self) -> usize {
        match self { Self::Dense(d) => d.len(), Self::Regional(r) => r.presence.len() }
    }

    pub(super) fn get(&self, key: &Cell) -> Option<&V> {
        match self {
            Self::Dense(d) => d.get(key),
            Self::Regional(r) => r.pages.get(&region(*key))?.get(key),
        }
    }

    pub(super) fn get_mut(&mut self, key: &Cell) -> Option<&mut V> {
        match self {
            Self::Dense(d) => d.get_mut(key),
            Self::Regional(r) => r.pages.get_mut(&region(*key))?.get_mut(key),
        }
    }

    pub(super) fn get_or_insert_with(&mut self, key: Cell, make: impl FnOnce() -> V) -> &mut V {
        match self {
            Self::Dense(d) => d.get_or_insert_with(key, make),
            Self::Regional(r) => {
                r.presence.get_or_insert_with(key, || ());
                r.pages.entry(region(key)).or_default().entry(key).or_insert_with(make)
            }
        }
    }

    pub(super) fn remove(&mut self, key: &Cell) -> Option<V> {
        match self {
            Self::Dense(d) => d.remove(key),
            Self::Regional(r) => {
                let page = r.pages.get_mut(&region(*key))?;
                let removed = page.remove(key)?;
                if page.is_empty() { r.pages.remove(&region(*key)); }
                r.presence.remove(key);
                Some(removed)
            }
        }
    }

    pub(super) fn iter(&self) -> Box<dyn Iterator<Item = (Cell, &V)> + '_> {
        match self {
            Self::Dense(d) => Box::new(d.iter()),
            Self::Regional(r) => Box::new(r.presence.iter().map(move |(key, _)| {
                (key, &r.pages[&region(key)][&key])
            })),
        }
    }

    pub(super) fn values(&self) -> Box<dyn Iterator<Item = &V> + '_> {
        match self {
            Self::Dense(d) => Box::new(d.values()),
            Self::Regional(r) => Box::new(r.presence.iter().map(move |(key, _)| {
                &r.pages[&region(key)][&key]
            })),
        }
    }

    pub(super) fn values_mut(&mut self) -> Box<dyn Iterator<Item = &mut V> + '_> {
        match self {
            Self::Dense(d) => Box::new(d.values_mut()),
            Self::Regional(r) => Box::new(r.pages.values_mut().flat_map(|page| page.values_mut())),
        }
    }

    pub(super) fn for_each_value_mut_transient(&mut self, mut visit: impl FnMut(&mut V)) {
        match self {
            Self::Dense(d) => d.for_each_value_mut_transient(visit),
            Self::Regional(r) => r.pages.values_mut().for_each(|page| page.values_mut().for_each(&mut visit)),
        }
    }

    pub(super) fn dense_filled(&self) -> Option<(usize, u8, &[u64])> {
        match self { Self::Dense(d) => d.dense_filled(), Self::Regional(r) => r.presence.dense_filled() }
    }

    pub(super) fn get_dense_slot(&self, slot: usize) -> Option<&V> {
        match self {
            Self::Dense(d) => d.get_dense_slot(slot),
            Self::Regional(r) => {
                r.presence.get_dense_slot(slot)?;
                let (side, shift, _) = r.presence.dense_filled()?;
                self.get(&((slot >> shift) as u16, (slot & (side - 1)) as u16))
            }
        }
    }

    pub(super) fn sync_into(&mut self, mirror: &mut Self) {
        if let (Self::Dense(source), Self::Dense(dest)) = (&mut *self, &mut *mirror) {
            source.sync_into(dest);
            return;
        }
        // The presentation copy is not a second regional simulation owner.
        let mut dest = CellMap::new();
        for (key, value) in self.iter() { dest.insert(key, value.clone()); }
        *mirror = Self::Dense(dest);
    }

}

impl OccupancyCells<CellOccupancy> {
    pub(super) fn stats(&self) -> RegionOccupancyStats {
        match self {
            Self::Dense(_) => Default::default(),
            Self::Regional(r) => RegionOccupancyStats {
                regions: r.pages.len(), cells: r.presence.len(), ..r.stats
            },
        }
    }

    pub(super) fn record_serial(&mut self, moves: &[RegionCrossing]) {
        let Self::Regional(r) = self else { unreachable!("region mode required") };
        r.stats.batches += 1;
        r.stats.crossings += moves.len() as u64;
        r.stats.serial_crossings += moves.len() as u64;
        r.stats.boundary_crossings += moves.iter().filter(|m|
            region(m.old_cell) != region(m.new_cell)).count() as u64;
    }

    /// Each job owns both the ordered cell lists and the caller's disjoint
    /// actor rows for one region. No raw reservation or boundary edit enters.
    pub(super) fn commit_joint_crossings<T: Send>(
        &mut self, moves: Vec<(RegionCrossing, T)>, apply_actor: impl Fn(T) + Sync,
    ) -> u64 {
        let Self::Regional(r) = self else { unreachable!("region mode required") };
        let count = moves.len();
        let mut mail = BTreeMap::<Region, Vec<(RegionCrossing, T)>>::new();
        for (m, row) in moves {
            assert!(m.is_local());
            r.presence.get_or_insert_with(m.new_cell, || ());
            mail.entry(region(m.old_cell)).or_default().push((m, row));
        }
        let mut jobs: Vec<_> = mail.into_iter().map(|(key, rows)| {
            (key, r.pages.remove(&key).unwrap_or_default(), rows, Vec::<Cell>::new(), 0u64)
        }).collect();
        let job_count = jobs.len();
        let work = |(_, page, rows, touched, removed): &mut (Region, Page, Vec<(RegionCrossing, T)>, Vec<Cell>, u64)| {
            for (m, row) in rows.drain(..) {
                if let Some(cell) = page.get_mut(&m.old_cell) {
                    let mut building = false;
                    cell.occupants.retain(|o| {
                        let remove = o.entity_id == m.id && o.layer == m.old_layer;
                        building |= remove && o.is_building;
                        !remove
                    });
                    *removed += u64::from(building);
                    if cell.is_empty() { page.remove(&m.old_cell); }
                    else if cell.len() == 1 { cell.occupants.shrink_to_fit(); }
                }
                apply_actor(row);
                page.entry(m.new_cell).or_default().insert_occupant(CellOccupant {
                    entity_id: m.id, layer: m.new_layer, sub_cell: Some(m.new_sub_cell),
                    is_building: false, slot: Some(m.slot),
                }, CellListInsertion::PrependNonBuilding);
                touched.extend([m.old_cell, m.new_cell]);
            }
        };
        r.stats.batches += 1;
        r.stats.crossings += count as u64;
        r.stats.jobs += job_count as u64;
        r.stats.joint_batches += 1;
        r.stats.joint_rows += count as u64;
        r.stats.joint_jobs += job_count as u64;
        if job_count > 1 {
            r.stats.worker_batches += 1;
            r.stats.joint_worker_batches += 1;
            crate::sim::parallel::for_each_mut(&mut jobs, work);
        } else {
            r.stats.serial_crossings += count as u64;
            jobs.iter_mut().for_each(work);
        }
        let mut removed = 0u64;
        for (key, page, _, touched, changes) in jobs {
            removed = removed.wrapping_add(changes);
            for cell in touched {
                if !page.contains_key(&cell) { r.presence.remove(&cell); }
            }
            if !page.is_empty() { r.pages.insert(key, page); }
        }
        removed
    }

    /// Workers own distinct mutable page leases. Ordering within a page is
    /// the coordinator's original remove/add stream, including same-cell moves.
    /// No observer may read membership until the presence bits are published.
    pub(super) fn commit_crossings(&mut self, moves: &[RegionCrossing]) -> u64 {
        let Self::Regional(r) = self else { unreachable!("region mode required") };
        enum Edit {
            Remove(Cell, u64, MovementLayer),
            Add(Cell, CellOccupant),
        }
        impl Edit {
            fn cell(&self) -> Cell {
                match self { Self::Remove(cell, ..) | Self::Add(cell, _) => *cell }
            }
        }
        let mut mail = BTreeMap::<Region, Vec<Edit>>::new();
        for m in moves {
            let old = region(m.old_cell);
            let new = region(m.new_cell);
            mail.entry(old).or_default().push(Edit::Remove(m.old_cell, m.id, m.old_layer));
            mail.entry(new).or_default().push(Edit::Add(m.new_cell, CellOccupant {
                entity_id: m.id, layer: m.new_layer, sub_cell: Some(m.new_sub_cell),
                is_building: false, slot: Some(m.slot),
            }));
            r.stats.boundary_crossings += u64::from(old != new);
            // Grow the presence index in the same coordinate domain as the
            // original store, even if a later edit removes this entry.
            r.presence.get_or_insert_with(m.new_cell, || ());
        }
        // Move only touched page handles out of the directory. The lists stay
        // allocated in their original region page; no scan across idle regions.
        let mut jobs: Vec<_> = mail.into_iter().map(|(key, edits)| {
            (key, r.pages.remove(&key).unwrap_or_default(), edits, 0u64)
        }).collect();
        let work = |(_, page, edits, building_changes): &mut (Region, Page, Vec<Edit>, u64)| {
            for edit in edits.iter() {
                match edit {
                    Edit::Remove(key, id, layer) => {
                        let Some(cell) = page.get_mut(key) else { continue };
                        let mut building = false;
                        cell.occupants.retain(|o| {
                            let remove = o.entity_id == *id && o.layer == *layer;
                            building |= remove && o.is_building;
                            !remove
                        });
                        *building_changes += u64::from(building);
                        if cell.is_empty() { page.remove(key); }
                        else if cell.len() == 1 { cell.occupants.shrink_to_fit(); }
                    }
                    Edit::Add(key, member) => {
                        page.entry(*key).or_default().insert_occupant(*member, CellListInsertion::PrependNonBuilding);
                    }
                }
            }
        };
        r.stats.batches += 1;
        r.stats.jobs += jobs.len() as u64;
        r.stats.crossings += moves.len() as u64;
        if moves.len() >= 64 && jobs.len() > 1 {
            r.stats.worker_batches += 1;
            crate::sim::parallel::for_each_mut(&mut jobs, work);
        } else {
            r.stats.serial_crossings += moves.len() as u64;
            jobs.iter_mut().for_each(work);
        }
        let mut building_changes = 0u64;
        for (key, page, edits, removed) in jobs {
            building_changes = building_changes.wrapping_add(removed);
            for edit in edits {
                let cell = edit.cell();
                if !page.contains_key(&cell) { r.presence.remove(&cell); }
            }
            if !page.is_empty() { r.pages.insert(key, page); }
        }
        building_changes
    }
}

impl<V: Clone + Default> Default for OccupancyCells<V> {
    fn default() -> Self { Self::new() }
}

impl<V: Clone + Default + PartialEq> PartialEq for OccupancyCells<V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl<V: Clone + Default + std::fmt::Debug> std::fmt::Debug for OccupancyCells<V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<V: Clone + Default + Serialize> Serialize for OccupancyCells<V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (key, value) in self.iter() { map.serialize_entry(&key, value)?; }
        map.end()
    }
}

impl<'de, V: Clone + Default + Deserialize<'de>> Deserialize<'de> for OccupancyCells<V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        CellMap::deserialize(deserializer).map(Self::Dense)
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;
    use super::super::OccupancyGrid;
    use vera20k_sim_storage::sim::slots::Slots;

    #[test]
    fn values_follow_canonical_cell_order_in_both_storage_modes() {
        // Interleaved region/page keys: page traversal is not global cell order.
        let mut cells = OccupancyCells::<u32>::new();
        for (key, value) in [((1, 64), 1), ((0, 64), 2), ((1, 1), 3),
                             ((64, 1), 4), ((0, 1), 5)] {
            cells.get_or_insert_with(key, || value);
        }
        let expected: Vec<_> = cells.values().copied().collect();
        assert_eq!(expected, vec![5, 2, 3, 1, 4]);
        cells.enable(true);
        assert_eq!(cells.values().copied().collect::<Vec<_>>(), expected);
        cells.enable(false);
        assert_eq!(cells.values().copied().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn regional_crossings_match_ordered_membership_and_wire() {
        let mut slots = Slots::default();
        let mut serial = OccupancyGrid::new();
        let mut moves = Vec::new();
        serial.add(64, 1, 999, MovementLayer::Ground, None, CellListInsertion::AppendBuilding);
        for id in 1..=128u64 {
            slots.place(id);
            let slot = slots.get(id).unwrap();
            let old_cell = if id % 2 == 0 { (63, 1) } else { (64, 2) };
            let new_cell = if id % 2 == 0 { (64, 1) } else { (63, 1) };
            let layer = if id % 3 == 0 { MovementLayer::Bridge } else { MovementLayer::Ground };
            serial.add_with_slot(old_cell.0, old_cell.1, id, Some(slot), layer, Some(2),
                CellListInsertion::PrependNonBuilding);
            moves.push(RegionCrossing {
                old_cell, old_layer: layer, new_cell,
                new_layer: MovementLayer::Ground, id, slot, new_sub_cell: 4,
            });
        }
        let mut regional = serial.clone();
        regional.enable_regions(true);
        for m in &moves {
            serial.remove_on_layer(m.old_cell.0, m.old_cell.1, m.id, m.old_layer);
            serial.add_with_slot(m.new_cell.0, m.new_cell.1, m.id, Some(m.slot),
                m.new_layer, Some(m.new_sub_cell), CellListInsertion::PrependNonBuilding);
        }
        regional.commit_region_crossings(&mut moves);
        assert!(moves.is_empty());
        let stats = regional.region_stats();
        assert_eq!(stats.crossings, 128);
        assert_eq!(stats.boundary_crossings, 128);
        assert_eq!(stats.worker_batches, 1);
        assert_eq!(stats.jobs, 2);
        assert_eq!(regional.generation(), serial.generation());
        assert_eq!(regional.building_changes(), serial.building_changes());
        assert_eq!(regional.dense_filled(), serial.dense_filled());
        let (side, shift, _) = regional.dense_filled().unwrap();
        let slot = (64usize << shift) | (1 & (side - 1));
        assert_eq!(regional.get_dense_slot(slot).unwrap().as_slice(),
            serial.get_dense_slot(slot).unwrap().as_slice());
        for cell in [(63, 1), (64, 1), (64, 2)] {
            assert_eq!(regional.get(cell.0, cell.1).map(CellOccupancy::as_slice),
                serial.get(cell.0, cell.1).map(CellOccupancy::as_slice));
        }
        // The state hash must also remain equal across storage modes.
        use std::hash::{DefaultHasher, Hasher};
        let hash = |grid: &OccupancyGrid| {
            let mut hasher = DefaultHasher::new();
            grid.hash_memberships(&mut hasher);
            hasher.finish()
        };
        assert_eq!(hash(&regional), hash(&serial));
        let bytes = crate::util::save_codec::serialize(&serial).unwrap();
        assert_eq!(bytes, crate::util::save_codec::serialize(&regional).unwrap());
        let restored: OccupancyGrid = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(!restored.regions_enabled());
        regional.enable_regions(false);
        assert_eq!(bytes, crate::util::save_codec::serialize(&regional).unwrap());
        assert_eq!(bytes, crate::util::save_codec::serialize(&restored).unwrap());
    }
}
