//! L1: pure strategic recovery prioritization.

/// L1: use actual asset capabilities, rather than stock names or factions.
/// Only the native host can determine legal capture and effective ownership.
#[derive(Debug, Clone, Copy, Default)]
pub struct RecoveryNeed {
    pub yard: bool,
    pub income: bool,
    pub maker_factory: bool,
    pub maker_prerequisite: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct AssetCapability {
    pub yard: bool,
    pub income: bool,
    pub maker_factory: bool,
    pub maker_prerequisite: bool,
}

impl RecoveryNeed {
    pub fn rank(self, cap: AssetCapability) -> u8 {
        if self.yard && cap.yard { 4 }
        else if self.yard && self.maker_factory && cap.maker_factory { 3 }
        else if self.yard && self.maker_prerequisite && cap.maker_prerequisite { 2 }
        else if self.income && cap.income { 1 }
        else { 0 }
    }
}


/// Host-projected, coarse readiness facts. These flags convey evidence, not
/// a command permission; the host must still revalidate its exact scope.
#[derive(Debug, Clone, Copy, Default)]
pub struct CapitalReadiness {
    pub authorized: bool,
    pub sovereign_economy: bool,
    pub critical_work: bool,
    pub power_ready: bool,
    pub essential_production_ready: bool,
    pub available_fighters: usize,
}

impl CapitalReadiness {
    pub fn permits_projects(self) -> bool {
        self.authorized && self.sovereign_economy && !self.critical_work
            && self.power_ready && self.essential_production_ready
            && self.available_fighters >= 8
    }
}

/// Strategic policy, not a particular ruleset or faction name.
pub fn continuity_priority(vulnerable: bool, fighters: usize, harvesters: usize) -> Option<u16> {
    if vulnerable { Some(100) }
    else if fighters >= 12 && harvesters >= 2 { Some(60) }
    else { None }
}

pub const CROSS_UNIT_PRIORITY: u16 = 80;
pub const CROSS_FACILITY_PRIORITY: u16 = 70;
