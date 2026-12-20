// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! In-process federation control plane. Each owner stays in its own
//! ordinary skirmish, with exactly one controllable native local House.
//! Session handles are process-local capabilities, not network authentication.

use std::sync::{Arc, mpsc::{Sender, TrySendError}};
use std::thread::JoinHandle;

use vera20k_core::sim::command::Command;
use vera20k_core::sim::runtime::SimRuntime;
use vera20k_core::sim::intern::InternedId;
use vera20k_core::skirmish_launch::computer_house_name;

use crate::battle_view;
use crate::economy_view::{Book, EconomyReport, Reader, Wallet};
use crate::federation::{Seat, SeatKind, cancel, finish, prepare_with_ready, seat_directory, validate_grid};
use crate::topology::{Grid, LocalCell, WorldCell, Viewport};
use crate::{AuthorityHost, LoadConfig, LocalClient, Projection, RunConfig, RunReport, load_skirmish};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntityKey {
    pub region: usize,
    pub local_id: u64,
}

/// Semantic intents only. Never accept caller-supplied native records or ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    Move { entity: EntityKey, target: WorldCell },
    Stop { entity: EntityKey },
    Deploy { entity: EntityKey },
}

#[derive(Clone, Debug)]
pub struct Session {
    player: usize,
    proof: Arc<()>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    UnknownPlayer,
    ComputerSeat,
    AlreadyAttached,
    StaleSession,
    WrongRegion,
    InvalidCell,
    Busy,
    OwnerStopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Computer,
    Offline,
    Attached,
    RegionStopped,
}

/// Resolved native House names are region scoped and never used as a global
/// identity or a wire-width change. Interned IDs stay inside each runtime.
#[derive(Clone, Debug)]
pub struct Player {
    pub seat: Seat,
    pub native_house: String,
}

/// Coordinator projection, not a writable wallet. Tick/frame belong to the
/// player's own region. Missing wallet is distinct from zero credits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerEconomy {
    pub seat: Seat,
    pub presence: Presence,
    pub frame: u64,
    pub tick: u64,
    pub wallet: Option<Wallet>,
}

pub struct LiveRunReport {
    pub run: RunReport,
    pub economy: EconomyReport,
    pub view: battle_view::Report,
    pub border: Option<crate::border::Report>,
}

#[derive(Clone, Debug)]
pub struct InitialEntity {
    pub key: EntityKey,
    pub cell: LocalCell,
    pub type_name: String,
}

#[derive(Debug)]
pub(crate) struct Boot {
    pub(crate) houses: Vec<String>,
    local_entities: Vec<InitialEntity>,
    // Only for the offline hostile-input smoke check; not exposed by a
    // player projection or a network API.
    foreign_id: Option<u64>,
}

struct Directory {
    players: Vec<Player>,
    attached: Vec<Option<Arc<()>>>,
    grid: Grid,
}

impl Directory {
    fn new(players: Vec<Player>, grid: Grid) -> Self {
        let attached = vec![None; players.len()];
        Self { players, attached, grid }
    }

    fn seat(&self, id: usize) -> Result<Seat, Refusal> {
        self.players.get(id).map(|p| p.seat).ok_or(Refusal::UnknownPlayer)
    }

    fn attach(&mut self, player: usize) -> Result<Session, Refusal> {
        if self.seat(player)?.kind != SeatKind::Local {
            return Err(Refusal::ComputerSeat);
        }
        if self.attached[player].is_some() {
            return Err(Refusal::AlreadyAttached);
        }
        let proof = Arc::new(());
        self.attached[player] = Some(Arc::clone(&proof));
        Ok(Session { player, proof })
    }

    fn authenticate(&self, session: &Session) -> Result<Seat, Refusal> {
        let seat = self.seat(session.player)?;
        if !self.attached[session.player].as_ref().is_some_and(|p| Arc::ptr_eq(p, &session.proof)) {
            return Err(Refusal::StaleSession);
        }
        Ok(seat)
    }

    fn detach(&mut self, session: &Session) -> Result<(), Refusal> {
        self.authenticate(session)?;
        self.attached[session.player] = None;
        Ok(())
    }

