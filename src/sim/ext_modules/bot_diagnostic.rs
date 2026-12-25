//! Test-only read-only guest observations. Do not call, deliver to or modify a module.
//! These are not measurements of quota or evidence of an AI playing.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
pub struct DiagnosticModule {
    pub source: ModuleSource,
    pub name: Option<String>,
    pub disabled: Option<String>,
    pub started: bool,
    pub base_budget: u64,
    pub seat_budget: u64,
    pub memory_bytes: usize,
    pub last_frame_ops: u64,
    pub frame_budget: u64,
    pub pending_orders: Vec<(i64,u32,String,usize)>
}


/// Snapshot the already-installed module. No native policy is replaced and no guest runs.
#[cfg(any(test, feature = "test-support"))]
pub fn bot_modules(sim: &Simulation) -> Vec<DiagnosticModule> {
    super::diagnostic_bot_slots(sim.ext_modules()).iter().filter(|s| s.source.is_bot()).map(|s| DiagnosticModule {
        source: s.source,
        name: s.name.as_ref().map(|n| n.to_string()),
        started: s.started,
        disabled: s.disabled.clone(),
        memory_bytes: s.module.memory_len(),
        pending_orders: s.orders.iter().map(|o| (o.house as i64, o.frame, format!("{:?}", o.command), o.units.len())).collect(),
        base_budget: s.base_budget,
        seat_budget: s.seat_budget,
        last_frame_ops: s.last_frame_ops,
        frame_budget: s.frame_budget,
    }).collect()
}

/// Read-only projection of the implemented engine properties. No actions.
#[cfg(any(test, feature = "test-support"))]
pub fn bot_snapshot_properties(sim: &Simulation, rules: &crate::rules::ruleset::RuleSet, index: usize) -> Vec<(&'static str,i64,vera20k_wasm_ext::Status)> {
    let reader: Reader<'_> = Reader::from_simulation(sim, rules);
    ["BotStatus", "BotFrameOps"].into_iter().filter_map(|name| reader.bot_property(index, name).map(|(value, status)| (name, value, status))).collect()
}


// Read-only probe helpers; never grant a client gate, seat a bot or call guest code.
use super::{ModuleSource, Reader};
use crate::sim::world::Simulation;

/// Test-only, side-effect-free view of registered event watchers and undelivered records.
/// This does not install a trigger or request an event to be raised.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
pub struct DiagnosticWatcher {
    pub source: ModuleSource,
    pub handle: u64,
    pub enabled: bool,
    pub created: u32,
    pub event_kinds: Vec<i32>,
    pub action_kinds: Vec<i32>,
}

#[cfg(any(test, feature = "test-support"))]
pub fn bot_watchers(sim: &Simulation, source: ModuleSource) -> Vec<DiagnosticWatcher> {
    let triggers = sim.trigger_runtime().module_triggers();
    triggers.handles().into_iter().filter_map(|handle| {
        let t = triggers.get(handle)?;
        (t.source() == source).then(|| DiagnosticWatcher {
            source, handle, enabled: t.enabled(), created: t.created(),
            event_kinds: t.events().iter().map(|e| e.kind).collect(),
            action_kinds: t.actions().iter().map(|a| a.kind).collect(),
        })
    }).collect()
}

#[cfg(any(test, feature = "test-support"))]
pub fn bot_event_backlog(sim: &Simulation, source: ModuleSource) -> (usize, usize, bool) {
    let triggers = sim.trigger_runtime().module_triggers();
    (triggers.queued(source), triggers.deferred_of(source), triggers.queue_overflowed(source))
}

/// Read-only engine facts for an audit, without resuming player actions or mutating a frame.
/// `ready_outcome_for_owner` is the same public outcome query used by the presentation layer.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
pub struct GameFrameObservation {
    pub winner_houses: u32,
    pub ready_outcomes: Vec<(usize, Option<crate::sim::house_state::HouseOutcomeState>)>,
    pub trigger_movie_pending: bool,
    pub network_failure_pending: bool,
}

pub fn game_frame_observation(sim: &Simulation) -> GameFrameObservation {
    let owners: Vec<_> = sim.houses().order().to_vec();
    GameFrameObservation {
        winner_houses: owners.iter().filter(|owner| sim.network_match_winners().is_some_and(|winners| winners.contains(owner))).count() as u32,
        ready_outcomes: owners.iter().enumerate().map(|(i, owner)| (i, sim.ready_outcome_for_owner(*owner))).collect(),
        trigger_movie_pending: sim.trigger_movie_waiting(),
        network_failure_pending: sim.pending_network_failure().is_some(),
    }
}

/// Read the existing public house-level `BotStatus`, `BotFrameOps`, `BotSeat`.
/// This is a status probe, not a measure of actual gameplay progress.
#[cfg(any(test, feature = "test-support"))]
pub fn bot_status(sim: &Simulation, rules: &crate::rules::ruleset::RuleSet, index: usize) -> StatusSnapshot {
    let reader: Reader<'_> = Reader::from_simulation(sim, rules);
    StatusSnapshot {
        slot: (0..u8::MAX).find(|&seat| sim.ext_modules().claims().bot_house(seat) == Some(index)).map(ModuleSource::Bot),
        seat: reader.bot_property(index, "BotSeat").and_then(|(v,s)| (s == vera20k_wasm_ext::Status::Ok).then_some(v)),
        status: reader.bot_property(index, "BotStatus"),
        compat_ops: reader.bot_property(index, "BotFrameOps").map(|(v,_)| v),
    }
}

#[derive(Debug)]
pub struct StatusSnapshot {
    pub seat: Option<i64>,
    pub status: Option<(i64, vera20k_wasm_ext::Status)>,
    pub compat_ops: Option<i64>,
    pub slot: Option<ModuleSource>,
}
impl StatusSnapshot {
    pub fn slot(&self) -> Option<ModuleSource> { self.slot }
    pub fn is_playing(&self) -> bool { self.status == Some((super::BOT_PLAYING, vera20k_wasm_ext::Status::Ok)) }
}

/// Existing per-frame bookkeeping; reading it neither calls the guest nor arms a gate.
/// The ops counter is retained for compatibility and is not a progress measure.
#[cfg(any(test, feature = "test-support"))]
pub fn bot_frame_bookkeeping(sim: &Simulation, slot: ModuleSource) -> Option<u64> {
    super::ext_runtime(sim.ext_modules())?.slots.iter().find(|s| s.source == slot)
        .map(|s| s.last_frame_ops)
}

/// List own live objects with their canonical type names and IDs, using the same
/// visibility as the test host. No memory is read inside the guest and no host
/// methods are called. This is an observer, not a capability for a module.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
pub struct OwnedObjectObservation {
    pub id: u64,
    pub type_name: String,
    pub category: String,
    pub is_structure: bool,
}

#[cfg(any(test, feature = "test-support"))]
pub fn bot_owned_objects(sim: &Simulation, house_index: usize) -> Vec<OwnedObjectObservation> {
    let owner = sim.houses().order()[house_index];
    sim.entities().iter_sorted().filter(|&(id, entity)| {
        entity.owner() == owner && sim.entities().is_object_alive(id)
    }).map(|(id, entity)| OwnedObjectObservation {
        id,
        type_name: sim.interner().try_resolve(entity.type_ref()).unwrap_or("<unresolved>").to_owned(),
        category: format!("{:?}", entity.category()),
        is_structure: entity.category() == crate::map::entities::EntityCategory::Structure,
    }).collect()
}

