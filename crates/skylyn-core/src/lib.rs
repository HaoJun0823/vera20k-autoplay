//! Portable SkyLyn contracts, independent of engine and platform state.
//! This initial slice defines evidence and dispatch feedback. It does not
//! own native actors, allocate identities or implement a wire ABI.
#![no_std]
#![forbid(unsafe_code)]

pub mod evidence;
pub mod feedback;

/// Simulation tick in the current observation/session domain.
/// Not wall time and not comparable across unrelated sessions or restores
/// unless the host has established a shared epoch.
pub type Tick = u64;
