// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, TryLockError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use vera20k_core::sim::command::Command;
use vera20k_core::sim::runtime::SimRuntime;

use crate::engine::Engine;

const INBOX_CAPACITY: usize = 1024;
const COMMANDS_PER_FRAME: usize = 128;
const MAX_SAMPLED_FRAMES: u64 = 1_000_000;

/// Diagnostic projection only: no hidden objects or writable world reference.
/// The gameplay projection with entity deltas is a later milestone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Projection {
    pub tick: u64,
    pub objects: usize,
    pub committed_frames: u64,
    pub queued_commands: u64,
    pub rejected_commands: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct RunConfig {
    pub tick_ms: NonZeroU32,
    /// Relative limit of committed frames for this run; None is unbounded.
    pub max_frames: Option<NonZeroU64>,
    pub paced: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    Limit,
    MatchEnded,
    Requested,
}

#[derive(Clone, Copy, Debug)]
pub struct RunReport {
    pub reason: StopReason,
    pub final_projection: Projection,
    pub final_hash: u64,
    /// Time inside frame/ingress/diagnostic projection work, excluding pacing.
    pub total_work: Duration,
    pub max_frame_work: Duration,
    pub projection_skips: u64,
    pub region_stats: vera20k_core::sim::projectile::RegionFlightStats,
    pub region_anim_stats: vera20k_core::sim::anim_class::RegionAnimStats,
    pub claim_region_stats: vera20k_core::sim::occupancy::RegionClaimStats,
    pub occupancy_region_stats: vera20k_core::sim::occupancy::RegionOccupancyStats,
    pub actor_region_stats: vera20k_core::sim::entity_store::ActorRegionStats,
}

/// Optional benchmark-only sample; never retains a world or presentation copy.
#[derive(Clone, Copy, Debug)]
pub struct FrameSample {
    pub frame: u64,
    pub world_tick: u64,
    pub sim_work: Duration,
    pub host_work: Duration,
    /// Strict-mode fence wall time; zero in all ordinary modes.
    pub sync_wait: Duration,
    pub serial_wait: Duration,
    /// Strict owner diagnostics: begin includes pre-step phase waits.
    pub pre_work: Duration,
    pub phase_wait: Duration,
    pub post_work: Duration,
    /// Only the last owner executes the commit callback.
    pub commit_work: Duration,
    /// Actual interval between global commits (zero for first/ordinary frame).
    pub commit_interval: Duration,
    pub objects: usize,
}

/// In-process trusted endpoint, not a remote authentication interface.
/// Submissions never wait on the simulation; full/disconnected is explicit.
pub struct LocalClient {
    inner: Client<Command>,
}

impl LocalClient {
    pub fn try_submit(&self, order: Command) -> Result<(), TrySendError<Command>> {
        self.inner.sender.try_send(order)
    }

    /// None means the publisher is busy or poisoned; keep the previous view.
    pub fn latest(&self) -> Option<Projection> {
        self.inner.latest()
    }

    pub fn request_stop(&self) {
        self.inner.stop.store(true, Ordering::Release);
    }
}

/// The sole owner of an actual VERA20k runtime for the entire run.
/// No runtime borrow, mutable world handle or full-world copy escapes.
pub struct AuthorityHost {
    inner: Host<Engine>,
}

impl AuthorityHost {
    pub fn new(runtime: SimRuntime) -> Result<(Self, LocalClient), String> {
        let (inner, client) = Host::new(Engine::new(runtime)?);
        Ok((Self { inner }, LocalClient { inner: client }))
    }

    pub(crate) fn new_fixed_ffa(runtime: SimRuntime, ids: Vec<vera20k_core::sim::intern::InternedId>) -> Result<(Self, LocalClient), String> {
        let (inner, client) = Host::new(Engine::new_fixed_ffa(runtime, ids)?);
        Ok((Self { inner }, LocalClient { inner: client }))
    }

    pub(crate) fn from_playable_engine(engine: Engine) -> Self {
        let (inner, client)=Host::new(engine);
        drop(client);
        Self { inner }
    }

