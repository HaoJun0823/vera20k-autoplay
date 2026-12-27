//! Live spatial compute scheduling for native offline skirmish.
//!
//! This is a bridge toward federated ownership, NOT independent world state.
//! Native phase inputs are still immutable views of the coordinator world.
//! Workers compute real native decisions by spatial tile. The coordinator
//! repacks decisions into original candidate order, so native ordered cell
//! claims, synchronous receivers, RNG and global authority are unchanged.
//! No lookahead, guessed effects, or delayed cross-object writes.

use std::collections::{BTreeMap, HashSet};
use std::time::Instant;

use super::Simulation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComputeMode {
    Ordinary,
    Serial,
    Parallel,
}

impl ComputeMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ordinary => "ordinary",
            Self::Serial => "serial",
            Self::Parallel => "parallel",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComputeConfig {
    pub mode: ComputeMode,
    pub tile_side: u16,
}

impl ComputeConfig {
    pub const ORDINARY: Self = Self { mode: ComputeMode::Ordinary, tile_side: 64 };

    pub fn region(self, x: u16, y: u16) -> (u16, u16) {
        debug_assert!(self.tile_side > 0);
        (x / self.tile_side, y / self.tile_side)
    }

    fn enabled(self) -> Option<Self> {
        (self.mode != ComputeMode::Ordinary && (8..=512).contains(&self.tile_side))
            .then_some(self)
    }
}

/// Per-phase actual work, never part of native gameplay or save/hash state.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlanReport {
    pub candidates: usize,
    pub regions: usize,
    pub unresolved: usize,
    pub jobs: usize,
    pub threads: usize,
    /// Actual wall-clock overlap of jobs in different tiles on different
    /// OS threads. Not CPU time, a speedup claim, or state isolation proof.
    pub cross_region_overlap: bool,
    pub elapsed_us: u128,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ComputeEvidence {
    pub movement_phases: u64,
    pub combat_phases: u64,
    pub candidates: u64,
    pub multi_region_phases: u64,
    pub cross_region_overlap_phases: u64,
    pub unresolved: u64,
    pub max_regions: usize,
    pub max_threads: usize,
}

impl ComputeEvidence {
    pub fn add(&mut self, other: Self) {
        self.movement_phases += other.movement_phases;
        self.combat_phases += other.combat_phases;
        self.candidates += other.candidates;
        self.multi_region_phases += other.multi_region_phases;
        self.cross_region_overlap_phases += other.cross_region_overlap_phases;
        self.unresolved += other.unresolved;
        self.max_regions = self.max_regions.max(other.max_regions);
        self.max_threads = self.max_threads.max(other.max_threads);
    }