    fn route(&self, session: &Session, intent: Intent) -> Result<(usize, Command), Refusal> {
        let seat = self.authenticate(session)?;
        let entity = match intent {
            Intent::Move { entity, .. } | Intent::Stop { entity } | Intent::Deploy { entity } => entity,
        };
        if entity.region != seat.region {
            return Err(Refusal::WrongRegion);
        }
        let entity_id = entity.local_id;
        let command = match intent {
            Intent::Move { target, .. } => {
                if self.grid.region_at(target) != Some(seat.region) {
                    return Err(Refusal::WrongRegion);
                }
                let (_, cell) = self.grid.unproject(target).ok_or(Refusal::InvalidCell)?;
                Command::Move { entity_id, target_rx: cell.x, target_ry: cell.y }
            }
            Intent::Stop { .. } => Command::Stop { entity_id },
            Intent::Deploy { .. } => Command::DeployMcv { entity_id },
        };
        Ok((seat.region, command))
    }
}

pub(crate) fn inspect_boot(runtime: &SimRuntime, region: usize, computers: usize) -> Result<(Boot, Vec<InternedId>), String> {
    let sim = &runtime.simulation;
    let local = sim.session().current_house().ok_or("missing native local house")?;
    let mut houses = vec![sim.resolve(local).to_owned()];
    let mut house_ids = vec![local];
    for slot in 0..computers {
        let name = computer_house_name(slot);
        let owner = sim.houses().order().iter().copied()
            .find(|&owner| sim.resolve(owner) == name)
            .ok_or_else(|| format!("missing native computer house {name}"))?;
        if owner == local || houses.iter().any(|h| h.as_str() == sim.resolve(owner)) {
            return Err("duplicate native house binding".into());
        }
        houses.push(sim.resolve(owner).to_owned());
        house_ids.push(owner);
    }
    let mut local_entities = Vec::new();
    let mut foreign_id = None;
    for (local_id, actor) in sim.entities().iter_sorted() {
        if actor.owner() == local {
            local_entities.push(InitialEntity {
                key: EntityKey { region, local_id },
                cell: LocalCell { x: actor.position.rx(), y: actor.position.ry() },
                type_name: sim.resolve(actor.type_ref()).to_owned(),
            });
        } else if foreign_id.is_none() {
            foreign_id = Some(local_id);
        }
    }
    Ok((Boot { houses, local_entities, foreign_id }, house_ids))
}

struct Owner {
    client: LocalClient,
    boot: Boot,
    task: Option<JoinHandle<Result<LiveRunReport, String>>>,
    economy: Reader,
    view: battle_view::Reader,
    start: Option<Sender<()>>,
}

impl Owner {
    fn stopped(&self) -> bool {
        self.task.as_ref().is_none_or(|t| t.is_finished())
    }
}

/// Live coordinator, owned by one caller thread. There is no tick barrier.
/// Explicit shutdown joins workers; dropping requests stop but never blocks
/// on gameplay work. Call wait only for bounded runs or after request_stop.
pub struct LiveFederation {
    directory: Directory,
    owners: Vec<Owner>,
    started: bool,
    economy: Book,
    view: battle_view::Book,
}

impl LiveFederation {
    pub fn launch(loads: Vec<LoadConfig>, config: RunConfig, grid: Grid) -> Result<Self, String> {
        let mut live = Self::prepare(loads, config, grid)?;
        live.start()?;
        Ok(live)
    }

    /// Load and bind owners but keep their one-time startup gates closed.
    /// Useful for deterministic pre-start commands; not a per-frame barrier.
    pub fn prepare(loads: Vec<LoadConfig>, config: RunConfig, grid: Grid) -> Result<Self, String> {
        Self::prepare_inner(loads, config, grid, false)
    }

    /// Experimental direct owner-to-owner observation exchange.
    pub fn prepare_with_borders(loads: Vec<LoadConfig>, config: RunConfig, grid: Grid) -> Result<Self, String> {
        Self::prepare_inner(loads, config, grid, true)
    }

