// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Independent ordinary skirmishes, each loaded and advanced on its own
//! persistent OS thread. No world sharing, per-frame cross-region barrier,
//! migration, shared economy, or gameplay projection in this first milestone.

use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::{AuthorityHost, FrameSample, LoadConfig, RunConfig, RunReport, load_skirmish};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Serial,
    Parallel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeatKind {
    Local,
    Computer,
}

/// A coordinator-owned directory, not an authoritative House/economy replica.
/// Local slot zero is the local client; subsequent slots are logical AI seats
/// in launch-roster order, not native House IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    pub global_id: usize,
    pub region: usize,
    pub local_slot: usize,
    pub kind: SeatKind,
}

pub fn seat_directory(computers: &[usize]) -> Vec<Seat> {
    let mut seats = Vec::new();
    for (region, &count) in computers.iter().enumerate() {
        for local_slot in 0..=count {
            seats.push(Seat {
                global_id: seats.len(),
                region,
                local_slot,
                kind: if local_slot == 0 { SeatKind::Local } else { SeatKind::Computer },
            });
        }
    }
    seats
}

pub struct RegionReport {
    pub region: usize,
    pub elapsed: Duration,
    pub report: RunReport,
    pub samples: Vec<FrameSample>,
}

pub struct Report {
    pub elapsed: Duration,
    pub seats: Vec<Seat>,
    pub regions: Vec<RegionReport>,
}

struct Pending<T> {
    start: Sender<()>,
    task: JoinHandle<Result<T, String>>,
}

/// Dropping an unreleased start token cancels a prepared task. All tasks are
/// joined on initialization failure, even if some have already loaded.
fn prepare<T: Send + 'static, F: FnOnce() -> Result<T, String>>(
    region: usize,
    initialize: impl FnOnce() -> Result<F, String> + Send + 'static,
) -> Result<Pending<T>, String> {
    let (ready_tx, ready_rx) = mpsc::channel();
    let (start, gate) = mpsc::channel();
    let task = thread::Builder::new()
        .name(format!("vera20k-region-{region}"))
        .stack_size(vera20k_core::util::GAME_STACK_BYTES)
        .spawn(move || {
            let run = match initialize() {
                Ok(run) => run,
                Err(error) => {
                    let _ = ready_tx.send(Err(error.clone()));
                    return Err(error);
                }
            };
            ready_tx.send(Ok(())).map_err(|_| "coordinator gone".to_string())?;
            gate.recv().map_err(|_| "region startup cancelled".to_string())?;
            run()
        })
        .map_err(|e| format!("spawn region {region}: {e}"))?;
    match ready_rx.recv() {
        Ok(Ok(())) => Ok(Pending { start, task }),
        status => {
            drop(start);
            let _ = task.join();
            let error = status.ok().and_then(Result::err)
                .unwrap_or_else(|| "owner failed during loading".into());
            Err(format!("load region {region}: {error}"))
        }
    }
}

fn cancel<T>(tasks: Vec<Pending<T>>) {
    for Pending { start, task } in tasks {
        drop(start);
        let _ = task.join();
    }
}

fn finish<T>(task: JoinHandle<Result<T, String>>) -> Result<T, String> {
    task.join().map_err(|_| "region thread panicked".to_string())?
}

fn execute<T>(tasks: Vec<Pending<T>>, mode: Mode) -> Result<Vec<T>, String> {
    let mut results = Vec::with_capacity(tasks.len());
    // No frame barrier: the only gate is the one-time benchmark start.
    match mode {
        Mode::Parallel => {
            let handles: Vec<_> = tasks.into_iter().map(|Pending { start, task }| {
                let _ = start.send(());
                task
            }).collect();
            for task in handles {
                results.push(finish(task));
            }
        }
        Mode::Serial => {
            for Pending { start, task } in tasks {
                let _ = start.send(());
                results.push(finish(task));
            }
        }
    }
    // Collect errors only after joining every owner.
    results.into_iter().collect()
}

/// Load all ordinary matches, then run the same workload serially or in
/// parallel. Region owners initialize on their own threads, serially at boot,
/// so loader TLS remains on the owner and startup is excluded from timing.
pub fn run(loads: Vec<LoadConfig>, config: RunConfig, mode: Mode) -> Result<Report, String> {
    if loads.is_empty() || loads.len() > 32 {
        return Err("expected 1..=32 independent regions".into());
    }
    let frames = config.max_frames.ok_or("federation benchmark requires a frame limit")?;
    if frames.get() > 1_000_000 || config.paced {
        return Err("federation requires unpaced 1..=1000000 committed frames".into());
    }
    let counts: Vec<_> = loads.iter().map(|load| load.computers).collect();
    if counts.iter().any(|&n| !(1..=119).contains(&n)) {
        return Err("each region requires 1..=119 computers".into());
    }
    let seats = seat_directory(&counts);
    let mut tasks = Vec::new();
    for (region, load) in loads.into_iter().enumerate() {
        let task = prepare(region, move || {
            let (host, client) = AuthorityHost::new(load_skirmish(&load)?)?;
            Ok(move || {
                let begin = Instant::now();
                let result = host.run_sampled(config);
                let elapsed = begin.elapsed();
                drop(client);
                let (report, samples) = result?;
                Ok(RegionReport { region, elapsed, report, samples })
            })
        });
        match task {
            Ok(task) => tasks.push(task),
            Err(error) => {
                cancel(tasks);
                return Err(error);
            }
        }
    }
    let start = Instant::now();
    let regions = execute(tasks, mode)?;
    Ok(Report { elapsed: start.elapsed(), seats, regions })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    #[test]
    fn directory_has_unique_global_seats_and_local_routes() {
        let seats = seat_directory(&[2, 1]);
        assert_eq!(seats.len(), 5);
        assert_eq!(seats[3], Seat { global_id: 3, region: 1, local_slot: 0, kind: SeatKind::Local });
        assert_eq!(seats[4].kind, SeatKind::Computer);
        assert!(seats.iter().enumerate().all(|(i, s)| i == s.global_id));
    }

    #[test]
    fn parallel_owners_overlap_and_are_distinct_threads() {
        let barrier = Arc::new(Barrier::new(2));
        let tasks = (0..2).map(|region| {
            let barrier = barrier.clone();
            prepare(region, move || Ok(move || {
                barrier.wait();
                Ok(thread::current().id())
            })).unwrap()
        }).collect();
        let ids = execute(tasks, Mode::Parallel).unwrap();
        assert_ne!(ids[0], ids[1]);
    }

    #[test]
    fn serial_runs_in_region_order_and_keeps_owner_threads() {
        let tasks = (0..3).map(|region| prepare(region, move || Ok(move || Ok(region))).unwrap()).collect();
        assert_eq!(execute(tasks, Mode::Serial).unwrap(), vec![0, 1, 2]);
    }

    #[test]
    fn failure_is_returned_after_joining_every_owner() {
        let tasks = vec![prepare(0, || Ok(|| Err("failed".into()))).unwrap(), prepare(1, || Ok(|| Ok(1))).unwrap()];
        assert_eq!(execute(tasks, Mode::Parallel).unwrap_err(), "failed");
    }
}
