//! Portable AP026 decision evidence. No engine orders, money ownership or
//! actor authority. The host supplies currently observed facts and owns
//! admission. Thresholds are conservative initial research parameters.

/// Expected value, not a wallet credit. Stock startup is payable only on a
/// transfer from a passive house; a hostile recapture has no startup payout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IncomePrize {
    pub startup: i32,
    pub recurring: i32,
    pub interval: u64,
    pub passive_owner: bool,
    pub competitive: bool,
}
impl IncomePrize {
    pub fn startup_credit(self) -> i32 {
        if self.passive_owner { self.startup.max(0) } else { 0 }
    }
    pub fn value(self, horizon: u64, travel: u64) -> i32 {
        if travel >= horizon {return 0;}
        let held = horizon - travel;
        let recurring = if self.interval > 0 {
            i64::from(self.recurring.max(0)).saturating_mul(
                i64::try_from(held / self.interval).unwrap_or(i64::MAX))
        } else { 0 };
        let cash = i64::from(self.startup_credit());
        // Relative counterfactual only, not spendable cash. Require evidence
        // of a competitor, not merely the existence of an enemy house.
        let denial = if self.competitive { cash } else { 0 };
        cash.saturating_add(denial).saturating_add(recurring).clamp(0, 6000) as i32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombatEffect { Unknown, Observing, Effective, NoNetEffect }

/// A continuous target observation window distinct from actor activity.
/// Health delta is a shared outcome, never proof of this actor's damage.
/// The native caller supplies matching, actual weapon-cycle witnesses.
#[derive(Debug, Clone, Copy, Default)]
pub struct EffectWindow {
    sample: Option<(u64, i32)>,
    began: u64,
    start_hp: i32,
    cycles: u16,
}
impl EffectWindow {
    pub fn observe(&mut self, tick:u64, hp:Option<i32>, firing:bool, cycle:bool) -> CombatEffect {
        let Some(hp) = hp.filter(|hp| *hp > 0 && firing) else {
            *self = Self::default();
            return CombatEffect::Unknown;
        };
        if self.sample.is_none_or(|(last,_)| tick < last || tick.saturating_sub(last)>45) {
            *self = Self { sample:Some((tick,hp)),began:tick,start_hp:hp,cycles:0 };
            return CombatEffect::Observing;
        }
        if self.sample.is_some_and(|(last,_)| tick>last) && cycle {
            self.cycles=self.cycles.saturating_add(1);
        }
        self.sample=Some((tick,hp));
        if tick.saturating_sub(self.began)<450 || self.cycles<3 {
            return CombatEffect::Observing;
        }
        // Any sustained net reduction is useful evidence. A window with no
        // decrease (including damage wholly repaired) requires review.
        if hp<self.start_hp {
            *self=Self {sample:Some((tick,hp)),began:tick,start_hp:hp,cycles:0};
            CombatEffect::Effective
        } else {
            CombatEffect::NoNetEffect
        }
    }
}

/// Bounded conservative screen for a new exposed offensive placement.
/// This is not a full battle simulator. AP027 will replace the count proxy
/// with a capability/exchange forecast; quiet guard/capture are separate.
pub fn exposed_group_ready(exposed:bool, present:usize, feasible:usize, local_support:usize) -> bool {
    !exposed || (present.saturating_add(feasible)>=3)
        || (present.saturating_add(feasible)>=1 && local_support>=3)
}

/// Only actual cargo may satisfy a departure requirement. Planned soldiers
/// still walking to a transport cannot be substituted for boarded members.
pub fn combat_departure_ready(capture:bool, actual:usize, local_support:usize) -> bool {
    if capture {actual>=1} else {exposed_group_ready(true,actual,0,local_support)}
}

/// Soft autonomous oscillation: A->B->A without movement or new purpose.
/// The native host must exempt immediate safety and specialist actions.
#[derive(Debug, Clone, Copy)]
pub struct IntentHistory<T> {
    prior: Option<T>,
    current: T,
    at: u64,
    cell: (u16,u16),
}
impl<T: Copy+Eq> IntentHistory<T> {
    pub fn new(goal:T, at:u64, cell:(u16,u16))->Self {
        Self{prior:None,current:goal,at,cell}
    }
    pub fn admitted(&mut self, goal:T, at:u64, cell:(u16,u16)) {
        if goal!=self.current {
            self.prior=Some(self.current);
            self.current=goal;
            self.at=at;
            self.cell=cell;
        }
    }
    pub fn current(&self)->T {self.current}
    pub fn blocks_reversal(&self, goal:T, native:T, now:u64, cell:(u16,u16))->bool {
        self.prior==Some(goal) && self.current==native && goal!=native
            && cell==self.cell && now.saturating_sub(self.at)<30 && now>=self.at
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ap026_startup_requires_passive_owner_and_is_not_future_cash() {
        let mut p=IncomePrize{startup:1000,recurring:20,interval:100,passive_owner:true,competitive:true};
        assert_eq!(p.startup_credit(),1000);
        assert_eq!(p.value(1000,0),2200);
        assert_eq!(p.value(1000,1000),0);
        p.passive_owner=false;
        assert_eq!(p.startup_credit(),0);
        assert_eq!(p.value(1000,0),200);
    }
    #[test]
    fn ap026_fire_activity_is_not_effect() {
        let mut w=EffectWindow::default();
        for t in (0..450).step_by(15) {
            assert_eq!(w.observe(t,Some(500),true,true),CombatEffect::Observing);
        }
        assert_eq!(w.observe(450,Some(500),true,true),CombatEffect::NoNetEffect);
        assert_eq!(w.observe(465,Some(490),true,true),CombatEffect::Effective);
    }
    #[test]
    fn ap026_gap_is_unknown_not_repair() {
        let mut w=EffectWindow::default();
        w.observe(0,Some(500),true,true);
        assert_eq!(w.observe(480,Some(500),true,true),CombatEffect::Observing);
        assert_eq!(w.observe(495,None,false,false),CombatEffect::Unknown);
        assert_eq!(w.observe(510,Some(500),true,true),CombatEffect::Observing);
    }
    #[test]
    fn ap026_deployment_requires_actual_group_or_local_support() {
        assert!(!exposed_group_ready(true,0,2,0));
        assert!(exposed_group_ready(false,0,1,0));
        assert!(!combat_departure_ready(false,2,0));
        assert!(combat_departure_ready(false,1,3));
        assert!(combat_departure_ready(true,1,0));
        assert!(!combat_departure_ready(true,0,5));
    }
    #[test]
    fn ap026_aba_without_motion_does_not_replace() {
        let mut h=IntentHistory::new(1,10,(5,5));
        h.admitted(2,12,(5,5));
        assert!(h.blocks_reversal(1,2,13,(5,5)));
        assert!(!h.blocks_reversal(1,2,13,(6,5)));
        assert!(!h.blocks_reversal(1,2,42,(5,5)));
        assert!(!h.blocks_reversal(1,3,13,(5,5)));
    }
}