    fn prepare_inner(loads: Vec<LoadConfig>, config: RunConfig, grid: Grid, borders: bool) -> Result<Self, String> {
        if loads.len() != grid.count() || loads.iter().any(|l| l.passive_local || !(1..=119).contains(&l.computers)) {
            return Err("live federation needs matching grid and active local seats".into());
        }
        if !config.paced && config.max_frames.is_none() {
            return Err("unbounded live federation must be paced".into());
        }
        let counts: Vec<_> = loads.iter().map(|l| l.computers).collect();
        let seats = seat_directory(&counts);
        let mut tasks = Vec::new();
        let mut metadata = Vec::new();
        let requests = battle_view::RequestSlot::default();
        let mut ports = borders.then(|| crate::border::ports(grid).into_iter());
        for (region, load) in loads.into_iter().enumerate() {
            let mut port = ports.as_mut().and_then(|p| p.next());
            let region_requests = requests.clone();
            let result = prepare_with_ready(region, move || {
                let runtime = load_skirmish(&load)?;
                validate_grid(&runtime, Some(grid), region)?;
                let (boot, house_ids) = inspect_boot(&runtime, region, load.computers)?;
                let (host, client) = AuthorityHost::new_federated(runtime)?;
                let (publisher, reader) = host.economy_mailbox(region, &house_ids);
                let (view, view_reader) = battle_view::mailbox(region_requests);
                if let Some(port) = port.as_mut() { host.boot_borders(grid, region, &house_ids, port); }
                Ok((move || {
                    let (run, economy, view, border) = host.run_with_views(config, region, grid, house_ids, publisher, view, port)?;
                    Ok(LiveRunReport { run, economy, view, border })
                }, (client, boot, reader, view_reader)))
            });
            match result {
                Ok((task, data)) => {
                    tasks.push(task);
                    metadata.push(data);
                }
                Err(error) => {
                    cancel(tasks);
                    return Err(error);
                }
            }
        }
        let players: Vec<_> = seats.into_iter().map(|seat| Player {
            native_house: metadata[seat.region].1.houses[seat.local_slot].clone(),
            seat,
        }).collect();
        // Startup-only validation of the real home roster. No foreign
        // proxy House is provisioned by today's independent skirmishes.
        if let Err(error)=crate::identity::HouseBindings::new(grid,&players,&[]) {
            cancel(tasks);
            return Err(format!("invalid federation home bindings: {error:?}"));
        }
        let mut economy = Book::new(counts.iter().map(|&n| n+1).collect());
        for (region, (_, _, reader, _)) in metadata.iter().enumerate() {
            let result = reader.latest().ok_or_else(|| "missing boot economy sample".to_string())
                .and_then(|sample| economy.insert(region, sample));
            if let Err(error) = result {
                cancel(tasks);
                return Err(error);
            }
        }
        let owners = tasks.into_iter().zip(metadata).map(|(task, (client, boot, reader, view))| {
            Owner { client, boot, economy: reader, view, task: Some(task.task), start: Some(task.start) }
        }).collect();
        Ok(Self { directory: Directory::new(players, grid), owners, started: false, economy, view: battle_view::Book::new(grid, requests) })
    }

    pub fn start(&mut self) -> Result<(), String> {
        if self.started {
            return Err("federation already started".into());
        }
        self.started = true;
        let mut failed = false;
        for owner in &mut self.owners {
            if owner.start.take().is_none_or(|start| start.send(()).is_err()) {
                failed = true;
            }
        }
        if failed {
            self.request_stop();
            let _ = self.wait();
            return Err("region failed before release".into());
        }
        Ok(())
    }

    pub fn players(&self) -> &[Player] { &self.directory.players }

    pub fn presence(&self, player: usize) -> Result<Presence, Refusal> {
        let seat = self.directory.seat(player)?;
        if self.owners[seat.region].stopped() {
            return Ok(Presence::RegionStopped);
        }
        if seat.kind == SeatKind::Computer {
            return Ok(Presence::Computer);
        }
        Ok(if self.directory.attached[player].is_some() { Presence::Attached } else { Presence::Offline })
    }

    pub fn attach(&mut self, player: usize) -> Result<Session, Refusal> {
        let seat = self.directory.seat(player)?;
        if self.owners[seat.region].stopped() {
            return Err(Refusal::OwnerStopped);
        }
        self.directory.attach(player)
    }

