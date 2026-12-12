//! Pure match-layer simulation tick helpers: pass admission decisions,
//! exact-step receipts, replay recording/sealing, verdict/campaign score
//! models, pacing inputs, house colour lookups, and tactical world/cell
//! coordinate conversion.
//!
//! Full-client tick orchestration lives in [`super::sim_tick_driver`].

use std::path::Path;

use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::match_diagnostics::MatchDiagnosticsState;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::startup::MatchStartup;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::strings::Strings;
use crate::app::types::SIM_TICK_MS;
use crate::map::terrain;
use crate::net::live_commands::LiveCommandSession;
use crate::render::sprite_atlas;
use crate::sim::production;
use crate::sim::replay::{ReplayLog, ReplayStartup};
use crate::sim::world::{FrameEffects, SimFrameOutput, TickLane};

/// Directory for Rust-only deterministic diagnostic logs.
pub use crate::app::recent_replays::REPLAYS_DIR;

/// A score page only needs an early flush when it can offer Watch Replay.
/// Other diagnostic segments still flush when their match is retired.
pub fn offers_result_replay(external: bool, diagnostics: &MatchDiagnosticsState) -> bool {
    !external
        && diagnostics
            .replay_log()
            .and_then(|log| log.startup.as_deref())
            .and_then(recent_replay_map)
            .is_some()
}

pub fn recent_replay_map(startup: &ReplayStartup) -> Option<&str> {
    (!cfg!(all(target_arch = "wasm32", target_os = "unknown"))
        && crate::app::recent_replays::records_mode(startup.recorded_game_mode()))
    .then(|| startup.map_name())
}

pub fn write_replay_log(
    match_diagnostics: &mut MatchDiagnosticsState,
    session_tick: u64,
) -> Option<std::path::PathBuf> {
    match match_diagnostics.flush_to(session_tick, Path::new(REPLAYS_DIR), replay_flush_time()) {
        Ok(Some(flush)) => {
            log::info!(
                "Deterministic diagnostic log flushed: {} ticks -> {}",
                flush.tick_count,
                flush.path.display()
            );
            Some(flush.path)
        }
        Ok(None) => None,
        Err(e) => {
            log::error!("Diagnostic-log flush failed: {e}");
            None
        }
    }
}

/// Capture the initial world before either a frame or a skirmish cheat can change it.
#[allow(clippy::too_many_arguments)]
pub fn prepare_replay_recording(
    sim_runtime: &SimHost,
    session: &MatchSession,
    startup: &MatchStartup,
    match_diagnostics: &mut MatchDiagnosticsState,
    loaded_map_source: Option<&crate::map::source::LoadedMapSource>,
    loaded_map_hash: Option<u64>,
    every_frame_network: bool,
    process_assets: &ProcessAssets,
) {
    if let Some(rt) = sim_runtime.runtime() {
        use crate::sim::replay::ReplayLaunchInput;
        let campaign = session.network_authored_start();
        let launch = campaign
            .map(|campaign| ReplayLaunchInput::MapHouses(&campaign.authored))
            .or_else(|| {
                session
                    .network_setup()
                    .or_else(|| startup.offline_launch())
                    .map(ReplayLaunchInput::Slots)
            });
        let _ = match_diagnostics.get_or_begin_replay(rt);
        match_diagnostics.retain_replay_startup(
            rt,
            launch,
            loaded_map_source,
            loaded_map_hash,
            crate::sim::replay::ReplayStartOptions {
                every_frame_network,
                quick_coop_starts: session
                    .network_wol_start()
                    .is_some_and(|start| start.quick_coop),
                personal_rules: process_assets
                    .native_rules()
                    .map(|owner| owner.personal_rules().clone())
                    .unwrap_or_default(),
                campaign_carry_over: session.network_campaign_carry_over(),
            },
            session,
        );
    }
}

/// Close and flush the active replay segment when the simulation is already
/// home (no threaded tick in flight).
pub fn close_home_replay_segment_for_new_timeline(
    sim_runtime: &SimHost,
    match_diagnostics: &mut MatchDiagnosticsState,
    frame_stopped: bool,
) {
    let session_tick = seal_replay_log(sim_runtime, match_diagnostics.replay_log_mut(), frame_stopped);
    match match_diagnostics.close_segment_for_new_timeline(
        session_tick,
        Path::new(REPLAYS_DIR),
        replay_flush_time(),
    ) {
        Ok(Some(flush)) => log::info!(
            "Deterministic diagnostic log flushed: {} ticks -> {}",
            flush.tick_count,
            flush.path.display()
        ),
        Ok(None) => {}
        Err(e) => {
            log::error!("Diagnostic-log close failed at timeline boundary; segment discarded: {e}")
        }
    }
}

pub fn seal_replay_log(
    host: &SimHost,
    replay_log: Option<&mut ReplayLog>,
    frame_stopped: bool,
) -> u64 {
    let Some(rt) = host.home_runtime() else {
        return 0;
    };
    if !frame_stopped && let Some(log) = replay_log {
        log.finish(&rt.simulation);
    }
    rt.simulation.session().tick()
}

pub fn replay_flush_time() -> u64 {
    crate::util::time::SystemTime::now()
        .duration_since(crate::util::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The local player's own `[EndGameScreens]` entry for the result just
/// admitted: its picture and music, or `None` when the rules set names nothing
/// for this country and half.
pub fn local_end_game_entry<'a>(
    sim_runtime: &'a SimHost,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    outcome: crate::sim::house_state::HouseOutcomeKind,
) -> Option<crate::rules::end_game::EndGamePresentation<'a>> {
    let sim = &sim_runtime.runtime()?.simulation;
    // A mission owns its own result screens; the match card is a match's.
    // Someone who watched only AI play has no result of their own.
    if sim.session().uses_campaign_world()
        || crate::app::match_runtime::scenario_exit::watching_only_ai(sim)
    {
        return None;
    }
    let house = sim
        .session()
        .current_house()
        .and_then(|owner| sim.houses().get(&owner))?;
    let kind = match outcome {
        crate::sim::house_state::HouseOutcomeKind::Victory => {
            crate::rules::end_game::EndGameKind::Victory
        }
        crate::sim::house_state::HouseOutcomeKind::Defeat => {
            crate::rules::end_game::EndGameKind::Defeat
        }
    };
    let country = sim.resolve(house.country()?);
    rules?.end_game_screens().presentation(country, kind)
}

/// The battlefield's own theme for the result (`[EndGameScreens] *Music=`).
///
/// It runs when the verdict is taken, after any clip the result waited for,
/// one beat before the score page asks for its own `Score*` half.
pub fn start_verdict_theme(
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    profile: &RetailOptionsProfile,
    outcome: crate::sim::house_state::HouseOutcomeKind,
    wall_ms: u64,
) {
    if !profile.custom_end_game_banner() {
        return;
    }
    let theme = local_end_game_entry(sim_runtime, rules, outcome)
        .and_then(|entry| entry.banner_music().map(str::to_owned));
    let Some(theme) = theme else {
        return;
    };
    let Some(assets) = process_assets.manager() else {
        return;
    };
    audio.play_theme(&theme, assets, wall_ms);
    log::info!("Match end: the battlefield theme switches to '{theme}'");
}

/// The result's own EVA line, spoken through the shared `VoxClass` owner.
///
/// `HouseClass::Flag_To_Win 0x004FCBA9` / `Flag_To_Lose 0x004FCDA1` say it with
/// `EDX = -1`; [`crate::app::match_runtime::sound_dispatch::outcome_eva_event`]
/// owns that selection for the simulation's event, and this replays the same
/// selection when the frame's delivery withheld the original for a clip.
pub fn play_outcome_eva(
    sim_runtime: &SimHost,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    outcome: crate::sim::house_state::HouseOutcomeKind,
) {
    let campaign = sim_runtime
        .runtime()
        .is_none_or(|runtime| runtime.simulation.session().uses_campaign_world());
    let event = crate::app::match_runtime::sound_dispatch::outcome_eva_event(outcome, campaign);
    let (Some(sfx), Some(catalog), Some(assets)) = (
        audio.sfx_player.as_mut(),
        process_assets.audio_catalog(),
        process_assets.manager(),
    ) else {
        return;
    };
    if sfx.play_eva(event, None, catalog.eva(), assets, catalog.index()) {
        log::info!("Match end: the verdict speaks '{event}'");
    } else {
        log::warn!("Match end: '{event}' was not admitted; the verdict stays silent");
    }
}

pub fn build_campaign_score_screen_model_from_sources(
    elapsed_score_ticks: i32,
    difficulty: i32,
    ranking: &crate::map::ranking::RankingSection,
    houses: impl IntoIterator<Item = (bool, u32)>,
    side: i32,
    mut resolve_label: impl FnMut(&str) -> String,
) -> crate::ui::campaign_score_shell::CampaignScoreScreenModel {
    let mut model = crate::ui::campaign_score_shell::CampaignScoreScreenModel {
        side,
        ..Default::default()
    };
    let elapsed_score_seconds = elapsed_score_ticks / 60;
    model.your_time = format_campaign_score_time(elapsed_score_seconds);
    let par_score_ticks = ranking.par_time_for_difficulty(difficulty);
    let par_score_seconds = par_score_ticks / 60;
    model.par_time = format_campaign_score_time(par_score_seconds);
    // Native `0x6C9231..33` divides both Scenario+0x61C and ParTime by 60,
    // then selects the over-par strings only when elapsed is strictly greater.
    model.over_par = elapsed_score_seconds > par_score_seconds;
    let (rank_key, commendation_key) = if elapsed_score_seconds <= par_score_seconds {
        (&ranking.under_par_title, &ranking.under_par_message)
    } else {
        (&ranking.over_par_title, &ranking.over_par_message)
    };
    model.rank = resolve_label(rank_key);
    model.commendation = resolve_label(commendation_key);
    // Native 0x6C92C1 sums all four Killed*Types arrays for every HouseClass
    // with PlayerControl set. MatchStatistics is the existing per-house total
    // owner; `player_control` is the matching +0x1ED bit.
    let enemies_destroyed = houses
        .into_iter()
        .fold(0u32, |sum, (player_control, kills)| {
            if player_control {
                sum.wrapping_add(kills)
            } else {
                sum
            }
        });
    model.enemies_destroyed = enemies_destroyed.to_string();
    model
}

pub fn resolve_campaign_score_label(strings: &Strings, native_key: &str) -> String {
    strings.text(native_key)
}

