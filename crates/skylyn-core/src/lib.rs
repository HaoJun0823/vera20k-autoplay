//! Portable strategy kernel. No engine, ABI, IO, randomness, clock, or native
//! authority. The caller supplies tick-stamped evidence; results are advisory.
//! The native owner must revalidate each proposal and account for real effects.
#![forbid(unsafe_code)]

pub mod contracts;
pub mod autonomy;
pub mod assignment;
pub mod operation;
pub mod budget;
pub mod demand;
pub mod decision;
pub mod procurement;
pub mod evidence;
pub mod knowledge;
pub mod history;
pub mod task_record;
pub mod commitment;
pub mod combat_value;
pub mod tempo;
pub mod advantage;
pub mod opportunity;
pub mod cognition;
pub mod coordination;
pub mod strategy;

pub use cognition::CoreRisk;
pub use contracts::{ActorId, Tick, ProjectKind, Quote};
pub use coordination::{DeliveryProgress, ReviewClock, Funding, FundingLease, DefenderFact, reserve_loans};
pub use strategy::{RecoveryNeed, AssetCapability, CapitalReadiness, continuity_priority,
    CROSS_UNIT_PRIORITY, CROSS_FACILITY_PRIORITY};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod contract_tests;

pub mod integration;

pub mod asset_memory;
pub mod execution;
