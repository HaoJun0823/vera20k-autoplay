// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Experimental local authority host. No UI, renderer, socket or legacy
//! lockstep dependency in the host API. One runtime is owned for its lifetime.
//! Optional region-flight leases exercise the first worker-owned state slice.

mod engine;
mod host;
mod frame_gate;

pub use engine::{Difficulty, LoadConfig, load_skirmish};
pub use host::{AuthorityHost, FrameSample, LocalClient, Projection, RunConfig, RunReport, StopReason};

pub mod federation;
pub mod topology;
pub mod live;
pub mod economy_view;
pub mod battle_view;

pub mod border;

pub mod migration;

pub mod native_probe;

pub mod migration_transport;

pub mod identity;

pub mod native_view;

pub mod playable;

pub mod playable_socket;

pub mod session;
pub mod stock_oracle;

pub mod residency_contract;

pub mod world_ownership;
pub mod namespace_probe;

pub mod numeric_authority;
pub mod handoff_probe;

pub mod native_map_partition;
pub mod native_map_probe;

pub mod native_foot_partition;
pub mod native_foot_probe;

pub mod native_cohort;
pub mod native_lifecycle;
pub mod native_global;

pub mod native_server;
mod native_server_journal;

pub mod native_acceptance;
