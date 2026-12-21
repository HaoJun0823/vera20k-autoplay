// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Reuse production scenario loading and ordinary frame execution. The
//! authority never asks a client to service a network/voice/movie wait.

use std::num::NonZeroU64;
use std::path::PathBuf;

use vera20k_core::assets::asset_manager::{AssetManager, MediaArchiveMode};
use vera20k_core::headless_scenario::{self, battle_session};
use vera20k_core::map::source::load_map_ini_by_name_or_path_with_assets;
use vera20k_core::map::waypoints::skirmish_player_capacity;
use vera20k_core::sim::command::{Command, CommandEnvelope};
use vera20k_core::sim::runtime::SimRuntime;
use vera20k_core::sim::intern::{InternedId, StringInterner};
use vera20k_core::sim::house_diplomacy::HouseAlliances;
use vera20k_core::rules::rule_policy::RulePolicy;
use vera20k_core::rules::ruleset::RuleSet;
use vera20k_core::sim::scenario_session::ScenarioGameMode;
use vera20k_core::sim::world::{FrameEffects, TickLane};
use vera20k_core::skirmish_launch::{AiDifficulty, LaunchCountry, computer_house_name};

pub const MAX_COMPUTERS: usize = 119;

#[derive(Clone, Copy, Debug, Default)]
pub enum Difficulty {
    #[default]
    Mixed,
    Easy,
    Normal,
    Hard,
    Vera,
}

#[derive(Debug)]
pub struct LoadConfig {
    pub retail_dir: PathBuf,
    pub map: String,
    pub seed: u32,
    pub computers: usize,
    pub difficulty: Difficulty,
    /// Match the headless benchmark's passive local seat when requested.
    pub passive_local: bool,
    /// Opt-in Battle rules with competitive alliances disabled, for a matched FFA reference.
    pub fixed_ffa: bool,
    pub region_flights: bool,
    pub region_anims: bool,
    pub region_events: bool,
    pub region_receivers: bool,
    pub region_damage: bool,
    pub region_volley: bool,
    pub region_actors: bool,
    pub region_active: bool,
    pub region_joint_crossings: bool,
    pub region_joint_claims: bool,
    pub region_buildings: bool,
    pub region_planning: bool,
    pub region_post: bool,
    pub region_fused: bool,
    pub region_occupancy: bool,
    pub region_claims: bool,
}

fn roster(computers: usize, difficulty: Difficulty) -> Vec<(LaunchCountry, AiDifficulty)> {
    // Same country/difficulty rotation as sim_bench_match::COMPUTER_ROSTER.
    const COUNTRIES: [LaunchCountry; 10] = [
        LaunchCountry::Russia,
        LaunchCountry::France,
        LaunchCountry::Yuri,
        LaunchCountry::Iraq,
        LaunchCountry::Korea,
        LaunchCountry::Cuba,
        LaunchCountry::GreatBritain,
        LaunchCountry::America,
        LaunchCountry::Germany,
        LaunchCountry::Libya,
    ];
    const MIXED: [AiDifficulty; 3] =
        [AiDifficulty::Hard, AiDifficulty::Normal, AiDifficulty::Easy];
    (0..computers)
        .map(|i| {
            let level = match difficulty {
                Difficulty::Mixed => MIXED[i % MIXED.len()],
                Difficulty::Easy => AiDifficulty::Easy,
                Difficulty::Normal => AiDifficulty::Normal,
                Difficulty::Hard => AiDifficulty::Hard,
                Difficulty::Vera => AiDifficulty::Vera,
            };
            (COUNTRIES[i % COUNTRIES.len()], level)
        })
        .collect()
}

/// Load the same ordinary Battle scenario entry point as sim-bench.
/// This is intentionally not a benchmark binary or a second rules engine.
pub fn load_skirmish(config: &LoadConfig) -> Result<SimRuntime, String> {
    load_skirmish_with_hash(config).map(|(runtime, _)| runtime)
}

pub(crate) fn load_skirmish_with_hash(config: &LoadConfig) -> Result<(SimRuntime, u64), String> {
    load_region(config, false, false)
}

/// Observer is a native observer, not a competitive human or dummy AI.
pub(crate) fn load_region(config: &LoadConfig, observer: bool, playable: bool) -> Result<(SimRuntime, u64), String> {
    load_region_with_mode(config, observer, playable, None, None)
        .map(|(runtime, hash, _)| (runtime, hash))
}

