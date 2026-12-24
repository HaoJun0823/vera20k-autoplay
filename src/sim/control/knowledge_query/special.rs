//! L0-07: special combinations and conditional effects of explicit pairs.
//! Native read-only predicates and processed records only; no passenger
//! insertion, ownership change, spy transaction, upgrade or power refresh.
use super::{Answer,Coverage,Evidence,Query,ToolId,ActorState,TransportQuote,GarrisonQuote};
use crate::rules::combat_capability::{WeaponEffect,weapon_effect};
use crate::rules::object_type::{FactoryType,ObjectCategory,ObjectType,WEAPON_SLOT_COUNT};
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::combat::combat_weapon::{weapon_for_index,occupant_weapon_record,occupied_reach_cells};
use crate::sim::control::observation::{CargoFacts,CurrentContact};
use crate::sim::intern::InternedId;
use crate::sim::world::EngineerBuildingAction;

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct MechanismWeapon {
    pub id:String,
    pub effect:WeaponEffect,
    pub damage:i32,
    pub rof:i32,
    pub range_leptons:i32,
}
fn weapon_fact(rules:&RuleSet,w:&WeaponType)->MechanismWeapon {
    MechanismWeapon{id:w.id.clone(),effect:weapon_effect(rules,w),damage:w.damage,
        rof:w.rof,range_leptons:w.range_leptons}
}

fn can_probe(a:&ActorState)->bool {
    a.cell.is_some() && a.health.is_some_and(|hp|hp>0)
        && a.scope.orderable && !a.scope.excluded_by_hand_or_team
        && a.inside_transport.is_none()
}

#[derive(Debug,Clone)]
pub struct GunnerModeQuote {
    pub authored_passenger_mode:i32,
    pub current_weapon_number:i32,
    pub current_turret_index:i32,
    pub current_weapon:Option<MechanismWeapon>,
    /// Ordinary final mode selector, conditional on this passenger actually
    /// receiving the gunner seat; not the currently selected gunner's identity.
    /// Charge-turret types retain their words, so no replacement is projected.
    pub conditional_weapon_number:Option<i32>,
    pub conditional_turret_index:Option<i32>,
    /// Native ordinary type record at current chassis rank, excluding
    /// other transients/manager hand-off, not a prediction of fire admission.
    pub conditional_weapon:Option<MechanismWeapon>,
}

#[derive(Debug,Clone)]
pub struct CombinationQuote {
    pub transport:TransportQuote,
    /// A Gunner vehicle may replace its ordinary weapon rather than add the
    /// passenger's attack. A non-Gunner has no such mode projection.
    pub gunner_mode:Option<GunnerModeQuote>,
    /// Authored open-top permission, not actual fire admission or active DPS.
    pub open_topped:bool,
    /// A distinct absorber mechanism, not a garrison or turret swap.
    pub power_absorber:bool,
}

