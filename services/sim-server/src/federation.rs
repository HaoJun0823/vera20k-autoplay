// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Independent ordinary skirmishes, each loaded and advanced on its own
//! persistent OS thread. Serial/Parallel remain independent; Strict adds
//! a common frame commit fence, not cross-region gameplay or shared economy.

use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::topology::{EntityCell, Grid};
use crate::{AuthorityHost, FrameSample, LoadConfig, RunConfig, RunReport, load_skirmish};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Serial,
    Parallel,
    /// Independent owners with a common strict frame commit.
    Strict,
    /// Strict owner frames with experimental competitive roster and identity plane.
    Playable,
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
    pub cells: Option<Vec<EntityCell>>,
}

pub struct Report {
    pub elapsed: Duration,
    pub seats: Vec<Seat>,
    pub regions: Vec<RegionReport>,
    pub grid: Option<Grid>,
}

pub(crate) struct Pending<T> {
    pub(crate) start: Sender<()>,
    pub(crate) task: JoinHandle<Result<T, String>>,
}

/// Dropping an unreleased start token cancels a prepared task. All tasks are
/// joined on initialization failure, even if some have already loaded.
fn prepare<T: Send + 'static, F: FnOnce() -> Result<T, String> + 'static>(
    region: usize,
    initialize: impl FnOnce() -> Result<F, String> + Send + 'static,
) -> Result<Pending<T>, String> {
    prepare_with_ready(region, move || initialize().map(|run| (run, ()))).map(|(task, ())| task)
}

pub(crate) fn prepare_with_ready<T: Send + 'static, F: FnOnce() -> Result<T, String> + 'static, M: Send + 'static>(
    region: usize,
    initialize: impl FnOnce() -> Result<(F, M), String> + Send + 'static,
) -> Result<(Pending<T>, M), String> {
    let (ready_tx, ready_rx) = mpsc::channel();
    let (start, gate) = mpsc::channel();
    let task = thread::Builder::new()
        .name(format!("vera20k-region-{region}"))
        .stack_size(vera20k_core::util::GAME_STACK_BYTES)
        .spawn(move || {
            let (run, metadata) = match initialize() {
                Ok(pair) => pair,
                Err(error) => {
                    let _ = ready_tx.send(Err(error.clone()));
                    return Err(error);
                }
            };
            ready_tx.send(Ok(metadata)).map_err(|_| "coordinator gone".to_string())?;
            gate.recv().map_err(|_| "region startup cancelled".to_string())?;
            run()
        })
        .map_err(|e| format!("spawn region {region}: {e}"))?;
    match ready_rx.recv() {
        Ok(Ok(metadata)) => Ok((Pending { start, task }, metadata)),
        status => {
            drop(start);
            let _ = task.join();
            let error = status.ok().and_then(Result::err)
                .unwrap_or_else(|| "owner failed during loading".into());
            Err(format!("load region {region}: {error}"))
        }
    }
}

pub(crate) fn cancel<T>(tasks: Vec<Pending<T>>) {
    for Pending { start, task } in tasks {
        drop(start);
        let _ = task.join();
    }
}

pub(crate) fn finish<T>(task: JoinHandle<Result<T, String>>) -> Result<T, String> {
    task.join().map_err(|_| "region thread panicked".to_string())?
}