    pub(crate) fn new_federated(runtime: SimRuntime) -> Result<(Self, LocalClient), String> {
        let (inner, client) = Host::new(Engine::new_federated(runtime)?);
        Ok((Self { inner }, LocalClient { inner: client }))
    }

    /// Create telemetry on the owner after ordinary scenario loading.
    pub(crate) fn economy_mailbox(&self, region: usize,
        house_ids: &[vera20k_core::sim::intern::InternedId],
    ) -> (crate::economy_view::Publisher, crate::economy_view::Reader) {
        crate::economy_view::mailbox(self.inner.driver.economy_snapshot(region, house_ids, 0))
    }

    pub(crate) fn boot_borders(&self, grid: crate::topology::Grid, region: usize,
        house_ids: &[vera20k_core::sim::intern::InternedId], port: &mut crate::border::Port,
    ) {
        port.capture(|rect| self.inner.driver.border_sample(grid, region, house_ids, 0, rect));
    }

    /// Live federation only: economy every 15 committed frames; subscribed
    /// viewport every 6. Both at configured limit. Never capture after
    /// an uncommitted native end/error.
    pub(crate) fn run_with_views(self, config: RunConfig, region: usize,
        grid: crate::topology::Grid,
        house_ids: Vec<vera20k_core::sim::intern::InternedId>,
        publisher: crate::economy_view::Publisher,
        view: crate::battle_view::Publisher,
        border: Option<crate::border::Port>,
    ) -> Result<(RunReport, crate::economy_view::EconomyReport, crate::battle_view::Report, Option<crate::border::Report>), String> {
        self.run_with_joint_views(config,region,grid,house_ids,publisher,view,border,None,None,None)
    }

    /// Experimental live owner lane. The ordinary host loop remains the
    /// sole frame driver; a bounded protocol pump runs at frame boundaries.
    pub(crate) fn run_with_joint_views(mut self, config: RunConfig, region: usize,
        grid: crate::topology::Grid,
        house_ids: Vec<vera20k_core::sim::intern::InternedId>,
        mut publisher: crate::economy_view::Publisher,
        mut view: crate::battle_view::Publisher,
        mut border: Option<crate::border::Port>,
        mut joint: Option<crate::native_probe::joint::Worker>,
        samples: Option<&mut Vec<FrameSample>>,
        native_view: Option<crate::native_view::Capture>,
    ) -> Result<(RunReport, crate::economy_view::EconomyReport, crate::battle_view::Report, Option<crate::border::Report>), String> {
        // All peers publish boot summaries before the one-time release.
        // Poll before the first native frame; never require a response.
        if let Some(port) = border.as_mut() { port.poll(); }
        let tile = grid.tile(region).ok_or("invalid view region")?;
        let report = {
            let mut observe = |engine: &Engine, projection: Projection| {
                let frame = projection.committed_frames;
                if let Some(capture) = &native_view { capture.publish(engine.runtime(), frame); }
                if frame % 15 == 0 || config.max_frames.is_some_and(|n| n.get() == frame) {
                    publisher.capture(|| engine.economy_snapshot(region, &house_ids, frame));
                }
                if let Some(port) = border.as_mut() {
                    if frame % crate::border::INTERVAL == 0 || config.max_frames.is_some_and(|n| n.get() == frame) {
                        port.capture(|rect| engine.border_sample(grid, region, &house_ids, frame, rect));
                        port.poll();
                    }
                }
                if frame % crate::battle_view::INTERVAL == 0 || config.max_frames.is_some_and(|n| n.get() == frame) {
                    view.capture(tile, |query| engine.battle_view(grid, region, &house_ids, frame, query));
                }
            };
            if let Some(worker)=joint.as_mut() {
                self.inner.run_inner_with_boundary(config,samples,Some(&mut observe),Some(&mut |engine:&mut Engine,p|worker.pump(engine.runtime_mut(),p.committed_frames)))?
            } else {
                self.inner.run_inner(config, samples, Some(&mut observe))?
            }
        };
        Ok((report, publisher.finish(), view.finish(), border.map(crate::border::Port::finish)))
    }

