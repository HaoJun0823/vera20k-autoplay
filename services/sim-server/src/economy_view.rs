// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Latest-value telemetry, not a second wallet. Native House owns every
//! credit mutation. No cross-region spending, transfers or global tick.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Native signed values preserved exactly, including wrapped counters and
/// storage-backed available money. None in a snapshot means the bound House
/// no longer exists, not an empty wallet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wallet {
    pub cash: i32,
    pub available: i32,
    pub spent: i32,
    pub score: i32,
    pub defeated: bool,
}

/// Rows in validated local seat order; neutral/system Houses excluded.
#[derive(Debug, PartialEq, Eq)]
pub struct RegionEconomy {
    pub region: usize,
    pub frame: u64,
    pub tick: u64,
    pub wallets: Vec<Option<Wallet>>,
}

#[derive(Clone)]
pub(crate) struct Reader {
    latest: Arc<Mutex<Arc<RegionEconomy>>>,
}

impl Reader {
    /// Never wait on a writer. The coordinator can retain its prior Arc.
    pub(crate) fn latest(&self) -> Option<Arc<RegionEconomy>> {
        self.latest.try_lock().ok().map(|value| Arc::clone(&*value))
    }
}

pub(crate) struct Publisher {
    latest: Arc<Mutex<Arc<RegionEconomy>>>,
    last: Arc<RegionEconomy>,
    captures: u64,
    skipped: u64,
    total_work: Duration,
    max_work: Duration,
}

/// Bounded report: no historical wallet vectors are accumulated.
#[derive(Debug)]
pub struct EconomyReport {
    pub last: Arc<RegionEconomy>,
    /// Includes the initial frame-zero sample.
    pub captures: u64,
    pub skipped: u64,
    /// Timing of periodic capture and nonblocking publication only.
    /// Excludes initial map load/boot snapshot.
    pub total_work: Duration,
    pub max_work: Duration,
}

pub(crate) fn mailbox(initial: RegionEconomy) -> (Publisher, Reader) {
    let last = Arc::new(initial);
    let latest = Arc::new(Mutex::new(Arc::clone(&last)));
    (Publisher {
        latest: Arc::clone(&latest), last, captures: 1, skipped: 0,
        total_work: Duration::ZERO, max_work: Duration::ZERO,
    }, Reader { latest })
}

impl Publisher {
    /// Snapshot only after a committed frame. One latest slot, no queue
    /// buildup and never a blocking lock on the simulation owner.
    pub(crate) fn capture(&mut self, produce: impl FnOnce() -> RegionEconomy) {
        let start = Instant::now();
        let value = Arc::new(produce());
        self.captures += 1;
        self.last = Arc::clone(&value);
        match self.latest.try_lock() {
            Ok(mut latest) => *latest = value,
            Err(_) => self.skipped += 1,
        }
        let elapsed = start.elapsed();
        self.total_work += elapsed;
        self.max_work = self.max_work.max(elapsed);
    }

    pub(crate) fn finish(self) -> EconomyReport {
        EconomyReport {
            last: self.last, captures: self.captures, skipped: self.skipped,
            total_work: self.total_work, max_work: self.max_work,
        }
    }
}

/// Coordinator-only cache. It contains observations, not spendable credits.
/// No single global tick or claim of simultaneous observation across owners.
pub(crate) struct Book {
    seats: Vec<usize>,
    regions: Vec<Option<Arc<RegionEconomy>>>,
}

impl Book {
    pub(crate) fn new(seats: Vec<usize>) -> Self {
        let regions = vec![None; seats.len()];
        Self { seats, regions }
    }

    /// Reject wrong region/shape and regressing stamps; duplicate snapshots
    /// must have identical contents. Region lifetimes cannot be reused in
    /// this prototype. A restarted match needs a fresh Book/epoch.
    pub(crate) fn insert(&mut self, region: usize, sample: Arc<RegionEconomy>) -> Result<(), String> {
        if sample.region != region || self.seats.get(region).copied() != Some(sample.wallets.len()) {
            return Err("economy sample region/roster mismatch".into());
        }
        let slot = &mut self.regions[region];
        if let Some(old) = slot {
            if sample.frame < old.frame || sample.tick < old.tick
                || (sample.frame == old.frame && sample.as_ref() != old.as_ref())
            {
                return Err("economy sample is stale or conflicting".into());
            }
        }
        *slot = Some(sample);
        Ok(())
    }

    pub(crate) fn get(&self, region: usize) -> Option<&RegionEconomy> {
        self.regions.get(region)?.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(region: usize, frame: u64, cash: i32) -> RegionEconomy {
        RegionEconomy { region, frame, tick: frame+10, wallets: vec![Some(Wallet {
            cash, available: cash, spent: 0, score: 0, defeated: false,
        })] }
    }

    #[test]
    fn slow_reader_never_blocks_and_final_sample_is_retained() {
        let (mut writer, reader) = mailbox(sample(0,0,100));
        let lock = reader.latest.lock().unwrap();
        writer.capture(|| sample(0,15,90));
        assert_eq!(lock.frame, 0);
        drop(lock);
        writer.capture(|| sample(0,30,80));
        assert_eq!(reader.latest().unwrap().frame, 30);
        let report = writer.finish();
        assert_eq!((report.captures, report.skipped, report.last.frame), (3,1,30));
    }

    #[test]
    fn no_stale_or_foreign_updates_and_signed_values_preserved() {
        let mut book = Book::new(vec![1,1]);
        book.insert(0,Arc::new(sample(0,30,-1))).unwrap();
        assert!(book.insert(0,Arc::new(sample(0,15,5))).is_err());
        assert!(book.insert(0,Arc::new(sample(1,30,5))).is_err());
        assert!(book.insert(0,Arc::new(sample(0,30,5))).is_err());
        book.insert(0,Arc::new(sample(0,30,-1))).unwrap();
        assert_eq!(book.get(0).unwrap().wallets[0].unwrap().cash,-1);
        assert!(book.get(1).is_none());
    }
}