    fn record(&mut self, phase: Phase, report: PlanReport) {
        match phase {
            Phase::Movement => self.movement_phases += 1,
            Phase::Combat => self.combat_phases += 1,
        }
        self.candidates += report.candidates as u64;
        self.multi_region_phases += (report.regions > 1) as u64;
        self.cross_region_overlap_phases += report.cross_region_overlap as u64;
        self.unresolved += report.unresolved as u64;
        self.max_regions = self.max_regions.max(report.regions);
        self.max_threads = self.max_threads.max(report.threads);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Phase { Movement, Combat }

fn process_config() -> ComputeConfig {
    // Desktop and native headless only; the ordinary path is unchanged on wasm.
    if cfg!(target_arch = "wasm32") { return ComputeConfig::ORDINARY; }
    static CONFIG: std::sync::OnceLock<ComputeConfig> = std::sync::OnceLock::new();
    *CONFIG.get_or_init(|| {
        let raw = std::env::var("VERA20K_SPATIAL_COMPUTE").unwrap_or_default();
        let mode = match raw.as_str() {
            "" | "ordinary" => ComputeMode::Ordinary,
            "serial" => ComputeMode::Serial,
            "parallel" => ComputeMode::Parallel,
            _ => {
                log::error!("invalid VERA20K_SPATIAL_COMPUTE={raw:?}; spatial compute not enabled");
                return ComputeConfig::ORDINARY;
            }
        };
        if mode == ComputeMode::Ordinary { return ComputeConfig::ORDINARY; }
        let tile_side = match std::env::var("VERA20K_SPATIAL_TILE") {
            Ok(s) => match s.parse::<u16>() {
                Ok(side) if (8..=512).contains(&side) => side,
                _ => {
                    log::error!("invalid VERA20K_SPATIAL_TILE={s:?}; spatial compute not enabled");
                    return ComputeConfig::ORDINARY;
                }
            },
            Err(_) => 64,
        };
        log::info!("spatial_compute_configured mode={} tile={} authority=single_world",
            mode.label(), tile_side);
        ComputeConfig { mode, tile_side }
    })
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TEST_SCOPE: std::cell::RefCell<Option<(ComputeConfig, ComputeEvidence, bool, bool, bool)>> =
        const { std::cell::RefCell::new(None) };
}

/// Scoped overrides permit three actual native worlds to be compared in one
/// process without modifying the process environment or any gameplay state.
#[cfg(any(test, feature = "test-support"))]
pub fn with_config_for_test<T>(
    config: ComputeConfig, f: impl FnOnce() -> T,
) -> (T, ComputeEvidence) {
    with_storage_for_test(config,false,false,false,f)
}

#[cfg(any(test, feature = "test-support"))]
pub fn with_regional_config_for_test<T>(
    config: ComputeConfig, f: impl FnOnce() -> T,
) -> (T, ComputeEvidence) {
    with_storage_for_test(config,true,false,false,f)
}

#[cfg(any(test, feature = "test-support"))]
pub fn with_migrating_config_for_test<T>(
    config:ComputeConfig,f:impl FnOnce()->T,
)->(T,ComputeEvidence) {
    with_storage_for_test(config,true,true,false,f)
}

#[cfg(any(test,feature="test-support"))]
pub fn with_regional_world_config_for_test<T>(config:ComputeConfig,f:impl FnOnce()->T)->(T,ComputeEvidence) {
    with_storage_for_test(config,true,true,true,f)
}

#[cfg(all(test,tests_sim_world_p_s))]
thread_local! {
    static NATIVE_FLIGHT_TRACE:std::cell::Cell<Option<ComputeMode>>=const {std::cell::Cell::new(None)};
}

#[cfg(all(test,tests_sim_world_p_s))]
pub(crate) fn native_flight_trace_mode_for_test()->Option<ComputeMode> {
    NATIVE_FLIGHT_TRACE.with(|scope|scope.get())
}

#[cfg(all(test,tests_sim_world_p_s))]
pub(crate) fn with_native_flight_trace_for_test<T>(mode:ComputeMode,f:impl FnOnce()->T)->T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {NATIVE_FLIGHT_TRACE.with(|scope|scope.set(None));}
    }
    NATIVE_FLIGHT_TRACE.with(|scope| {
        assert!(scope.get().is_none(),"nested native flight trace");
        scope.set(Some(mode));
    });
    let _reset=Reset;
    f()
}

#[cfg(any(test, feature = "test-support"))]
fn with_storage_for_test<T>(
    config: ComputeConfig, regional:bool, migrate:bool, world:bool, f: impl FnOnce() -> T,
) -> (T, ComputeEvidence) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) { TEST_SCOPE.with(|s| { s.borrow_mut().take(); }); }
    }
    TEST_SCOPE.with(|s| {
        assert!(s.borrow().is_none(), "nested spatial compute test scope");
        *s.borrow_mut() = Some((config, ComputeEvidence::default(),regional,migrate,world));
    });
    let _reset = Reset;
    let value = f();
    let (_, evidence, _, _, _) = TEST_SCOPE.with(|s| s.borrow_mut().take().unwrap());
    (value, evidence)
}