fn format_campaign_score_time(total_seconds: i32) -> String {
    let hours = total_seconds / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    let seconds = total_seconds % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

#[cfg(all(test, tests_app_match))]
mod campaign_score_model_tests {
    use super::build_campaign_score_screen_model_from_sources;
    use crate::assets::csf_file::test_csf;
    use crate::map::ranking::parse_ranking_section;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::MatchStatistics;

    #[test]
    fn campaign_score_model_uses_ranking_difficulty_native_buckets_csf_and_player_control_kills() {
        let ranking = parse_ranking_section(&IniFile::from_str(
            "[Ranking]\nParTimeEasy=00:00:01\nParTimeMedium=00:00:02\nParTimeHard=00:00:15\nUnderParTitle=GUI:FastRank\nUnderParMessage=GUI:FastMessage\nOverParTitle=GUI:SlowRank\nOverParMessage=GUI:SlowMessage\n",
        ));
        let csf = test_csf(&[
            ("GUI:FastRank", "Gold"),
            ("GUI:FastMessage", "Under par"),
            ("GUI:SlowRank", "Silver"),
            ("GUI:SlowMessage", "Over par"),
        ]);
        // Production supplies the existing per-house MatchStatistics::kills()
        // projection; these represent two PlayerControl houses plus an AI.
        let player_a = MatchStatistics::from_totals_for_test(3, 2, 0, 0, 0);
        let player_b = MatchStatistics::from_totals_for_test(4, 1, 0, 0, 0);
        let computer = MatchStatistics::from_totals_for_test(90, 10, 0, 0, 0);
        let houses = [
            (true, player_a.kills()),
            (true, player_b.kills()),
            (false, computer.kills()),
        ];
        let resolve = |key: &str| csf.text(key).into_owned();

        // Scenario+0x60C raw 2 selects ParTimeHard. Elapsed=959 and Par=900
        // both divide to the same native 60-tick bucket, so this is UnderPar.
        let equal_bucket =
            build_campaign_score_screen_model_from_sources(959, 2, &ranking, houses, 0, resolve);
        assert_eq!(equal_bucket.par_time, "00:00:15");
        assert_eq!(equal_bucket.your_time, "00:00:15");
        assert_eq!(equal_bucket.rank, "Gold");
        assert_eq!(equal_bucket.commendation, "Under par");
        assert_eq!(equal_bucket.enemies_destroyed, "10");

        let over_bucket =
            build_campaign_score_screen_model_from_sources(960, 2, &ranking, houses, 0, |key| {
                csf.text(key).into_owned()
            });
        assert_eq!(over_bucket.your_time, "00:00:16");
        assert_eq!(over_bucket.rank, "Silver");
        assert_eq!(over_bucket.commendation, "Over par");
        assert_eq!(over_bucket.enemies_destroyed, "10");
    }
}

/// The 0x108 title: the proc writes `GUI:SkirmishScore` for GameMode 5 and
/// `GUI:MultiplayerScore` otherwise (`0x005C9BDF..0x005C9C34`).
pub fn score_title_key(mode: SessionMode) -> &'static str {
    if mode == SessionMode::Skirmish {
        "GUI:SkirmishScore"
    } else {
        "GUI:MultiplayerScore"
    }
}

/// App-local evidence that one tactical diagnostic pump advanced exactly one
/// gameplay frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExactStepReceipt {
    pub tick_before: u64,
    pub tick_after: u64,
    pub binary_frame_before: u32,
    pub binary_frame_after: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExactStepError {
    #[error(
        "exact tactical step requires an accepted match, installed campaign or committed saved world"
    )]
    MissingAdmittedWorld,
    #[error("exact tactical step requires the InGame screen")]
    ScreenNotInGame,
    #[error("exact tactical step requires a live simulation")]
    SimulationMissing,
    #[error("exact tactical step advanced {actual} ticks instead of exactly one")]
    TickDelta { actual: u64 },
    #[error("exact tactical step advanced gameplay frame by {actual} instead of exactly one")]
    FrameDelta { actual: u32 },
}

pub fn validate_exact_step_receipt(
    receipt: ExactStepReceipt,
) -> Result<(), ExactStepError> {
    let tick_delta = receipt.tick_after.saturating_sub(receipt.tick_before);
    if tick_delta != 1 {
        return Err(ExactStepError::TickDelta { actual: tick_delta });
    }
    let frame_delta = receipt
        .binary_frame_after
        .wrapping_sub(receipt.binary_frame_before);
    if frame_delta != 1 {
        return Err(ExactStepError::FrameDelta {
            actual: frame_delta,
        });
    }
    Ok(())
}

/// `main_tick_owns_audio_pump`'s decision: an admitted match in
/// `g_GameMode` 0 or 5, on a pass no loop of its own pumps.
pub fn audio_pump_follows_main_tick(
    mode: SessionMode,
    match_admitted: bool,
    own_loop: bool,
) -> bool {
    mode.is_single_player() && match_admitted && !own_loop
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallClockServiceAdmission {
    pub simulation: bool,
    pub tactical_mutation: bool,
}

/// Map the app's two pause sources onto their distinct production effects.
/// A real in-scenario modal follows the native service pump for both simulation
/// and tactical-view mutation. VERA's developer pause has no native modal, so
/// it stops simulation only and leaves ordinary per-render camera/placement
/// updates admitted.
///
/// `ProcessModalServicePump @ 0x00623120` runs Main_Tick behind a modal only
/// outside `g_GameMode` 0 and 5; offline, it services messages and repaints
/// with the world frozen. Its other blockers, the lobby byte `0x00A8D60E`,
/// the counter `0x00A8DAB4` and Main_Tick's reentrancy byte `0x00ABCD58`
/// (read by `0x0055CBF0`), stay clear here: VERA's in-game modal pass never
/// runs inside Main_Tick, event execution or the lobby.
pub fn wall_clock_service_admission(
    paused: bool,
    modal_open: bool,
    mode: SessionMode,
) -> WallClockServiceAdmission {
    let tactical_mutation = !modal_open || mode.is_network();
    WallClockServiceAdmission {
        simulation: if modal_open {
            tactical_mutation
        } else {
            !paused
        },
        tactical_mutation,
    }
}

/// Raw per-pass predicates for one in-game runtime advance. The wall-clock and
/// exact-step entries fill every field from live state, so the freeze matrix
/// can be exercised from the same predicates production consults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimePassInputs {
    pub exact_step: bool,
    /// The window owns the foreground; gates input polling.
    pub window_active: bool,
    /// The deactivated window freezes the world
    /// (`app::state::focus_freeze_active`).
    pub focus_frozen: bool,
    pub startup_admitted: bool,
    pub frame_stepping: bool,
    pub paused: bool,
    pub scenario_paused: bool,
    pub menu_open: bool,
    pub session_mode: SessionMode,
    /// The frame pacer's pure timing answer (`should_admit` with no pause
    /// block). Pause/menu service blocking is applied by the decision, not by
    /// the pacer consult.
    pub pacer_timing_admits: bool,
    /// `Wait_For_Players` is waiting for a peer's frames: no frame commits.
    pub network_wait: bool,
    /// Its dialog 0xEA is open: the wait loop stops servicing tactical input
    /// and drawing (`0x006497EC` needs `!bVar2`).
    pub network_dialog_open: bool,
}

/// The admission outcome of one runtime pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimePassDecision {
    pub run_sim: bool,
    pub tick_lane: TickLane,
    pub admitted_by_pacer: bool,
    pub tactical_mutation: bool,
    /// Main_Tick's input poll, which writes the right-drag latch.
    pub scroll_input: bool,
    /// The camera may take the scroll steps its own clock owes this pass
    /// (`input::camera`): `scroll_input`'s lifecycle without the pacer's timing.
    pub camera_scroll: bool,
    /// Game frames are running, whatever this pass's timing. Only then do
    /// Follow and a cinematic pan rewrite the view.
    pub frames_running: bool,
    /// Sidebar Action 6A7780 visits this pass, driving the credits counter,
    /// strip scroll, tab flash and power-bar animation. VERA runs these UI
    /// clocks with the world: a deactivated window keeps them going unless the
    /// configured focus freeze holds, so they follow production progress
    /// instead of gamemd's unconditional `A8ED80` input poll (55D8AB). The
    /// menu (A8EDA0), scenario pause (55D82E..55D877) and Wait_For_Players
    /// dialog (6497EC) still stop them.
    pub sidebar_action: bool,
}

/// Decide one in-game runtime pass from raw predicates. This is the single
/// freeze contract for simulation admission and Sidebar Action's visits:
/// paused/menu redraws, focus-frozen windows, missing startup receipts, and
/// closed pacer windows all resolve to `run_sim: false`, and a committed
/// network-modal frame keeps its non-`Ordinary` lane. `sidebar_action_gate_matrix`
/// pins the matrix through this function.
pub fn decide_runtime_pass(inputs: RuntimePassInputs) -> RuntimePassDecision {
    if inputs.exact_step && !inputs.network_wait {
        // Exact diagnostic stepping is an explicit request, not a wall-clock
        // modal pump: it advances exactly one Ordinary frame even while the
        // app is paused, and never records pacer admission.
        return RuntimePassDecision {
            run_sim: true,
            tick_lane: TickLane::Ordinary,
            admitted_by_pacer: false,
            tactical_mutation: true,
            scroll_input: true,
            camera_scroll: true,
            frames_running: true,
            sidebar_action: true,
        };
    }
    let service =
        wall_clock_service_admission(inputs.paused, inputs.menu_open, inputs.session_mode);
    let pacer_admitted = service.simulation && inputs.pacer_timing_admits;
    let scenario_blocks =
        super::scenario_pause::blocks_main_tick(inputs.session_mode, inputs.scenario_paused);
    let frame_gate =
        !inputs.focus_frozen && !scenario_blocks && inputs.startup_admitted && !inputs.network_wait;
    let run_sim = frame_gate && (inputs.frame_stepping || pacer_admitted);
    let tick_lane = if inputs.paused && inputs.session_mode.is_network() {
        TickLane::NetworkModal
    } else {
        TickLane::Ordinary
    };
    let input_gate = inputs.window_active
        && inputs.startup_admitted
        && service.tactical_mutation
        && !inputs.network_dialog_open;
    // VERA's developer-pause camera and the existing network policy.
    let input_between_frames =
        (inputs.paused && !inputs.menu_open) || inputs.session_mode.is_network();
    let scroll_input = input_gate && (run_sim || input_between_frames);
    RuntimePassDecision {
        run_sim,
        tick_lane,
        admitted_by_pacer: run_sim && !inputs.frame_stepping && pacer_admitted,
        tactical_mutation: service.tactical_mutation && !inputs.network_dialog_open,
        // Main_Tick polls GScreen input at 0x55D8AB. ThrottleFrame's offline
        // modes 0/5 skip its extra poll at 0x55E253, so a redraw during that
        // wait must not latch a right drag. Native executions:
        // tools/input_oracle/fast_scroll.json (throttle_cases).
        scroll_input,
        // Scroll steps run between game frames too. A scenario pause is the
        // stop that remains: Main_Tick returns before input (0x55D830..0x55D859).
        camera_scroll: input_gate && (!scenario_blocks || input_between_frames),
        frames_running: frame_gate && !inputs.paused,
        // The Sidebar Action UI clocks run with the world, not with input
        // focus: only a configured focus freeze stops them on deactivation
        // (the same gate as `frame_gate`). Production progress keeps counting
        // in a visible background window, so credits must not stand still.
        sidebar_action: !inputs.focus_frozen
            && inputs.startup_admitted
            && !inputs.menu_open
            && !inputs.network_dialog_open
            && !scenario_blocks,
    }
}