    /// Detach rejects future submissions through this handle. Already queued
    /// commands are not cancelled. The region never waits for another player.
    pub fn detach(&mut self, session: &Session) -> Result<(), Refusal> {
        self.directory.detach(session)
    }

    /// Ok means QUEUED in the bounded owner inbox, not applied/committed.
    pub fn try_submit(&self, session: &Session, intent: Intent) -> Result<(), Refusal> {
        let (region, command) = self.directory.route(session, intent)?;
        let owner = &self.owners[region];
        if owner.stopped() {
            return Err(Refusal::OwnerStopped);
        }
        owner.client.try_submit(command).map_err(|e| match e {
            TrySendError::Full(_) => Refusal::Busy,
            TrySendError::Disconnected(_) => Refusal::OwnerStopped,
        })
    }

    /// Initial owned IDs for a local player. This is a boot roster, not a
    /// live viewport; IDs may since have died or changed owners.
    pub fn initial_entities(&self, session: &Session) -> Result<&[InitialEntity], Refusal> {
        let seat = self.directory.authenticate(session)?;
        Ok(&self.owners[seat.region].boot.local_entities)
    }

    pub fn latest(&self, region: usize) -> Option<Projection> {
        self.owners.get(region)?.client.latest()
    }

    fn refresh_economy(&mut self, region: usize) -> Result<(), String> {
        // After joining, the owner report is definitive even if a final
        // publication was skipped. Its older mailbox must not overwrite it.
        if self.owners[region].task.is_none() { return Ok(()); }
        if let Some(sample) = self.owners[region].economy.latest() {
            self.economy.insert(region, sample)?;
        }
        Ok(())
    }

    fn economy_row(&self, seat: Seat) -> Result<PlayerEconomy, String> {
        let sample = self.economy.get(seat.region).ok_or("missing region economy sample")?;
        Ok(PlayerEconomy {
            seat, presence: self.presence(seat.global_id).map_err(|e| format!("{e:?}"))?,
            tick: sample.tick, frame: sample.frame,
            wallet: *sample.wallets.get(seat.local_slot).ok_or("missing local wallet row")?,
        })
    }

    /// Trusted operator-only telemetry: independent region time stamps,
    /// not an atomic global snapshot. A busy reader keeps its prior sample.
    pub fn operator_economy(&mut self) -> Result<Vec<PlayerEconomy>, String> {
        for region in 0..self.owners.len() {
            self.refresh_economy(region)?;
        }
        self.directory.players.iter().map(|p| self.economy_row(p.seat)).collect()
    }

    /// Player-facing path exposes only the attached player's own wallet.
    pub fn my_economy(&mut self, session: &Session) -> Result<PlayerEconomy, String> {
        let seat = self.directory.authenticate(session).map_err(|e| format!("{e:?}"))?;
        self.refresh_economy(seat.region)?;
        self.economy_row(seat)
    }

    /// Single trusted diagnostic subscription. Busy is retryable; a new
    /// generation invalidates all previous observations immediately.
    pub fn subscribe_viewport(&mut self, rect: Viewport) -> Result<battle_view::Query, String> {
        self.view.subscribe(rect)
    }

    /// Bounded native cell-list and AircraftTracker view, not all stored
    /// entities. A large rectangle must be narrowed or use stored scope.
    pub fn subscribe_indexed_viewport(&mut self, rect: Viewport) -> Result<battle_view::Query, String> {
        self.view.subscribe_scope(rect, battle_view::Scope::Indexed)
    }

    pub fn clear_viewport(&mut self) -> Result<(), String> { self.view.clear() }

    pub fn operator_view(&mut self) -> Option<battle_view::Snapshot> {
        for (region, owner) in self.owners.iter().enumerate() {
            if owner.task.is_some() {
                if let Some(sample) = owner.view.latest() { self.view.insert(region, sample); }
            }
        }
        self.view.snapshot()
    }

    pub fn all_stopped(&self) -> bool { self.owners.iter().all(Owner::stopped) }

    pub fn request_stop(&self) {
        for owner in &self.owners {
            owner.client.request_stop();
        }
    }

