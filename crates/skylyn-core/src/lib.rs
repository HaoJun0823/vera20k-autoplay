//! Portable SkyLyn contracts, independent of engine and platform state.
//! Evidence, dispatch feedback and existing organization primitives.
//! Native actors, task ownership and the wire ABI remain outside this crate.
#![no_std]
#![forbid(unsafe_code)]

// The extracted delivery book retains the reference's ordered sets.
// `alloc` works without `std`; the eventual runtime supplies the allocator.
extern crate alloc;

pub mod evidence;
pub mod feedback;
pub mod organization;

/// Simulation tick in the current observation/session domain.
/// Not wall time and not comparable across unrelated sessions or restores
/// unless the host has established a shared epoch.
pub type Tick = u64;