/// Observed synchronous dependencies in the actual current native state.
/// Incomplete by design: absence of an edge NEVER authorizes execution.
/// Path reservations, future movement, recursive receivers, managers,
/// cargo, terrain/bridge changes, RNG and House dependencies are not closed.
#[derive(Debug,Clone,Default,PartialEq,Eq)]
pub struct RegionalDependencySnapshot {
    pub edges:std::collections::BTreeSet<((i32,i32),(i32,i32))>,
    pub cell_links:u64,
    pub target_links:u64,
    pub projectile_links:u64,
    pub unresolved:u64,
    pub navigation_links:u64,
    pub path_claims:u64,
    pub cargo_links:u64,
    pub manager_links:u64,
    pub reservation_cells:u64,
    pub radar_dirty_cells:u64,
    pub path_conflicts:u64,
}
/// Full-frame admission is intentionally fail-closed. Known references
/// are not a complete forecast of synchronous effects and future claims.
/// This report cannot be used as a worker capability.
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct RegionalFrameEligibility {
    pub independent_frame_eligible:bool,
    pub unresolved_links:u64,
    pub observed_cross_owner_edges:usize,
    pub ordered_reasons:&'static [&'static str],
}
impl RegionalDependencySnapshot {
    pub fn full_frame_eligibility(&self)->RegionalFrameEligibility {
        RegionalFrameEligibility{
            independent_frame_eligible:false,
            unresolved_links:self.unresolved,
            observed_cross_owner_edges:self.edges.len(),
            ordered_reasons:&["recursive_receivers","future_native_path_admission",
                "terrain_zone_publication","house_economy_diplomacy","global_rng_and_logic",
                "unclosed_manager_and_extension_callbacks"],
        }
    }
    fn link(&mut self,a:(i32,i32),b:Option<(i32,i32)>) {
        if let Some(b)=b {
            if a!=b {self.edges.insert(if a<b {(a,b)} else {(b,a)});}
        } else {self.unresolved+=1;}
    }
}

impl Simulation {
    pub fn regional_world_columns_summary(&self)->[Option<(usize,usize)>;4] {
        [self.substrate.occupancy.regional_summary(),
         self.substrate.raw_cell_occupation.regional_summary(),
         self.substrate.hidden_occupation.regional_summary(),
         self.substrate.air_slots.regional_summary()]
    }

    pub fn regional_dependency_snapshot(&self,tile:u16)->RegionalDependencySnapshot {
        assert!((8..=512).contains(&tile));
        let mut snapshot=RegionalDependencySnapshot::default();
        let entities=&self.substrate.entities;
        let mut path_claimants=std::collections::BTreeMap::<(u16,u16),(i32,i32)>::new();
        let owner=|id|entities.regional_owner(id).map(|(x,y)|(i32::from(x),i32::from(y)));
        self.substrate.occupancy.visit_memberships(|(x,y),id|{
            snapshot.cell_links+=1;
            snapshot.link((i32::from(x/tile),i32::from(y/tile)),owner(id));
        });
        for (id,actor,_) in entities.iter_with_hot() {
            let Some(region)=owner(id) else {continue;};
            if let Some(target)=entities.attack_target_of(id) {
                snapshot.target_links+=1;
                let remote=match target {
                    crate::sim::combat::TargetKind::Entity(target)=>owner(target),
                    crate::sim::combat::TargetKind::Cell(x,y)=>Some((i32::from(x/tile),i32::from(y/tile))),
                };
                snapshot.link(region,remote);
            }
            let nav=&actor.navigation;
            for target in [nav.nav_com(),nav.nav_com_aux(),nav.suspended_nav_com()].into_iter().flatten()
                .chain(nav.nav_queue().iter().copied()).chain(nav.nav_list().iter().copied()) {
                snapshot.navigation_links+=1;
                let remote=match target {
                    crate::sim::components::NavTargetRef::Object{id}=>owner(id),
                    crate::sim::components::NavTargetRef::Cell{rx,ry}=>Some((i32::from(rx/tile),i32::from(ry/tile))),
                };
                snapshot.link(region,remote);
            }
            // Replay the retained native path window, not a guessed
            // straight line. These are potential path claims, not
            // admission tokens or proof that a future route is fixed.
            let path=nav.path_replay();
            let remaining=path.remaining_directions();
            if !remaining.is_empty() {
                if let Some((x,y))=path.reference_cell() {
                    let (mut x,mut y)=(i32::from(x),i32::from(y));
                    for &dir in remaining {
                        let Some(&(dx,dy))=crate::util::direction::DIRECTION_DELTAS.get(usize::from(dir)) else {
                            snapshot.unresolved+=1;break;
                        };
                        x+=i32::from(dx);y+=i32::from(dy);
                        snapshot.path_claims+=1;
                        let remote=self.map.resolved_terrain.as_ref().and_then(|terrain|{
                            let (rx,ry)=(u16::try_from(x).ok()?,u16::try_from(y).ok()?);
                            terrain.cell(rx,ry)?;
                            if let Some(previous)=path_claimants.insert((rx,ry),region) {
                                if previous!=region {
                                    snapshot.path_conflicts+=1;
                                    snapshot.link(region,Some(previous));
                                }
                            }
                            Some((i32::from(rx/tile),i32::from(ry/tile)))
                        });
                        snapshot.link(region,remote);
                    }
                } else {snapshot.unresolved+=1;}
            }
            let role=actor.passenger_role();
            for target in [role.inside_transport_id(),role.transporter(),actor.pending_entry(),actor.bunker.occupant(),actor.bunker.link().installed_in()]
                .into_iter().flatten()
                .chain(role.cargo().into_iter().flat_map(|c|c.passengers().iter().copied()))
                .chain(role.occupants().ids().iter().copied()) {
                snapshot.cargo_links+=1;
                snapshot.link(region,owner(target));
            }
            if let Some(manager)=actor.capture_manager() {
                for victim in manager.victims() {
                    snapshot.manager_links+=1;snapshot.link(region,owner(victim));
                }
            }
        }
        for (id,manager) in self.substrate.spawn_managers.records() {
            for child in manager.expiry_names() {
                snapshot.manager_links+=1;
                if let Some(region)=owner(id) {snapshot.link(region,owner(child));}
                else {snapshot.unresolved+=1;}
            }
        }
        for (id,manager) in self.substrate.slave_managers.records() {
            for slave in manager.slaves() {
                snapshot.manager_links+=1;
                if let Some(region)=owner(id) {snapshot.link(region,owner(slave));}
                else {snapshot.unresolved+=1;}
            }
        }
        for (id,miner) in self.substrate.miners.records() {
            if let Some(refinery)=miner.reserved_refinery() {
                snapshot.manager_links+=1;
                if let Some(region)=owner(id) {snapshot.link(region,owner(refinery));}
                else {snapshot.unresolved+=1;}
            }
        }
        snapshot.reservation_cells=self.substrate.base_reservations.entries().len() as u64;
        snapshot.radar_dirty_cells=self.radar_terrain_dirty_cells().len() as u64;
        for (&id,bullet) in self.projectiles.iter() {
            let Some(region)=self.projectiles.regional_owner(id) else {snapshot.unresolved+=1;continue;};
            snapshot.projectile_links+=1;
            snapshot.link(region,owner(bullet.source_id()));
            if let Some(target)=bullet.target().object_id() {
                snapshot.projectile_links+=1;
                snapshot.link(region,owner(target));
            }
        }
        snapshot
    }

