// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Opt-in resident ownership for the real MissionCom column, not an index
//! over a second dense copy. Global entity slots route to page-local rows.
//! Page membership is refreshed at the live-object pass boundary; all
//! ordinary id/slot APIs keep working between boundaries.

#[cfg(feature = "region-authority")]
use std::collections::BTreeMap;
use crate::sim::components::Position;
use crate::sim::mission::MissionCom;
use vera20k_sim_storage::sim::dense_id_map::Placement;
use super::{EntityStore, GameEntity};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct RegionId(i32, i32);

impl RegionId {
    #[inline]
    pub(super) fn at(_position: &Position) -> Self {
        #[cfg(feature = "region-authority")]
        { return Self(i32::from(_position.rx()) / 64, i32::from(_position.ry()) / 64); }
        #[cfg(not(feature = "region-authority"))]
        { Self::default() }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ActorRegionStats {
    pub active_mission_regions: usize,
    /// Resident rows including tombstones pending the ordinary compaction.
    pub mission_rows: usize,
    pub mission_migrations: u64,
    pub sleep_batches: u64,
    pub sleep_jobs: u64,
    pub sleep_visits: u64,
    pub building_renewals: u64,
    pub building_dispatches: u64,
    pub building_rate_dispatches: u64,
    pub building_rate_worker_dispatches: u64,
    pub building_worker_batches: u64,
    pub ground_batches: u64,
    pub ground_jobs: u64,
    pub ground_steps: u64,
    pub active_pose: RegionActivePoseStats,
    pub planning: RegionPlanningStats,
    pub post: super::RegionPostStats,
    pub receivers: super::RegionReceiverStats,
    pub damage: super::RegionDamageStats,
    pub volley: super::RegionVolleyStats,
}

/// Sparse pose lease coverage; slot_domain is the full entity slot extent
/// that the previous dense scan would have visited, not work measured in time.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RegionActivePoseStats {
    pub batches: u64,
    pub worker_batches: u64,
    pub rows: u64,
    pub jobs: u64,
    pub regions: u64,
    pub slot_domain: u64,
}

/// Counts of submitted spatial read jobs, not measurements of speedup.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RegionPlanningStats {
    pub batches: u64,
    pub regions: u64,
    pub jobs: u64,
    pub actors: u64,
    pub scans: u64,
    pub building_scans: u64,
}

#[cfg(feature = "region-authority")]
#[derive(Debug, Clone, Copy)]
struct Address {
    page: usize,
    row: usize,
}

#[cfg(feature = "region-authority")]
#[derive(Debug, Default, Clone)]
struct Page {
    region: RegionId,
    rows: Vec<Option<MissionCom>>,
    free: Vec<usize>,
    live: usize,
}

#[cfg(feature = "region-authority")]
impl Page {
    fn insert(&mut self, mission: MissionCom) -> usize {
        self.live += 1;
        if let Some(row) = self.free.pop() {
            debug_assert!(self.rows[row].is_none());
            self.rows[row] = Some(mission);
            row
        } else {
            let row = self.rows.len();
            self.rows.push(Some(mission));
            row
        }
    }

    fn remove(&mut self, row: usize) -> MissionCom {
        let mission = self.rows[row].take().expect("live region mission row");
        self.live -= 1;
        if self.live == 0 {
            self.rows.clear();
            self.free.clear();
        } else {
            self.free.push(row);
        }
        mission
    }
}

#[cfg(feature = "region-authority")]
#[derive(Debug, Default, Clone)]
pub(super) struct RegionMissions {
    keys: BTreeMap<RegionId, usize>,
    pages: Vec<Page>,
    free_pages: Vec<usize>,
    // One address per canonical entity slot. A None is legal only while
    // compacting (a moved source); it cannot refer to a live entity.
    slots: Vec<Option<Address>>,
    migrations: u64,
    sleep_batches: u64,
    sleep_jobs: u64,
    sleep_visits: u64,
    building_renewals: u64,
    building_dispatches: u64,
    building_rate_dispatches: u64,
    building_rate_worker_dispatches: u64,
    building_worker_batches: u64,
    buildings_enabled: bool,
    planning_enabled: bool,
    planning: RegionPlanningStats,
}