/// `main_tick_pumps_audio` ([`main_tick_owns_audio_pump`]) runs the audio
/// service at Main_Tick's own points instead of once per pass.
pub(crate) fn advance_in_game_runtime(
    state: &mut AppState,
    now_ms: u64,
    main_tick_pumps_audio: bool,
) -> bool {
    let startup_admitted = state.match_state.startup.admits_ordinary_tick();
    if !startup_admitted {
        log::error!("Accepted match tick blocked: matching Rust L0 receipt is absent");
        // The whole pass is skipped: nothing below may run un-receipted. The
        // runtime decision re-checks the same predicate so the freeze contract
        // stays complete even without this call-site return.
        return false;
    }

    advance_in_game_runtime_mode(
        state,
        RuntimeAdvanceMode::WallClock { now_ms },
        startup_admitted,
        main_tick_pumps_audio,
    )
}

/// Advance exactly one production simulation step for the hidden tactical
/// checkpoint.
///
/// This is stricter than the ordinary app pump: sandbox admission is not
/// sufficient, the screen must be `InGame`, and the live simulation clock must
/// move by exactly one gameplay frame. The local pacer is re-anchored after
/// the step so a prior wall-clock interval cannot leak into normal admission.
pub(crate) fn advance_in_game_runtime_exact_step(
    state: &mut AppState,
) -> Result<ExactStepReceipt, ExactStepError> {
    let admitted = state.match_state.startup.admits_exact_step();
    if !admitted {
        return Err(ExactStepError::MissingAdmittedWorld);
    }
    if state.frontend.screen != GameScreen::InGame {
        return Err(ExactStepError::ScreenNotInGame);
    }
    // A tick an earlier pass sent to the simulation thread finishes first,
    // so the step is counted on the live world, not the published frame.
    finish_threaded_frame(state);
    let (tick_before, binary_frame_before) = state
        .match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .map(|sim| (sim.session().tick(), sim.session().binary_frame()))
        .ok_or(ExactStepError::SimulationMissing)?;

    advance_in_game_runtime_mode(state, RuntimeAdvanceMode::ExactOneStep, admitted, false);
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    state.platform.frame_pacer.reanchor(now_ms);

    let (tick_after, binary_frame_after) = state
        .match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .map(|sim| (sim.session().tick(), sim.session().binary_frame()))
        .ok_or(ExactStepError::SimulationMissing)?;
    let receipt = ExactStepReceipt {
        tick_before,
        tick_after,
        binary_frame_before,
        binary_frame_after,
    };
    validate_exact_step_receipt(receipt)?;
    Ok(receipt)
}

fn validate_exact_step_receipt(receipt: ExactStepReceipt) -> Result<(), ExactStepError> {
    let tick_delta = receipt.tick_after.saturating_sub(receipt.tick_before);
    if tick_delta != 1 {
        return Err(ExactStepError::TickDelta { actual: tick_delta });
    }
    let frame_delta = receipt
        .binary_frame_after
        .wrapping_sub(receipt.binary_frame_before);
    if frame_delta != 1 {
        return Err(ExactStepError::FrameDelta {
            actual: frame_delta,
        });
    }
    Ok(())
}