    /// Opt-in is intentionally excluded from network and campaign execution.
    /// This is a scheduling mode, not a new saved rule or gameplay topology.
    pub(crate) fn spatial_compute_config(&self) -> Option<ComputeConfig> {
        if cfg!(target_arch = "wasm32")
            || self.session.execution_topology().is_lockstep()
            || self.session.replay_observer()
            || self.replaying_recorded_commands
        { return None; }
        #[cfg(any(test, feature = "test-support"))]
        if let Some(config) = TEST_SCOPE.with(|s| s.borrow().as_ref().map(|(c,_,_,_,_)| *c)) {
            return config.enabled();
        }
        if self.session.game_mode() != crate::sim::scenario_session::ScenarioGameMode::Skirmish {
            return None;
        }
        process_config().enabled()
    }

    /// Called before the actual master Logic frame, never inside a live
    /// actor pass. Keep the original global slot ABI and native registries.
    /// Only the actor and hot-row columns are physically partitioned.
    pub(super) fn prepare_regional_storage(&mut self) {
        let Some(config)=self.spatial_compute_config() else {return;};
        #[cfg(any(test,feature="test-support"))]
        let scoped=TEST_SCOPE.with(|s|s.borrow().as_ref().map(|(_,_,regional,_,_)|*regional));
        #[cfg(not(any(test,feature="test-support")))]
        let scoped:Option<bool>=None;
        static REGIONAL:std::sync::OnceLock<bool>=std::sync::OnceLock::new();
        let enabled=scoped.unwrap_or_else(||*REGIONAL.get_or_init(||
            match std::env::var("VERA20K_SPATIAL_STORAGE").as_deref() {
                Ok("regional"|"migrating"|"regional-world")=>true,
                Ok("dense"|"")|Err(_)=>false,
                Ok(other)=>{
                    log::error!("invalid VERA20K_SPATIAL_STORAGE={other:?}; regional storage not enabled");
                    false
                }
            }));
        if !enabled {return;}
        if self.substrate.entities.enable_regional_storage(
            config.tile_side,config.mode==ComputeMode::Parallel)
        {
            let (regions,actors)=self.substrate.entities.regional_storage_summary().unwrap();
            log::info!("spatial_storage_installed mode={} tile={} regions={} actors={} authoritative_cold_and_hot=true global_slot_abi=true",
                config.mode.label(),config.tile_side,regions,actors);
        }
    }
    fn regional_world_requested(&self)->bool {
        #[cfg(any(test,feature="test-support"))]
        if let Some(world)=TEST_SCOPE.with(|s|s.borrow().as_ref().map(|(_,_,_,_,world)|*world)) {
            return world;
        }
        static WORLD:std::sync::OnceLock<bool>=std::sync::OnceLock::new();
        *WORLD.get_or_init(||std::env::var("VERA20K_SPATIAL_STORAGE").is_ok_and(|v|v=="regional-world"))
    }

