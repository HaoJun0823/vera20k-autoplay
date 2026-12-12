//! Match runtime owner (F12): the per-frame simulation advance transaction,
//! the local frame pacer, and the scenario exit cascade.

pub(crate) mod autoplay_session;
mod audio_pump;
pub(crate) use audio_pump::movie_owns_the_audio_pump;

pub(crate) mod beacons;
mod deferred_effects;
pub(crate) mod eva_producers;
mod frame_effects;
pub(crate) mod frame_pacer;
pub(crate) mod hud_message;
pub(crate) mod narrative_sync;
pub(crate) mod network_failure;
pub(crate) mod network_match;
pub(crate) mod network_quality;
mod redraw_gate;
pub(crate) mod scenario_exit;
pub(crate) mod scenario_pause;
pub(crate) mod session;
pub(crate) mod sim_host;
pub(crate) mod sim_tick;
pub(crate) mod sound_dispatch;
pub(crate) mod state;
mod super_selection;
pub(crate) mod tactical_queries;
pub(crate) mod startup;
pub(crate) mod stage_result;
pub(crate) mod watching;

pub(crate) mod narrative_driver;
pub(crate) mod network_match_driver;
pub(crate) mod sim_tick_driver;
pub(crate) mod restore;

#[cfg(feature = "telemetry-dashboard")]
pub mod telemetry;

#[cfg(all(test, tests_app_match_host))]
#[path = "selection_voice_tests.rs"]
mod selection_voice_tests;

#[cfg(all(test, tests_app_match_host))]
#[path = "sound_boundary_tests.rs"]
mod sound_boundary_tests;

#[cfg(all(test, tests_app_match_host))]
#[path = "building_death_sound_tests.rs"]
mod building_death_sound_tests;
