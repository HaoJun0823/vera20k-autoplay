// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Trusted local diagnostic viewport, not a replicated world or fog-of-war API.
//! Owners produce independently; current generation only, no global tick.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use crate::topology::{Grid, LocalCell, WorldCell, Viewport};

pub const INTERVAL: u64 = 6;
pub const MAX_SCAN: usize = 16_384;
pub const MAX_ROWS: usize = 2_048;
pub const MAX_LATTICE: usize = 4_096;
pub const MAX_CELL_MEMBERS: usize = 8_192;
pub const MAX_AIR_MEMBERS: usize = 4_096;

/// Indexed coverage is intentionally different from the stored-record view.
/// It covers native cell-list members in the rectangle and AircraftTracker
/// members whose current anchor projects into the rectangle, not every
/// stored actor (e.g. transported / limbo actors without membership).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Stored,
    Indexed,
    /// Bounded live-on-map physical slot scan for the local operator.
    LiveStored,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndexStats {
    pub lattice_positions: usize,
    pub cell_queries: usize,
    pub cell_members: usize,
    pub air_members: usize,
    pub cell_cap: bool,
    pub air_cap: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Query {
    pub generation: u64,
    pub rect: Viewport,
    pub scope: Scope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObserverInfo {
    pub category: vera20k_core::map::entities::EntityCategory,
    pub health: i32,
    pub strength: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub local_id: u64,
    pub cell: LocalCell,
    pub world: WorldCell,
    /// Region-local interned type index (not a cross-runtime type ID).
    pub type_index: u32,
    /// Native seat binding; neutral/system actors have None.
    pub local_slot: Option<usize>,
    /// Only collected for the explicit operator live scope.
    pub observer: Option<ObserverInfo>,
}

#[derive(Debug)]
pub struct Sample {
    pub region: usize,
    pub query: Query,
    pub frame: u64,
    pub tick: u64,
    /// Physical slots including holes; bounded scan is independent of churn.
    pub total_slots: usize,
    /// Stored: physical slots. Indexed: visited cell/air member references.
    pub scanned: usize,
    pub index: Option<IndexStats>,
    pub matched: usize,
    pub rows: Vec<Row>,
}

impl Sample {
    /// Complete only within the declared scope. Absence is never proof of death.
    pub fn partial(&self) -> bool {
        self.matched > self.rows.len() || match self.index {
            Some(index) => index.cell_cap || index.air_cap,
            None => self.scanned < self.total_slots,
        }
    }
}

pub(crate) fn intersects(a: Viewport, b: Viewport) -> bool {
    a.width != 0 && a.height != 0 && b.width != 0 && b.height != 0
        && u64::from(a.u) < u64::from(b.u)+u64::from(b.width)
        && u64::from(b.u) < u64::from(a.u)+u64::from(a.width)
        && u64::from(a.v) < u64::from(b.v)+u64::from(b.height)
        && u64::from(b.v) < u64::from(a.v)+u64::from(a.height)
}

pub(crate) fn collect(
    region: usize, query: Query, frame: u64, tick: u64,
    records: impl ExactSizeIterator<Item = Option<Row>>,
) -> Sample {
    let total_slots = records.len();
    let mut sample = Sample { region, query, frame, tick, total_slots, scanned: 0,
        matched: 0, rows: Vec::new(), index: None };
    for record in records.take(MAX_SCAN) {
        sample.scanned += 1;
        if let Some(row) = record {
            sample.matched += 1;
            if sample.rows.len() < MAX_ROWS { sample.rows.push(row); }
        }
    }
    sample
}

/// Iterate the actual projected lattice, not an enclosing native rectangle.
/// Count parity holes in the lattice budget. Ground and aircraft have
/// separate membership budgets, so a dense cell cannot starve the air scan.
/// The shared row cap still may omit air rows; partial is then true.
/// The closures borrow the native indexes; no global index rebuild.
pub(crate) fn collect_indexed<I: Iterator<Item = u64>>(
    grid: Grid, region: usize, query: Query, frame: u64, tick: u64, total_slots: usize,
    mut members: impl FnMut(LocalCell) -> I,
    air: impl Iterator<Item = u64>,
    mut resolve: impl FnMut(u64) -> Option<Row>,
) -> Sample {
    let mut stats = IndexStats::default();
    let mut sample = Sample { region, query, frame, tick, total_slots, scanned: 0,
        matched: 0, rows: Vec::new(), index: None };
    let mut seen = HashSet::new();
    let mut offer = |id| {
        // Resolve from the actual entity store, not cached cell position.
        // Footprints and ground/air overlap can repeat a stable ID.
        if !seen.insert(id) { return; }
        if let Some(row) = resolve(id).filter(|row| query.rect.contains(row.world)) {
            sample.matched += 1;
            if sample.rows.len() < MAX_ROWS { sample.rows.push(row); }
        }
    };
    if let Some(rect) = grid.tile(region).and_then(|tile| tile.intersection(query.rect)) {
        'cells: for v in rect.v..rect.v+rect.height {
            for u in rect.u..rect.u+rect.width {
                if stats.lattice_positions == MAX_LATTICE {
                    stats.cell_cap = true;
                    break 'cells;
                }
                stats.lattice_positions += 1;
                let Some((owner, cell)) = grid.unproject(WorldCell { u, v }) else { continue; };
                debug_assert_eq!(owner, region);
                stats.cell_queries += 1;
                for id in members(cell) {
                    if stats.cell_members == MAX_CELL_MEMBERS {
                        stats.cell_cap = true;
                        break 'cells;
                    }
                    stats.cell_members += 1;
                    offer(id);
                }
            }
        }
    }
    for id in air {
        if stats.air_members == MAX_AIR_MEMBERS {
            stats.air_cap = true;
            break;
        }
        stats.air_members += 1;
        offer(id);
    }
    sample.scanned = stats.cell_members + stats.air_members;
    sample.index = Some(stats);
    sample
}

#[derive(Clone, Default)]
pub(crate) struct RequestSlot(Arc<RwLock<Option<Query>>>);

#[derive(Clone)]
pub(crate) struct Reader(Arc<Mutex<Option<Arc<Sample>>>>);

impl Reader {
    pub(crate) fn latest(&self) -> Option<Arc<Sample>> {
        self.0.try_lock().ok().and_then(|value| value.clone())
    }
}

pub(crate) struct Publisher {
    requests: RequestSlot,
    latest: Reader,
    report: Report,
}

#[derive(Debug, Default)]
pub struct Report {
    pub last: Option<Arc<Sample>>,
    pub captures: u64,
    pub skipped_reads: u64,
    pub skipped_publishes: u64,
    pub scanned: u64,
    pub published_rows: u64,
    pub indexed_captures: u64,
    pub lattice_positions: u64,
    pub cell_queries: u64,
    pub cell_members: u64,
    pub air_members: u64,
    pub partial_captures: u64,
    pub total_work: Duration,
    pub max_work: Duration,
}

pub(crate) fn mailbox(requests: RequestSlot) -> (Publisher, Reader) {
    let reader = Reader(Arc::new(Mutex::new(None)));
    (Publisher { requests, latest: reader.clone(), report: Report::default() }, reader)
}

impl Publisher {
    pub(crate) fn capture(&mut self, tile: Viewport, produce: impl FnOnce(Query) -> Sample) {
        // Drop request lock before touching native state.
        let query = match self.requests.0.try_read() {
            Ok(value) => *value,
            Err(_) => { self.report.skipped_reads += 1; return; },
        };
        let Some(query) = query.filter(|q| intersects(tile, q.rect)) else { return; };
        let start = Instant::now();
        let sample = Arc::new(produce(query));
        self.report.captures += 1;
        self.report.scanned += sample.scanned as u64;
        if sample.partial() { self.report.partial_captures += 1; }
        if let Some(index) = sample.index {
            self.report.indexed_captures += 1;
            self.report.lattice_positions += index.lattice_positions as u64;
            self.report.cell_queries += index.cell_queries as u64;
            self.report.cell_members += index.cell_members as u64;
            self.report.air_members += index.air_members as u64;
        }
        self.report.last = Some(Arc::clone(&sample));
        match self.latest.0.try_lock() {
            Ok(mut slot) => {
                self.report.published_rows += sample.rows.len() as u64;
                *slot = Some(sample);
            }
            Err(_) => self.report.skipped_publishes += 1,
        }
        let elapsed = start.elapsed();
        self.report.total_work += elapsed;
        self.report.max_work = self.report.max_work.max(elapsed);
    }

    pub(crate) fn finish(self) -> Report { self.report }
}

/// Independent region stamps and explicit pending regions; no simultaneous
/// world image. This is intentionally not a Session-facing API.
pub struct Snapshot {
    pub query: Query,
    pub regions: Vec<Arc<Sample>>,
    pub pending: Vec<usize>,
}

pub(crate) struct Book {
    grid: Grid,
    requests: RequestSlot,
    current: Option<Query>,
    generation: u64,
    cache: Vec<Option<Arc<Sample>>>,
}

impl Book {
    pub(crate) fn new(grid: Grid, requests: RequestSlot) -> Self {
        Self { grid, requests, current: None, generation: 0, cache: vec![None; grid.count()] }
    }

    pub(crate) fn subscribe(&mut self, rect: Viewport) -> Result<Query, String> {
        self.subscribe_scope(rect, Scope::Stored)
    }

    pub(crate) fn subscribe_scope(&mut self, rect: Viewport, scope: Scope) -> Result<Query, String> {
        let world = self.grid.world();
        if rect.width == 0 || rect.height == 0
            || rect.u.checked_add(rect.width).is_none_or(|end| end > world.width)
            || rect.v.checked_add(rect.height).is_none_or(|end| end > world.height)
        { return Err("viewport outside grid or empty".into()); }
        if scope == Scope::Indexed && (0..self.grid.count()).any(|region| {
            self.grid.tile(region).and_then(|tile| tile.intersection(rect))
                .is_some_and(|clip| u64::from(clip.width)*u64::from(clip.height) > MAX_LATTICE as u64)
        }) {
            return Err("indexed viewport exceeds 4096 lattice positions per region; narrow it or use stored scope".into());
        }
        let generation = self.generation.checked_add(1).ok_or("viewport generation exhausted")?;
        let query = Query { generation, rect, scope };
        *self.requests.0.try_write().map_err(|_| "viewport request busy; retry")? = Some(query);
        self.generation = generation;
        self.current = Some(query);
        self.cache.fill(None);
        Ok(query)
    }

    pub(crate) fn clear(&mut self) -> Result<(), String> {
        *self.requests.0.try_write().map_err(|_| "viewport request busy; retry")? = None;
        self.current = None;
        self.cache.fill(None);
        Ok(())
    }

    pub(crate) fn insert(&mut self, region: usize, sample: Arc<Sample>) {
        if self.current != Some(sample.query) || sample.region != region { return; }
        let Some(slot) = self.cache.get_mut(region) else { return; };
        if slot.as_ref().is_none_or(|old| sample.frame >= old.frame && sample.tick >= old.tick) {
            *slot = Some(sample);
        }
    }

    pub(crate) fn snapshot(&self) -> Option<Snapshot> {
        let query = self.current?;
        let mut result = Snapshot { query, regions: Vec::new(), pending: Vec::new() };
        for (region, sample) in self.cache.iter().enumerate() {
            if !intersects(self.grid.tile(region).expect("valid region"), query.rect) { continue; }
            match sample {
                Some(sample) => result.regions.push(Arc::clone(sample)),
                None => result.pending.push(region),
            }
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: usize) -> Row {
        Row { local_id: id as u64, cell: LocalCell { x:32,y:32 },
            world: WorldCell { u:32,v:31 }, type_index: 0, local_slot: Some(0), observer: None }
    }

    #[test]
    fn caps_and_exact_completion() {
        let q = Query { generation:1, rect: Grid::new(1,1,32).unwrap().world(), scope: Scope::Stored };
        let sample = collect(0,q,6,6,(0..MAX_SCAN+1).map(|id| Some(row(id))));
        assert_eq!((sample.scanned,sample.matched,sample.rows.len()), (MAX_SCAN,MAX_SCAN,MAX_ROWS));
        assert!(sample.partial());
        let sample = collect(0,q,6,6,(0..MAX_ROWS).map(|id| Some(row(id))));
        assert!(!sample.partial());
        let sample = collect(0,q,6,6,(0..MAX_SCAN+1).map(|_| None));
        assert!(sample.partial()); // even when zero returned
    }

    #[test]
    fn indexed_clips_tiles_deduplicates_and_checks_current_anchor() {
        let grid = Grid::new(2,1,32).unwrap();
        let q = Query { generation:1, rect: Viewport {u:30,v:30,width:4,height:4}, scope:Scope::Indexed };
        let mut lookups = 0;
        let sample = collect_indexed(grid,0,q,6,6,100_000,
            |_| [1,2,4].into_iter(), [1,3,5].into_iter(), |id| {
                lookups += 1;
                let mut r = row(id as usize);
                if id == 4 { return None; } // stale membership
                if id == 5 { r.world.u = 40; } // current anchor outside query
                Some(r)
            });
        let index = sample.index.unwrap();
        assert_eq!((index.lattice_positions,index.cell_queries,index.cell_members,index.air_members),(16,8,24,3));
        assert_eq!(lookups,5);
        assert_eq!(sample.rows.iter().map(|r| r.local_id).collect::<Vec<_>>(),vec![1,2,3]);
        assert!(!sample.partial()); // huge physical slot count is irrelevant to this scope
    }

    #[test]
    fn indexed_member_caps_are_independent_and_exact_cap_is_complete() {
        let grid = Grid::new(1,1,32).unwrap();
        let q = Query {generation:1,rect:Viewport {u:32,v:31,width:1,height:1},scope:Scope::Indexed};
        let sample = collect_indexed(grid,0,q,6,6,MAX_CELL_MEMBERS+MAX_AIR_MEMBERS,
            |_| 0..MAX_CELL_MEMBERS as u64+1,
            20_000..20_000+MAX_AIR_MEMBERS as u64+1, |_| None);
        let stats = sample.index.unwrap();
        assert_eq!((stats.cell_members,stats.air_members),(MAX_CELL_MEMBERS,MAX_AIR_MEMBERS));
        assert!(stats.cell_cap && stats.air_cap && sample.partial());
        let sample = collect_indexed(grid,0,q,6,6,100_000,
            |_| 0..MAX_CELL_MEMBERS as u64,
            20_000..20_000+MAX_AIR_MEMBERS as u64, |_| None);
        assert!(!sample.partial());

        let sample = collect_indexed(grid,0,q,6,6,MAX_ROWS+1,
            |_| 0..MAX_ROWS as u64+1, std::iter::empty(),
            |id| Some(row(id as usize)));
        assert_eq!((sample.matched,sample.rows.len()),(MAX_ROWS+1,MAX_ROWS));
        assert!(sample.partial());
    }

    #[test]
    fn oversized_indexed_view_rejected_without_changing_generation() {
        let grid = Grid::new(2,1,64).unwrap();
        let mut book = Book::new(grid,RequestSlot::default());
        let old = book.subscribe(grid.world()).unwrap();
        assert!(book.subscribe_scope(grid.world(),Scope::Indexed).is_err());
        assert_eq!(book.snapshot().unwrap().query,old);
        let rect = Viewport{u:96,v:0,width:64,height:64};
        let new = book.subscribe_scope(rect,Scope::Indexed).unwrap();
        assert_eq!(new.generation,old.generation+1);
        assert_eq!(book.snapshot().unwrap().pending,vec![0,1]);
    }

    #[test]
    fn no_wait_no_stale_generation_and_only_intersecting_regions() {
        let grid = Grid::new(2,1,32).unwrap();
        let requests = RequestSlot::default();
        let (mut publisher, reader) = mailbox(requests.clone());
        let mut book = Book::new(grid,requests.clone());
        let q = book.subscribe(grid.tile(0).unwrap()).unwrap();
        publisher.capture(grid.tile(1).unwrap(), |_| panic!("outside view"));
        let request_lock = requests.0.write().unwrap();
        publisher.capture(grid.tile(0).unwrap(), |_| panic!("busy request"));
        drop(request_lock);
        publisher.capture(grid.tile(0).unwrap(), |q| collect(0,q,6,6,[Some(row(1))].into_iter()));
        book.insert(0,reader.latest().unwrap());
        assert_eq!(book.snapshot().unwrap().regions.len(),1);
        let q2 = book.subscribe(grid.tile(1).unwrap()).unwrap();
        assert!(q2.generation > q.generation);
        book.insert(0,reader.latest().unwrap());
        let snapshot = book.snapshot().unwrap();
        assert!(snapshot.regions.is_empty());
        assert_eq!(snapshot.pending,vec![1]);
        let lock = reader.0.lock().unwrap();
        publisher.capture(grid.tile(1).unwrap(), |q| collect(1,q,12,12,[None].into_iter()));
        drop(lock);
        let report = publisher.finish();
        assert_eq!((report.captures,report.skipped_reads,report.skipped_publishes),(2,1,1));
        book.insert(1,report.last.unwrap());
        assert!(book.snapshot().unwrap().pending.is_empty());
        assert!(book.subscribe(Viewport {u:u32::MAX,v:0,width:2,height:2}).is_err());
        book.clear().unwrap();
        assert!(book.snapshot().is_none());
    }
}