fn advance_in_game_runtime_mode(
    state: &mut AppState,
    mode: RuntimeAdvanceMode,
    startup_admitted: bool,
    main_tick_pumps_audio: bool,
) -> bool {
    let replaying = state.match_state.match_diagnostics.is_replay_playback();
    state
        .match_state
        .sync_multiplayer_pause_clock(crate::app::match_runtime::frame_pacer::wall_clock_ms());
    // ExecuteDoList64CD0C is a blocking message box inside this frame. Even
    // exact-step diagnostics must not admit another Logic pass while it waits.
    if super::network_failure::pending(&state.frontend.screen, &state.match_state) {
        super::network_failure::show(&state.platform, &mut state.dialogs, &mut state.match_state);
        return false;
    }
    if crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime) {
        // House4F8649/4F8772 services48D080 inside this Main_Tick;
        // it never re-enters55D7C2's timed-pause/Chrono/input prelude.
        let completed = advance_one_simulation_frame(
            state,
            TickLane::Ordinary,
            None,
            FrameResume::OutcomeWait,
            false,
        );
        state
            .match_state
            .sync_multiplayer_pause_clock(crate::app::match_runtime::frame_pacer::wall_clock_ms());
        return completed;
    }
    if let Some(committed) = resume_interrupted_frame(state, InterruptedFrame::TriggerMovie) {
        return committed;
    }
    crate::app::input::commands::reconcile_paid_super_weapon_cursor(&mut state.match_state);
    // VERA's canonical pause barrier is authoritative even for diagnostic
    // exact stepping. The derived predicate becomes true only after the
    // entire barrier frame, including a retained network transaction, finishes.
    // Transport and UI continue in the outer service loop.
    if state.match_state.multiplayer_paused()
        || state
            .match_state
            .match_presentation
            .narrative_sync
            .pending()
    {
        return false;
    }
    if !replaying {
        let mut sounds = UiSounds::default();
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        );
        crate::app::input::build_repeat::top_up(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.strings,
            &mut sounds,
            &state.settings,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                ),
                &state.shell_rules,
                &state.match_state.sim_runtime,
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
    }
    let frame_stepping =
        matches!(mode, RuntimeAdvanceMode::WallClock { .. }) && state.diag.frame_step.requested();
    let resume_wait = state
        .match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.pending_network_wait());
    // Locally paced frames keep their due time; see `admitted_frame_start_ms`.
    let mut paced_frame_start_ms = None;
    let pacer_timing_admits = match mode {
        RuntimeAdvanceMode::WallClock { now_ms } => {
            // Pure timing consult; pause/menu blocking belongs to the decision.
            let (game_speed, network_fps) = local_pacing_inputs(&state.match_state);
            if let Some(live) = state
                .match_state
                .live_network
                .as_ref()
                .filter(|live| live.uses_sequenced_lockstep())
            {
                if live.has_terminal_network_error() {
                    true
                } else if let Some(runtime) = state.match_state.sim_runtime.runtime() {
                    let frame = runtime.simulation.session().binary_frame();
                    let inputs = online_pacing_inputs(
                        &state.platform,
                        &state.diag.frame_step,
                        &state.match_state,
                        frame,
                        now_ms,
                    );
                    state.platform.frame_pacer.admits_online_frame(
                        crate::util::time::Instant::now(),
                        frame,
                        live.committed_frontier(),
                        inputs,
                        resume_wait,
                    )
                } else {
                    false
                }
            } else {
                let pacer = &state.platform.frame_pacer;
                paced_frame_start_ms =
                    Some(pacer.admitted_frame_start_ms(now_ms, game_speed, network_fps));
                pacer.should_admit(now_ms, game_speed, network_fps, false)
            }
        }
        RuntimeAdvanceMode::ExactOneStep => false,
    };
    let wall_ms = match mode {
        RuntimeAdvanceMode::WallClock { now_ms } => now_ms,
        RuntimeAdvanceMode::ExactOneStep => crate::app::match_runtime::frame_pacer::wall_clock_ms(),
    };
    let frame_start_ms = paced_frame_start_ms.unwrap_or(wall_ms);
    let service_live = matches!(mode, RuntimeAdvanceMode::WallClock { .. })
        && !replaying
        && !state.match_state.match_presentation.in_game_menu.is_open()
        && !state.match_state.debug_pause
        && !crate::app::state::focus_freeze_active(&state.platform, &state.match_state);
    if service_live {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        );
        super::scenario_pause::poll(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio,
            &state.settings,
            wall_ms,
        );
    }
    let scenario_paused = state
        .match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.session().scenario_paused());
    if service_live
        && super::scenario_pause::blocks_main_tick(
            state.match_state.session_mode(),
            scenario_paused,
        )
        && pacer_timing_admits
    {
        // Main_Tick55D830..55D859 services53B560 and returns without Logic.
        // A Finish here admits the world only on the following pass. Its
        // Network_ServiceLoop (`0x0055D835`) comes first.
        if main_tick_pumps_audio {
            pump_audio_service(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.movie_player,
                &state.match_state,
                &state.process_assets,
                state.loading.leased_assets(),
                &mut state.audio,
                &state.settings,
                &state.random,
                wall_ms,
                Some(frame_start_ms),
            );
        }
        super::scenario_pause::apply_chrono_screen_step(state);
        state
            .platform
            .frame_pacer
            .record_admitted_frame(frame_start_ms);
        // The early return still draws the tactical view (0x0055D84F).
        state
            .match_state
            .match_presentation
            .tactical_composite
            .note_main_tick();
    }
    let mut decision = decide_runtime_pass(RuntimePassInputs {
        exact_step: matches!(mode, RuntimeAdvanceMode::ExactOneStep),
        window_active: state.platform.focus.window_active(),
        focus_frozen: crate::app::state::focus_freeze_active(&state.platform, &state.match_state),
        startup_admitted,
        frame_stepping,
        paused: state.match_state.paused(),
        scenario_paused: scenario_paused && !replaying,
        menu_open: state.match_state.match_presentation.in_game_menu.is_open(),
        session_mode: state.match_state.session_mode(),
        pacer_timing_admits,
        network_wait: state.match_state.network_wait.waiting(),
        network_dialog_open: state.match_state.network_wait.dialog_open(),
    });
    if resume_wait {
        // Native Wait_For_Players is inside the already admitted MainTick.
        // Pacing and pause cannot re-admit that frame. Before0xEA opens,
        // Wait_For_Players6497F1..64984D still services tactical input; the
        // existing dialog gate alone suppresses that presentation work.
        decision.run_sim = !state
            .match_state
            .live_network
            .as_ref()
            .is_some_and(|live| live.uses_sequenced_lockstep())
            || pacer_timing_admits;
        decision.tick_lane = TickLane::Ordinary;
        decision.admitted_by_pacer = matches!(mode, RuntimeAdvanceMode::WallClock { .. });
    }
    if replaying {
        let can_advance = state.match_state.match_diagnostics.playback_can_advance();
        decision.run_sim &= can_advance;
        decision.frames_running &= can_advance;
        decision.tactical_mutation = false;
        // Camera remains available when the last recorded frame is frozen.
        decision.scroll_input = state.platform.focus.window_active()
            && !crate::app::state::focus_freeze_active(&state.platform, &state.match_state);
        decision.camera_scroll = decision.scroll_input;
    }
    if frame_stepping {
        state.diag.frame_step.consume();
        if let RuntimeAdvanceMode::WallClock { now_ms } = mode {
            state.platform.frame_pacer.reanchor(now_ms);
        }
    }

    // Scrolling runs on the camera's own clock so its speed never follows the
    // game speed. A diagnostic step is one exact poll and reads no wall clock.
    let scroll_steps = match mode {
        RuntimeAdvanceMode::WallClock { .. } => crate::app::input::camera::take_scroll_steps(
            &mut state.match_state.input,
            decision.camera_scroll,
            decision.frames_running,
            decision.run_sim,
        ),
        RuntimeAdvanceMode::ExactOneStep if decision.scroll_input => {
            crate::app::input::camera::ScrollSteps::Whole
        }
        RuntimeAdvanceMode::ExactOneStep => crate::app::input::camera::ScrollSteps::None,
    };
    // Sample the gesture once, before simulation. Apply its request at the
    // native Tactical__AI/pre-follow seam, after this frame's bounds writers.
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    let mouse_scroll = crate::app::input::camera::sample_mouse_scroll(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.settings,
        decision.scroll_input,
        scroll_steps,
    );
    if decision.run_sim {
        let tick_lane = decision.tick_lane;
        let resume = if resume_wait {
            FrameResume::NetworkWait
        } else {
            FrameResume::None
        };
        if decision.admitted_by_pacer && !resume_wait {
            // MainTick arms its timer before Logic; time already spent in
            // Wait_For_Players must not restart that interval on completion.
            state
                .platform
                .frame_pacer
                .record_admitted_frame(frame_start_ms);
        }
        // Which frames go to the simulation thread: [`frame_ticks_inline`]
        // (docs/en/sim-thread.md).
        let (game_speed, network_fps) = local_pacing_inputs(&state.match_state);
        let pacer = &state.platform.frame_pacer;
        let hashes_state = !replaying
            && state
                .match_state
                .sim_runtime
                .runtime()
                .is_some_and(|rt| rt.simulation.next_frame_hashes_state());
        let now = crate::util::time::Instant::now();
        // Online, the relay's frontier and the online pacer admit the next
        // frame (the catch-up loop in `App::service_match_runtime`).
        let another_pass_follows = match state
            .match_state
            .live_network
            .as_ref()
            .filter(|live| live.uses_sequenced_lockstep() && !live.has_terminal_network_error())
        {
            // A frame step has cleared its request above; it ticks inline
            // whatever this answers.
            Some(live) => state.match_state.sim_runtime.runtime().is_some_and(|rt| {
                let next_frame = rt.simulation.session().binary_frame().wrapping_add(1);
                pacer.another_online_pass_follows(
                    now,
                    next_frame,
                    live.committed_frontier(),
                    online_pacing_inputs(
                        &state.platform,
                        &state.diag.frame_step,
                        &state.match_state,
                        next_frame,
                        wall_ms,
                    ),
                )
            }),
            None => pacer.another_pass_follows(
                now,
                crate::app::match_runtime::frame_pacer::wall_clock_ms(),
                game_speed,
                network_fps,
            ),
        };
        let inline = frame_ticks_inline(
            frame_stepping || matches!(mode, RuntimeAdvanceMode::ExactOneStep),
            super::sim_host::sim_thread_always(),
            hashes_state,
            another_pass_follows,
            state.match_state.sim_runtime.lend_cost(),
            pacer.expected_frame_cost(),
        );
        let debug_frames =
            if !frame_stepping && !replaying && debug_speed_allowed(&state.match_state) {
                state.platform.frame_pacer.debug_speed().saturating_sub(1)
            } else {
                0
            };
        let mut frame_committed = advance_one_simulation_frame(
            state,
            tick_lane,
            mouse_scroll,
            resume,
            inline || debug_frames > 0,
        );
        // Debug speed runs further frames in this paced pass, each through
        // the same frame transaction; the pacer interval is unchanged.
        for frame in 1..=debug_frames {
            // A stopped frame's world must not run again.
            if state.match_state.frame_stopped
                || state.match_state.scenario_outcome.is_some()
                || state.match_state.scenario_exit.is_some()
                || crate::app::App::local_outcome_exit_ready(&state.match_state)
                || crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime)
                || pending_trigger_movie(&state.match_state.sim_runtime)
            {
                break;
            }
            frame_committed |= advance_one_simulation_frame(
                state,
                tick_lane,
                None,
                FrameResume::None,
                inline || frame < debug_frames,
            );
        }
        if pending_trigger_movie(&state.match_state.sim_runtime) {
            return false;
        }
        // One Main_Tick, one tactical composite (RenderFrame 0x0055D8F2),
        // however many frames debug speed runs in this pass. A frame on the
        // simulation thread has nothing to show yet: its composite is noted
        // when it finishes ([`finish_threaded_frame`]), so its picture is
        // drawn once, not once now and again then.
        if !state.match_state.sim_runtime.is_lent() {
            state
                .match_state
                .match_presentation
                .tactical_composite
                .note_main_tick();
        }
        state
            .match_state
            .sync_multiplayer_pause_clock(crate::app::match_runtime::frame_pacer::wall_clock_ms());
        if crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime) {
            return false;
        }
        if super::network_failure::pending(&state.frontend.screen, &state.match_state) {
            super::network_failure::show(
                &state.platform,
                &mut state.dialogs,
                &mut state.match_state,
            );
            return false;
        }
        // A frame sent to the simulation thread has no result yet: the pass
        // that finishes it does this ([`finish_threaded_frame`]).
        if frame_committed || !state.match_state.sim_runtime.is_lent() {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            after_frame(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.settings,
                frame_committed,
            );
        }
    } else if let Some(request) = mouse_scroll {
        crate::app::input::camera::commit_camera_scroll(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &mut state.match_state,
            &state.settings,
            request,
        );
    }
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    // The start recorded above for a frame the pacer admitted.
    let tick_start_ms =
        (decision.run_sim && decision.admitted_by_pacer && !resume_wait).then_some(frame_start_ms);
    after_simulation_pass(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &state.movie_player,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.process_assets,
        state.loading.leased_assets(),
        &state.strings,
        &mut state.audio,
        &state.settings,
        &state.random,
        decision,
        main_tick_pumps_audio,
        tick_start_ms,
        scroll_steps,
        replaying,
    )
}

/// The client work that follows one frame's result, committed or not.
fn after_frame(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    frame_committed: bool,
) {
    // What the frame sent client modules waits for the next render frame
    // (`ui_modules`); taken first, before a draw captures the frame again.
    if frame_committed {
        crate::app::ui_modules::collect_sim_outbox(match_state);
    }
    #[cfg(feature = "telemetry-dashboard")]
    if frame_committed && diag.telemetry_active() {
        match_state.telemetry_tick_rate.record(Instant::now());
    }
    if frame_committed {
        // House4F92E2's strip pass reaches this frame as a pending
        // recheck; membership must not wait for the next player input.
        let recheck = match_state
            .match_presentation
            .sidebar_projection
            .model
            .cameo_recheck_pending();
        // Native Strip AI6A8CF3 requests redraw throughout the authored
        // flash window, even with no input. Reuse the one projection owner
        // only in these windows; ordinary idle ticks do not enumerate cameos.
        let flashing = match_state.sim_runtime.runtime().is_some_and(|runtime| {
            match_state
                .match_presentation
                .sidebar_projection
                .model
                .cameo_redraw_requested(runtime.simulation.session().binary_frame() as i32)
        });
        // StripDraw6A9540 asks each entry's availability and reads its
        // Factory while drawing, so the drawn state follows the simulation
        // even when no pass, input or flash window rebuilt the projection
        // this frame.
        // Auto play issues the same commands a player's clicks issue and
        // writes the same cameo request that a press writes, but a cameo's
        // membership, queue and readiness are only rebuilt by a full
        // projection pass (its request is admitted before the House pass
        // inserts the button). Without this the sidebar shows nothing
        // while the house builds, which reads as the house doing
        // something it may not.
        let auto_playing = match_state.auto_play.is_some();
        if recheck || flashing || auto_playing {
            // The rebuilt view takes the same drawn state.
            crate::app::presentation::sidebar_render::refresh_sidebar_projection(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                settings,
            );
        } else {
            crate::app::presentation::sidebar_render::refresh_sidebar_cameo_draw_state(match_state);
        }
        crate::app::presentation::sw_sidebar::refresh_draw_state(match_state);
    }
}

/// Finish the frame the simulation thread ran since the last pass: its tail,
/// then the client work that follows a frame. Every pass starts with it, so
/// pause service, exit routing, menus and saves read a world whose last tick
/// the client has fully taken. Nothing happens when no tick is out.
pub(crate) fn finish_threaded_frame(state: &mut AppState) {
    let Some(frame_committed) = finish_threaded_tick(state, None) else {
        return;
    };
    finish_frame_pass(state, frame_committed);
}

fn finish_frame_pass(state: &mut AppState, frame_committed: bool) {
    if crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime)
        || super::network_failure::pending(&state.frontend.screen, &state.match_state)
        || pending_trigger_movie(&state.match_state.sim_runtime)
    {
        return;
    }
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    after_frame(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.process_assets,
        &state.strings,
        &mut state.audio,
        &state.settings,
        frame_committed,
    );
    // What the pass that admitted the frame left to its result: the
    // Main_Tick's tactical composite, and its audio pump after Logic
    // (`0x0055DE4A`), so the tick's sounds start now and not when the next
    // frame is admitted.
    state
        .match_state
        .match_presentation
        .tactical_composite
        .note_main_tick();
    crate::app::presentation::building_anim::drain_sound_events(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &mut state.match_state,
        &state.process_assets,
        &mut state.audio.sfx_player,
        &state.settings,
    );
    if main_tick_owns_audio_pump(&state.frontend.screen, &state.match_state, true) {
        // No frame is admitted while a tick is out, so the pacer's last start
        // is this tick's: the frame the pacer admitted, or the movie resume's
        // reanchor.
        let now_ms = super::frame_pacer::wall_clock_ms();
        pump_audio_service(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.movie_player,
            &state.match_state,
            &state.process_assets,
            state.loading.leased_assets(),
            &mut state.audio,
            &state.settings,
            &state.random,
            now_ms,
            state.platform.frame_pacer.last_frame_start(now_ms),
        );
    }
}