    /// Standalone binary runs the same owner loop directly.
    pub fn run(self, config: RunConfig) -> Result<RunReport, String> {
        self.inner.run(config)
    }

    /// Opt-in stock session. Existing local and regional run paths are unchanged.
    pub(crate) fn run_stock_session(mut self, config: RunConfig, owner: &crate::session::Owner,
        mut oracle: Option<crate::stock_oracle::Oracle>, residency_at: Option<u64>)
        -> Result<(RunReport, Option<crate::stock_oracle::OracleReport>), String>
    {
        let failure = std::cell::RefCell::new(None::<String>);
        let mut residency = None;
        let report = self.inner.run_inner_with_boundary(config, None,
            Some(&mut |engine, projection| {
                if let Err(error) = owner.commit(projection.committed_frames) {
                    *failure.borrow_mut() = Some(error);
                    return;
                }
                if let Some(trace) = oracle.as_mut() {
                    trace.capture(engine.runtime(), projection.committed_frames, false);
                }
            }),
            Some(&mut |engine, projection| {
                if let Some(error) = failure.borrow().as_ref() { return Err(error.clone()); }
                if residency_at == Some(projection.committed_frames) {
                    let sim = &mut engine.runtime_mut().simulation;
                    let ids: Vec<_> = sim.entities().iter_sorted().map(|(id, _)| id).collect();
                    residency = Some(sim.federation_residency_roundtrip(&ids)?);
                }
                owner.begin(engine, projection.committed_frames + 1)
            }))?;
        if let Some(error) = failure.into_inner() { return Err(error); }
        if residency_at.is_some() && residency.is_none() {
            return Err("requested residency audit frontier was not reached".into());
        }
        let trace = oracle.map(|trace| trace.finish(self.inner.driver.runtime(), &report, residency));
        Ok((report, trace))
    }

    /// Collect only committed frames, bounded and without file I/O in the loop.
    pub fn run_sampled(self, config: RunConfig) -> Result<(RunReport, Vec<FrameSample>), String> {
        self.inner.run_sampled(config)
    }

    /// Opt-in final offline diagnostic projection, captured on the owner.
    /// Never used by the ordinary server or on every committed frame.
    pub fn run_sampled_cells(mut self, config: RunConfig)
        -> Result<(RunReport, Vec<FrameSample>, Vec<crate::topology::EntityCell>), String>
    {
        let (report, samples) = self.inner.sample_retained(config)?;
        Ok((report, samples, self.inner.driver.entity_cells()))
    }

    /// Finite 11J diagnostic: same Engine and owner loop, strict global fence.
    /// There is no exposed live ingress until tick-tagged commands are added.
    pub(crate) fn run_strict_sampled(self, config: RunConfig, gate: crate::frame_gate::Owner,
        cells: bool) -> Result<(RunReport, Vec<FrameSample>, Option<Vec<crate::topology::EntityCell>>), String> {
        self.run_playable_sampled(config,gate,cells,None)
    }

    pub(crate) fn run_playable_sampled(mut self, config: RunConfig, mut gate: crate::frame_gate::Owner,
        cells: bool, mut lane: Option<crate::playable::Lane>) -> Result<(RunReport, Vec<FrameSample>, Option<Vec<crate::topology::EntityCell>>), String> {
        let limit = config.max_frames.map(NonZeroU64::get)
            .filter(|&n| n <= MAX_SAMPLED_FRAMES)
            .ok_or("strict sampling requires a finite limit of at most 1000000 frames")?;
        let mut samples = Vec::new();
        samples.try_reserve_exact(limit as usize).map_err(|e| e.to_string())?;
        let hooks=lane.as_mut().map(|lane|lane as &mut dyn CoordinatedHooks<Engine>);
        let report = self.inner.run_coordinated_lane(config, Some(&mut samples), None, None, Some(&mut gate), hooks)?;
        gate.finish()?;
        let cells = cells.then(|| self.inner.driver.entity_cells());
        Ok((report, samples, cells))
    }

