//! L0 shared semantic tools. Computation happens in the calling layer's
//! context. Neither this module nor its budget owns a scheduler, actor,
//! world state, native admission, strategy or reservation.
pub mod combat;
pub mod economy;
pub mod requirements;
pub mod bootstrap;
pub mod risk;
pub mod time;
pub mod portfolio;
pub mod navigation;
pub mod actions;
pub mod region;
pub mod leverage;
pub mod mining;
pub mod initiative;
pub mod formation;
pub mod support;
pub mod siege;
pub mod effects;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    ResolvedRules,
    CurrentObservation,
    RememberedObservation,
    NativeRead,
    Model,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    Complete,
    Partial,
    Unknown,
    BudgetExhausted,
}

/// Explicit per-caller work allowance, not wall-clock CPU or frame budget.
/// Charge before each operation; exhaustion is not a negative finding.
#[derive(Debug, Clone, Copy)]
pub struct QueryBudget {
    remaining: usize,
}
impl QueryBudget {
    pub fn new(limit: usize) -> Self { Self { remaining: limit } }
    pub fn remaining(&self) -> usize { self.remaining }
    pub fn take(&mut self, cost: usize) -> bool {
        if cost > self.remaining { return false; }
        self.remaining -= cost;
        true
    }
}

#[cfg(test)]
mod tests;

pub mod continuity;

pub mod transport;

pub mod topology;

pub mod engagement;

pub mod economic_advantage;

pub mod cohort;

pub mod map_advantage;

/// AP071 independent field deployment and observed leg progress.
pub mod deployment;
pub mod scouting;

pub mod pressure;

pub mod reinforcement;

pub mod maneuver;

pub mod front_supply;

pub mod activation;

pub mod security;

pub mod belief;
pub mod crush;