    /// The three native side tables follow the authoritative actor owner.
    /// A missing actor is never assigned an invented physical tile.
    fn reconcile_regional_managers(&mut self) {
        let entities=&self.substrate.entities;
        let moved=[
            self.substrate.miners.reconcile_regions(entities),
            self.substrate.spawn_managers.reconcile_regions(entities),
            self.substrate.slave_managers.reconcile_regions(entities),
        ];
        if moved.into_iter().any(|n|n!=0) {
            log::info!("spatial_native_manager_transfer moved={moved:?} actual_rows=true frame_boundary=true");
        }
    }

    pub fn regional_manager_summary(&self)->[Option<(usize,usize,usize,u64)>;3] {
        [self.substrate.miners.regional_summary(),self.substrate.spawn_managers.regional_summary(),
         self.substrate.slave_managers.regional_summary()]
    }

    #[cfg(any(test,feature="test-support"))]
    pub fn native_side_records_bytes_for_test(&self)->Vec<u8> {
        let miners:Vec<_>=self.substrate.miners.records().collect();
        let spawns:Vec<_>=self.substrate.spawn_managers.records().collect();
        let slaves:Vec<_>=self.substrate.slave_managers.records().collect();
        crate::util::save_codec::serialize(&(miners,spawns,slaves,
            &self.substrate.base_reservations,self.substrate.base_reservations.dummy_mask())).unwrap()
    }

    pub fn regional_manager_owners_current(&self)->bool {
        let entities=&self.substrate.entities;
        let miners=&self.substrate.miners;
        let spawns=&self.substrate.spawn_managers;
        let slaves=&self.substrate.slave_managers;
        miners.records().all(|(id,_)|miners.physical_owner(id)==Some(entities.regional_owner(id)))
            && spawns.records().all(|(id,_)|spawns.physical_owner(id)==Some(entities.regional_owner(id)))
            && slaves.records().all(|(id,_)|slaves.physical_owner(id)==Some(entities.regional_owner(id)))
    }

    pub fn regional_reservation_summary(&self)->Option<(usize,usize)> {
        self.substrate.base_reservations.regional_summary()
    }

    pub(super) fn prepare_regional_world(&mut self) {
        let Some(config)=self.spatial_compute_config() else {return;};
        if !self.regional_world_requested() {return;}
        assert!(self.substrate.entities.regional_storage_enabled());
        let tile=config.tile_side;
        let first_managers=self.substrate.miners.regional_summary().is_none()
            || self.substrate.spawn_managers.regional_summary().is_none()
            || self.substrate.slave_managers.regional_summary().is_none();
        self.reconcile_regional_managers();
        let reservations=self.substrate.base_reservations.enable_regional_storage(tile);
        if first_managers || reservations {
            log::info!("spatial_native_side_columns_installed managers={:?} reservations={:?} actual_rows=true authority=ordered_coordinator",
                self.regional_manager_summary(),self.regional_reservation_summary());
        }
        let installed=[
            self.substrate.occupancy.enable_regional_storage(tile),
            self.substrate.raw_cell_occupation.enable_regional_storage(tile),
            self.substrate.hidden_occupation.enable_regional_storage(tile),
            self.substrate.air_slots.enable_regional_storage(tile),
            self.projectiles.enable_regional_storage(tile,config.mode==ComputeMode::Parallel),
        ];
        if installed.into_iter().any(|v|v) {
            log::info!("spatial_world_columns_installed tile={} mode={} cells={:?} raw={:?} hidden={:?} air={:?} bullets=true actual_rows=true",
                tile,config.mode.label(),self.substrate.occupancy.regional_summary(),
                self.substrate.raw_cell_occupation.regional_summary(),
                self.substrate.hidden_occupation.regional_summary(),self.substrate.air_slots.regional_summary());
        }
    }