/// A pass that finds a tick still on the simulation thread
/// (docs/en/sim-thread.md): it admits no frame, as a pass the pacer does not
/// admit, and takes nothing from the world, reading the frame published for
/// the tick. The camera takes the steps its own clock owes, so scrolling
/// keeps the picture rate however long the tick takes, and the per-pass
/// presentation services run.
pub(crate) fn service_beside_tick<R>(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    loading_assets: Option<&AssetManager>,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    random: &crate::app::process_random::ProcessRandom,
) {
    if frontend.screen != GameScreen::InGame {
        return;
    }
    let replaying = match_state.match_diagnostics.is_replay_playback();
    let scenario_paused = match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.session().scenario_paused());
    let decision = decide_runtime_pass(RuntimePassInputs {
        exact_step: false,
        window_active: platform.focus.window_active(),
        focus_frozen: crate::app::state::focus_freeze_active(platform, match_state),
        startup_admitted: match_state.startup.admits_ordinary_tick(),
        frame_stepping: false,
        paused: match_state.paused(),
        scenario_paused: scenario_paused && !replaying,
        menu_open: match_state.match_presentation.in_game_menu.is_open(),
        session_mode: match_state.session_mode(),
        pacer_timing_admits: false,
        network_wait: match_state.network_wait.waiting(),
        network_dialog_open: match_state.network_wait.dialog_open(),
    });
    let scroll_steps = crate::app::input::camera::take_scroll_steps(
        &mut match_state.input,
        decision.camera_scroll,
        decision.frames_running,
        false,
    );
    if let Some(request) = crate::app::input::camera::sample_mouse_scroll(
        platform,
        renderer,
        frontend,
        match_state,
        rules_source,
        shell_rules,
        settings,
        decision.scroll_input,
        scroll_steps,
    ) {
        crate::app::input::camera::commit_camera_scroll(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            settings,
            request,
        );
    }
    // A held key release has not reached the keys yet: an arrow it lets go
    // must not keep scrolling until the tick is back.
    let keyboard_steps = if platform.window_events_held() {
        crate::app::input::camera::ScrollSteps::None
    } else {
        scroll_steps
    };
    after_simulation_pass(
        platform,
        renderer,
        diag,
        frontend,
        movie_player,
        match_state,
        rules_source,
        shell_rules,
        process_assets,
        loading_assets,
        strings,
        audio,
        settings,
        random,
        decision,
        false,
        None,
        keyboard_steps,
        replaying,
    );
}

/// Move the simulation's pending radar marks into the minimap's
/// backlog. Without a minimap they stay with the simulation.
pub(crate) fn drain_radar_marks(match_state: &mut super::state::MatchState) {
    let Some(minimap) = match_state.match_presentation.minimap.as_mut() else {
        return;
    };
    if let Some((terrain, visibility)) = match_state.sim_runtime.take_radar_marks() {
        minimap.queue_radar_terrain_cells(terrain);
        minimap.queue_radar_visibility_marks(visibility);
    }
}

/// What every pass does after its simulation step, whether or not a frame
/// ran. `tick_start_ms` is the start the pass recorded for a frame the pacer
/// admitted, from which that Main_Tick's audio pump measures its gate
/// ([`pump_audio_service`]).
fn after_simulation_pass<R>(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    loading_assets: Option<&AssetManager>,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    random: &crate::app::process_random::ProcessRandom,
    decision: RuntimePassDecision,
    main_tick_pumps_audio: bool,
    tick_start_ms: Option<u64>,
    scroll_steps: crate::app::input::camera::ScrollSteps,
    replaying: bool,
) -> bool {
    // MainThrottle55E33B publishes Logic visits per60 wall-clock buckets,
    // including the path where the pacer admitted no simulation frame.
    let wall_ms = crate::app::diagnostics::state::radar_presentation_ms(diag, match_state);
    match_state
        .match_presentation
        .detail
        .borrow_mut()
        .throttle_tail(wall_ms);

    // Ordered native source/global operations were applied with the frame
    // output; they alone relight cells. Follow the detail option.
    refresh_cell_lighting(match_state);

    let sidebar_visits = crate::app::presentation::sidebar_gadgets::current_sidebar_action_visits(
        match_state,
        decision.sidebar_action,
    );
    crate::app::presentation::building_anim::update_power_bar_anim(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        settings,
        wall_ms,
        sidebar_visits,
    );
    crate::app::presentation::sidebar_render::advance_sidebar_credits(
        match_state,
        rules_source,
        shell_rules,
        sidebar_visits,
    );
    crate::app::presentation::sidebar_gadgets::update_sidebar_gadget_state(
        match_state,
        rules_source,
        shell_rules,
        sidebar_visits,
    );
    // Every unlocked pass republishes the complete sidebar projection,
    // including the retained House power pair the tooltip driver reads.
    if match_state
        .match_presentation
        .sidebar_projection
        .view()
        .is_some()
        && !crate::app::input::campaign_input::is_locked(match_state)
    {
        crate::app::presentation::sidebar_render::republish_sidebar_projection(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
        );
        crate::app::input::chrome_input::refresh_pointer(
            platform,
            renderer,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            settings,
        );
    }
    // The audio service is NOT gated on the simulation. gamemd's
    // `AudioSystem::Pump @ 0x00406F70` hangs off `Network_ServiceLoop @
    // 0x0048D080`, whose callers include `Main_Tick` itself (offline, the
    // running match's: `main_tick_owns_audio_pump`), the network modes'
    // `Main::ThrottleFrame @ 0x0055E160`, `ProcessModalServicePump @
    // 0x00623120`, the House and GameExit waits and `ShellDialog::RunUntilResult
    // @ 0x0060D380`, so the sound arbiter, the EVA queue and `ThemeClass::AI`
    // keep running behind a pause, an open menu and a loading screen alike.
    // Pause is expressed separately, by suspending the events and stopping the
    // playing channels (`GamePause::Enter @ 0x00406F00`).
    // `ThemeClass::AI` itself runs from `pump_audio_service` on every screen;
    // only `Main_Tick @ 0x0055D360`'s scenario-running head rule (retained ==
    // -1 -> `Queue_Song(-2)`; `InGameMusic == 0` -> `Stop(1)` + `Queue(-3)`)
    // belongs to the in-game frame.
    #[cfg(feature = "video")]
    let music_now_ms = renderer
        .video
        .audio_clock_ms()
        .unwrap_or_else(crate::app::match_runtime::frame_pacer::wall_clock_ms);
    #[cfg(not(feature = "video"))]
    let music_now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    crate::app::presentation::building_anim::drain_sound_events(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        process_assets,
        &mut audio.sfx_player,
        settings,
    );
    let in_game_music = settings.in_game_music();
    audio.main_tick_theme(in_game_music, music_now_ms);
    // Main_Tick's Network_ServiceLoop after Logic (`0x0055DE4A`). Logic's
    // sounds reach the arbiter in the drain above, so they start in this
    // same Main_Tick, as native's direct submissions do. A frame on the
    // simulation thread has delivered none yet: its pump runs when it
    // finishes ([`finish_threaded_frame`]).
    if decision.run_sim && main_tick_pumps_audio && !match_state.sim_runtime.is_lent() {
        pump_audio_service(
            platform,
            renderer,
            frontend,
            movie_player,
            match_state,
            process_assets,
            loading_assets,
            audio,
            settings,
            random,
            music_now_ms,
            tick_start_ms,
        );
    }
    crate::app::input::camera::queue_keyboard_scroll(match_state, scroll_steps);
    if decision.tactical_mutation || replaying {
        crate::app::input::camera::animate_zoom(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            settings,
        );
    }
    if decision.tactical_mutation {
        update_building_placement_preview(
            platform,
            renderer,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            settings,
            FoundationCentre::Tactical,
        );
    }
    decision.run_sim
}

/// Whether an admitted frame ticks on this thread instead of going to the
/// simulation thread (docs/en/sim-thread.md). A frame goes only when that saves
/// this thread time: one expected to cost less here than the last lent one
/// did (`lend_cost`: its copy, drop and any wait) ticks inline. A frame that
/// another pass of the service follows (`another_pass_follows`) ticks inline
/// too unless lending it is measured cheaper. A frame that hashes its state
/// for the replay log always goes: it costs far more than the frames around
/// it, whose cost the estimate follows, and its tick is known before it runs.
pub fn frame_ticks_inline(
    must_tick_inline: bool,
    always_lend: bool,
    hashes_state: bool,
    another_pass_follows: bool,
    lend_cost: Option<std::time::Duration>,
    expected_cost: std::time::Duration,
) -> bool {
    let lending_is_cheaper = lend_cost.is_some_and(|lent| expected_cost > lent);
    let worth_lending = always_lend || hashes_state || lend_cost.is_none() || lending_is_cheaper;
    must_tick_inline
        || !worth_lending
        || (another_pass_follows && !(lending_is_cheaper || hashes_state))
}

/// How often an offline match hashes its state for the replay log: every
/// 300th tick, about five seconds at GameSpeed 1, and after the frame that
/// ends the match. Only the replay log's diagnostic checks read it, and
/// replay verification compares only the ticks the log recorded; on a large
/// map with many houses one hash costs more than a frame's budget. Network
/// matches keep [`crate::sim::replay::PLAY_HASH_INTERVAL`].
pub const OFFLINE_REPLAY_HASH_INTERVAL: std::num::NonZeroU64 =
    std::num::NonZeroU64::new(300).unwrap();

/// The replay-log hash interval of normal play: offline or `network`.
pub fn play_hash_interval(network: bool) -> std::num::NonZeroU64 {
    if network {
        crate::sim::replay::PLAY_HASH_INTERVAL
    } else {
        OFFLINE_REPLAY_HASH_INTERVAL
    }
}

/// Game speed and network FPS for the local frame timer.
/// Relay-sequenced play uses the online pacer.
pub fn local_pacing_inputs(
    sim_runtime: &SimHost,
    live_network: Option<&LiveCommandSession>,
    fallback_game_speed: i32,
) -> (u8, Option<u16>) {
    let game_speed = sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .map_or_else(
            || crate::sim::game_options::clamp_game_speed(fallback_game_speed),
            |sim| {
                crate::sim::game_options::clamp_game_speed(sim.session().game_options().game_speed)
            },
        );
    (
        game_speed,
        super::network_match::frame_budget(live_network, sim_runtime),
    )
}

/// Debug speed is limited to an offline Skirmish; online, LAN and campaign
/// play keep one frame per paced interval.
pub fn debug_speed_allowed(mode: SessionMode, has_live_network: bool) -> bool {
    mode == SessionMode::Skirmish && !has_live_network
}