pub(crate) fn execute<T>(tasks: Vec<Pending<T>>, mode: Mode) -> Result<Vec<T>, String> {
    let mut results = Vec::with_capacity(tasks.len());
    // Release all parallel owners before joining any; Strict has its own
    // recurring fence inside the owner loop.
    match mode {
        Mode::Parallel | Mode::Strict | Mode::Playable => {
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
    run_with_grid(loads, config, mode, None)
}

pub(crate) fn validate_grid(runtime: &vera20k_core::sim::runtime::SimRuntime, grid: Option<Grid>, region: usize) -> Result<(), String> {
    if let Some(grid) = grid {
        let sim = &runtime.simulation;
        let n = grid.native_size() as i32;
        if sim.playfield_bounds().is_none_or(|b| b.base != n)
            || sim.playfield_size_height() != Some(n)
        {
            return Err(format!("region {region}: loaded map does not match declared square Size {n}"));
        }
        if let Some(raw)=grid.padded_local_size(region){
            let expected=vera20k_core::sim::cell_rect::PlayfieldBounds::from_raw_local_size(n,n,raw);
            if sim.playfield_bounds()!=Some(expected){
                return Err(format!("region {region}: padded native LocalSize mismatch"));
            }
        }
    }
    Ok(())
}

/// Optional logical placement + final diagnostic cells. The grid must match
/// the actual square map sizes from the loaded native playfield.
pub fn run_with_grid(loads: Vec<LoadConfig>, config: RunConfig, mode: Mode, grid: Option<Grid>)
    -> Result<Report, String>
{
    if mode==Mode::Playable {
        let (prepared,_client)=crate::playable::prepare(loads,config,grid.ok_or("playable mode requires grid")?,1)?;
        return prepared.run();
    }
    if grid.is_some_and(|g| g.count() != loads.len()) {
        return Err("grid region count differs from map count".into());
    }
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
    let (control, tickets) = if mode == Mode::Strict {
        let (control, tickets) = crate::frame_gate::Controller::new(loads.len(), frames.get())?;
        (Some(control), tickets.into_iter().map(Some).collect::<Vec<_>>())
    } else {
        (None, (0..loads.len()).map(|_| None).collect())
    };
    let mut tasks = Vec::new();
    for (region, (load, ticket)) in loads.into_iter().zip(tickets).enumerate() {
        let task = prepare(region, move || {
            let runtime = load_skirmish(&load)?;
            validate_grid(&runtime, grid, region)?;
            let (host, client) = if load.fixed_ffa {
                let (_, ids) = crate::live::inspect_boot(&runtime, region, load.computers)?;
                AuthorityHost::new_fixed_ffa(runtime, ids)?
            } else {
                AuthorityHost::new(runtime)?
            };
            Ok(move || {
                let begin = Instant::now();
                let result = if let Some(ticket) = ticket {
                    // No untagged commands or client-dependent waits in strict 11J.
                    drop(client);
                    host.run_strict_sampled(config, ticket, grid.is_some())
                } else {
                    let result = if grid.is_some() {
                        host.run_sampled_cells(config).map(|(r, s, c)| (r, s, Some(c)))
                    } else {
                        host.run_sampled(config).map(|(r, s)| (r, s, None))
                    };
                    drop(client);
                    result
                };
                let elapsed = begin.elapsed();
                let (report, samples, cells) = result?;
                Ok(RegionReport { region, elapsed, report, samples, cells })
            })
        });
        match task {
            Ok(task) => tasks.push(task),
            Err(error) => {
                if let Some(control) = &control { control.abort(error.clone()); }
                cancel(tasks);
                return Err(error);
            }
        }
    }
    let start = Instant::now();
    let regions = execute(tasks, mode).map_err(|error| {
        if let Some(control) = &control { control.abort(error) } else { error }
    })?;
    if let Some(control) = &control {
        if control.committed() != frames.get()
            || regions.iter().any(|region| region.report.final_projection.committed_frames != frames.get())
        {
            return Err(control.abort("strict final watermark mismatch".into()));
        }
    }
    Ok(Report { elapsed: start.elapsed(), seats, regions, grid })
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
    fn metadata_arrives_before_run_and_cancel_never_runs_owner() {
        let (tx, rx) = mpsc::channel();
        let (pending, metadata) = prepare_with_ready(0, move || {
            Ok((move || { tx.send(()).unwrap(); Ok(()) }, 42))
        }).unwrap();
        assert_eq!(metadata, 42);
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
        cancel(vec![pending]);
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected)));
    }

    #[test]
    fn failure_is_returned_after_joining_every_owner() {
        let tasks = vec![prepare(0, || Ok(|| Err("failed".into()))).unwrap(), prepare(1, || Ok(|| Ok(1))).unwrap()];
        assert_eq!(execute(tasks, Mode::Parallel).unwrap_err(), "failed");
    }
}