/// A locally admitted mission visit. Guard renewals carry only the
/// original handler's dispatch epilogue; worker pages own the actual write.
#[derive(Clone, Copy, Debug)]
pub enum RegionMissionWork {
    Count,
    Building { now: i32, delay: Option<i32>, rate: bool },
}
impl RegionMissionWork {
    fn apply(self, mission: &mut MissionCom) {
        mission.count_ai_visit();
        if let Self::Building { now, delay: Some(delay), .. } = self {
            mission.write_dispatch_epilogue(now, delay);
        }
    }
}

#[cfg(feature = "region-authority")]
impl RegionMissions {
    fn allocate(&mut self, region: RegionId, mission: MissionCom) -> Address {
        let page = if let Some(&page) = self.keys.get(&region) {
            page
        } else {
            let page = if let Some(page) = self.free_pages.pop() {
                self.pages[page].region = region;
                page
            } else {
                let page = self.pages.len();
                self.pages.push(Page { region, ..Page::default() });
                page
            };
            self.keys.insert(region, page);
            page
        };
        Address { page, row: self.pages[page].insert(mission) }
    }

    fn address(&self, slot: usize) -> Address {
        self.slots[slot].expect("a live mission has a region address")
    }

    fn get(&self, slot: usize) -> &MissionCom {
        let a = self.address(slot);
        self.pages[a.page].rows[a.row].as_ref().expect("live regional mission")
    }

    fn get_mut(&mut self, slot: usize) -> &mut MissionCom {
        let a = self.address(slot);
        self.pages[a.page].rows[a.row].as_mut().expect("live regional mission")
    }

    fn release(&mut self, a: Address) -> MissionCom {
        let page = &mut self.pages[a.page];
        let mission = page.remove(a.row);
        if page.live == 0 {
            self.keys.remove(&page.region);
            self.free_pages.push(a.page);
        }
        mission
    }

    fn write(&mut self, edit: Placement, region: RegionId, mission: MissionCom) {
        let a = self.allocate(region, mission);
        let slot = edit.index();
        if edit.reuses_row() {
            if let Some(old) = self.slots[slot].replace(a) {
                self.release(old);
            }
        } else {
            self.slots.insert(slot, Some(a));
        }
    }

    fn move_row(&mut self, src: usize, dest: usize) {
        // Slots::compact always copies from a strictly later source; transfer
        // the address rather than copying the authoritative mission.
        debug_assert!(src > dest);
        let a = self.slots[src].take().expect("compacting live mission");
        if let Some(old) = self.slots[dest].replace(a) {
            self.release(old);
        }
    }

    fn truncate(&mut self, len: usize) {
        while self.slots.len() > len {
            if let Some(a) = self.slots.pop().expect("slot") {
                self.release(a);
            }
        }
    }

    fn rehome(&mut self, slot: usize, region: RegionId) {
        let old = self.address(slot);
        if self.keys.get(&region) == Some(&old.page) {
            return;
        }
        let mission = self.release(old);
        let a = self.allocate(region, mission);
        self.slots[slot] = Some(a);
        self.migrations += 1;
    }

    /// The requests were admitted by the ordered actor walk and cannot
    /// publish cross-object effects. Each worker exclusively owns its page.
    fn count_visits(&mut self, slots: &[(usize, RegionMissionWork)]) {
        self.sleep_batches += 1;
        self.sleep_visits += slots.len() as u64;
        // One pass, no additional hot-path work when only 2b actor pages
        // are enabled. Count the new actual dispatches separately.
        let mut renewals = 0u64;
        let mut rate_dispatches = 0u64;
        if self.buildings_enabled {
            for &(_, work) in slots {
                if let RegionMissionWork::Building { delay, rate, .. } = work {
                    renewals += 1;
                    self.building_dispatches += u64::from(delay.is_some());
                    rate_dispatches += u64::from(delay.is_some() && rate);
                }
            }
        }
        self.building_renewals += renewals;
        self.building_rate_dispatches += rate_dispatches;
        // Most busy frames have short runs. Do not build/schedule tiny jobs.
        if slots.len() < 64 {
            for &(slot, work) in slots {
                work.apply(self.get_mut(slot));
            }
            return;
        }
        let mut by_page = BTreeMap::<usize, Vec<(usize, RegionMissionWork)>>::new();
        for &(slot, work) in slots {
            let a = self.address(slot);
            by_page.entry(a.page).or_default().push((a.row, work));
        }
        let mut jobs: Vec<_> = self.pages.iter_mut().enumerate().filter_map(|(index, page)| {
            by_page.remove(&index).map(|rows| (page, rows))
        }).collect();
        debug_assert!(by_page.is_empty());
        self.sleep_jobs += jobs.len() as u64;
        let work = |(page, rows): &mut (&mut Page, Vec<(usize, RegionMissionWork)>)| {
            for &(row, work) in rows.iter() {
                work.apply(page.rows[row].as_mut().expect("admitted regional mission"));
            }
        };
        if jobs.len() > 1 {
            self.building_worker_batches += u64::from(renewals > 0);
            self.building_rate_worker_dispatches += rate_dispatches;
            crate::sim::parallel::for_each_mut(&mut jobs, work);
        } else {
            jobs.iter_mut().for_each(work);
        }
    }