pub fn should_record_replay_tick(tick_result: &crate::sim::world::TickResult) -> bool {
    // The frame tail always emits a hash on a completed terminal frame,
    // including Cooperative's result without a score snapshot. Suspended
    // prefixes leave both the frame commit and hash for the resumed tail.
    tick_result.frame_committed || tick_result.state_hash.is_some()
}

pub fn record_replay_frame(log: Option<&mut ReplayLog>, output: &mut SimFrameOutput) {
    if let Some(log) = log
        && should_record_replay_tick(&output.tick)
    {
        log.record_tick(
            output.tick.tick,
            output.take_admitted_commands(),
            output.tick.state_hash,
        );
    }
}

/// Client boundaries that return to an interrupted simulation frame.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InterruptedFrame {
    ChecksumModal,
    NetworkLeave,
    TriggerMovie,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FrameResume {
    None,
    Client(InterruptedFrame),
    NetworkWait,
    OutcomeWait,
    /// Queue_AI of a network frame whose Logic ran on the simulation thread
    /// (`DeferredClientEffects::hands_off_queue`). It resumes as a network
    /// wait does; the thread's part already counted the frame's cost.
    QueueHandoff,
}

impl FrameResume {
    /// Run the frame this resume names with the caller's effects.
    pub fn run(
        self,
        rt: &mut crate::sim::runtime::SimRuntime,
        due_commands: &[crate::sim::command::CommandEnvelope],
        tick_lane: TickLane,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, crate::sim::world::FrameAdvanceError> {
        match self {
            Self::Client(InterruptedFrame::ChecksumModal) => {
                rt.resume_after_network_failure(effects)
            }
            Self::NetworkWait | Self::QueueHandoff => rt.resume_network_wait(effects),
            Self::Client(InterruptedFrame::NetworkLeave) => rt.leave_network_wait(effects),
            Self::OutcomeWait => rt.resume_outcome_wait(effects),
            Self::Client(InterruptedFrame::TriggerMovie) => rt.resume_after_trigger_movie(effects),
            Self::None => rt.advance_frame(due_commands, SIM_TICK_MS, tick_lane, effects),
        }
    }
}

/// House+56F9, the House colour an Ares `Beam.IsHouseColor` birth keeps
/// (TechnoClass_FireRadBeam1, Ares.dll 10056010), through the shared
/// colour-map lookup the other House+56F9 readers use.
pub fn house_rgb(
    runtime: Option<&crate::sim::runtime::SimRuntime>,
    colors: &crate::map::houses::HouseColorMap,
    owner: crate::sim::intern::InternedId,
) -> [u8; 3] {
    let Some(runtime) = runtime else {
        return [0; 3];
    };
    let name = runtime.simulation.interner().resolve(owner);
    let index = colors
        .get(name)
        .copied()
        .unwrap_or(crate::rules::house_colors::NO_REMAP);
    crate::render::palette_light::house_color_rgb(&runtime.resources.rules.house_color_ramps, index)
}

/// House+56FC, the laser color a `LaserColor::House` or `Beam.IsHouseColor`
/// birth resolves through.
pub fn house_laser_rgb(
    runtime: Option<&crate::sim::runtime::SimRuntime>,
    colors: &crate::map::houses::HouseColorMap,
    owner: crate::sim::intern::InternedId,
) -> [u8; 3] {
    let Some(runtime) = runtime else {
        return [0; 3];
    };
    let name = runtime.simulation.interner().resolve(owner);
    // CreateHouses gives the two literal special houses InitColor
    // (0x688320/0x688373, which writes +56F9 only) but no ComputeRemap, so
    // the constructor's white +56FC..+56FE (0x4F5C2E..0x4F5C54) stays.
    if !runtime.simulation.session().uses_campaign_world()
        && (name.eq_ignore_ascii_case("Neutral") || name.eq_ignore_ascii_case("Special"))
    {
        return [0xFF; 3];
    }
    let index = colors.get(name).copied().or_else(|| {
        colors
            .iter()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
            .map(|(_, &color)| color)
    });
    index.map_or([0; 3], |index| {
        crate::render::palette_light::house_laser_rgb(
            &runtime.resources.rules.house_color_ramps,
            index,
        )
    })
}

fn advance_one_simulation_frame(
    state: &mut AppState,
    tick_lane: TickLane,
    mouse_scroll: Option<(f32, f32)>,
    resume: FrameResume,
    // Whether the frame must end inside the call: an exact step or a debug
    // frame step never goes to the simulation thread.
    inline: bool,
) -> bool {
    // docs/en/sim-thread.md phase 4: the tick the simulation thread ran since
    // the last pass finishes first, so this frame starts from its results.
    // That tail takes this pass's camera scroll.
    let threaded_finished = finish_threaded_tick(state, mouse_scroll);
    let mouse_scroll = if threaded_finished.is_some() {
        None
    } else {
        mouse_scroll
    };
    if threaded_finished.is_some()
        && (crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime)
            || super::network_failure::pending(&state.frontend.screen, &state.match_state)
            || state.match_state.frame_stopped
            || pending_trigger_movie(&state.match_state.sim_runtime)
            || pending_network_wait(&state.match_state.sim_runtime))
    {
        // The next pass resumes that frame inline.
        return threaded_finished.unwrap_or(false);
    }
    let replaying = state.match_state.match_diagnostics.is_replay_playback();
    let resuming = resume != FrameResume::None;
    // MainTick55D3DA..55DE3A: a House outcome modal can suspend Logic before
    // Queue_AI. Keep its start with the live channel until that boundary, then
    // take it once; subsequent network-wait polls do not add samples.
    if !resuming && let Some(live) = state.match_state.live_network.as_mut() {
        live.begin_processing(super::frame_pacer::wall_clock_ms() as u32);
    }
    // With `Custom End Game Movie` on, the result's own EVA line waits until
    // no commander clip is in its way. See
    // [`super::FrameClientBoundary::with_deferred_verdict`].
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    let defer_verdict_to_clip = crate::app::commander_feedback::withholds_verdict_line(
        &state.frontend,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.settings,
    );
    // Trigger definitions are runtime-bound (F07), so a live runtime is the
    // only activity source; the old trigger-only fixture mode is unrepresentable.
    let runtime_active = state.match_state.sim_runtime.is_installed();
    if !runtime_active {
        return threaded_finished.unwrap_or(false);
    }
    // Input QueueVoice requests precede this Logic pass. This shared consumer
    // only admits queued requests; positional redrive/EVA service remain at
    // their existing owners, and voices wait for actual Techno-head markers.
    if !resuming {
        crate::app::presentation::building_anim::drain_pending_sound_events(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            &state.settings,
        );
    }

    prepare_replay_recording(&mut state.match_state, &state.process_assets);