/// Opt-in native mode selection for the stock authority, never the experimental FFA override.
pub(crate) fn load_stock_mode(config: &LoadConfig, mode: vera20k_core::skirmish_launch::SkirmishLaunchMode)
    -> Result<(SimRuntime, u64), String>
{
    load_region_with_mode(config, false, false, Some(mode), None)
        .map(|(runtime, hash, _)| (runtime, hash))
}

pub(crate) fn load_namespace_mode(config: &LoadConfig,
    mode: vera20k_core::skirmish_launch::SkirmishLaunchMode,
    namespace: Option<&vera20k_core::sim::world::native_namespace::NativeNamespacePlan>)
    -> Result<(SimRuntime, u64, vera20k_core::map::map_file::MapHeader), String>
{
    load_region_with_mode(config, false, false, Some(mode), namespace.map(crate::namespace_probe::NamespaceLoad::Planned))
}

pub(crate) fn load_bootstrap_mode(config: &LoadConfig,
    mode: vera20k_core::skirmish_launch::SkirmishLaunchMode, lane: vera20k_core::sim::world::StableIdLane)
    -> Result<(SimRuntime, u64, vera20k_core::map::map_file::MapHeader), String>
{
    load_region_with_mode(config, false, false, Some(mode), Some(crate::namespace_probe::NamespaceLoad::Bootstrap(lane)))
}