    fn stats(&self) -> ActorRegionStats {
        ActorRegionStats {
            active_mission_regions: self.pages.iter().filter(|p| p.live != 0).count(),
            mission_rows: self.pages.iter().map(|p| p.live).sum(),
            mission_migrations: self.migrations,
            sleep_batches: self.sleep_batches,
            sleep_jobs: self.sleep_jobs,
            sleep_visits: self.sleep_visits,
            building_renewals: self.building_renewals,
            building_dispatches: self.building_dispatches,
            building_rate_dispatches: self.building_rate_dispatches,
            building_rate_worker_dispatches: self.building_rate_worker_dispatches,
            building_worker_batches: self.building_worker_batches,
            planning: self.planning,
            ..ActorRegionStats::default()
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum MissionColumn {
    Dense(Vec<MissionCom>),
    #[cfg(feature = "region-authority")]
    Regional(RegionMissions),
}

impl Default for MissionColumn {
    fn default() -> Self { Self::Dense(Vec::new()) }
}

impl MissionColumn {
    #[inline]
    pub(super) fn regional(&self) -> bool {
        #[cfg(feature = "region-authority")]
        { return matches!(self, Self::Regional(_)); }
        #[cfg(not(feature = "region-authority"))]
        { false }
    }

    #[cfg(not(feature = "region-authority"))]
    pub(super) fn enable(&mut self, enabled: bool, _actors: &[Option<GameEntity>]) {
        assert!(!enabled, "region-authority feature not compiled");
    }

    #[cfg(feature = "region-authority")]
    pub(super) fn enable(&mut self, enabled: bool, actors: &[Option<GameEntity>]) {
        if enabled == self.regional() {
            return;
        }
        match std::mem::take(self) {
            Self::Dense(rows) => {
                debug_assert_eq!(rows.len(), actors.len());
                let mut next = RegionMissions::default();
                next.slots.reserve(rows.len());
                for (mission, actor) in rows.into_iter().zip(actors) {
                    let region = actor.as_ref().map_or_else(RegionId::default,
                        |actor| RegionId::at(&actor.position));
                    let address = next.allocate(region, mission);
                    next.slots.push(Some(address));
                }
                *self = Self::Regional(next);
            }
            #[cfg(feature = "region-authority")]
            Self::Regional(regions) => {
                let dense = (0..regions.slots.len()).map(|slot| *regions.get(slot)).collect();
                *self = Self::Dense(dense);
            }
        }
    }

    pub(super) fn reserve(&mut self, additional: usize) {
        match self {
            Self::Dense(rows) => rows.reserve(additional),
            #[cfg(feature = "region-authority")]
            Self::Regional(regions) => regions.slots.reserve(additional),
        }
    }

    pub(super) fn write(&mut self, edit: Placement, _region: RegionId, mission: MissionCom) {
        match self {
            Self::Dense(rows) => edit.write(rows, mission),
            #[cfg(feature = "region-authority")]
            Self::Regional(regions) => regions.write(edit, _region, mission),
        }
    }

    #[inline]
    pub(super) fn get(&self, slot: usize) -> &MissionCom {
        match self {
            Self::Dense(rows) => &rows[slot],
            #[cfg(feature = "region-authority")]
            Self::Regional(regions) => regions.get(slot),
        }
    }

    #[inline]
    pub(super) fn get_mut(&mut self, slot: usize) -> &mut MissionCom {
        match self {
            Self::Dense(rows) => &mut rows[slot],
            #[cfg(feature = "region-authority")]
            Self::Regional(regions) => regions.get_mut(slot),
        }
    }

    pub(super) fn move_row(&mut self, src: usize, dest: usize) {
        match self {
            Self::Dense(rows) => rows[dest] = rows[src],
            #[cfg(feature = "region-authority")]
            Self::Regional(regions) => regions.move_row(src, dest),
        }
    }

    pub(super) fn truncate(&mut self, len: usize) {
        match self {
            Self::Dense(rows) => rows.truncate(len),
            #[cfg(feature = "region-authority")]
            Self::Regional(regions) => regions.truncate(len),
        }
    }

    #[cfg(not(feature = "region-authority"))]
    pub(super) fn rehome(&mut self, _actors: &[Option<GameEntity>]) {}

    #[cfg(feature = "region-authority")]
    pub(super) fn rehome(&mut self, actors: &[Option<GameEntity>]) {
        if let Self::Regional(regions) = self {
            for (slot, actor) in actors.iter().enumerate() {
                if let Some(actor) = actor {
                    regions.rehome(slot, RegionId::at(&actor.position));
                }
            }
        }
    }

    pub(super) fn planning_enabled(&self) -> bool {
        #[cfg(feature = "region-authority")]
        if let Self::Regional(regions) = self { return regions.planning_enabled; }
        false
    }
    pub(super) fn enable_planning(&mut self, enabled: bool) {
        #[cfg(feature = "region-authority")]
        if let Self::Regional(regions) = self {
            regions.planning_enabled = enabled;
            return;
        }
        assert!(!enabled, "regional planning requires regional actors");
    }
    pub(super) fn planning_page(&self, _slot: usize) -> Option<usize> {
        #[cfg(feature = "region-authority")]
        if let Self::Regional(regions) = self {
            return Some(regions.address(_slot).page);
        }
        None
    }
    pub(super) fn note_planning(&mut self, _stats: RegionPlanningStats) {
        #[cfg(feature = "region-authority")]
        if let Self::Regional(regions) = self {
            let p = &mut regions.planning;
            p.batches += _stats.batches;
            p.regions += _stats.regions;
            p.jobs += _stats.jobs;
            p.actors += _stats.actors;
            p.scans += _stats.scans;
            p.building_scans += _stats.building_scans;
        }
    }

    pub(super) fn buildings_enabled(&self) -> bool {
        #[cfg(feature = "region-authority")]
        if let Self::Regional(regions) = self { return regions.buildings_enabled; }
        false
    }
    pub(super) fn enable_buildings(&mut self, enabled: bool) {
        #[cfg(feature = "region-authority")]
        if let Self::Regional(regions) = self {
            regions.buildings_enabled = enabled;
            return;
        }
        assert!(!enabled, "regional building missions require regional actors");
    }
    pub(super) fn count_visits(&mut self, slots: &[(usize, RegionMissionWork)]) {
        match self {
            Self::Dense(rows) => {
                for &(slot, work) in slots {
                    work.apply(&mut rows[slot]);
                }
            }
            #[cfg(feature = "region-authority")]
            Self::Regional(regions) => regions.count_visits(slots),
        }
    }

    #[cfg(feature = "region-authority")]
    pub(super) fn stats(&self) -> ActorRegionStats {
        match self {
            Self::Dense(_) => ActorRegionStats::default(),
            #[cfg(feature = "region-authority")]
            Self::Regional(regions) => regions.stats(),
        }
    }
}

impl EntityStore {
    pub fn enable_region_actors(&mut self, enabled: bool) {
        // A normal-Guard sleeper was admitted by the optional building
        // predicate. It cannot retain that certificate when leaving mode.
        if !enabled && self.region_buildings_enabled() {
            self.wake_all();
        }
        self.cols.hot.enable_region_missions(enabled, &self.cols.entities);
        #[cfg(feature = "region-authority")]
        {
            self.region_ground_stats = ActorRegionStats::default();
            if !enabled {
                self.region_post_enabled = false;
                self.region_fused_enabled = false;
                self.region_active_enabled = false;
                self.region_joint_crossings_enabled = false;
                self.region_joint_claims_enabled = false;
            }
        }
    }

    pub fn region_actors_enabled(&self) -> bool {
        self.cols.hot.region_missions_enabled()
    }

    pub fn enable_region_joint_claims(&mut self, enabled: bool) {
        assert!(!enabled || self.region_actors_enabled(), "joint claims require regional actors");
        #[cfg(feature = "region-authority")]
        { self.region_joint_claims_enabled = enabled; }
    }
    pub fn region_joint_claims_enabled(&self) -> bool {
        #[cfg(feature = "region-authority")]
        { self.region_joint_claims_enabled && self.region_actors_enabled() }
        #[cfg(not(feature = "region-authority"))]
        { false }
    }

    pub fn enable_region_joint_crossings(&mut self, enabled: bool) {
        assert!(!enabled || self.region_actors_enabled(), "joint crossings require regional actors");
        #[cfg(feature = "region-authority")]
        { self.region_joint_crossings_enabled = enabled; }
    }
    pub fn region_joint_crossings_enabled(&self) -> bool {
        #[cfg(feature = "region-authority")]
        { self.region_joint_crossings_enabled && self.region_actors_enabled() }
        #[cfg(not(feature = "region-authority"))]
        { false }
    }

    pub fn enable_region_active(&mut self, enabled: bool) {
        assert!(!enabled || self.region_actors_enabled(), "active pose leasing requires regional actors");
        #[cfg(feature = "region-authority")]
        { self.region_active_enabled = enabled; }
    }
    pub fn region_active_enabled(&self) -> bool {
        #[cfg(feature = "region-authority")]
        { self.region_active_enabled && self.region_actors_enabled() }
        #[cfg(not(feature = "region-authority"))]
        { false }
    }

    pub fn enable_region_buildings(&mut self, enabled: bool) {
        let changed = self.region_buildings_enabled() != enabled;
        self.cols.hot.enable_region_buildings(enabled);
        if changed {
            self.wake_all();
        }
    }
    pub fn region_buildings_enabled(&self) -> bool {
        self.cols.hot.region_buildings_enabled()
    }

    pub fn enable_region_planning(&mut self, enabled: bool) {
        self.cols.hot.enable_region_planning(enabled);
    }
    pub fn region_planning_enabled(&self) -> bool {
        self.cols.hot.region_planning_enabled()
    }
    /// The caller holds a resolved live slot throughout the read pass.
    /// The page number is scheduling metadata, never a canonical identity.
    pub fn region_planning_page_at(&self, slot: super::EntitySlot) -> Option<usize> {
        self.cols.hot.region_planning_page(slot.index())
    }
    pub fn note_region_planning(&mut self, stats: RegionPlanningStats) {
        self.cols.hot.note_region_planning(stats);
    }

    pub fn sync_actor_regions(&mut self) {
        self.cols.hot.sync_region_missions(&self.cols.entities);
    }

    /// Complete a contiguous run of admitted, side-effect-free sleep visits.
    /// The caller must flush before any object mutation or world callback.
    pub fn commit_region_sleep_counts(&mut self, pending: &mut Vec<(super::EntitySlot, u64, RegionMissionWork)>) {
        if pending.is_empty() {
            return;
        }
        let slots: Vec<_> = pending.drain(..).map(|(slot, id, work)| {
            (self.resolve_slot(Some(slot), id).expect("sleep batch must flush before lifecycle edits").index(), work)
        }).collect();
        self.cols.hot.count_region_visits(&slots);
    }

    pub fn actor_region_stats(&self) -> ActorRegionStats {
        #[cfg(feature = "region-authority")]
        {
            let mut stats = self.cols.hot.region_mission_stats();
            stats.ground_batches = self.region_ground_stats.ground_batches;
            stats.ground_jobs = self.region_ground_stats.ground_jobs;
            stats.ground_steps = self.region_ground_stats.ground_steps;
            stats.active_pose = self.region_ground_stats.active_pose;
            stats.post = self.region_ground_stats.post;
            stats.receivers = self.region_receiver_stats;
            stats.damage = self.region_damage_stats;
            stats.volley = self.region_volley_stats;
            return stats;
        }
        #[cfg(not(feature = "region-authority"))]
        { ActorRegionStats::default() }
    }
}