    let unit_voice_owners = state
        .audio
        .sfx_player
        .as_ref()
        .map(|sfx| sfx.pending_unit_voice_owners())
        .unwrap_or_default();
    // Compute local owner before mutable borrow of simulation.
    let local_owner_for_fog = preferred_local_owner_name(&state.match_state);
    // Cache local owner name before mutable sim borrow (avoids borrow conflict).
    let local_owner_name =
        crate::app::input::commands::preferred_local_owner_name(&state.match_state);
    let sound_listener = crate::app::presentation::building_anim::sound_listener(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &state.match_state,
        &state.settings,
    );
    let session_mode = state.match_state.session_mode();
    let other_local_pause = state.match_state.local_paused();
    let rules_owner = state.process_assets.native_rules();
    let initial_save = if !resuming && tick_lane == TickLane::Ordinary {
        crate::app::persistence::commands::prepare_initial_campaign_save(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &state.match_state,
            &state.persistence,
            &state.settings,
            &state.audio,
            &state.diag,
            rules_owner,
        )
    } else {
        None
    };
    // VERA-only accessibility rows. The frame's synchronously delivered
    // sound prefix is played by FrameClientBoundary, whose pass also fills
    // this sink; the frame tail handles the suffix. Both must be merged so
    // an EVA row is never lost just because its voice played early.
    let detailed_eva_text = state.settings.detailed_eva_text();
    let prefix_eva_text = Vec::new();
    let fps_panel_shown = state.renderer.performance_overlay.is_visible();
    let observing_commands = state.match_state.match_diagnostics.observes_commands();
    // docs/en/sim-thread.md: a network frame lent to the simulation thread runs
    // there up to Queue_AI. A restore replays many frames per pass, each
    // waiting for the last, so it stays inline.
    let queue_handoff = state.match_state.sim_runtime.thread_enabled()
        && !inline
        && resume == FrameResume::None
        && tick_lane == TickLane::Ordinary
        && !replaying
        && !observing_commands
        && initial_save.is_none()
        && state
            .match_state
            .live_network
            .as_ref()
            .is_some_and(|live| !live.restoring_match());
    // docs/en/sim-thread.md: a frame that can run without the lent client
    // owners takes what it reads from them now and records its writes.
    let deferred = (queue_handoff
        || super::deferred_effects::DeferredClientEffects::applies(
            &state.match_state,
            replaying,
            observing_commands,
            initial_save.is_some(),
        ))
    .then(|| {
        super::deferred_effects::DeferredClientEffects::take(
            state.match_state.input.planning.active(),
            state.audio.sfx_player.as_mut(),
            &state.process_assets,
            &state.match_state.scenario_outcome,
            defer_verdict_to_clip,
            queue_handoff,
        )
    });
    // An ordinary frame runs on the simulation thread; drawing reads its last
    // published frame.
    let threaded = deferred.is_some()
        && !inline
        && resume == FrameResume::None
        && tick_lane == TickLane::Ordinary
        && state.match_state.sim_runtime.thread_enabled();
    if threaded {
        // The frame published for this tick shows every cell ticked so far;
        // their radar marks go to the minimap with it, since no draw
        // takes them while the tick is out (`App::drain_radar_marks`).
        drain_radar_marks(&mut state.match_state);
    }
    let hash_interval = play_hash_interval(state.match_state.live_network.is_some());
    let slow = crate::app::cncnet::SpawnSlowPc::of(&state.external_launch);
    // A spawn test switch counts a tick this thread runs itself apart from
    // the service around it (`spawn_frame_cost`).
    let inline_cost = state.external_launch.cost_span();
    // A lent tick publishes the frame the last read captured: until `lend`
    // below, this dispatch writes nothing a frame records.
    let parts = if threaded {
        state.match_state.sim_runtime.lend_parts()
    } else {
        state.match_state.sim_runtime.tick_parts()
    };
    let Some((rt, frame_checksums)) = parts else {
        return threaded_finished.unwrap_or(false);
    };
    let sim = &mut rt.simulation;
    let native_frame = sim.session().binary_frame();
    if !resuming {
        sim.prepare_unit_voice_visits(unit_voice_owners);
    }
    // Normal play hashes its state once every `play_hash_interval` frames
    // and on the frame that ends the match, for the replay log.
    sim.hash_state_every(if replaying {
        std::num::NonZeroU64::MIN
    } else {
        hash_interval
    });
    // Report points need the ledger whether or not a dashboard is
    // attached; `publish_if_due` only runs with a client. Elsewhere
    // the performance panel's Most CPU row reads it while the panel shows.
    sim.set_frame_profiling(
        cfg!(feature = "telemetry-dashboard") || cfg!(feature = "perf") || fps_panel_shown,
    );
    // Delay-zero AnimClass construction can emit StartSound during the
    // final map-load sweep. Keep it until this first tactical drain;
    // `drain(..)` below still consumes every event exactly once.
    // Auto play is another command producer: it runs before the drain, so what
    // it issues now is among this frame's due commands. It steps only in the
    // lane that drains, so nothing it issues waits for a later frame's drain.
    // A lent frame drains on the simulation thread; the orders issued here are
    // already in the queue by then.
    let drains_this_frame = !replaying && !resuming && tick_lane == TickLane::Ordinary;
    if drains_this_frame && let Some(session) = state.match_state.auto_play.as_mut() {
        // The session owns the pairing the player would notice: it steps the
        // host, mirrors every admitted command into the strip, and hands the
        // commands back. Nothing here names a command kind, so a new one with a
        // visible half cannot be forgotten in a match nobody reads.
        session.step(
            sim,
            &rt.resources.rules,
            &mut state.match_state.match_presentation.sidebar_projection,
        );
    }
    // A lent frame takes its due commands on the simulation thread, after
    // its frame is published: taken here, the published world would have a
    // selection or control group neither queued nor applied.
    let due_commands = if !threaded && drains_this_frame {
        sim.take_due_commands()
    } else {
        Vec::new()
    };
    // Recorded whether or not a client is attached: the history ring
    // backfills a dashboard that connects mid-match.
    // A lent tick spends them on the simulation thread, the unreported
    // part before its cost is timed and the rest inside it.
    if !threaded {
        crate::app::cncnet::SpawnSlowPc::spend(slow.unreported);
    }
    let advance_started = crate::util::time::Instant::now();
    if !threaded {
        crate::app::cncnet::SpawnSlowPc::spend(slow.tick);
    }
    let production_visits = state
        .match_state
        .match_presentation
        .sidebar_projection
        .model
        .production_factory_visits(&rt.simulation);
    let mut finish = FrameFinish {
        native_frame,
        local_owner_for_fog,
        local_owner_name,
        defer_verdict_to_clip,
        detailed_eva_text,
        prefix_eva_text,
        deferred,
    };
    if threaded {
        let job = move |rt: &mut crate::sim::runtime::SimRuntime| -> super::sim_host::SimJobResult {
            crate::app::cncnet::SpawnSlowPc::spend(slow.unreported);
            let started = crate::util::time::Instant::now();
            crate::app::cncnet::SpawnSlowPc::spend(slow.tick);
            let logic_started_ms = super::frame_pacer::wall_clock_ms();
            let deferred = finish
                .deferred
                .as_mut()
                .expect("a threaded tick defers its client effects");
            let due_commands = rt.simulation.take_due_commands();
            let output = run_deferred_tick(
                rt,
                deferred,
                &production_visits,
                &due_commands,
                tick_lane,
                FrameResume::None,
            );
            Box::new(ThreadedTick {
                finish,
                output,
                tick_cost: started.elapsed(),
                logic_ms: (logic_started_ms, super::frame_pacer::wall_clock_ms()),
            })
        };
        // The passes and draws beside the tick show the placement preview and
        // the cursor's kept answers, which ask the live world. Answered now,
        // with the world home, they are one tick late at most however many
        // ticks in a row are lent; no draw may find the world home between.
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        );
        update_building_placement_preview(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.settings,
            FoundationCentre::Tactical,
        );
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        );
        crate::app::input::cursor::answer_kept_questions(
            &state.platform,
            &state.config,
            &state.renderer,
            &state.frontend,
            &state.match_state,
            rules,
            crate::app::shell_rules::active_overlays(
                &state.shell_rules,
                &state.match_state.sim_runtime,
            ),
            &state.strings,
            &state.settings,
        );
        state
            .match_state
            .match_presentation
            .electric_bolts
            .capture_owner_sources(&state.match_state.sim_runtime);
        state.match_state.sim_runtime.lend(Box::new(job));
        if let Some(request) = mouse_scroll {
            crate::app::input::camera::commit_camera_scroll(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &mut state.match_state,
                &state.settings,
                request,
            );
        }
        return threaded_finished.unwrap_or(false);
    }
    // F07: the runtime is the one production frame API — bound
    // resources, no caller-substitutable inputs.
    let mut output = if let Some(deferred) = &mut finish.deferred {
        match run_deferred_tick(
            rt,
            deferred,
            &production_visits,
            &due_commands,
            tick_lane,
            resume,
        ) {
            Ok(output) => output,
            Err(error) => {
                stop_failed_frame(&mut state.match_state.frame_stopped, false, &error);
                return threaded_finished.unwrap_or(false);
            }
        }
    } else {
        let (replay_playback, observations) = state
            .match_state
            .match_diagnostics
            .playback_and_observations_mut();
        let mut observations = observations;
        let observing_commands = observations.is_some();
        let mut command_applied = |sim: &crate::sim::world::Simulation,
                                   record: &crate::sim::command::CommandRecord,
                                   applied: bool| {
            if let Some(log) = observations.as_deref_mut() {
                log.record(sim, record, applied);
            }
        };
        let active_tab = crate::app::persistence::commands::saved_active_tab(
            state.match_state.match_presentation.active_sidebar_tab,
        );
        let mut prepared = initial_save;
        let persistence = &mut state.persistence;
        let mut campaign_save =
            |sim: &crate::sim::world::Simulation,
             sidebar: &mut crate::app::sidebar_projection::SidebarModel,
             elapsed_clock: &mut super::frame_pacer::ScenarioElapsedClock| {
                if let Some(Ok(prepared)) = prepared.as_mut() {
                    // Strip6A8F42 clears requests before MainTick55DBCD.
                    // Preparation preceded the input prefix; snapshot the
                    // same sidebar owner again at the actual save boundary.
                    if let Some(owner) = sim.session().current_house() {
                        sidebar.reconcile_factory_links(sim, owner);
                    }
                    let order = sidebar
                        .saved_order()
                        .map(|order| order.with_active_tab(active_tab));
                    prepared.refresh_sidebar_order(order);
                }
                crate::app::persistence::commands::initial_campaign_save(
                    prepared.take(),
                    sim,
                    persistence,
                    elapsed_clock,
                );
            };
        let playback = match (
            state.audio.sfx_player.as_mut(),
            state.process_assets.manager(),
            state.process_assets.audio_catalog(),
        ) {
            (Some(sfx), Some(assets), Some(catalog)) => Some((
                sfx,
                crate::app::presentation::building_anim::SoundPlaybackInputs {
                    assets,
                    catalog,
                    listener: sound_listener,
                },
            )),
            _ => None,
        };
        let minimap = &mut state.match_state.match_presentation.minimap;
        let mut admit_radar = |request, tick, rules: &crate::rules::ruleset::RuleSet| {
            minimap
                .as_mut()
                .is_some_and(|minimap| minimap.admit_radar_event(request, tick, Some(rules)))
        };
        let has_radar = &mut state.match_state.match_presentation.has_radar;
        let radar_anim = &mut state.match_state.match_presentation.radar_anim;
        let replay_observer = rt.simulation.session().replay_observer();
        let mut set_tactical_radar =
            |available: bool,
             sfx: Option<&mut crate::audio::sfx::SfxPlayer>,
             rules: &crate::rules::ruleset::RuleSet| {
                crate::app::presentation::building_anim::set_tactical_radar(
                    has_radar,
                    radar_anim.as_mut(),
                    sfx,
                    rules,
                    available || replay_observer,
                )
            };
        // Only Ares bounty or ProduceCashDisplay sums emit text, so this runs in every game.
        let flying_credits = &state.match_state.match_presentation.flying_credits;
        let mut queue_bounty =
            |sim: crate::sim::world::ClientWorld<'_>,
             rules: &crate::rules::ruleset::RuleSet,
             text: crate::sim::bounty::BountyText| {
                flying_credits.borrow_mut().admit(sim, rules, text);
            };
        let mut boundary = super::frame_effects::FrameClientBoundary::new(
            playback,
            finish.local_owner_name.as_deref(),
            &mut state.match_state.match_audio.sound_events,
            &mut admit_radar,
        )
        .with_tactical_radar(&mut set_tactical_radar)
        .with_planning(
            &mut state.match_state.input.planning,
            &mut state.match_state.input.selection_state,
        )
        .with_latency_fudge(state.match_state.session.latency_fudge())
        .with_frame_checksums(frame_checksums)
        .with_live_network(state.match_state.live_network.as_mut())
        .with_scenario_pause(
            &mut state.match_state.match_presentation.scenario_pause,
            &mut state.match_state.scenario_elapsed_clock,
            session_mode,
            other_local_pause,
        )
        .with_sidebar(
            &mut state
                .match_state
                .match_presentation
                .sidebar_projection
                .model,
            Some(&mut campaign_save),
        )
        .with_outcome_wait(&mut state.match_state.scenario_outcome)
        .with_replay_playback(replaying)
        .with_deferred_verdict(defer_verdict_to_clip)
        .with_eva_text(detailed_eva_text.then_some(&mut finish.prefix_eva_text))
        .with_quiet_sounds(&mut state.match_state.match_audio.quiet);
        let effects = FrameEffects::for_client(&mut boundary)
            .with_trigger_movie_hold(!replaying)
            .with_production_strip(&production_visits)
            .with_bounty_text(&mut queue_bounty);
        let mut effects = if observing_commands {
            effects.with_command_applied(&mut command_applied)
        } else {
            effects
        };
        if let Some(playback) = replay_playback {
            match playback.advance(rt, &mut effects) {
                Ok(Some(output)) => output,
                Ok(None) => return false,
                Err(error) => {
                    let message = format!("Replay failed: {error:#}");
                    log::error!("{message}");
                    if !state.frontend.replays.playing() {
                        state.external_launch.replace_failure(message);
                    }
                    return false;
                }
            }
        } else {
            let network = rt.simulation.session().game_mode().is_network();
            match resume.run(rt, &due_commands, tick_lane, &mut effects) {
                Ok(advanced) => advanced,
                Err(error) => {
                    stop_failed_frame(&mut state.match_state.frame_stopped, network, &error);
                    return false;
                }
            }
        }
    };
    // The thread's part of a handed-off frame counted its cost; the exchange
    // adds no second sample.
    let tick_cost = (resume != FrameResume::QueueHandoff).then(|| advance_started.elapsed());
    state
        .external_launch
        .count_cost(Sample::InlineTick(inline_cost));
    if let Some(tick_cost) = tick_cost {
        state
            .platform
            .frame_pacer
            .record_frame_cost(tick_cost, false);
        state.external_launch.count_cost(Sample::Tick {
            took: tick_cost,
            lent: false,
        });
    }
    record_replay_frame(
        state.match_state.match_diagnostics.replay_log.as_mut(),
        &mut output,
    );
    let committed = finish_simulation_frame(state, finish, output, tick_cost, mouse_scroll);
    threaded_finished.unwrap_or(false) | committed
}