    /// Only a completed native frame can publish new physical owners.
    /// All work in that frame used the previous ownership epoch.
    pub(super) fn finish_regional_transfer(&mut self) {
        if !self.substrate.entities.regional_storage_enabled() || self.spatial_compute_config().is_none() {return;}
        #[cfg(any(test,feature="test-support"))]
        let scoped=TEST_SCOPE.with(|s|s.borrow().as_ref().map(|(_,_,_,migrate,_)|*migrate));
        #[cfg(not(any(test,feature="test-support")))]
        let scoped:Option<bool>=None;
        static MIGRATING:std::sync::OnceLock<bool>=std::sync::OnceLock::new();
        if !scoped.unwrap_or_else(||*MIGRATING.get_or_init(||
            std::env::var("VERA20K_SPATIAL_STORAGE").is_ok_and(|v|v=="migrating" || v=="regional-world"))) {return;}
        let Some(terrain)=self.map.resolved_terrain.as_ref() else {return;};
        let (width,height)=(terrain.width(),terrain.height());
        self.substrate.entities.relocate_completed_frame(width,height);
        if self.regional_world_requested() {
            self.projectiles.relocate_completed_frame();
            self.reconcile_regional_managers();
            if self.session.tick()%120==0 {
                let config=self.spatial_compute_config().expect("regional world configured");
                let deps=self.regional_dependency_snapshot(config.tile_side);
                log::info!("spatial_native_dependency_observation tick={} edges={} cell_links={} target_links={} projectile_links={} navigation_links={} path_claims={} cargo_links={} manager_links={} reservation_cells={} radar_dirty_cells={} unresolved={} closure_complete=false independent_frame_eligible=false authority=ordered_coordinator",
                    self.session.tick(),deps.edges.len(),deps.cell_links,deps.target_links,deps.projectile_links,
                    deps.navigation_links,deps.path_claims,deps.cargo_links,deps.manager_links,deps.reservation_cells,deps.radar_dirty_cells,deps.unresolved);
            }
        }
    }
}

