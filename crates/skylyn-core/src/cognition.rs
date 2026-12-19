//! L4: evidence memory, independent of native queries.
use crate::contracts::{ActorId, Tick};
use std::collections::BTreeMap;

/// L4: recent positive observations of threatened friendly assets. A temporary
/// loss of the attack pointer is unknown, not a proof of safety. Host-provided
/// own-asset existence is definitive; retained identity grants no attack right.
#[derive(Debug, Default)]
pub struct CoreRisk {
    last_pressure: BTreeMap<ActorId, Tick>,
}
impl CoreRisk {
    pub fn observe(
        &mut self,
        now: Tick,
        direct: impl IntoIterator<Item = ActorId>,
        mut still_owned: impl FnMut(ActorId) -> bool,
        quiet_ticks: Tick,
    ) {
        self.last_pressure.retain(|&id, last| {
            still_owned(id) && now >= *last && now - *last < quiet_ticks
        });
        for id in direct {
            if still_owned(id) {
                self.last_pressure.insert(id, now);
            }
        }
    }
    pub fn active(&self) -> bool { !self.last_pressure.is_empty() }
    pub fn assets(&self) -> impl Iterator<Item = ActorId> + '_ {
        self.last_pressure.keys().copied()
    }
    pub fn clear(&mut self) { self.last_pressure.clear(); }
}