    pub fn wait(&mut self) -> Result<Vec<RunReport>, String> {
        self.wait_with_economy().map(|reports| reports.into_iter().map(|r| r.run).collect())
    }

    pub fn wait_with_economy(&mut self) -> Result<Vec<LiveRunReport>, String> {
        if !self.started {
            return Err("federation not started; release gates or drop coordinator".into());
        }
        // Join every owner before propagating any failure. Ingest the final
        // captured sample even if its latest-slot publish was skipped.
        let reports: Vec<_> = self.owners.iter_mut().map(|owner| {
            owner.task.take().ok_or_else(|| "owner already joined".to_string()).and_then(finish)
        }).collect();
        let reports: Vec<LiveRunReport> = reports.into_iter().collect::<Result<_, _>>()?;
        for (region, report) in reports.iter().enumerate() {
            self.economy.insert(region, Arc::clone(&report.economy.last))?;
            if let Some(sample) = &report.view.last { self.view.insert(region, Arc::clone(sample)); }
        }
        Ok(reports)
    }

    /// Offline diagnostic only, used to exercise owner-side foreign-ID
    /// rejection even when a caller forges an entity's region label.
    pub fn smoke_foreign_id(&self, session: &Session) -> Result<Option<EntityKey>, Refusal> {
        let seat = self.directory.authenticate(session)?;
        Ok(self.owners[seat.region].boot.foreign_id.map(|local_id| EntityKey { region: seat.region, local_id }))
    }
}

impl Drop for LiveFederation {
    fn drop(&mut self) {
        self.request_stop();
        if !self.started {
            // All are waiting on their one-time gates: dropping the gates
            // cancels them without entering the simulation loop.
            for owner in &mut self.owners {
                drop(owner.start.take());
            }
            for owner in &mut self.owners {
                if let Some(task) = owner.task.take() {
                    let _ = task.join();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory() -> Directory {
        let players = seat_directory(&[1, 1]).into_iter().map(|seat| Player {
            seat, native_house: "local-name".into(),
        }).collect();
        Directory::new(players, Grid::new(2, 1, 32).unwrap())
    }

    #[test]
    fn capability_is_revoked_by_detach_and_cannot_cross_directory() {
        let mut d = directory();
        let mut other = directory();
        let first = d.attach(0).unwrap();
        let _ = other.attach(0).unwrap();
        assert_eq!(other.authenticate(&first), Err(Refusal::StaleSession));
        assert!(matches!(d.attach(0), Err(Refusal::AlreadyAttached)));
        assert!(matches!(d.attach(1), Err(Refusal::ComputerSeat)));
        d.detach(&first).unwrap();
        let next = d.attach(0).unwrap();
        assert_eq!(d.authenticate(&first), Err(Refusal::StaleSession));
        assert!(d.authenticate(&next).is_ok());
    }

    #[test]
    fn same_native_id_in_other_region_is_never_routed() {
        let mut d = directory();
        let s = d.attach(2).unwrap();
        let entity = EntityKey { region: 0, local_id: 7 };
        assert_eq!(d.route(&s, Intent::Stop { entity }), Err(Refusal::WrongRegion));
        let entity = EntityKey { region: 1, local_id: 7 };
        assert_eq!(d.route(&s, Intent::Stop { entity }), Ok((1, Command::Stop { entity_id: 7 })));
    }

    #[test]
    fn move_maps_exact_cell_and_rejects_seam_and_other_region() {
        let mut d = directory();
        let s = d.attach(2).unwrap();
        let entity = EntityKey { region: 1, local_id: 7 };
        assert_eq!(d.route(&s, Intent::Move { entity, target: WorldCell { u: 96, v: 31 } }),
            Ok((1, Command::Move { entity_id: 7, target_rx: 32, target_ry: 32 })));
        assert_eq!(d.route(&s, Intent::Move { entity, target: WorldCell { u: 64, v: 1 } }), Err(Refusal::InvalidCell));
        assert_eq!(d.route(&s, Intent::Move { entity, target: WorldCell { u: 32, v: 31 } }), Err(Refusal::WrongRegion));
    }
}