    /// The integrated client can instead move the owner onto a dedicated
    /// thread. Dropping the client does not stop the host. Call request_stop
    /// then join when ending a local match; do not join on the render loop.
    pub fn spawn(self, config: RunConfig) -> std::io::Result<JoinHandle<Result<RunReport, String>>> {
        thread::Builder::new()
            .name("vera20k-authority".into())
            .stack_size(vera20k_core::util::GAME_STACK_BYTES)
            .spawn(move || self.run(config))
    }
}

pub(crate) trait CoordinatedHooks<D> {
    fn begin(&mut self,driver:&mut D,frame:u64,gate:&mut crate::frame_gate::Owner)->Result<(),String>;
    fn stage(&mut self,driver:&mut D,frame:u64)->Result<(),String>;
    fn commit(&mut self,frame:u64)->Result<(),String>;
}

// Internal engine seam makes scheduler invariants testable without retail files.
// It is not a second simulation implementation.
pub(crate) trait Driver {
    type Order;
    fn submit(&mut self, order: Self::Order) -> bool;
    fn step(&mut self, tick_ms: u32) -> Result<bool, String>;
    fn tick(&self) -> u64;
    fn objects(&self) -> usize;
    fn state_hash(&self) -> u64;
    fn claim_region_stats(&self) -> vera20k_core::sim::occupancy::RegionClaimStats {
        Default::default()
    }
    fn occupancy_region_stats(&self) -> vera20k_core::sim::occupancy::RegionOccupancyStats {
        Default::default()
    }
    fn actor_region_stats(&self) -> vera20k_core::sim::entity_store::ActorRegionStats {
        Default::default()
    }
    fn region_anim_stats(&self) -> vera20k_core::sim::anim_class::RegionAnimStats {
        Default::default()
    }
    fn region_stats(&self) -> vera20k_core::sim::projectile::RegionFlightStats {
        Default::default()
    }
}

struct Client<O> {
    sender: SyncSender<O>,
    snapshot: Arc<Mutex<Projection>>,
    stop: Arc<AtomicBool>,
}

impl<O> Client<O> {
    fn latest(&self) -> Option<Projection> {
        self.snapshot.try_lock().ok().map(|value| *value)
    }
}

struct Host<D: Driver> {
    driver: D,
    inbox: Receiver<D::Order>,
    snapshot: Arc<Mutex<Projection>>,
    stop: Arc<AtomicBool>,
    projection: Projection,
    projection_skips: u64,
}

impl<D: Driver> Host<D> {
    fn new(driver: D) -> (Self, Client<D::Order>) {
        let (sender, inbox) = sync_channel(INBOX_CAPACITY);
        let projection = Projection {
            tick: driver.tick(),
            objects: driver.objects(),
            ..Projection::default()
        };
        let snapshot = Arc::new(Mutex::new(projection));
        let stop = Arc::new(AtomicBool::new(false));
        let client = Client {
            sender,
            snapshot: Arc::clone(&snapshot),
            stop: Arc::clone(&stop),
        };
        (Self {
            driver,
            inbox,
            snapshot,
            stop,
            projection,
            projection_skips: 0,
        }, client)
    }

    fn drain_ingress(&mut self) {
        for _ in 0..COMMANDS_PER_FRAME {
            let Ok(order) = self.inbox.try_recv() else {
                // Both Empty and Disconnected are "no more input now".
                break;
            };
            if self.driver.submit(order) {
                self.projection.queued_commands += 1;
            } else {
                self.projection.rejected_commands += 1;
            }
        }
    }

    fn publish(&mut self) {
        self.projection.tick = self.driver.tick();
        self.projection.objects = self.driver.objects();
        match self.snapshot.try_lock() {
            Ok(mut latest) => *latest = self.projection,
            Err(TryLockError::WouldBlock | TryLockError::Poisoned(_)) => {
                // A slow/dead reader cannot hold the authoritative thread.
                // The next committed projection replaces this skipped view.
                self.projection_skips += 1;
            }
        }
    }

    fn run(mut self, config: RunConfig) -> Result<RunReport, String> {
        self.run_inner(config, None, None)
    }

