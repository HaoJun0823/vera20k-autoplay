//! Native passenger/weapon interactions interpreted from the active rules.
//!
//! `Gunner=yes` changes the carrier's active weapon to the *passenger's*
//! `IFVMode` slot; `OpenTopped=yes` instead lets each passenger fire its own
//! `OpenTransportWeapon` (or its native primary/secondary choice). These are
//! different interactions: never add all IFV weapon records together. A mod
//! can replace any unit or weapon name without changing these decisions.

use crate::rules::object_type::ObjectType;
use crate::rules::combat_capability::{UnitProfile, SeatUse, WeaponEffect, WeaponMatch,
    weapon_effect, weapon_match};
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::control::observation::Observation;

use super::squared_distance;

/// The single Gunner slot the native passenger sets on the chassis.
pub(super) use crate::rules::combat_capability::gunner_weapon;

/// A bounded estimate of useful *shots*, not the unit's entire army value.
/// Repair and suicidal weapons have their own specialists, not generic
/// long-lived combat boarding orders. Special warhead effects are not DPS.
fn weapon_score(rules: &RuleSet, weapon: &WeaponType,
    target: Option<&ObjectType>,
) -> i64 {
    if weapon_effect(rules, weapon) != WeaponEffect::Direct { return 0; }
    let Some(target) = target else {
        // Unknown enemies: a broad estimate only, never select a repair,
        // suicide, controller or indirect mode as generic sustained damage.
        if rules.weapon_projectile(weapon).is_none() {return 0;}
        return i64::from(weapon.damage.max(0).min(200))
            .saturating_mul(i64::from(weapon.burst.clamp(1, 8)))
            .saturating_mul(i64::from((weapon.range_leptons / 256).clamp(1, 18)))
            / i64::from(weapon.rof.clamp(15, 300));
    };
    let WeaponMatch::Direct(fire)=weapon_match(rules,weapon,target,
        UnitProfile::of(target).airborne_type) else {return 0;};
    i64::from(fire.output90()).saturating_add(i64::from(fire.range_cells().clamp(0,24))*3)
}

/// Expected incremental value of filling a single seat. The native engine
/// still decides which weapon fires and whether the passenger may enter;
/// this only chooses which *legal* spare passenger deserves a scarce seat.
pub(super) fn passenger_value(
    rules: &RuleSet, obs: &Observation<'_>,
    carrier: &ObjectType, passenger: &ObjectType, at: (u16, u16),
) -> i64 {
    match UnitProfile::of(carrier).seat_use {
        SeatUse::Gunner => {
            if carrier.gunner_turrets.is_charge_turret(){return 0;}
            let Some(weapon) = gunner_weapon(rules, carrier, passenger) else { return 0; };
            // Value the change of mode, not just the loaded gun in isolation.
            let empty=carrier.weapon_at(0).and_then(|id|rules.weapon(id));
            return gunner_gain(rules,obs,weapon,empty,at);
        }
        SeatUse::OpenTopped => {}
        _ => return 0,
    }
    let indices: Vec<usize> = if passenger.open_transport_weapon >= 0 {
        usize::try_from(passenger.open_transport_weapon).ok().into_iter().collect()
    } else {
        (0..2).collect()
    };
    indices.into_iter().filter_map(|slot| {
        let weapon = rules.weapon(passenger.weapon_at(slot)?)?;
        Some(score_on_visible_front(rules, obs, weapon, at))
    }).max().unwrap_or(0)
}