/// What a frame's tail needs from before its tick.
struct FrameFinish {
    native_frame: u32,
    local_owner_for_fog: Option<String>,
    local_owner_name: Option<String>,
    defer_verdict_to_clip: bool,
    detailed_eva_text: bool,
    /// VERA-only EVA rows the frame's synchronous sound prefix posted.
    prefix_eva_text: Vec<crate::app::input::messages::HudMessage>,
    deferred: Option<super::deferred_effects::DeferredClientEffects>,
}

/// A tick the simulation thread ran, back with what its tail needs.
struct ThreadedTick {
    finish: FrameFinish,
    output: Result<SimFrameOutput, crate::sim::world::FrameAdvanceError>,
    tick_cost: crate::util::time::Duration,
    /// When the job started and ended (`wall_clock_ms`): for a network
    /// frame, the Logic visit that Queue_AI measures.
    logic_ms: (u64, u64),
}

fn take_threaded_tick(
    host: &mut super::sim_host::SimHost,
    replay_log: Option<&mut ReplayLog>,
) -> Option<ThreadedTick> {
    let result = host.take_job_result()?;
    let mut tick = *result
        .downcast::<ThreadedTick>()
        .expect("the simulation thread runs only frame ticks");
    if let Ok(output) = &mut tick.output {
        record_replay_frame(replay_log, output);
    }
    Some(tick)
}

/// VERA-only: a failed frame must not crash the game. A peer's malformed
/// event reaches here in a LAN/online match, and mod or map data the
/// simulation refuses (an unknown `MovementZone=`, say) reaches here in any
/// match. The frame did not commit, so this timeline never runs again; the
/// box's Stop returns to the shell, which saves the replay. A checksum
/// mismatch never arrives here (it suspends the frame instead), so neither
/// the log nor the box (`network_failure::vera_body`) calls this a desync.
pub fn stop_failed_frame(
    frame_stopped: &mut bool,
    network: bool,
    error: &dyn std::fmt::Display,
) {
    if network {
        log::error!("Network match stopped by an error, not a desync: {error}");
    } else {
        log::error!("Match stopped by a simulation error: {error}");
    }
    *frame_stopped = true;
}

pub fn pending_network_wait(sim_runtime: &SimHost) -> bool {
    sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.pending_network_wait())
}

pub fn pending_trigger_movie(sim_runtime: &SimHost) -> bool {
    sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.trigger_movie_waiting())
}

/// Whether the running match is blocked on a network failure, interruption, or
/// fatal frame stop (`network_failure::pending` delegates here).
pub fn network_failure_pending(
    screen: &crate::ui::game_screen::GameScreen,
    frame_stopped: bool,
    sim_runtime: &SimHost,
) -> bool {
    *screen == crate::ui::game_screen::GameScreen::InGame
        && (frame_stopped
            || sim_runtime.runtime().is_some_and(|rt| {
                rt.simulation.pending_network_failure().is_some()
                    || rt.simulation.pending_network_interruption().is_some()
            }))
}

/// Where `DisplayClass::UpdateFoundationCenter @ 0x004A91B0` takes an armed
/// building's foundation centre from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundationCentre {
    /// The Cell under the cursor wherever it is. The Home view
    /// (`0x0073181A`), the four view bookmarks (`0x005373C3`, `0x005374B3`,
    /// `0x005375A3`, `0x00537693`) and the radar event jump (`0x00734200`)
    /// pass the null centre, which means it (`0x004A91E2..0x004A92B1`); a
    /// placement retry passes the cursor's `ProcessClickCoords` Cell
    /// (`0x004FB3F8..0x004FB484`).
    Cursor,
    /// The tactical gadget's call each frame (`DisplayClass::Action @
    /// 0x004AAC10`, at `0x004AAD04`), which only the battlefield's region
    /// reaches: off it, over the sidebar or the radar, the centre stays.
    Tactical,
    /// A given Cell: placement start's factory Cell
    /// (`HouseClass::Begin_Building_Placement @ 0x004FB840`, at `0x004FB8FE`).
    Cell((u16, u16)),
}

impl FoundationCentre {
    /// The centre Cell this call takes, or `None` where the latched centre
    /// (`has_centre`) stays; `cursor` answers the Cell under the cursor.
    pub fn cell(
        self,
        has_centre: bool,
        over_battlefield: bool,
        cursor: impl FnOnce() -> (u16, u16),
    ) -> Option<(u16, u16)> {
        match self {
            Self::Cell(cell) => Some(cell),
            Self::Tactical if has_centre && !over_battlefield => None,
            Self::Cursor | Self::Tactical => Some(cursor()),
        }
    }
}

/// Undo the current view transform before resolving a tactical click. Keep
/// subpixels here: the shared tactical inverse owns pixel quantization.
pub fn screen_point_to_world_with_camera(
    screen: (f32, f32),
    camera: (f32, f32),
    zoom: f32,
) -> (f32, f32) {
    // Screen pixel / zoom = world offset from camera top-left.
    (screen.0 / zoom + camera.0, screen.1 / zoom + camera.1)
}

/// Borrow current real-cell levels and flags for the inverse. There is no app
/// projection to invalidate after collapse, tile changes or world replacement.
/// Native 6D674C resolves the current cell before reading level/0x100/0x800; see
/// tools/bridge_click_state_oracle/README.md.
pub fn tactical_cells(
    sim: &crate::sim::world::Simulation,
) -> Option<&dyn terrain::TacticalCellLookup> {
    sim.resolved_terrain()
        .map(|terrain| terrain as &dyn terrain::TacticalCellLookup)
}

/// Shared owner for world-space point -> map-cell resolution in the app layer.
///
/// Any app code that already has world coordinates should use this instead of
/// re-calling the tactical inverse inline.
pub fn world_point_to_cell(
    world_x: f32,
    world_y: f32,
    cells: Option<&dyn terrain::TacticalCellLookup>,
) -> (u16, u16) {
    let inverse = terrain::screen_to_cell_tactical_inverse(
        world_x,
        world_y,
        terrain::TacticalInverseContext {
            cells,
            viewport_offset_x: 0.0,
            viewport_offset_y: 0.0,
        },
    );
    let (iso_rx, iso_ry) = match inverse {
        terrain::TacticalInverseResult::Cell { rx, ry }
        | terrain::TacticalInverseResult::Fallback { rx, ry } => (rx, ry),
    };
    (
        // Current Rust app callers expect a concrete in-map cell. Keep this
        // clamp isolated here until off-map sentinel behavior is modeled.
        iso_rx.round().max(0.0) as u16,
        iso_ry.round().max(0.0) as u16,
    )
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::{
        ExactStepError, ExactStepReceipt, validate_exact_step_receipt, world_point_to_cell,
    };
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use std::collections::BTreeMap;

    #[test]
    fn exact_receipt_accepts_one_wrapping_gameplay_frame() {
        let receipt = ExactStepReceipt {
            tick_before: 9,
            tick_after: 10,
            binary_frame_before: u32::MAX,
            binary_frame_after: 0,
        };
        assert_eq!(validate_exact_step_receipt(receipt), Ok(()));
    }

    #[test]
    fn exact_receipt_rejects_zero_or_multiple_frame_advances() {
        let receipt = |tick_after, binary_frame_after| ExactStepReceipt {
            tick_before: 10,
            tick_after,
            binary_frame_before: 20,
            binary_frame_after,
        };

        assert_eq!(
            validate_exact_step_receipt(receipt(10, 21)),
            Err(ExactStepError::TickDelta { actual: 0 })
        );
        assert_eq!(
            validate_exact_step_receipt(receipt(11, 20)),
            Err(ExactStepError::FrameDelta { actual: 0 })
        );
        assert_eq!(
            validate_exact_step_receipt(receipt(11, 22)),
            Err(ExactStepError::FrameDelta { actual: 2 })
        );
    }

    #[test]
    fn world_point_to_cell_round_trips_ground_iso_anchor() {
        let (rx, ry, z) = (10_u16, 5_u16, 4_u8);
        let (world_x, world_y) = (150.0, 180.0);
        let mut height_map = BTreeMap::new();
        for hx in 8..=12 {
            for hy in 3..=7 {
                height_map.insert((hx, hy), z);
            }
        }

        assert_eq!(
            world_point_to_cell(
                world_x,
                world_y,
                Some(&crate::map::terrain::TacticalCellFixture {
                    levels: &height_map,
                    bridges: None
                })
            ),
            (rx, ry)
        );
    }

    #[test]
    fn high_terrain_picking_round_trips_camera_and_zoom() {
        let cells = (0..32)
            .flat_map(|ry| {
                (0..32).map(move |rx| {
                    let mut cell = ResolvedTerrainCell::clear_for_test(rx, ry);
                    cell.level = 16;
                    cell
                })
            })
            .collect();
        let terrain = ResolvedTerrainGrid::from_cells(32, 32, cells);
        let camera = (-93.5, 80.25);
        let zoom = 1.5;
        let (x, y) = crate::map::terrain::iso_to_screen(16, 16, 16);
        let screen = ((x + 30.0 - camera.0) * zoom, (y + 15.0 - camera.1) * zoom);
        let world = super::screen_point_to_world_with_camera(screen, camera, zoom);
        assert_eq!(
            world_point_to_cell(world.0, world.1, Some(&terrain)),
            (16, 16)
        );
    }

    #[test]
    fn world_point_to_cell_clamps_negative_results_to_zero() {
        let height_map = BTreeMap::new();
        assert_eq!(
            world_point_to_cell(
                -500.0,
                -500.0,
                Some(&crate::map::terrain::TacticalCellFixture {
                    levels: &height_map,
                    bridges: None
                })
            ),
            (0, 0)
        );
    }
}
