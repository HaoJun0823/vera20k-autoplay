// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Trusted local diagnostic viewport, not a replicated world or fog-of-war API.
//! Owners produce independently; current generation only, no global tick.

use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use crate::topology::{Grid, LocalCell, WorldCell, Viewport};

pub const INTERVAL: u64 = 6;
pub const MAX_SCAN: usize = 16_384;
pub const MAX_ROWS: usize = 2_048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Query {
    pub generation: u64,
    pub rect: Viewport,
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
}

#[derive(Debug)]
pub struct Sample {
    pub region: usize,
    pub query: Query,
    pub frame: u64,
    pub tick: u64,
    /// Physical slots including holes; bounded scan is independent of churn.
    pub total_slots: usize,
    pub scanned: usize,
    pub matched: usize,
    pub rows: Vec<Row>,
}

impl Sample {
    /// False means complete for stored records with projectable cells only.
    /// True means absence of an ID must not imply death or deletion.
    pub fn partial(&self) -> bool {
        self.scanned < self.total_slots || self.matched > self.rows.len()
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
        matched: 0, rows: Vec::new() };
    for record in records.take(MAX_SCAN) {
        sample.scanned += 1;
        if let Some(row) = record {
            sample.matched += 1;
            if sample.rows.len() < MAX_ROWS { sample.rows.push(row); }
        }
    }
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
        let world = self.grid.world();
        if rect.width == 0 || rect.height == 0
            || rect.u.checked_add(rect.width).is_none_or(|end| end > world.width)
            || rect.v.checked_add(rect.height).is_none_or(|end| end > world.height)
        { return Err("viewport outside grid or empty".into()); }
        let generation = self.generation.checked_add(1).ok_or("viewport generation exhausted")?;
        let query = Query { generation, rect };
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
            world: WorldCell { u:32,v:31 }, type_index: 0, local_slot: Some(0) }
    }

    #[test]
    fn caps_and_exact_completion() {
        let q = Query { generation:1, rect: Grid::new(1,1,32).unwrap().world() };
        let sample = collect(0,q,6,6,(0..MAX_SCAN+1).map(|id| Some(row(id))));
        assert_eq!((sample.scanned,sample.matched,sample.rows.len()), (MAX_SCAN,MAX_SCAN,MAX_ROWS));
        assert!(sample.partial());
        let sample = collect(0,q,6,6,(0..MAX_ROWS).map(|id| Some(row(id))));
        assert!(!sample.partial());
        let sample = collect(0,q,6,6,(0..MAX_SCAN+1).map(|_| None));
        assert!(sample.partial()); // even when zero returned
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