/// Live pair: the native conditional weapon at the chassis' actual rank,
/// not the hypothetical fresh type slot. The quote is read-only and bounded;
/// its positive predicate is not a seat reservation or an Enter receipt.
pub(super) fn live_combination(rules:&RuleSet,obs:&Observation<'_>,passenger:u64,carrier:u64)
    ->Option<crate::sim::control::knowledge_query::CombinationQuote>{
    use crate::sim::control::knowledge_query::{Coverage,Query,QueryBudget};
    let mut q=Query::new(obs,rules,QueryBudget::new(9usize.saturating_add(obs.passengers(carrier))));
    let answer=q.combination_quote(passenger,carrier);
    if answer.coverage==Coverage::BudgetExhausted{return None;}
    let quote=answer.value?;
    if !quote.transport.passenger.scope.orderable
        || quote.transport.passenger.scope.excluded_by_hand_or_team
        || !quote.transport.carrier.scope.orderable
        || quote.transport.carrier.scope.excluded_by_hand_or_team
        || quote.transport.native_can_enter!=Some(true)
        || quote.transport.linked_to_carrier{return None;}
    Some(quote)
}

pub(super) fn live_passenger_value(rules:&RuleSet,obs:&Observation<'_>,
    carrier:u64,passenger:u64,at:(u16,u16))->i64{
    let Some(quote)=live_combination(rules,obs,passenger,carrier)else{return 0;};
    if quote.transport.gunner {
        let Some(mode)=quote.gunner_mode else{return 0;};
        let Some(weapon)=mode.conditional_weapon.as_ref()
            .filter(|w|w.effect==WeaponEffect::Direct).and_then(|w|rules.weapon(&w.id))
            else{return 0;};
        let current=mode.current_weapon.as_ref().and_then(|w|rules.weapon(&w.id));
        return gunner_gain(rules,obs,weapon,current,at);
    }
    // OpenTopped remains a type-level fire estimate, not a turret swap.
    // The live native transport predicate has already checked this pair.
    let (Some(ct),Some(pt))=(obs.object_type(rules,quote.transport.carrier.type_id),
        obs.object_type(rules,quote.transport.passenger.type_id)) else{return 0;};
    passenger_value(rules,obs,ct,pt,at)
}

pub(super) fn live_repair_pair(rules:&RuleSet,obs:&Observation<'_>,passenger:u64,carrier:u64)->bool{
    live_combination(rules,obs,passenger,carrier)
        .and_then(|q|q.gunner_mode).and_then(|m|m.conditional_weapon)
        .is_some_and(|w|w.effect==WeaponEffect::Repair&&w.damage<0)
}

fn gunner_gain(
    rules:&RuleSet, obs:&Observation<'_>, loaded:&WeaponType, empty:Option<&WeaponType>,
    at:(u16,u16),
)->i64 {
    if weapon_effect(rules,loaded)!=WeaponEffect::Direct {return 0;}
    let gain=|target:Option<&ObjectType>|weapon_score(rules,loaded,target)
        .saturating_sub(empty.map_or(0,|gun|weapon_score(rules,gun,target)));
    let mut best=None::<i64>;
    for enemy in obs.visible_enemy_entities() {
        if squared_distance(at,enemy.cell)>32*32 {continue;}
        let Some(target)=obs.object_type(rules,enemy.type_id) else {continue;};
        let value=gain(Some(target));
        best=Some(best.map_or(value,|old|old.max(value)));
    }
    best.unwrap_or_else(||gain(None)).max(0)
}

fn score_on_visible_front(
    rules: &RuleSet, obs: &Observation<'_>, weapon: &WeaponType,
    at: (u16, u16),
) -> i64 {
    let mut value = 0i64;
    let mut seen = 0usize;
    for enemy in obs.visible_enemy_entities() {
        if squared_distance(at, enemy.cell) > 32 * 32 { continue; }
        let Some(target) = obs.object_type(rules, enemy.type_id) else { continue; };
        value = value.max(weapon_score(rules, weapon, Some(target)));
        seen += 1;
    }
    if seen == 0 { weapon_score(rules, weapon, None) }
    else { value }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn skylyn_special_live_combination_uses_native_mode_and_owned_pair(){
        let rules=RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(concat!(
            "[InfantryTypes]\n0=RIDER\n1=MECH\n",
            "[VehicleTypes]\n0=HULL\n",
            "[RIDER]\nStrength=100\nSpeed=4\nSize=1\nIFVMode=1\nPrimary=GunA\n",
            "[MECH]\nStrength=100\nSpeed=4\nSize=1\nIFVMode=2\nEngineer=yes\n",
            "[HULL]\nStrength=400\nSpeed=6\nPassengers=1\nSizeLimit=2\nGunner=yes\nTurretCount=3\nWeapon1=GunA\nWeapon2=GunB\nWeapon3=FixGun\n",
            "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
            "[GunA]\nDamage=10\nROF=30\nRange=3\nWarhead=Hit\nProjectile=Bullet\n",
            "[GunB]\nDamage=80\nROF=30\nRange=5\nWarhead=Hit\nProjectile=Bullet\n",
            "[FixGun]\nDamage=-20\nROF=30\nRange=2\nWarhead=Hit\nProjectile=Bullet\n",
            "[Bullet]\nAG=yes\nInviso=yes\n[Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            "[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n"
        ))).unwrap();
        let mut sim=crate::sim::arena_fixture::rival_arena_known(&rules,0xA461);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let hull=sim.spawn_object("HULL","Americans",10,10,0,&rules).unwrap();
        let rider=sim.spawn_object("RIDER","Americans",11,10,0,&rules).unwrap();
        let mechanic=sim.spawn_object("MECH","Americans",10,11,0,&rules).unwrap();
        let hostile=sim.spawn_object("RIDER","Russians",14,10,0,&rules).unwrap();
        let obs=Observation::new(&sim,owner);
        let before=sim.state_hash();
        let combo=live_combination(&rules,&obs,rider,hull).expect("native boarding pair");
        assert_eq!(combo.gunner_mode.unwrap().conditional_weapon_number,Some(1));
        assert!(live_passenger_value(&rules,&obs,hull,rider,(10,10))>0);
        assert!(live_repair_pair(&rules,&obs,mechanic,hull));
        assert_eq!(live_passenger_value(&rules,&obs,hull,mechanic,(10,10)),0);
        assert!(live_combination(&rules,&obs,hostile,hull).is_none());
        assert_eq!(sim.state_hash(),before);
    }

    #[test]
    fn gunner_uses_passengers_mode_not_every_weapon_on_the_chassis() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let carrier = rules.object("FV").expect("IFV");
        let engineer = rules.object("ENGINEER").expect("engineer");
        let infantry = rules.object("E1").expect("GI");
        assert!(gunner_weapon(&rules, carrier, engineer)
            .is_some_and(|w| w.damage < 0));
        assert!(gunner_weapon(&rules, carrier, infantry)
            .is_some_and(|w| w.damage > 0));
        let fortress = rules.object("BFRT").expect("battle fortress");
        assert!(fortress.open_topped);
        assert!(gunner_weapon(&rules, fortress, engineer).is_none());
        // Two cross-side combinations from the *rule fields*, never ID
        // branches in production code. The returned IFV slot is the exact
        // weapon the native passenger will select on this carrier.
        let tesla = rules.object("SHK").expect("tesla trooper");
        assert_eq!(tesla.ifv_mode, 6);
        assert!(gunner_weapon(&rules, carrier, tesla).is_some_and(|w|
            w.damage > 0 && w.range_leptons >= 6 * 256));
        let terrorist = rules.object("TERROR").expect("terrorist");
        assert_eq!(terrorist.ifv_mode, 11);
        assert!(gunner_weapon(&rules, carrier, terrorist).is_some_and(|w|
            w.suicide && w.damage > 0));
    }

    #[test]
    fn suicide_and_repair_are_not_generic_frontline_damage() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules()
        else { return; };
        let ifv = rules.object("FV").expect("IFV");
        let engineer = rules.object("ENGINEER").expect("engineer");
        let repair = gunner_weapon(&rules, ifv, engineer).expect("repair gun");
        assert_eq!(weapon_score(&rules, repair, None), 0);
        if let Some(terrorist) = rules.object("TERROR") {
            if let Some(weapon) = gunner_weapon(&rules, ifv, terrorist) {
                if weapon.suicide { assert_eq!(weapon_score(&rules, weapon, None), 0); }
            }
        }
    }
}