    fn run_sampled(mut self, config: RunConfig) -> Result<(RunReport, Vec<FrameSample>), String> {
        self.sample_retained(config)
    }

    fn sample_retained(&mut self, config: RunConfig) -> Result<(RunReport, Vec<FrameSample>), String> {
        let limit = config.max_frames.map(NonZeroU64::get)
            .filter(|&n| n <= MAX_SAMPLED_FRAMES)
            .ok_or("CSV sampling requires a finite limit of at most 1000000 frames")?;
        let mut samples = Vec::new();
        samples.try_reserve_exact(limit as usize).map_err(|e| e.to_string())?;
        let report = self.run_inner(config, Some(&mut samples), None)?;
        Ok((report, samples))
    }

    fn run_inner(&mut self, config: RunConfig, samples: Option<&mut Vec<FrameSample>>,
        observer: Option<&mut dyn FnMut(&D, Projection)>,
    ) -> Result<RunReport, String> {
        self.run_inner_with_boundary(config,samples,observer,None)
    }

    fn run_inner_with_boundary(&mut self, config: RunConfig, samples: Option<&mut Vec<FrameSample>>,
        observer: Option<&mut dyn FnMut(&D, Projection)>,
        boundary: Option<&mut dyn FnMut(&mut D,Projection)->Result<(),String>>,
    ) -> Result<RunReport, String> {
        self.run_coordinated(config, samples, observer, boundary, None)
    }

    fn run_coordinated(&mut self, config: RunConfig, samples: Option<&mut Vec<FrameSample>>,
        observer: Option<&mut dyn FnMut(&D, Projection)>,
        boundary: Option<&mut dyn FnMut(&mut D,Projection)->Result<(),String>>,
        gate: Option<&mut crate::frame_gate::Owner>,
    ) -> Result<RunReport, String> {
        self.run_coordinated_lane(config,samples,observer,boundary,gate,None)
    }