fn conditional_gunner_mode(ty:&ObjectType,mode:i32,ares:bool)->Option<i32> {
    if ty.gunner_turrets.is_charge_turret(){return None;}
    let limit=if ares {ty.weapon_count}else{WEAPON_SLOT_COUNT as i32};
    Some(if (0..limit).contains(&mode){mode}else{0})
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum GarrisonWeaponSource {
    Disabled,
    Ra2BuildingSlots,
    YRInfantryRecord,
}

#[derive(Debug,Clone)]
pub struct GarrisonEffectQuote {
    pub garrison:GarrisonQuote,
    pub source:GarrisonWeaponSource,
    /// For the proposed infantry if it becomes the firing occupant. Does
    /// not mean this infantry is the current selected shooter.
    pub conditional_occupant_weapon:Option<MechanismWeapon>,
    /// RA2 structure's authored base records instead of infantry's gun.
    pub ra2_building_weapon_slots:[Option<MechanismWeapon>;2],
    /// Own occupied site's current native slot-0 record, which may be
    /// overridden by installed upgrades and need not belong to this infantry.
    pub own_current_slot0:Option<MechanismWeapon>,
    /// Native structure range rule before range modifiers/target checks.
    pub conditional_base_reach_cells:Option<i32>,
    /// Raw global settings; host and occupant overrides and actual combat
    /// calculations are not applied here.
    pub global_damage_multiplier:f32,
    pub global_rof_multiplier:f32,
}

#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct SpyVeterancy {
    pub infantry:bool,
    pub vehicles:bool,
    pub naval:bool,
    pub aircraft:bool,
    pub buildings:bool,
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub enum SpyMechanism {
    RadarReset,
    PowerOutage{frames:i32},
    StockTech{planning_side:i32},
    AresTech{bits:u32},
    UndoReverseEngineering,
    ResetStockSuper{type_name:String},
    ResetAresBuildingSupers,
    GrantAresSuper{type_name:String,permanent:bool},
    /// Raw processed percentage and optional positive cap/fixed amount.
    /// No foreign wallet is read. Stock and Ares money semantics differ.
    Cash{percentage_bits:u32,ares_amount:Option<i32>},
    Veterancy(SpyVeterancy),
    Sabotage{delay_frames:i32},
    RevealProduction,
    RevealRadar,
}

#[derive(Debug,Clone)]
pub struct InfiltrationEffectQuote {
    pub actor:ActorState,
    pub building:CurrentContact,
    pub agent:bool,
    pub infiltrate:bool,
    pub spyable:bool,
    pub native_entrance:Option<bool>,
    pub ares_custom:bool,
    /// Configured arms, not a transaction receipt; stock has at most one
    /// in native priority order; Ares custom may have several.
    pub conditional_mechanisms:Vec<SpyMechanism>,
}

fn spy_mechanisms(rules:&RuleSet,ty:&ObjectType)->(bool,Vec<SpyMechanism>) {
    use SpyMechanism::*;
    let custom=rules.ares_form() && ty.infiltration_rules().custom;
    let mut out=Vec::new();
    if custom {
        let s=ty.infiltration_rules();
        if s.reset_radar {out.push(RadarReset);}
        if s.power_outage_duration>0 {out.push(PowerOutage{frames:s.power_outage_duration});}
        if s.stolen_tech!=0 {out.push(AresTech{bits:s.stolen_tech});}
        if s.undo_reverse_engineer {out.push(UndoReverseEngineering);}
        if s.reset_super_weapons {out.push(ResetAresBuildingSupers);}
        if let Some(name)=&s.super_weapon {out.push(GrantAresSuper{type_name:name.clone(),permanent:s.super_weapon_permanent});}
        if s.sabotage_delay!=0 {
            let delay=if s.sabotage_delay<0 {rules.c4_delay_frames()}else{s.sabotage_delay};
            if delay>=0 {out.push(Sabotage{delay_frames:delay});}
        }
        if s.stolen_money_amount>0 || f32::from_bits(s.stolen_money_percentage.bits())>0.0 {
            out.push(Cash{percentage_bits:s.stolen_money_percentage.bits(),ares_amount:Some(s.stolen_money_amount)});
        }
        let rank=SpyVeterancy{infantry:s.infantry_veterancy||s.unit_veterancy&&ty.factory_type()==Some(FactoryType::InfantryType),
            vehicles:s.vehicle_veterancy||s.unit_veterancy&&ty.factory_type()==Some(FactoryType::UnitType),
            naval:s.naval_veterancy,aircraft:s.aircraft_veterancy,buildings:s.building_veterancy};
        if rank!=SpyVeterancy::default(){out.push(Veterancy(rank));}
        if s.reveal_production {out.push(RevealProduction);}
        if s.reveal_radar {out.push(RevealRadar);}
    } else {
        // Match spy_infiltration::infiltrate_building's mutually exclusive
        // stock arm order. Type possibilities do not inspect foreign state.
        let arm=if ty.radar {Some(RadarReset)}
            else if ty.power>0 {Some(PowerOutage{frames:rules.general.spy_power_blackout})}
            else if rules.is_build_tech(&ty.id) {Some(StockTech{planning_side:ty.ai_base_planning_side})}
            else if let Some(name)=ty.super_weapon.as_ref().filter(|name|rules.super_weapon(name).is_some()) {
                Some(ResetStockSuper{type_name:name.clone()})
            } else if ty.storage>0 {
                Some(Cash{percentage_bits:rules.general.spy_money_steal_percent.bits(),ares_amount:None})
            } else if let Some(factory @ (FactoryType::InfantryType|FactoryType::UnitType))=ty.factory_type() {
                Some(Veterancy(SpyVeterancy{infantry:factory==FactoryType::InfantryType,
                    vehicles:factory==FactoryType::UnitType,..Default::default()}))
            } else {None};
        out.extend(arm);
    }
    (custom,out)
}

#[derive(Debug,Clone)]
pub struct CaptureEffectQuote {
    pub engineer:ActorState,
    pub building:CurrentContact,
    pub capturable:bool,
    /// Raw stock Repairable field; Ares EngineerRepairable is handled by
    /// native_action rather than treating this raw bit as the final gate.
    pub repairable:bool,
    pub bridge_repair_hut:bool,
    pub native_action_evaluated:bool,
    pub native_action:Option<EngineerBuildingAction>,
    /// True only for a foreign target with the native Capture action.
    /// A Repair/Damage action is not a transfer or future power income.
    pub conditional_ownership_transfer:bool,
    pub base_rated_power:i32,
    pub factory:Option<FactoryType>,
    pub produce_cash_amount:i32,
    pub produce_cash_delay:i32,
}

#[derive(Debug,Clone)]
pub struct PowerPassengerQuote {
    pub building:ActorState,
    pub infantry_absorb:bool,
    pub unit_absorb:bool,
    pub extra_output_per_passenger:i32,
    pub base_rated_power:i32,
    pub cargo:Option<CargoFacts>,
    pub online_latch:bool,
    pub warped_out:bool,
    pub emp_remaining:i32,
    /// Raw positive ExtraPower component before native HP scaling,
    /// enhancers, EMP, drain, blackout and any installed upgrade output.
    pub current_rated_extra:Option<i32>,
    /// One additional distinct passenger, conditional on successful entry.
    /// Only emitted when the supplied pair has a positive native entry fact
    /// and the rider is not already in the cargo. Not meter delta.
    pub conditional_rated_extra_after_entry:Option<i32>,
    pub passenger:Option<TransportQuote>,
    pub native_absorb_entry:Option<bool>,
}
fn rated_absorber_extra(absorber:bool,extra:i32,count:u32)->Option<i32> {
    if !absorber || extra<=0 {return Some(0);}
    extra.checked_mul(i32::try_from(count).ok()?)
}

#[derive(Debug,Clone)]
pub struct UpgradeEffectQuote {
    pub building:ActorState,
    pub upgrade_type:InternedId,
    pub requested_host_type:Option<String>,
    pub host_type_matches:bool,
    pub host_type_slots:i32,
    pub requested_level:i32,
    pub installed_count:i8,
    pub installed_types:[Option<InternedId>;3],
    /// Native host/type gate only, not complete installation/admission.
    pub native_host_accepts:bool,
    pub upgrade_rated_power:i32,
    pub upgrade_cash_startup:i32,
    pub upgrade_cash_amount:i32,
    pub upgrade_cash_delay:i32,
    pub authored_supers:[Option<String>;2],
    /// These are the candidate upgrade's own ordinary slots, not a
    /// post-installation combined weapon list or fire admission.
    pub upgrade_weapon_slots:[Option<MechanismWeapon>;2],
}

impl<'a,'world> Query<'a,'world> {
    pub fn combination_quote(&mut self,passenger:u64,carrier:u64)->Answer<CombinationQuote> {
        let e=Evidence::NativeRead;
        let obs=self.obs;
        if !self.budget.take(4){return self.answer(ToolId::CombinationQuote,e,Coverage::BudgetExhausted,None);}
        let nested=obs.with_l0_advisor_dummy_scope(||self.transport_quote(passenger,carrier));
        let Some(transport)=nested.value else{return self.answer(ToolId::CombinationQuote,e,nested.coverage,None);};
        let (Some(pt),Some(ct))=(obs.object_type(self.rules,transport.passenger.type_id),obs.object_type(self.rules,transport.carrier.type_id)) else {
            return self.answer(ToolId::CombinationQuote,e,Coverage::Unknown,None);
        };
        let mut q=CombinationQuote{open_topped:ct.open_topped,power_absorber:ct.absorbs_passengers(),
            transport,gunner_mode:None};
        if nested.coverage==Coverage::BudgetExhausted {
            return self.answer(ToolId::CombinationQuote,e,Coverage::BudgetExhausted,Some(q));
        }
        if ct.category==ObjectCategory::Vehicle && ct.gunner {
            if let Some((word,turret,rank))=obs.l0_own_gunner_words(carrier) {
                let current=obs.with_l0_advisor_dummy_scope(||obs.current_contact(self.rules,carrier)
                    .and_then(|_|obs.active_gunner_weapon(self.rules,carrier))).map(|w|weapon_fact(self.rules,w));
                let mode=conditional_gunner_mode(ct,pt.ifv_mode,self.rules.ares());
                let slot=mode.map(|i|if ct.turret_count>0{i}else{0});
                let selected=slot.and_then(|i|weapon_for_index(ct,rank,i))
                    .and_then(|record|record.weapon(self.rules)).map(|w|weapon_fact(self.rules,w));
                q.gunner_mode=Some(GunnerModeQuote{authored_passenger_mode:pt.ifv_mode,
                    current_weapon_number:word,current_turret_index:turret,current_weapon:current,
                    conditional_weapon_number:mode,
                    conditional_turret_index:mode.map(|i|ct.gunner_turrets.turret_for_weapon(i)),
                    conditional_weapon:selected});
            }
        }
        self.answer(ToolId::CombinationQuote,e,Coverage::Partial,Some(q))
    }

    pub fn garrison_effect_quote(&mut self,infantry:u64,building:u64)->Answer<GarrisonEffectQuote> {
        let e=Evidence::NativeRead;
        let obs=self.obs;
        if !self.budget.take(4){return self.answer(ToolId::GarrisonEffectQuote,e,Coverage::BudgetExhausted,None);}
        let nested=obs.with_l0_advisor_dummy_scope(||self.garrison_quote(infantry,building));
        let Some(garrison)=nested.value else{return self.answer(ToolId::GarrisonEffectQuote,e,nested.coverage,None);};
        let (Some(at),Some(bt))=(obs.object_type(self.rules,garrison.infantry.type_id),obs.object_type(self.rules,garrison.building.type_id)) else {
            return self.answer(ToolId::GarrisonEffectQuote,e,Coverage::Unknown,None);
        };
        let source=if !bt.can_be_occupied || !bt.occupants_fire(){GarrisonWeaponSource::Disabled}
            else if self.rules.ra2(){GarrisonWeaponSource::Ra2BuildingSlots}
            else{GarrisonWeaponSource::YRInfantryRecord};
        let mut q=GarrisonEffectQuote{garrison,source,conditional_occupant_weapon:None,
            ra2_building_weapon_slots:[None,None],own_current_slot0:None,conditional_base_reach_cells:None,
            global_damage_multiplier:self.rules.garrison_rules.occupy_damage_multiplier,
            global_rof_multiplier:self.rules.garrison_rules.occupy_rof_multiplier};
        if nested.coverage==Coverage::BudgetExhausted {
            return self.answer(ToolId::GarrisonEffectQuote,e,Coverage::BudgetExhausted,Some(q));
        }
        if q.garrison.building.own && q.garrison.own_occupied_reach_cells.is_some() {
            q.own_current_slot0=obs.with_l0_advisor_dummy_scope(||obs.observed_actor_weapon(self.rules,building,0))
                .map(|w|weapon_fact(self.rules,w));
        }
        if source!=GarrisonWeaponSource::Disabled {
            q.conditional_base_reach_cells=Some(occupied_reach_cells(bt,self.rules));
            if source==GarrisonWeaponSource::Ra2BuildingSlots {
                q.ra2_building_weapon_slots=std::array::from_fn(|i|weapon_for_index(bt,0,i as i32)
                    .and_then(|record|record.weapon(self.rules)).map(|w|weapon_fact(self.rules,w)));
            } else if at.occupier {
                q.conditional_occupant_weapon=obs.l0_own_rank(infantry)
                    .and_then(|rank|occupant_weapon_record(at,rank))
                    .and_then(|record|record.weapon(self.rules)).map(|w|weapon_fact(self.rules,w));
            }
        }
        self.answer(ToolId::GarrisonEffectQuote,e,Coverage::Partial,Some(q))
    }

    pub fn infiltration_effect_quote(&mut self,actor:u64,building:u64)->Answer<InfiltrationEffectQuote> {
        let e=Evidence::NativeRead;
        let obs=self.obs;
        if !self.budget.take(6){return self.answer(ToolId::InfiltrationEffectQuote,e,Coverage::BudgetExhausted,None);}
        let pair=obs.with_l0_advisor_dummy_scope(||Some((obs.own_actor_state(actor)?,obs.current_contact(self.rules,building)?)));
        let Some((a,b))=pair else{return self.answer(ToolId::InfiltrationEffectQuote,e,Coverage::Unknown,None);};
        if !obs.with_l0_advisor_dummy_scope(||obs.is_hostile(building)){return self.answer(ToolId::InfiltrationEffectQuote,e,Coverage::Unknown,None);}
        let (Some(at),Some(bt))=(obs.object_type(self.rules,a.type_id),obs.object_type(self.rules,b.type_id)) else {
            return self.answer(ToolId::InfiltrationEffectQuote,e,Coverage::Unknown,None);
        };
        if at.category!=ObjectCategory::Infantry || bt.category!=ObjectCategory::Building {
            return self.answer(ToolId::InfiltrationEffectQuote,e,Coverage::Unknown,None);
        }
        let native_entrance=if can_probe(&a) {
            if at.agent&&at.infiltrate&&bt.spyable {obs.with_l0_advisor_dummy_scope(||obs.l0_spy_entrance(self.rules,actor,building))}
            else{Some(false)}
        }else{None};
        let (ares_custom,conditional_mechanisms)=if at.agent&&at.infiltrate&&bt.spyable {
            spy_mechanisms(self.rules,bt)
        }else{(false,Vec::new())};
        self.answer(ToolId::InfiltrationEffectQuote,e,Coverage::Partial,Some(InfiltrationEffectQuote{
            actor:a,building:b,agent:at.agent,infiltrate:at.infiltrate,spyable:bt.spyable,native_entrance,
            ares_custom,conditional_mechanisms}))
    }

    pub fn capture_effect_quote(&mut self,engineer:u64,building:u64)->Answer<CaptureEffectQuote> {
        let e=Evidence::NativeRead;
        let obs=self.obs;
        if !self.budget.take(6){return self.answer(ToolId::CaptureEffectQuote,e,Coverage::BudgetExhausted,None);}
        let pair=obs.with_l0_advisor_dummy_scope(||Some((obs.own_actor_state(engineer)?,obs.current_contact(self.rules,building)?)));
        let Some((a,b))=pair else{return self.answer(ToolId::CaptureEffectQuote,e,Coverage::Unknown,None);};
        let (Some(at),Some(bt))=(obs.object_type(self.rules,a.type_id),obs.object_type(self.rules,b.type_id)) else {
            return self.answer(ToolId::CaptureEffectQuote,e,Coverage::Unknown,None);
        };
        if at.category!=ObjectCategory::Infantry || !at.engineer || bt.category!=ObjectCategory::Building {
            return self.answer(ToolId::CaptureEffectQuote,e,Coverage::Unknown,None);
        }
        let native_action_evaluated=can_probe(&a);
        let native_action=native_action_evaluated.then(||obs.with_l0_advisor_dummy_scope(||obs.l0_engineer_action(self.rules,engineer,building))).flatten();
        let conditional_ownership_transfer=!b.own && native_action==Some(EngineerBuildingAction::Capture);
        self.answer(ToolId::CaptureEffectQuote,e,Coverage::Partial,Some(CaptureEffectQuote{
            engineer:a,building:b,capturable:bt.capturable,repairable:bt.repairable,
            bridge_repair_hut:bt.bridge_repair_hut,native_action_evaluated,native_action,conditional_ownership_transfer,
            base_rated_power:bt.power,factory:bt.factory_type(),produce_cash_amount:bt.produce_cash_amount,
            produce_cash_delay:bt.produce_cash_delay}))
    }

    pub fn power_passenger_quote(&mut self,building:u64,passenger:Option<u64>)->Answer<PowerPassengerQuote> {
        let e=Evidence::Model;
        let obs=self.obs;
        if !self.budget.take(6){return self.answer(ToolId::PowerPassengerQuote,e,Coverage::BudgetExhausted,None);}
        let Some(a)=obs.with_l0_advisor_dummy_scope(||obs.own_actor_state(building)) else {
            return self.answer(ToolId::PowerPassengerQuote,e,Coverage::Unknown,None);
        };
        let Some(bt)=obs.object_type(self.rules,a.type_id).filter(|t|t.category==ObjectCategory::Building) else {
            return self.answer(ToolId::PowerPassengerQuote,e,Coverage::Unknown,None);
        };
        let Some((online_latch,warped_out,emp_remaining))=obs.l0_absorber_state(building) else {
            return self.answer(ToolId::PowerPassengerQuote,e,Coverage::Unknown,None);
        };
        let cargo=obs.own_cargo_facts(building);
        let extra=bt.extra_power.output();
        let absorber=bt.absorbs_passengers();
        let mut q=PowerPassengerQuote{building:a,infantry_absorb:bt.infantry_absorb,unit_absorb:bt.unit_absorb,
            extra_output_per_passenger:extra,base_rated_power:bt.power,cargo,online_latch,warped_out,emp_remaining,
            current_rated_extra:rated_absorber_extra(absorber,extra,cargo.map_or(0,|c|c.count)),
            conditional_rated_extra_after_entry:None,passenger:None,native_absorb_entry:None};
        if let Some(p)=passenger {
            let nested=obs.with_l0_advisor_dummy_scope(||self.transport_quote(p,building));
            q.passenger=nested.value;
            if nested.coverage==Coverage::BudgetExhausted {
                return self.answer(ToolId::PowerPassengerQuote,e,Coverage::BudgetExhausted,Some(q));
            }
            if absorber && q.passenger.as_ref().is_some_and(|p|can_probe(&p.passenger)
                && obs.object_type(self.rules,p.passenger.type_id).is_some_and(|ty|
                    (ty.category==ObjectCategory::Infantry && bt.infantry_absorb)
                    || (ty.category==ObjectCategory::Vehicle && bt.unit_absorb))) {
                q.native_absorb_entry=obs.with_l0_advisor_dummy_scope(||obs.l0_absorb_entry(self.rules,p,building));
            }
            if q.native_absorb_entry==Some(true) && extra>0 && q.passenger.as_ref().is_some_and(|p|
                p.native_can_enter==Some(true)&&p.cargo_member==Some(false)&&!p.linked_to_carrier) {
                q.conditional_rated_extra_after_entry=cargo.and_then(|c|c.count.checked_add(1))
                    .and_then(|n|rated_absorber_extra(true,extra,n));
            }
        }
        self.answer(ToolId::PowerPassengerQuote,e,Coverage::Partial,Some(q))
    }

    pub fn upgrade_effect_quote(&mut self,building:u64,upgrade_type:InternedId)->Answer<UpgradeEffectQuote> {
        let e=Evidence::NativeRead;
        let obs=self.obs;
        if !self.budget.take(6){return self.answer(ToolId::UpgradeEffectQuote,e,Coverage::BudgetExhausted,None);}
        let Some(a)=obs.with_l0_advisor_dummy_scope(||obs.own_actor_state(building)) else{
            return self.answer(ToolId::UpgradeEffectQuote,e,Coverage::Unknown,None);
        };
        let (Some(bt),Some(ut))=(obs.object_type(self.rules,a.type_id),obs.object_type(self.rules,upgrade_type)) else{
            return self.answer(ToolId::UpgradeEffectQuote,e,Coverage::Unknown,None);
        };
        if bt.category!=ObjectCategory::Building||ut.category!=ObjectCategory::Building{
            return self.answer(ToolId::UpgradeEffectQuote,e,Coverage::Unknown,None);
        }
        let Some((installed_count,installed_types,native_host_accepts))=obs.with_l0_advisor_dummy_scope(||obs.l0_upgrade_host(self.rules,building,ut)) else{
            return self.answer(ToolId::UpgradeEffectQuote,e,Coverage::Unknown,None);
        };
        let requested_host_type=ut.building_upgrade().host().map(str::to_owned);
        let host_type_matches=requested_host_type.as_ref().is_some_and(|name|name.eq_ignore_ascii_case(&bt.id));
        let upgrade_weapon_slots=std::array::from_fn(|i|weapon_for_index(ut,0,i as i32)
            .and_then(|record|record.weapon(self.rules)).map(|w|weapon_fact(self.rules,w)));
        self.answer(ToolId::UpgradeEffectQuote,e,Coverage::Partial,Some(UpgradeEffectQuote{
            building:a,upgrade_type,requested_host_type,host_type_matches,host_type_slots:bt.building_upgrade().slots(),
            requested_level:ut.building_upgrade().level(),installed_count,installed_types,native_host_accepts,
            upgrade_rated_power:ut.power,upgrade_cash_startup:ut.produce_cash_startup,
            upgrade_cash_amount:ut.produce_cash_amount,upgrade_cash_delay:ut.produce_cash_delay,
            authored_supers:[ut.super_weapon.clone(),ut.super_weapon2.clone()],upgrade_weapon_slots}))
    }
}

#[cfg(all(test,tests_sim_c_g))]
mod tests {
    use super::*;
    use super::super::QueryBudget;
    use crate::rules::ares_switch::read_ares_way;
    use crate::sim::arena_fixture::{clear_ground_ini,rival_arena};
    use crate::sim::control::observation::Observation;

    fn rules()->RuleSet {
        let _stock=read_ares_way(false);
        RuleSet::from_ini(&clear_ground_ini(concat!(
            "[General]\nSpyPowerBlackout=120\nSpyMoneyStealPercent=40%\n",
            "[InfantryTypes]\n0=RIDER\n1=SPYMOD\n2=ENGMOD\n",
            "[VehicleTypes]\n0=HULL\n",
            "[BuildingTypes]\n0=ABSORB\n1=POST\n2=HOST\n3=UPMOD\n4=RADMOD\n5=STOREMOD\n",
            "[RIDER]\nStrength=100\nSpeed=4\nSize=1\nOccupier=yes\nIFVMode=1\nPrimary=GunA\nOccupyWeapon=GunB\n",
            "[SPYMOD]\nStrength=100\nSpeed=5\nAgent=yes\nInfiltrate=yes\n",
            "[ENGMOD]\nStrength=100\nSpeed=4\nEngineer=yes\n",
            "[HULL]\nStrength=400\nSpeed=6\nPassengers=2\nSizeLimit=2\nGunner=yes\nTurretCount=2\nWeapon1=GunA\nWeapon2=GunB\n",
            "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
            "[ABSORB]\nStrength=500\nPower=20\nExtraPower=40\nInfantryAbsorb=yes\nPassengers=3\nSizeLimit=2\nFoundation=1x1\n",
            "[POST]\nStrength=500\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=2\nFoundation=1x1\n",
            "[HOST]\nStrength=500\nRepairable=yes\nCapturable=yes\nSpyable=yes\nUpgrades=2\nPower=100\nFoundation=1x1\n",
            "[UPMOD]\nStrength=100\nPowersUpBuilding=HOST\nPowersUpToLevel=-1\nPower=30\nProduceCashAmount=7\nProduceCashDelay=10\nFoundation=1x1\n",
            "[RADMOD]\nStrength=500\nRadar=yes\nSpyable=yes\nPower=100\nStorage=200\nFoundation=1x1\n",
            "[STOREMOD]\nStrength=500\nSpyable=yes\nStorage=200\nFactory=UnitType\nFoundation=1x1\n",
            "[GunA]\nDamage=10\nROF=30\nRange=3\nWarhead=Hit\nProjectile=Bullet\n",
            "[GunB]\nDamage=20\nROF=40\nRange=5\nWarhead=Hit\nProjectile=Bullet\n",
            "[Bullet]\nAG=yes\nInviso=yes\n[Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            "[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n"
        ))).expect("synthetic rules")
    }

    #[test]
    fn l0_07_stock_spy_effects_are_one_priority_arm() {
        let r=rules();
        let (custom,radar)=spy_mechanisms(&r,r.object("RADMOD").unwrap());
        assert!(!custom);
        assert_eq!(radar,vec![SpyMechanism::RadarReset]);
        let (_,power)=spy_mechanisms(&r,r.object("HOST").unwrap());
        assert_eq!(power,vec![SpyMechanism::PowerOutage{frames:r.general.spy_power_blackout}]);
        let (_,cash)=spy_mechanisms(&r,r.object("STOREMOD").unwrap());
        assert_eq!(cash,vec![SpyMechanism::Cash{percentage_bits:r.general.spy_money_steal_percent.bits(),ares_amount:None}]);
    }

    #[test]
    fn l0_07_ares_custom_spy_combines_without_stock_power_arm() {
        let _ares=read_ares_way(true);
        let r=RuleSet::from_ini(&clear_ground_ini(concat!(
            "[BuildingTypes]\n0=B\n[B]\nRadar=yes\nPower=100\nFactory=UnitType\n",
            "SpyEffect.Custom=yes\nSpyEffect.PowerOutageDuration=30\n",
            "SpyEffect.StolenMoneyPercentage=50%\nSpyEffect.StolenMoneyAmount=12\n",
            "SpyEffect.UnitVeterancy=yes\nSpyEffect.NavalVeterancy=yes\nSpyEffect.RevealProduction=yes\n"
        ))).unwrap();
        let (custom,arms)=spy_mechanisms(&r,r.object("B").unwrap());
        assert!(custom);
        assert_eq!(arms,vec![
            SpyMechanism::PowerOutage{frames:30},
            SpyMechanism::Cash{percentage_bits:0.5f32.to_bits(),ares_amount:Some(12)},
            SpyMechanism::Veterancy(SpyVeterancy{vehicles:true,naval:true,..Default::default()}),
            SpyMechanism::RevealProduction,
        ]);
    }

    #[test]
    fn l0_07_gunner_selector_uses_bounds_not_summed_slots() {
        let r=rules();
        let ty=r.object("HULL").unwrap();
        assert_eq!(conditional_gunner_mode(ty,1,false),Some(1));
        assert_eq!(conditional_gunner_mode(ty,-1,false),Some(0));
        assert_eq!(conditional_gunner_mode(ty,WEAPON_SLOT_COUNT as i32,false),Some(0));
        // Separate direct type-record assertion without any current weapon mutation.
        let record=weapon_for_index(ty,0,1).and_then(|record|record.weapon(&r));
        assert!(record.is_some_and(|w|w.id.eq_ignore_ascii_case("GunB")));
    }

    #[test]
    fn l0_07_absorber_arithmetic_uses_cargo_count_not_size_or_garrison() {
        assert_eq!(rated_absorber_extra(true,40,2),Some(80));
        assert_eq!(rated_absorber_extra(false,40,2),Some(0));
        assert_eq!(rated_absorber_extra(true,-40,2),Some(0));
        assert_eq!(rated_absorber_extra(true,i32::MAX,2),None);
    }

    #[test]
    fn l0_07_queries_preserve_own_native_state_and_visibility() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA701);
        sim.intern_rule_type_ids(&r);
        sim.resolve_type_handles(&r);
        let owner=sim.interner.intern("Americans");
        let hull=sim.spawn_object("HULL","Americans",10,10,0,&r).unwrap();
        let rider=sim.spawn_object("RIDER","Americans",11,10,0,&r).unwrap();
        let post=sim.spawn_object("POST","Americans",12,12,0,&r).unwrap();
        let absorber=sim.spawn_object("ABSORB","Americans",14,14,0,&r).unwrap();
        let host=sim.spawn_object("HOST","Americans",15,15,0,&r).unwrap();
        let spy=sim.spawn_object("SPYMOD","Americans",10,12,0,&r).unwrap();
        let engineer=sim.spawn_object("ENGMOD","Americans",10,13,0,&r).unwrap();
        let enemy=sim.spawn_object("HOST","Russians",20,20,0,&r).unwrap();
        let hidden=sim.spawn_object("HOST","Russians",25,25,0,&r).unwrap();
        let foreign_post=sim.spawn_object("POST","Russians",21,20,0,&r).unwrap();
        let installed=sim.interner.intern("UPMOD");
        sim.substrate.entities.get_mut(host).unwrap()
            .set_building_upgrades_for_test(1,[Some(installed),None,None]);
        let carried=sim.spawn_object_limbo_at_height("RIDER","Americans",14,14,0,0,&r).unwrap();
        sim.substrate.entities.get_mut(absorber).unwrap().passenger_role_mut_for_test()
            .cargo_mut().unwrap().board_forced_chain(&[(carried,1.0)]);
        sim.substrate.entities.get_mut(carried).unwrap().set_passenger_role_for_test(
            crate::sim::passenger::PassengerRole::boarded_for_test(absorber,true));
        sim.fog=crate::sim::vision::FogState::new(32,32);
        for (x,y) in [(10,10),(11,10),(12,12),(14,14),(15,15),(10,12),(10,13),(20,20),(21,20)] {
            sim.fog.mark_visible_for_owner(owner,x,y);
        }
        let obs=Observation::new(&sim,owner);
        let expected_capture=obs.with_l0_advisor_dummy_scope(||sim.engineer_building_action(engineer,enemy,&r));
        let expected_spy=obs.with_l0_advisor_dummy_scope(||sim.infiltrator_building_action(spy,enemy,&r));
        let before=sim.state_hash();
        let dummy=sim.resolved_terrain().unwrap().shared_cell_dummy();
        let words=dummy.state_words();
        let _guard=dummy.guard_canonical_writes();
        let mut q=Query::new(&obs,&r,QueryBudget::new(256));

        let combo=q.combination_quote(rider,hull).value.unwrap();
        let gunner=combo.gunner_mode.unwrap();
        assert_eq!(gunner.authored_passenger_mode,1);
        assert_eq!(gunner.conditional_weapon_number,Some(1));
        assert_eq!(gunner.current_weapon_number,0);
        assert_eq!(combo.transport.cargo_member,Some(false));

        let g=q.garrison_effect_quote(rider,post).value.unwrap();
        assert_eq!(g.garrison.own_occupant_count,Some(0));
        if !r.ra2() {
            assert_eq!(g.source,GarrisonWeaponSource::YRInfantryRecord);
            assert!(g.conditional_occupant_weapon.as_ref().is_some_and(|w|w.id.eq_ignore_ascii_case("GunB")));
        }
        let fg=q.garrison_effect_quote(rider,foreign_post).value.unwrap();
        assert_eq!(fg.garrison.own_occupant_count,None);
        assert_eq!(fg.garrison.own_occupant_member,None);

        let sp=q.infiltration_effect_quote(spy,enemy).value.unwrap();
        if sp.native_entrance.is_some(){assert_eq!(sp.native_entrance,Some(expected_spy));}
        assert_eq!(sp.conditional_mechanisms,vec![SpyMechanism::PowerOutage{frames:r.general.spy_power_blackout}]);
        let cap=q.capture_effect_quote(engineer,enemy).value.unwrap();
        if cap.native_action_evaluated{assert_eq!(cap.native_action,expected_capture);}
        assert_eq!(cap.conditional_ownership_transfer,cap.native_action==Some(EngineerBuildingAction::Capture));

        let power=q.power_passenger_quote(absorber,Some(carried)).value.unwrap();
        assert_eq!(power.current_rated_extra,Some(40));
        assert_eq!(power.conditional_rated_extra_after_entry,None);
        assert_eq!(power.passenger.unwrap().cargo_member,Some(true));

        let up=q.upgrade_effect_quote(host,installed).value.unwrap();
        assert_eq!(up.installed_count,1);
        assert_eq!(up.installed_types,[Some(installed),None,None]);
        assert_eq!(up.native_host_accepts,crate::sim::building_upgrades::can_install_building_upgrade(
            sim.entities(),sim.interner(),host,r.object("UPMOD").unwrap(),owner,&r));
        assert_eq!(up.upgrade_rated_power,30);
        assert!(q.upgrade_effect_quote(enemy,installed).value.is_none());
        assert!(q.power_passenger_quote(enemy,None).value.is_none());
        assert!(q.infiltration_effect_quote(spy,hidden).value.is_none());
        assert!(q.capture_effect_quote(engineer,hidden).value.is_none());
        assert!(q.combination_quote(rider,enemy).value.is_none());
        assert_eq!(dummy.state_words(),words);
        assert_eq!(sim.state_hash(),before);
    }

    #[test]
    fn l0_07_budget_exhaustion_keeps_all_tool_identity() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA702);
        let owner=sim.interner.intern("Americans");
        let ty=sim.interner.intern("UPMOD");
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&r,QueryBudget::new(0));
        macro_rules! exhausted {($id:ident,$call:expr)=>{{
            let a=$call;
            assert_eq!(a.tool,ToolId::$id);
            assert_eq!(a.coverage,Coverage::BudgetExhausted);
            assert!(a.value.is_none());
        }};}
        exhausted!(CombinationQuote,q.combination_quote(1,2));
        exhausted!(GarrisonEffectQuote,q.garrison_effect_quote(1,2));
        exhausted!(InfiltrationEffectQuote,q.infiltration_effect_quote(1,2));
        exhausted!(CaptureEffectQuote,q.capture_effect_quote(1,2));
        exhausted!(PowerPassengerQuote,q.power_passenger_quote(1,None));
        exhausted!(UpgradeEffectQuote,q.upgrade_effect_quote(1,ty));
        assert_eq!(q.remaining(),0);
    }
}