fn load_region_with_mode(config: &LoadConfig, observer: bool, playable: bool,
    mode: Option<vera20k_core::skirmish_launch::SkirmishLaunchMode>,
    namespace: Option<crate::namespace_probe::NamespaceLoad<'_>>)
    -> Result<(SimRuntime, u64, vera20k_core::map::map_file::MapHeader), String>
{
    if config.computers == 0 || config.computers > MAX_COMPUTERS {
        return Err("computers must be 1..=119".into());
    }
    // Scope assets before the real loader to avoid retaining two asset owners.
    let capacity = {
        let assets = AssetManager::new(&config.retail_dir, MediaArchiveMode::STOCK_DIGITAL)
            .map_err(|e| format!("open retail assets: {e}"))?;
        let map = load_map_ini_by_name_or_path_with_assets(
            &config.retail_dir, &config.map, &assets,
        )
        .map_err(|e| format!("read map {}: {e}", config.map))?;
        usize::try_from(skirmish_player_capacity(&map.ini).saturating_sub(if observer { 0 } else { 1 }))
            .unwrap_or(0)
            .min(MAX_COMPUTERS)
    };
    if config.computers > capacity {
        return Err(format!(
            "{} admits at most {capacity} AI opponents beside the local seat",
            config.map
        ));
    }
    let mut launch = battle_session(&config.map, &roster(config.computers, config.difficulty));
    if let Some(mode) = mode { launch.mode = mode; }
    if observer {
        use vera20k_core::rules::skirmish_colors::OBSERVER_PRIORITY;
        launch.humans[0].set_observer(true);
        launch.humans[0].slot.color_index = OBSERVER_PRIORITY;
    }
    if playable {
        use vera20k_core::rules::skirmish_colors::OBSERVER_PRIORITY;
        // Reserve observer priority 8 and the human's priority 0 at home.
        for (index, ai) in launch.opponents.iter_mut().enumerate() {
            let index = index as u8 + u8::from(!observer);
            ai.color_index = if index >= OBSERVER_PRIORITY { index + 1 } else { index };
        }
    }
    let scene = if let Some(plan)=namespace {
        crate::namespace_probe::load_session(&config.retail_dir, &config.map, config.seed, launch, plan)?
    }else{
        headless_scenario::load_session(&config.retail_dir, &config.map, config.seed, launch)?
    };
    let map_hash = scene.map.ini.content_hash();
    let header = scene.map.header;
    let mut runtime = scene.runtime;
    // The playable loader binds the original art/rules content identity for
    // its read-only client, then enables the same server-side FFA profile.
    if config.fixed_ffa && !playable {
        enable_fixed_ffa(&mut runtime)?;
    }
    let sim = &mut runtime.simulation;
    let local = sim.session().current_house().ok_or("no local seat after launch")?;
    // Verify each requested seat actually exists; neutral/system Houses may also exist.
    for index in 0..config.computers {
        let name = computer_house_name(index);
        if !sim.houses().order().iter().any(|&owner| sim.resolve(owner) == name) {
            return Err(format!("requested AI seat {name} missing after launch"));
        }
    }
    if sim.session().game_mode() != ScenarioGameMode::Skirmish {
        return Err("authority round 1 requires ordinary offline skirmish".into());
    }
    // These are the real match/bench handoff settings, not experimental chunk logic.
    sim.batch_path_searches();
    sim.batch_target_scans();
    sim.present_effect_anims();
    sim.separate_turn_streams(true);
    sim.sleep_idle_objects(true);
    sim.enable_region_flights(config.region_flights || config.region_events);
    sim.enable_region_anims(config.region_anims);
    sim.enable_region_events(config.region_events);
    sim.enable_region_receivers(config.region_receivers);
    sim.enable_region_damage(config.region_damage);
    sim.enable_region_volley(config.region_volley);
    sim.enable_region_actors(config.region_actors || config.region_buildings || config.region_planning || config.region_post || config.region_fused || config.region_active || config.region_joint_crossings || config.region_joint_claims);
    sim.enable_region_buildings(config.region_buildings);
    sim.enable_region_planning(config.region_planning);
    sim.enable_region_post(config.region_post || config.region_fused);
    sim.enable_region_fused(config.region_fused);
    sim.enable_region_active(config.region_active);
    sim.enable_region_occupancy(config.region_occupancy || config.region_joint_crossings);
    sim.enable_region_joint_crossings(config.region_joint_crossings);
    sim.enable_region_claims(config.region_claims || config.region_joint_claims);
    sim.enable_region_joint_claims(config.region_joint_claims);
    sim.hash_state_every(NonZeroU64::new(15).expect("constant is nonzero"));
    if observer && !sim.session().is_observer_house(local) {
        return Err("AI-only region failed to launch a native observer".into());
    }
    if config.passive_local && !observer {
        sim.make_house_multiplay_passive(local);
    }
    Ok((runtime, map_hash, header))
}

/// A Battle launch can call Computer_Paranoid while establishing a base.
/// Fixed FFA suppresses that mechanism before the first native frame, not
/// by clearing a live alliance graph. Presentation never advances frames.
pub(crate) fn enable_fixed_ffa(runtime: &mut SimRuntime) -> Result<(), String> {
    let policy = runtime.simulation.session().rule_policy();
    configure_fixed_ffa(&mut runtime.resources_mut().rules, policy)
}

/// Preserve every other Battle rule (especially AINearestEnemy); do not
/// depend on the map supplying a particular [General] section.
fn configure_fixed_ffa(rules: &mut RuleSet, policy: RulePolicy) -> Result<(), String> {
    if policy.paranoid_ignores_allies_allowed() {
        return Err("fixed FFA cannot use a mode that bypasses AlliesAllowed".into());
    }
    rules.general.allies_allowed = false;
    Ok(())
}

/// Fail closed on an actual directed competitive alliance, including one
/// from a scripted rule. Self, neutral and observer Houses are not teams.
pub(crate) fn validate_competitive_alliances(
    alliances: &HouseAlliances, interner: &StringInterner, tick: u64,
    ids: impl Iterator<Item = InternedId> + Clone,
) -> Result<(), String> {
    for a in ids.clone() {
        for b in ids.clone() {
            if a != b && alliances.is_allied(interner, a, b) {
                return Err(format!("native competitive alliance is unsupported in global FFA: tick {tick}, {} -> {}",
                    interner.resolve(a), interner.resolve(b)));
            }
        }
    }
    Ok(())
}

// Monolithic FFA reference: same invariant as playable, only revalidate on
// native graph writes. No added per-frame pair scan in the timing workload.
struct FfaGuard {
    ids: Vec<InternedId>,
    writes: u64,
}

impl FfaGuard {
    fn validate(&mut self, runtime: &SimRuntime) -> Result<(), String> {
        let sim = &runtime.simulation;
        let graph = sim.house_alliances();
        if graph.writes() != self.writes {
            validate_competitive_alliances(graph, sim.interner(), sim.session().tick(),
                self.ids.iter().copied())?;
            self.writes = graph.writes();
        }
        Ok(())
    }
}

pub(crate) struct Engine {
    runtime: SimRuntime,
    strict_owner: Option<InternedId>,
    fixed_ffa: Option<FfaGuard>,
}

impl Engine {
    pub(crate) fn runtime(&self) -> &SimRuntime { &self.runtime }
    pub(crate) fn runtime_mut(&mut self)->&mut SimRuntime {&mut self.runtime}
    pub(crate) fn new_federated(runtime: SimRuntime) -> Result<Self, String> {
        let mut engine = Self::new(runtime)?;
        engine.strict_owner = engine.runtime.simulation.session().current_house();
        Ok(engine)
    }

    pub(crate) fn economy_snapshot(
        &self, region: usize, house_ids: &[InternedId], frame: u64,
    ) -> crate::economy_view::RegionEconomy {
        let sim = &self.runtime.simulation;
        let wallets = house_ids.iter().map(|id| sim.houses().get(id).map(|house| {
            let wallet = house.economy();
            crate::economy_view::Wallet {
                cash: wallet.credits(),
                available: wallet.available_money(),
                spent: wallet.spent_credits(),
                score: wallet.score(),
                defeated: house.is_defeated(),
            }
        })).collect();
        crate::economy_view::RegionEconomy { region, frame, tick: sim.session().tick(), wallets }
    }

    pub(crate) fn battle_view(&self, grid: crate::topology::Grid, region: usize,
        house_ids: &[InternedId], frame: u64, query: crate::battle_view::Query,
    ) -> crate::battle_view::Sample {
        self.view_sample(grid, region, house_ids, frame, query, true)
    }

    /// Border scope is cell-list only: no repeated map-wide air tracker walk.
    /// Never expose its Sample as an ordinary indexed viewport.
    pub(crate) fn border_sample(&self, grid: crate::topology::Grid, region: usize,
        house_ids: &[InternedId], frame: u64, rect: crate::topology::Viewport,
    ) -> crate::battle_view::Sample {
        use crate::battle_view::{Query, Scope};
        self.view_sample(grid, region, house_ids, frame, Query {generation:0,rect,scope:Scope::Indexed}, false)
    }

    fn view_sample(&self, grid: crate::topology::Grid, region: usize,
        house_ids: &[InternedId], frame: u64, query: crate::battle_view::Query, include_air: bool,
    ) -> crate::battle_view::Sample {
        use crate::topology::LocalCell;
        let sim = &self.runtime.simulation;
        use crate::battle_view::{self, Scope};
        let store = sim.entities();
        let row_for = |local_id, actor: &vera20k_core::sim::game_entity::GameEntity| {
            let cell = LocalCell { x: actor.position.rx(), y: actor.position.ry() };
            let world = grid.project(region, cell)?;
            if !query.rect.contains(world) { return None; }
            let observer = if query.scope == Scope::LiveStored {
                if !store.is_live_on_map(local_id) || sim.object_is_pending_delete(local_id) {
                    return None;
                }
                let (_,core)=store.get_with_core(local_id)?;
                let strength=self.runtime.resources.rules.object(sim.resolve(actor.type_ref()))
                    .map_or(0, |ty|ty.strength);
                Some(battle_view::ObserverInfo{category:actor.category(),health:core.health().current(),strength})
            } else { None };
            Some(battle_view::Row { local_id, cell, world,
                type_index: actor.type_ref().index(),
                local_slot: house_ids.iter().position(|&id| id == actor.owner()),
                observer,
            })
        };
        if query.scope == Scope::Indexed {
            let occupancy = sim.occupancy();
            return battle_view::collect_indexed(grid, region, query, frame, sim.session().tick(), store.slot_count(),
                move |cell| occupancy.get(cell.x, cell.y).into_iter().flat_map(|occupants| occupants.iter())
                    .map(|member| member.entity_id),
                store.airborne_ids().take(if include_air { usize::MAX } else { 0 }),
                |id| store.get(id).and_then(|actor| row_for(id, actor)));
        }
        // Cap physical slot visits, including holes in a long-running match.
        let records = (0..store.slot_count()).map(|index| {
            let slot = store.live_slot(index)?;
            row_for(slot.id(), slot.entity()?)
        });
        battle_view::collect(region, query, frame, sim.session().tick(), records)
    }

    pub(crate) fn entity_cells(&self) -> Vec<crate::topology::EntityCell> {
        self.runtime.simulation.entities().iter_sorted().map(|(stable_id, actor)| {
            crate::topology::EntityCell {
                stable_id,
                cell: crate::topology::LocalCell {
                    x: actor.position.rx(),
                    y: actor.position.ry(),
                },
            }
        }).collect()
    }

    pub(crate) fn new_fixed_ffa(runtime: SimRuntime, ids: Vec<InternedId>) -> Result<Self, String> {
        let sim = &runtime.simulation;
        let graph = sim.house_alliances();
        validate_competitive_alliances(graph, sim.interner(), sim.session().tick(), ids.iter().copied())?;
        let guard = FfaGuard { ids, writes: graph.writes() };
        let mut engine = Self::new(runtime)?;
        engine.fixed_ffa = Some(guard);
        Ok(engine)
    }

    pub(crate) fn new(runtime: SimRuntime) -> Result<Self, String> {
        if runtime.simulation.session().game_mode() != ScenarioGameMode::Skirmish {
            return Err("authority round 1 only supports offline skirmish".into());
        }
        if runtime.simulation.session().current_house().is_none() {
            return Err("authority round 1 requires a local player seat".into());
        }
        Ok(Self { runtime, strict_owner: None, fixed_ffa: None })
    }
}

impl super::host::Driver for Engine {
    type Order = Command;

    fn submit(&mut self, payload: Command) -> bool {
        // Trusted in-process intents only. Reject native records supplied by
        // the caller: their authoritative header bypasses envelope metadata.
        if matches!(&payload, Command::SynchronizedRecord { .. }) {
            return false;
        }
        let sim = &mut self.runtime.simulation;
        let Some(owner) = sim.session().current_house() else {
            return false;
        };
        if let Some(bound_owner) = self.strict_owner {
            if owner != bound_owner { return false; }
            // Defense in depth: the coordinator maps global IDs, but only
            // the live owner can decide whether a stable ID is still owned
            // by its current House. No native records or arbitrary semantic
            // commands are admitted through the federation endpoint.
            let entity_id = match &payload {
                Command::Move { entity_id, .. } | Command::Stop { entity_id }
                    | Command::DeployMcv { entity_id } => *entity_id,
                _ => return false,
            };
            if sim.entities().owner_of(entity_id) != Some(owner) {
                return false;
            }
            if let Command::Move { target_rx, target_ry, .. } = &payload {
                // Treat local playfield guards as unavailable for this
                // federation prototype; native pathing still owns traversal.
                if sim.playfield_bounds().is_none_or(|b|
                    !b.contains_geometry_packed(i32::from(*target_rx), i32::from(*target_ry)))
                {
                    return false;
                }
            }
        }
        if !sim.can_issue_local_command(&payload, &self.runtime.resources.rules) {
            return false;
        }
        let tick = sim.session().tick();
        let envelope = match payload {
            Command::DeployMcv { entity_id } => {
                // Match vera20k-play's native deploy admission.
                let Some(record) = sim.encode_deploy_record(owner, entity_id) else {
                    return false;
                };
                CommandEnvelope::synchronized(record, tick)
            }
            payload => CommandEnvelope::new(owner, tick, payload),
        };
        sim.issue_local_command(envelope)
    }

    fn step(&mut self, tick_ms: u32) -> Result<bool, String> {
        let frame = self.runtime.advance_frame(
            &[], tick_ms, TickLane::Ordinary, &mut FrameEffects::default(),
        ).map_err(|e| e.to_string())?;
        if frame.network_waiting || frame.network_failure.is_some()
            || frame.outcome_waiting || frame.trigger_movie_waiting
        {
            return Err("authority frame unexpectedly suspended; no committed projection published".into());
        }
        if let Some(guard) = &mut self.fixed_ffa {
            guard.validate(&self.runtime)?;
        }
        // Same no-commit end detection as the existing headless play driver.
        // Rich effects/render events are NOT yet exported by this diagnostic host.
        Ok(frame.tick.frame_committed)
    }

    fn tick(&self) -> u64 {
        self.runtime.simulation.session().tick()
    }

    fn objects(&self) -> usize {
        self.runtime.simulation.entities().len()
    }

    fn state_hash(&self) -> u64 {
        self.runtime.simulation.state_hash()
    }

    fn actor_region_stats(&self) -> vera20k_core::sim::entity_store::ActorRegionStats {
        self.runtime.simulation.entities().actor_region_stats()
    }

    fn occupancy_region_stats(&self) -> vera20k_core::sim::occupancy::RegionOccupancyStats {
        self.runtime.simulation.occupancy().region_stats()
    }

    fn claim_region_stats(&self) -> vera20k_core::sim::occupancy::RegionClaimStats {
        self.runtime.simulation.raw_cell_occupation().region_claim_stats()
    }

    fn region_anim_stats(&self) -> vera20k_core::sim::anim_class::RegionAnimStats {
        self.runtime.simulation.region_anim_stats()
    }

    fn region_stats(&self) -> vera20k_core::sim::projectile::RegionFlightStats {
        self.runtime.simulation.projectiles().region_flight_stats()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roster_supports_119_ai_and_preserves_rotation() {
        let entries = roster(119, Difficulty::Mixed);
        assert_eq!(entries.len(), 119);
        assert_eq!(entries[0], entries[30]);
        assert_eq!(roster(119, Difficulty::Hard).len(), 119);
    }
}

#[cfg(test)]
mod fixed_ffa_tests {
    use super::*;
    use vera20k_core::rules::ini_parser::IniFile;

    #[test]
    fn fixed_ffa_uses_native_gate_without_changing_ai_target_policy() {
        // AlliesAllowed is parsed from MultiplayerDialogSettings, not
        // General; AINearestEnemy is a separate General rule.
        for nearest in [false, true] {
            let ini = format!(
                "[MultiplayerDialogSettings]\nAlliesAllowed=yes\n[General]\nAINearestEnemy={}\n",
                if nearest { "yes" } else { "no" },
            );
            let mut rules = RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
            assert!(rules.general.allies_allowed);
            assert_eq!(rules.general.ai_nearest_enemy, nearest);
            let stock = RulePolicy::stock_multiplayer();
            assert!(configure_fixed_ffa(&mut rules, stock.with_paranoid_ignores_allies_allowed(true)).is_err());
            assert!(rules.general.allies_allowed);
            assert_eq!(rules.general.ai_nearest_enemy, nearest);
            configure_fixed_ffa(&mut rules, stock).unwrap();
            assert!(!rules.general.allies_allowed);
            assert_eq!(rules.general.ai_nearest_enemy, nearest);
        }
    }

    #[test]
    fn alliance_guard_rejects_one_way_competitive_edges_not_neutral_or_self() {
        use vera20k_core::map::houses::normalize_house_name;

        let mut interner = StringInterner::new();
        let a = interner.intern("a");
        let b = interner.intern("b");
        let neutral = interner.intern("neutral");
        // The native Simulation normalizes both keys before set_ally_bit.
        // Use the same writer contract here; unnormalized lower-case rows
        // are not visible to the name lookup or the lazily indexed matrix.
        let key = |id| normalize_house_name(interner.resolve(id));
        let mut graph = HouseAlliances::default();
        graph.set_ally_bit(key(a), key(a), true);
        graph.set_ally_bit(key(a), key(neutral), true);
        assert!(graph.by_name(&interner, a, neutral));
        assert!(graph.is_allied(&interner, a, neutral));
        assert!(graph.is_allied(&interner, a, a));
        assert!(!graph.is_allied(&interner, a, b));
        assert!(!graph.is_allied(&interner, b, a));
        assert!(validate_competitive_alliances(&graph, &interner, 26, [a,b].into_iter()).is_ok());

        // Add an actual one-way competitive alliance after the matrix is
        // populated. The guard must reject it, not overlook either direction.
        graph.set_ally_bit(key(b), key(a), true);
        assert!(graph.by_name(&interner, b, a));
        assert!(graph.is_allied(&interner, b, a));
        assert!(!graph.is_allied(&interner, a, b));
        let error = validate_competitive_alliances(&graph, &interner, 26, [a,b].into_iter()).unwrap_err();
        assert!(error.contains("tick 26, b -> a"));

        graph.set_ally_bit(key(b), key(a), false);
        assert!(!graph.is_allied(&interner, b, a));
        assert!(graph.is_allied(&interner, a, neutral));
        assert!(validate_competitive_alliances(&graph, &interner, 27, [a,b].into_iter()).is_ok());
    }
}
