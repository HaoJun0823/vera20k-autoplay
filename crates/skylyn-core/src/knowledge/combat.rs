//! Portable conditional exchange tools. Actual Verses, weapon slots and
//! eligibility are resolved by the host. No unit name or native Actor
//! pointer is needed; independent actors add, alternative weapon modes do not.
use std::collections::BTreeSet;
use crate::{ActorId, Tick, combat_value::Fire};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponOption {
    Direct(Fire),
    Incompatible,
    Unknown,
}

/// Choose one coherent direct alternative (keep volley and rate together).
/// Mark unknown compatible modes separately; no phantom simultaneous guns.
pub fn best_alternative(options: impl IntoIterator<Item=WeaponOption>) -> Fire {
    let mut chosen=Fire::default();
    let mut unknown=false;
    for option in options {
        match option {
            WeaponOption::Unknown => unknown=true,
            WeaponOption::Incompatible => {},
            WeaponOption::Direct(f) => {
                unknown|=f.unknown;
                if (f.per90,f.volley)>(chosen.per90,chosen.volley) { chosen=f; }
            }
        }
    }
    chosen.unknown=unknown;
    chosen
}

/// One distinct observed actor per contribution. A duplicate input is not
/// extra strength, and contradictory duplicate evidence is not trusted.
pub fn distinct_fire(rows: impl IntoIterator<Item=(ActorId,Fire)>) -> Fire {
    let mut seen=BTreeSet::new();
    let mut total=Fire::default();
    for (actor,fire) in rows {
        if seen.insert(actor) {total=total.plus(fire);}
        else {total.unknown=true;}
    }
    total
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Finish {
    /// Direct damage estimate with supplied repair and hit/uptime margins.
    Within(Tick),
    OutsideHorizon,
    NoNetEffect,
    Unknown,
}

/// Milli-HP per 90 native logic ticks. Accuracy/uptime is permille of the
/// authored sustained rate; recovery is a separate observed/model input.
/// No automatic capability for mind-control/parasites/air/naval specials.
pub fn finish(hp:u64, fire:Fire, repair_per90:Option<u64>, uptime_permille:u16,
              horizon:Tick) -> Finish {
    if hp==0 || fire.unknown || repair_per90.is_none() || uptime_permille>1000 {
        return Finish::Unknown;
    }
    let effective=u128::from(fire.per90)*u128::from(uptime_permille)/1000;
    let recovery=u128::from(repair_per90.unwrap_or(0));
    if effective<=recovery {return Finish::NoNetEffect;}
    let ticks=(u128::from(hp)*90).div_ceil(effective-recovery);
    if ticks>u128::from(horizon) {Finish::OutsideHorizon}
    else {Finish::Within(ticks as Tick)}
}

/// Conditional exchange over one explicit scenario. Own HP is that of the
/// exposed actor, not of unrelated reserves behind the front. Incoming
/// pressure includes approach and withdrawal; outgoing only the fire window.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Exchange {
    pub target_finish:Finish,
    /// Damage estimate not clamped to durability. None if threat unknown.
    pub incoming_damage:Option<u64>,
    pub remaining_hp:Option<u64>,
}
pub fn exchange(own_hp:u64,target_hp:u64,outgoing:Fire,incoming:Fire,
                approach:Tick, firing:Tick, withdrawal:Tick,
                recovery_per90:Option<u64>, uptime_permille:u16) -> Exchange {
    let target_finish=finish(target_hp,outgoing,recovery_per90,uptime_permille,firing);
    let exposure=approach.checked_add(firing).and_then(|t|t.checked_add(withdrawal));
    let incoming_damage=exposure.and_then(|ticks|super::risk::damage(incoming,ticks));
    Exchange {target_finish,incoming_damage,remaining_hp:incoming_damage.map(|damage|own_hp.saturating_sub(damage))}
}
