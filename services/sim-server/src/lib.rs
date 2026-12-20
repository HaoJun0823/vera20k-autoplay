// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Experimental local authority host. No UI, renderer, socket or legacy
//! lockstep dependency in the host API. One runtime is owned for its lifetime.
//! This round deliberately uses the existing unpartitioned simulation.

mod engine;
mod host;

pub use engine::{Difficulty, LoadConfig, load_skirmish};
pub use host::{AuthorityHost, LocalClient, Projection, RunConfig, RunReport, StopReason};