    fn run_coordinated_lane(&mut self, config: RunConfig, mut samples: Option<&mut Vec<FrameSample>>,
        mut observer: Option<&mut dyn FnMut(&D, Projection)>,
        mut boundary: Option<&mut dyn FnMut(&mut D,Projection)->Result<(),String>>,
        mut gate: Option<&mut crate::frame_gate::Owner>,
        mut hooks: Option<&mut dyn CoordinatedHooks<D>>,
    ) -> Result<RunReport, String> {
        if hooks.is_some() && gate.is_none() {return Err("coordinated hooks require strict gate".into());}
        if let Some(owner) = gate.as_ref() {
            if (config.paced && hooks.is_none()) || observer.is_some() || boundary.is_some()
                || self.driver.tick() != 0 || self.projection.committed_frames != 0
            {
                return Err(owner.fail("strict diagnostic requires fresh owner without independent ingress/views"));
            }
        }
        let step = Duration::from_millis(u64::from(config.tick_ms.get()));
        let mut total = Duration::ZERO;
        let mut max = Duration::ZERO;
        let reason = loop {
            if self.stop.load(Ordering::Acquire) {
                if let Some(owner) = gate.as_ref() {
                    return Err(owner.fail("owner stop requested"));
                }
                break StopReason::Requested;
            }
            if config.max_frames.is_some_and(|n| self.projection.committed_frames >= n.get()) {
                break StopReason::Limit;
            }

            if gate.as_ref().is_some_and(|owner|owner.stopped_at_boundary()){
                break StopReason::Requested;
            }
            let start = Instant::now();
            let next_frame = self.projection.committed_frames + 1;
            if let Some(owner) = gate.as_mut() {
                owner.check_next(next_frame)?;
                if let Some(hooks)=hooks.as_mut(){
                    hooks.begin(&mut self.driver,next_frame,owner).map_err(|e|owner.fail(e))?;
                }
            } else {
                if let Some(pump)=boundary.as_mut() {pump(&mut self.driver,self.projection)?;}
                self.drain_ingress();
            }
            let strict_sample=gate.is_some()&&samples.is_some();
            let pre_work=if strict_sample{start.elapsed()}else{Duration::ZERO};
            let serial_wait = if let Some(owner)=gate.as_ref(){owner.begin_native(next_frame)?}else{Duration::ZERO};
            let sim_start = samples.is_some().then(Instant::now);
            let committed = self.driver.step(config.tick_ms.get()).map_err(|error| {
                if let Some(owner) = gate.as_ref() { owner.fail(&error) } else { error }
            })?;
            let sim_work = sim_start.map(|t| t.elapsed());
            if !committed {
                // Never publish an uncommitted/failed frame as a committed tick.
                if let Some(owner) = gate.as_ref() {
                    return Err(owner.fail("native local match ended before common frame limit"));
                }
                break StopReason::MatchEnded;
            }
            if let Some(owner)=gate.as_ref(){owner.end_native(next_frame)?;}
            let mut post_work=Duration::ZERO;
            let mut commit_work=Duration::ZERO;
            let mut phase_wait=Duration::ZERO;
            let sync_wait = if let Some(owner) = gate.as_mut() {
                let post_start=strict_sample.then(Instant::now);
                if self.driver.tick() != next_frame {
                    return Err(owner.fail(format!("native tick {} != expected {next_frame}", self.driver.tick())));
                }
                if let Some(hooks)=hooks.as_mut(){
                    hooks.stage(&mut self.driver,next_frame).map_err(|e|owner.fail(e))?;
                    post_work=post_start.map_or(Duration::ZERO,|t|t.elapsed());
                    phase_wait=owner.phase_wait();
                    owner.arrive_with(next_frame,|frame|{
                        let started=strict_sample.then(Instant::now);
                        let result=hooks.commit(frame);
                        commit_work=started.map_or(Duration::ZERO,|t|t.elapsed());
                        result
                    })?
                } else {
                    post_work=post_start.map_or(Duration::ZERO,|t|t.elapsed());
                    phase_wait=owner.phase_wait();
                    owner.arrive(next_frame)?
                }
            } else {
                Duration::ZERO
            };
            self.projection.committed_frames = next_frame;
            self.publish();
            if let Some(observe) = observer.as_mut() {
                observe(&self.driver, self.projection);
            }
            let work = start.elapsed();
            total += work;
            max = max.max(work);
            if let (Some(samples), Some(sim_work)) = (samples.as_mut(), sim_work) {
                samples.push(FrameSample {
                    frame: self.projection.committed_frames,
                    world_tick: self.projection.tick,
                    sim_work,
                    host_work: work,
                    sync_wait,serial_wait,pre_work,phase_wait,post_work,commit_work,
                    commit_interval:gate.as_ref().map_or(Duration::ZERO,|owner|owner.commit_interval()),
                    objects: self.projection.objects,
                });
            }

            if config.paced && !self.stop.load(Ordering::Acquire)
                && !config.max_frames.is_some_and(|n| self.projection.committed_frames >= n.get())
            {
                // No unbounded catch-up loop when a frame exceeds its deadline.
                // A stop is observed no later than the next bounded sleep slice.
                while let Some(remaining) = step.checked_sub(start.elapsed()) {
                    if self.stop.load(Ordering::Acquire) || remaining.is_zero() {
                        break;
                    }
                    thread::sleep(remaining.min(Duration::from_millis(10)));
                }
            }
        };
        Ok(RunReport {
            reason,
            final_projection: self.projection,
            final_hash: self.driver.state_hash(),
            total_work: total,
            max_frame_work: max,
            projection_skips: self.projection_skips,
            region_stats: self.driver.region_stats(),
            region_anim_stats: self.driver.region_anim_stats(),
            actor_region_stats: self.driver.actor_region_stats(),
            occupancy_region_stats: self.driver.occupancy_region_stats(),
            claim_region_stats: self.driver.claim_region_stats(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        ticks: u64,
        commands: u64,
        stop_after: Option<u64>,
        fail: bool,
    }

    impl Driver for Fake {
        type Order = i64;
        fn submit(&mut self, n: i64) -> bool {
            if n < 0 { return false; }
            self.commands += n as u64;
            true
        }
        fn step(&mut self, _: u32) -> Result<bool, String> {
            if self.fail { return Err("frame error".into()); }
            if self.stop_after == Some(self.ticks) { return Ok(false); }
            self.ticks += 1;
            Ok(true)
        }
        fn tick(&self) -> u64 { self.ticks }
        fn objects(&self) -> usize { 42 }
        fn state_hash(&self) -> u64 { self.commands }
    }

    fn config(frames: u64) -> RunConfig {
        RunConfig {
            tick_ms: NonZeroU32::new(67).unwrap(),
            max_frames: NonZeroU64::new(frames),
            paced: false,
        }
    }

    #[test]
    fn strict_hosts_commit_contiguous_frames_without_clients() {
        let (control, owners) = crate::frame_gate::Controller::new(3, 8).unwrap();
        let tasks: Vec<_> = owners.into_iter().map(|mut gate| thread::spawn(move || {
            let (mut host, client) = Host::new(Fake::default());
            drop(client);
            let mut samples = Vec::new();
            let run = host.run_coordinated(config(8), Some(&mut samples), None, None, Some(&mut gate)).unwrap();
            gate.finish().unwrap();
            assert_eq!(run.reason, StopReason::Limit);
            assert_eq!(run.final_projection.tick, 8);
            assert_eq!(samples.iter().map(|s| s.frame).collect::<Vec<_>>(), (1..=8).collect::<Vec<_>>());
        })).collect();
        for task in tasks { task.join().unwrap(); }
        assert_eq!(control.committed(), 8);
    }

    #[test]
    fn strict_local_match_end_releases_peers_and_never_publishes_partial_frame() {
        let (control, owners) = crate::frame_gate::Controller::new(2, 5).unwrap();
        let tasks: Vec<_> = owners.into_iter().enumerate().map(|(region, mut gate)| thread::spawn(move || {
            let (mut host, client) = Host::new(Fake {
                stop_after: (region == 1).then_some(2),
                ..Fake::default()
            });
            let mut samples = Vec::new();
            let error = host.run_coordinated(config(5), Some(&mut samples), None, None, Some(&mut gate)).unwrap_err();
            assert!(error.contains("global frame 2"));
            assert!(error.contains("local match ended"));
            assert_eq!(client.latest().unwrap().committed_frames, 2);
            assert_eq!(samples.len(), 2);
        })).collect();
        for task in tasks { task.join().unwrap(); }
        assert_eq!(control.committed(), 2);
    }

    #[test]
    fn silent_and_disconnected_clients_do_not_stop_authority() {
        let (host, client) = Host::new(Fake::default());
        let run = host.run(config(3)).unwrap();
        assert_eq!(run.final_projection.tick, 3);
        assert_eq!(client.latest().unwrap().tick, 3);

        let (host, client) = Host::new(Fake::default());
        drop(client);
        assert_eq!(host.run(config(3)).unwrap().final_projection.tick, 3);
    }

    #[test]
    fn ingress_capacity_and_per_frame_budget_are_bounded() {
        let (host, client) = Host::new(Fake::default());
        for _ in 0..INBOX_CAPACITY {
            client.sender.try_send(1).unwrap();
        }
        assert_eq!(client.sender.try_send(1), Err(TrySendError::Full(1)));
        let run = host.run(config(2)).unwrap();
        assert_eq!(run.final_projection.queued_commands, (2 * COMMANDS_PER_FRAME) as u64);
        assert_eq!(run.final_hash, (2 * COMMANDS_PER_FRAME) as u64);
    }

    #[test]
    fn slow_projection_reader_does_not_block_ticks() {
        let (host, client) = Host::new(Fake::default());
        let locked = client.snapshot.lock().unwrap();
        let run = host.run(config(4)).unwrap();
        assert_eq!(run.final_projection.tick, 4);
        assert_eq!(run.projection_skips, 4);
        assert_eq!(locked.tick, 0);
    }

    #[test]
    fn refused_orders_and_match_end_are_not_false_commits() {
        let (host, client) = Host::new(Fake { stop_after: Some(2), ..Fake::default() });
        client.sender.try_send(-1).unwrap();
        client.sender.try_send(7).unwrap();
        let run = host.run(config(10)).unwrap();
        assert_eq!(run.reason, StopReason::MatchEnded);
        assert_eq!(run.final_projection.committed_frames, 2);
        assert_eq!(run.final_projection.rejected_commands, 1);
        assert_eq!(run.final_hash, 7);

        let (host, client) = Host::new(Fake { fail: true, ..Fake::default() });
        assert!(host.run(config(1)).is_err());
        assert_eq!(client.latest().unwrap().tick, 0);
    }

    #[test]
    fn observer_sees_only_committed_frames_and_not_end_attempt() {
        let (mut host, _client) = Host::new(Fake { stop_after: Some(2), ..Fake::default() });
        let mut observed = Vec::new();
        let report = host.run_inner(config(10), None, Some(&mut |driver: &Fake, p: Projection| {
            observed.push((driver.tick(), p.committed_frames, p.tick));
        })).unwrap();
        assert_eq!(report.reason, StopReason::MatchEnded);
        assert_eq!(observed, vec![(1,1,1),(2,2,2)]);
    }

    #[test]
    fn joint_boundary_runs_only_on_owner_before_each_step() {
        let (mut host, client) = Host::new(Fake::default());
        let mut before=Vec::new();
        let mut after=Vec::new();
        let result=host.run_inner_with_boundary(config(4),None,
            Some(&mut |d:&Fake,p:Projection| after.push((p.committed_frames,d.commands))),
            Some(&mut |d:&mut Fake,p:Projection|{
                assert_eq!(d.tick(),p.committed_frames);
                before.push(p.committed_frames);
                d.commands+=1;
                Ok(())
            })).unwrap();
        assert_eq!(before,vec![0,1,2,3]);
        assert_eq!(after,vec![(1,1),(2,2),(3,3),(4,4)]);
        assert_eq!(result.final_hash,4);
        assert_eq!(client.latest().unwrap().tick,4);
    }

    #[test]
    fn boundary_failure_cannot_publish_a_false_commit() {
        let (mut host,client)=Host::new(Fake::default());
        let result=host.run_inner_with_boundary(config(4),None,None,Some(&mut |_:&mut Fake,p:Projection|{
            if p.committed_frames==2 {Err("owner protocol failed".into())}else{Ok(())}
        }));
        assert!(result.is_err());
        assert_eq!(client.latest().unwrap().committed_frames,2);
    }

    #[test]
    fn sampled_run_records_only_committed_frames_and_is_bounded() {
        let (host, _client) = Host::new(Fake { stop_after: Some(2), ..Fake::default() });
        let (run, samples) = host.run_sampled(config(10)).unwrap();
        assert_eq!(run.reason, StopReason::MatchEnded);
        assert_eq!(samples.len(), 2);
        for (index, sample) in samples.iter().enumerate() {
            assert_eq!(sample.frame, index as u64 + 1);
            assert_eq!(sample.world_tick, sample.frame);
            assert_eq!(sample.objects, 42);
            assert!(sample.sim_work <= sample.host_work);
        }
        let (host, _client) = Host::new(Fake::default());
        assert!(host.run_sampled(config(MAX_SAMPLED_FRAMES + 1)).is_err());
        let (host, _client) = Host::new(Fake::default());
        let mut unbounded = config(1);
        unbounded.max_frames = None;
        assert!(host.run_sampled(unbounded).is_err());
    }

    #[test]
    fn explicit_stop_is_not_in_the_bounded_command_queue() {
        let (host, client) = Host::new(Fake::default());
        for _ in 0..INBOX_CAPACITY {
            client.sender.try_send(1).unwrap();
        }
        client.stop.store(true, Ordering::Release);
        let run = host.run(config(100)).unwrap();
        assert_eq!(run.reason, StopReason::Requested);
        assert_eq!(run.final_projection.committed_frames, 0);
    }
}