thread_local! {
    static FIRST_LOG: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

pub(crate) fn record(config: ComputeConfig, frame: u32, phase: Phase, report: PlanReport) {
    #[cfg(any(test, feature = "test-support"))]
    if TEST_SCOPE.with(|s| {
        let mut scope = s.borrow_mut();
        if let Some((_, evidence,_,_,_)) = scope.as_mut() {
            evidence.record(phase, report);
            true
        } else { false }
    }) { return; }
    // Log first actual use and first observed multi-region overlap in each
    // phase, then periodically. Never claim overlap simply from a pool size.
    let shift = match phase { Phase::Movement => 0, Phase::Combat => 2 };
    let first = FIRST_LOG.with(|seen| {
        let mask = (1u8 << shift) | if report.cross_region_overlap { 2u8 << shift } else { 0 };
        let old = seen.get();
        seen.set(old | mask);
        old & mask != mask
    });
    if first || frame % 120 == 0 {
        log::info!("spatial_compute phase={phase:?} frame={frame} mode={} tile={} candidates={} regions={} unresolved={} jobs={} threads={} cross_region_overlap={} elapsed_us={} authority=single_world",
            config.mode.label(), config.tile_side, report.candidates, report.regions,
            report.unresolved, report.jobs, report.threads, report.cross_region_overlap,
            report.elapsed_us);
    }
}

type Tile = Option<(u16, u16)>;
const JOB_LIMIT: usize = 128;

struct Job {
    tile: Tile,
    indices: Vec<usize>,
}

struct Done<R> {
    tile: Tile,
    thread: std::thread::ThreadId,
    started: Instant,
    ended: Instant,
    values: Vec<(usize, R)>,
}

/// Regional work is indexed by the original native candidate identity. A
/// missing/dead row is placed in an explicit unresolved bucket; the actual
/// native planner still decides admission, rather than dropping it here.
///
/// `init` is per job, local to the executing thread (e.g. a !Send Dummy
/// detach guard). Each native decision is calculated exactly once. Workers
/// own only scratch results and share a frozen native read view. The
/// coordinator alone restores canonical order before any native commit.
pub(crate) fn plan<R: Send, S>(
    config: ComputeConfig,
    count: usize,
    tile_of: impl Fn(usize) -> Tile,
    init: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, usize) -> R + Sync,
) -> (Vec<R>, PlanReport) {
    assert!(config.enabled().is_some());
    let clock = Instant::now();
    let mut groups = BTreeMap::<Tile, Vec<usize>>::new();
    for i in 0..count {
        groups.entry(tile_of(i)).or_default().push(i);
    }
    let regions = groups.keys().filter(|tile| tile.is_some()).count();
    let unresolved = groups.get(&None).map_or(0, Vec::len);
    let jobs: Vec<_> = groups.into_iter().flat_map(|(tile, indices)| {
        indices.chunks(JOB_LIMIT).map(|part| Job { tile, indices: part.to_vec() })
            .collect::<Vec<_>>()
    }).collect();
    let run = |job: &Job| {
        let started = Instant::now();
        let thread = std::thread::current().id();
        let mut local = init();
        let values = job.indices.iter().map(|&i| (i, work(&mut local, i))).collect();
        drop(local);
        Done { tile: job.tile, thread, started, ended: Instant::now(), values }
    };
    let mut done: Vec<_> = match config.mode {
        ComputeMode::Serial => jobs.iter().map(run).collect(),
        ComputeMode::Parallel => crate::sim::parallel::map(&jobs, run),
        ComputeMode::Ordinary => unreachable!("ordinary planning has its original path"),
    };
    let threads = done.iter().map(|d| d.thread).collect::<HashSet<_>>().len();

    // Sort only diagnostic intervals; candidate order is restored separately.
    // Stop at the first actual cross-tile overlap, without injecting delays.
    done.sort_by_key(|d| d.started);
    let mut cross_region_overlap = false;
    'overlap: for (i, a) in done.iter().enumerate() {
        if a.tile.is_none() { continue; }
        for b in &done[i + 1..] {
            if b.started >= a.ended { break; }
            if b.tile.is_some() && b.tile != a.tile && b.thread != a.thread {
                cross_region_overlap = true;
                break 'overlap;
            }
        }
    }
    let mut indexed: Vec<Option<R>> = (0..count).map(|_| None).collect();
    for result in done {
        for (i, value) in result.values {
            assert!(indexed[i].replace(value).is_none(), "duplicate native candidate result");
        }
    }
    let values = indexed.into_iter().map(|v| v.expect("missing native candidate result")).collect();
    (values, PlanReport {
        candidates: count, regions, unresolved, jobs: jobs.len(), threads,
        cross_region_overlap, elapsed_us: clock.elapsed().as_micros(),
    })
}

#[cfg(all(test, tests_sim_world_p_s))]
mod tests {
    use super::*;

    #[test]
    fn spatial_compute_reorders_real_work_only_at_the_barrier() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        for mode in [ComputeMode::Serial, ComputeMode::Parallel] {
            let config = ComputeConfig { mode, tile_side: 16 };
            let calls: Vec<_> = (0..515).map(|_| AtomicUsize::new(0)).collect();
            let (values, report) = plan(config, calls.len(),
                |i| (i != 514).then_some(((i % 4) as u16, 0)),
                || 0usize, |local, i| {
                    *local += 1;
                    calls[i].fetch_add(1, Ordering::Relaxed);
                    i * 3
                });
            assert_eq!(values, (0..515).map(|i| i * 3).collect::<Vec<_>>());
            assert!(calls.iter().all(|c| c.load(Ordering::Relaxed) == 1));
            assert_eq!((report.candidates, report.regions, report.unresolved), (515, 4, 1));
            assert!(report.jobs > report.regions);
            if mode == ComputeMode::Serial {
                assert_eq!(report.threads, 1);
                assert!(!report.cross_region_overlap);
            }
        }
    }
}
