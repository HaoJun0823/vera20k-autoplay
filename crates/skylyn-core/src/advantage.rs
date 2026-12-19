//! L0 evidence and L1 advantage policies. Integer-only, deterministic, no
//! engine types, hidden state, native orders, or presumed money transfers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalletSample {
    pub tick: u64,
    pub cash: i32,
    pub spent: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalletFlow {
    pub elapsed: u64,
    /// Net credits arriving before recorded spending; may include sales,
    /// refunds and other sources. This is NOT a mining-income counter.
    pub gross: i64,
    pub spending: i64,
    pub cash: i32,
}

impl WalletFlow {
    pub fn between(before: WalletSample, after: WalletSample) -> Option<Self> {
        let elapsed = after.tick.checked_sub(before.tick)?;
        if elapsed == 0 || before.cash < 0 || after.cash < 0
            || before.spent < 0 || after.spent < before.spent { return None; }
        let spending = i64::from(after.spent) - i64::from(before.spent);
        let gross = i64::from(after.cash) - i64::from(before.cash) + spending;
        (gross >= 0).then_some(Self { elapsed, gross, spending, cash: after.cash })
    }

    /// Rate-independent comparison against a vehicle-sized operating floor.
    /// The sampled interval must be long enough for a normal ore cycle.
    pub fn strained(self, operating_floor: i32) -> bool {
        self.elapsed >= 600 && operating_floor > 0
            && self.cash < operating_floor.saturating_mul(3)
            && self.gross < i64::from(operating_floor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CargoChange { Unchanged, Collected(u32), UnloadCandidate(u32), UnexplainedDecrease(u32) }

/// Cargo is measured independently of the wallet. Even native unloading is
/// only a candidate receipt here: attribution of credited money needs a
/// separate accounting witness.
pub fn cargo_change(before: u32, after: u32, docking: bool) -> CargoChange {
    if after > before { CargoChange::Collected(after-before) }
    else if after == before { CargoChange::Unchanged }
    else if docking { CargoChange::UnloadCandidate(before-after) }
    else { CargoChange::UnexplainedDecrease(before-after) }
}

/// Rank viable ore by a round-trip distance proxy, crowding and observed
/// stock stage. Neither distance nor stock is an exact ETA or money value.
pub fn mining_rank(approach: i32, haul: i32, workers: usize, stock_stage: u8, bay_load: usize) -> i32 {
    approach.max(0).saturating_add(haul.max(0).saturating_mul(4))
        .saturating_add((workers.min(8) as i32)*12)
        .saturating_add((bay_load.min(8) as i32)*5)
        .saturating_sub(i32::from(stock_stage.min(12))*2)
}

/// A blocked route is necessary, but a geometric corridor is only a
/// plausible repair opportunity, not proof that repairing a hut connects it.
pub fn bridge_demand(blocked: bool, direct: i32, to_hut: i32, from_hut: i32) -> bool {
    blocked && direct > 0 && to_hut >= 0 && from_hut >= 0
        && to_hut <= 32 && from_hut <= 32
        && to_hut.saturating_add(from_hut) <= direct.saturating_add(6)
}

/// One cheap specialist may operate before the main attack wave, but never
/// when actual home safety or the income dependency is missing.
pub fn raid_allowed(core_safe: bool, income_chain: bool, other_home_screen: usize,
                    leased: bool) -> bool {
    core_safe && income_chain && other_home_screen >= 2 && !leased
}

/// A nearby economy target may outrank a similarly distant generic front;
/// an economic bonus never turns a remote objective into a local one.
pub fn pressure_distance(distance:i32,economic:bool)->i32 {
    if economic {distance.saturating_sub(8).max(0)} else {distance}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn ap024_wallet_flow_distinguishes_spending_from_income() {
        let start=WalletSample{tick:0,cash:1600,spent:100};
        let end=WalletSample{tick:600,cash:900,spent:1000};
        let flow=WalletFlow::between(start,end).unwrap();
        assert_eq!((flow.gross,flow.spending),(200,900));
        assert!(flow.strained(800));
        assert!(WalletFlow::between(end,start).is_none());
        assert!(WalletFlow::between(start,WalletSample{tick:600,cash:0,spent:101}).is_none());
        assert!(!WalletFlow{cash:4000,..flow}.strained(800));
    }
    #[test] fn ap024_cargo_is_not_payment() {
        assert_eq!(cargo_change(4,1,false),CargoChange::UnexplainedDecrease(3));
        assert_eq!(cargo_change(4,1,true),CargoChange::UnloadCandidate(3));
        assert_eq!(cargo_change(1,4,false),CargoChange::Collected(3));
    }
    #[test] fn ap024_short_round_trip_beats_remote_stock() {
        assert!(mining_rank(8,5,2,2,3)<mining_rank(8,25,0,12,0));
        assert!(mining_rank(8,5,0,8,1)<mining_rank(8,5,3,8,4));
    }
    #[test] fn ap024_bridge_demands_blocked_corridor() {
        assert!(bridge_demand(true,30,15,16));
        assert!(!bridge_demand(false,30,15,16));
        assert!(!bridge_demand(true,10,15,16));
    }
    #[test] fn ap024_pressure_prefers_nearby_economy_not_remote() {
        assert!(pressure_distance(12,true)<pressure_distance(7,false));
        assert!(pressure_distance(50,true)>pressure_distance(7,false));
    }
    #[test] fn ap024_raid_preserves_home_screen() {
        assert!(raid_allowed(true,true,2,false));
        assert!(!raid_allowed(true,true,1,false));
        assert!(!raid_allowed(false,true,20,false));
        assert!(!raid_allowed(true,true,20,true));
    }
}
