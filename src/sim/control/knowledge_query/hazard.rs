//! L0-03: current hazard source/effect evidence, not a danger field.
//! No simulation mutation, global source scan, future damage integration,
//! target selection or persistent cache. Caller supplies candidate IDs.

use super::{Answer, Coverage, Evidence, Query, ToolId};
use crate::rules::combat_capability::{WeaponEffect, WeaponMatch, weapon_effect};
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::control::observation::CurrentContact;
pub use crate::sim::control::observation::{ControlManagerFacts, EffectState, RadiationAt};

/// Actual exposed slot's processed weapon, not an assertion it is selected
/// against any target, ready, in range, or able to damage a particular armor.
/// Numeric damage is authored weapon damage (e.g. mind-control can use this
/// field for capacity); it is not always HP. Range keeps native sentinels.
#[derive(Debug, Clone)]
pub struct WeaponHazard {
    pub slot: usize,
    pub weapon_id: String,
    pub warhead_id: Option<String>,
    pub effect: WeaponEffect,
    pub damage: i32,
    pub burst: i32,
    pub rof: i32,
    pub range_leptons: i32,
    pub minimum_range_leptons: i32,
    /// Authored projectile AA/AG flags; None means unresolved projectile.
    /// These are NOT target selection, altitude/underwater or hit admission.
    pub aa: Option<bool>,
    pub ag: Option<bool>,
    pub ambient_damage: i32,
    pub area_fire: bool,
    /// Raw authored impact spread, not a guaranteed footprint or damage.
    pub cell_spread: Option<f64>,
    pub percent_at_max: Option<f64>,
    pub rad_level: i32,
    pub radiation_warhead: Option<bool>,
    pub rad_type: Option<String>,
    /// Independent authored flags, not mutually exclusive with effect or
    /// with each other. Extensions/receiver gates can change applicability.
    pub warhead_flags: Option<WarheadHazardFlags>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WarheadHazardFlags {
    pub mind_control: bool,
    pub temporal: bool,
    pub parasite: bool,
    pub locomotor: bool,
    pub bomb: bool,
    pub bomb_disarm: bool,
    pub psychedelic: bool,
    pub psychic_damage: bool,
    pub delay_kill: bool,
    pub affects_allies: bool,
    pub affects_owner: Option<bool>,
    pub affects_enemies: bool,
}

fn weapon_facts(rules:&RuleSet, slot:usize, weapon:&WeaponType)->WeaponHazard {
    let head=rules.weapon_warhead(weapon);
    let projectile=rules.weapon_projectile(weapon);
    WeaponHazard {
        slot, weapon_id:weapon.id.clone(), warhead_id:head.map(|h|h.id.clone()),
        effect:weapon_effect(rules,weapon), damage:weapon.damage, burst:weapon.burst,
        rof:weapon.rof, range_leptons:weapon.range_leptons,
        minimum_range_leptons:weapon.minimum_range_leptons,
        aa:projectile.map(|p|p.aa), ag:projectile.map(|p|p.ag),
        ambient_damage:weapon.ambient_damage, area_fire:weapon.area_fire,
        cell_spread:head.map(|h|h.cell_spread_f64),
        percent_at_max:head.map(|h|h.percent_at_max_f64),
        rad_level:weapon.rad_level, radiation_warhead:head.map(|h|h.radiation),
        rad_type:weapon.rad_type.clone(),
        warhead_flags:head.map(|h|WarheadHazardFlags{
            mind_control:h.mind_control,temporal:h.temporal,parasite:h.parasite,
            locomotor:h.is_locomotor,bomb:h.ivan_bomb,bomb_disarm:h.bomb_disarm,
            psychedelic:h.psychedelic,psychic_damage:h.psychic_damage,
            delay_kill:h.causes_delay_kill,affects_allies:h.affects_allies,
            affects_owner:h.affects_owner,affects_enemies:h.affects_enemies,
        }),
    }
}

// Same exposed-slot enumeration as L0 effective_weapons. Neither authored
// modes nor returned records are a count of independent simultaneous guns.
fn slot_count(ty:&ObjectType)->usize {
    if ty.gunner {1} else {
        ty.weapon_mode_count().max(if ty.category==ObjectCategory::Building {2}else{0})
    }
}

/// Some sources can act via other native owners not resolved by the slot
/// list. Preserve these facts even if there are no direct weapon records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComplexHazardModes {
    pub gunner: bool,
    pub open_topped: bool,
    pub bunker: bool,
    pub occupation_fire: bool,
    pub deploy_fire: bool,
    pub spawns: bool,
    pub naval: bool,
    pub c4: bool,
    pub explodes: bool,
}

impl ComplexHazardModes {
    fn of(ty:&ObjectType)->Self {
        Self {gunner:ty.gunner,open_topped:ty.open_topped,bunker:ty.bunker,
            occupation_fire:ty.can_occupy_fire,deploy_fire:ty.deploy_fire,
            spawns:ty.spawns.is_some(),naval:ty.naval,c4:ty.c4,explodes:ty.explodes}
    }
}

/// One current contact. Foreign private cooldowns, ammunition, controller
/// capacity, hidden passengers, stored targets and memory are not read here.
#[derive(Debug, Clone)]
pub struct HazardSource {
    pub contact: CurrentContact,
    pub category: ObjectCategory,
    pub hostile: bool,
    /// Existing observed hostile-building power predicate only. None for
    /// other sources; false does not prove safety from every mechanism.
    pub hostile_building_operational: Option<bool>,
    pub complex: ComplexHazardModes,
    pub slot_count: usize,
    pub inspected_slots: usize,
    pub weapons: Vec<WeaponHazard>,
}

/// Caller-supplied candidates in input order; repeated IDs are inspected
/// at most once per invocation (charged before deduplication). Unknown
/// candidates never distinguish hidden, dead, unresolved, and absent.
/// A partial final source may be present on exhaustion; next_candidate
/// points to the first unfinished input index, which must be retried in full.
#[derive(Debug, Clone, Default)]
pub struct HazardSourcePage {
    pub sources: Vec<HazardSource>,
    pub unknown_candidates: usize,
    pub completed_candidates: usize,
    pub next_candidate: Option<usize>,
}

/// Conditional ordinary-component model for ONE actual slot and current
/// contact. Separate native immunity evidence is own-only; a special effect
/// never becomes HP or proof of eligibility in this quote.
#[derive(Debug, Clone)]
pub struct WeaponEffectQuote {
    pub source: CurrentContact,
    pub target: CurrentContact,
    pub weapon: WeaponHazard,
    /// Native high-flight predicate on an isolated cell query; not exact
    /// altitude or the whole native AA/AG targeting gate.
    pub target_high_flying: Option<bool>,
    /// The ordinary weapon/armor model uses that flight fact. None if the
    /// flight predicate was unavailable; not zero damage.
    pub ordinary_match: Option<WeaponMatch>,
    pub target_control_immune: Option<bool>,
}

impl<'a,'world> Query<'a,'world> {
    /// Bounded read of known candidate objects (e.g. from existing spatial
    /// indexes or current-contact projection). Not a world scan or an
    /// exhaustive list of threats within any radius.
    pub fn hazard_sources(&mut self,candidates:&[u64])->Answer<HazardSourcePage> {
        let e=Evidence::NativeRead;
        let mut page=HazardSourcePage::default();
        let mut seen=std::collections::BTreeSet::new();
        for (index,&actor) in candidates.iter().enumerate() {
            // Contact, type and relation/operational evidence, charged before
            // any lookup (even duplicates and unknown IDs).
            if !self.budget.take(3) {
                page.next_candidate=Some(index);
                return self.answer(ToolId::HazardSources,e,Coverage::BudgetExhausted,Some(page));
            }
            if !seen.insert(actor) {
                page.completed_candidates+=1;
                continue;
            }
            let Some(contact)=self.obs.current_contact(self.rules,actor) else {
                page.unknown_candidates+=1;
                page.completed_candidates+=1;
                continue;
            };
            let Some(ty)=self.obs.object_type(self.rules,contact.type_id) else {
                page.unknown_candidates+=1;
                page.completed_candidates+=1;
                continue;
            };
            let hostile=self.obs.is_hostile(actor);
            let mut source=HazardSource {contact,category:ty.category,hostile,
                hostile_building_operational:(hostile && ty.category==ObjectCategory::Building)
                    .then(||self.obs.visible_enemy_building_operational(self.rules,actor)),
                complex:ComplexHazardModes::of(ty),slot_count:slot_count(ty),
                inspected_slots:0,weapons:Vec::new()};
            for slot in 0..source.slot_count {
                if !self.budget.take(1) {
                    page.sources.push(source);
                    page.next_candidate=Some(index);
                    return self.answer(ToolId::HazardSources,e,Coverage::BudgetExhausted,Some(page));
                }
                source.inspected_slots+=1;
                if let Some(w)=self.obs.observed_actor_weapon(self.rules,actor,slot) {
                    source.weapons.push(weapon_facts(self.rules,slot,w));
                }
            }
            page.sources.push(source);
            page.completed_candidates+=1;
        }
        // Complete iteration is not complete hazard knowledge. Even an empty
        // input or all empty slot lists must never mean the region is safe.
        self.answer(ToolId::HazardSources,e,Coverage::Partial,Some(page))
    }

    /// Reuse the ordinary weapon/armor model, one selected input slot only.
    /// One side must be owned and both must be legally current contacts.
    /// No fire predicate, distance, splash, falloff, state mutation, or
    /// guarantee of damage/control/parasite attachment.
    pub fn weapon_effect_against(&mut self,actor:u64,slot:usize,target:u64)
        ->Answer<WeaponEffectQuote> {
        let e=Evidence::Model;
        if !self.budget.take(6) {
            return self.answer(ToolId::WeaponEffectAgainst,e,Coverage::BudgetExhausted,None);
        }
        let (Some(source),Some(victim))=(self.obs.current_contact(self.rules,actor),
            self.obs.current_contact(self.rules,target)) else {
            return self.answer(ToolId::WeaponEffectAgainst,e,Coverage::Unknown,None);
        };
        if !source.own && !victim.own {
            return self.answer(ToolId::WeaponEffectAgainst,e,Coverage::Unknown,None);
        }
        let (Some(firer),Some(ty))=(self.obs.object_type(self.rules,source.type_id),
            self.obs.object_type(self.rules,victim.type_id)) else {
            return self.answer(ToolId::WeaponEffectAgainst,e,Coverage::Unknown,None);
        };
        if slot>=slot_count(firer) {
            return self.answer(ToolId::WeaponEffectAgainst,e,Coverage::Unknown,None);
        }
        let Some(w)=self.obs.observed_actor_weapon(self.rules,actor,slot) else {
            return self.answer(ToolId::WeaponEffectAgainst,e,Coverage::Unknown,None);
        };
        let target_high_flying=self.obs.observed_high_flying(self.rules,target);
        let quote=WeaponEffectQuote{source,target:victim,weapon:weapon_facts(self.rules,slot,w),
            target_high_flying,ordinary_match:target_high_flying.map(|high|
                self.obs.cached_weapon_match(self.rules,w,ty,high)),
            target_control_immune:victim.own.then(||self.obs.own_control_immune(self.rules,target))};
        self.answer(ToolId::WeaponEffectAgainst,e,Coverage::Partial,Some(quote))
    }

    /// Actual retained native level in one currently visible in-playfield
    /// cell. Not a prediction from a radiation weapon's authored RadLevel.
    pub fn radiation_at(&mut self,cell:(u16,u16))->Answer<RadiationAt> {
        let e=Evidence::NativeRead;
        if !self.budget.take(1) {
            return self.answer(ToolId::RadiationAt,e,Coverage::BudgetExhausted,None);
        }
        let value=self.obs.visible_radiation_at(self.rules,cell);
        let coverage=if value.is_some(){Coverage::Complete}else{Coverage::Unknown};
        self.answer(ToolId::RadiationAt,e,coverage,value)
    }

    /// Only own instance's retained effect state (including limbo): no
    /// following controller, parasite, temporal or bomb pointers into fog.
    pub fn effect_state(&mut self,actor:u64)->Answer<EffectState> {
        let e=Evidence::NativeRead;
        if !self.budget.take(4) {
            return self.answer(ToolId::EffectState,e,Coverage::BudgetExhausted,None);
        }
        let value=self.obs.own_effect_state(self.rules,actor);
        let coverage=if value.is_some(){Coverage::Partial}else{Coverage::Unknown};
        self.answer(ToolId::EffectState,e,coverage,value)
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use super::super::QueryBudget;
    use crate::sim::arena_fixture::{clear_ground_ini,rival_arena};
    use crate::sim::control::observation::Observation;

    fn test_rules()->RuleSet {
        RuleSet::from_ini(&clear_ground_ini(concat!(
            "[VehicleTypes]\n0=LOW\n1=HIGH\n2=CONTROL\n",
            "[LOW]\nStrength=400\nArmor=light\nSpeed=5\nPrimary=WeakGun\n",
            "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
            "[HIGH]\nStrength=400\nArmor=light\nSpeed=5\nPrimary=StrongGun\n",
            "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
            "[CONTROL]\nStrength=400\nArmor=light\nSpeed=5\nPrimary=ControlGun\n",
            "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
            "[WeakGun]\nDamage=20\nROF=30\nRange=6\nWarhead=Hit\nProjectile=GroundShot\n",
            "[StrongGun]\nDamage=100\nROF=30\nRange=6\nWarhead=Splash\nProjectile=AllShot\nRadLevel=60\n",
            "[ControlGun]\nDamage=2\nROF=30\nRange=6\nWarhead=ControlHead\nProjectile=GroundShot\n",
            "[GroundShot]\nAG=yes\nAA=no\nInviso=yes\n",
            "[AllShot]\nAG=yes\nAA=yes\nInviso=yes\n",
            "[Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            "[Splash]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nCellSpread=2\nRadiation=yes\n",
            "[ControlHead]\nMindControl=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            "[Radiation]\nRadDurationMultiple=1\nRadApplicationDelay=16\nRadLevelMax=500\nRadLevelDelay=90\nRadLevelFactor=.2\nRadSiteWarhead=Splash\n"
        ))).expect("synthetic rules")
    }

    #[test]
    fn l0_03_hazard_source_modes_and_pair_model_are_distinct() {
        let rules=test_rules();
        let mut sim=rival_arena(&rules,0xA303);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let own=sim.spawn_object("LOW","Americans",10,10,255,&rules).unwrap();
        let low=sim.spawn_object("LOW","Russians",11,10,255,&rules).unwrap();
        let high=sim.spawn_object("HIGH","Russians",12,10,255,&rules).unwrap();
        let control=sim.spawn_object("CONTROL","Russians",13,10,255,&rules).unwrap();
        let hidden=sim.spawn_object("HIGH","Russians",24,24,255,&rules).unwrap();
        let cloaked=sim.spawn_object("HIGH","Russians",14,10,255,&rules).unwrap();
        {
            let entity=sim.substrate.entities.get_mut(cloaked).unwrap();
            entity.set_cloak_for_test(Some(Box::new(crate::sim::cloak_disguise::CloakRuntime::new(0))));
            entity.cloak_mut_for_test().unwrap().set_state_for_test(2);
        }
        sim.fog=crate::sim::vision::FogState::new(32,32);
        for x in 10..=14 {sim.fog.mark_visible_for_owner(owner,x,10);}
        let before=sim.state_hash();
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(1024));
        let answer=q.hazard_sources(&[low,high,control,hidden,cloaked,u64::MAX,low]);
        assert_eq!(answer.coverage,Coverage::Partial);
        let page=answer.value.unwrap();
        assert_eq!(page.completed_candidates,7);
        assert_eq!(page.unknown_candidates,3);
        assert_eq!(page.next_candidate,None);
        assert_eq!(page.sources.iter().map(|r|r.contact.actor).collect::<Vec<_>>(),vec![low,high,control]);
        assert!(page.sources.iter().all(|r|r.hostile && r.inspected_slots==r.slot_count));
        let weak=&page.sources[0].weapons[0];
        let strong=&page.sources[1].weapons[0];
        let mc=&page.sources[2].weapons[0];
        assert_eq!((weak.aa,weak.ag),(Some(false),Some(true)));
        assert_eq!((strong.aa,strong.ag),(Some(true),Some(true)));
        assert_eq!(strong.cell_spread,Some(2.0));
        assert_eq!(strong.rad_level,60);
        assert_eq!(strong.radiation_warhead,Some(true));
        assert_eq!(mc.effect,WeaponEffect::MindControl);
        assert!(mc.warhead_flags.unwrap().mind_control);
        let a=q.weapon_effect_against(low,0,own).value.unwrap();
        let b=q.weapon_effect_against(high,0,own).value.unwrap();
        let (Some(WeaponMatch::Direct(a)),Some(WeaponMatch::Direct(b)))=(a.ordinary_match,b.ordinary_match)
            else {panic!("ordinary component should be modeled")};
        assert!(b.volley_milli>a.volley_milli);
        let c=q.weapon_effect_against(control,0,own).value.unwrap();
        assert_eq!(c.ordinary_match,Some(WeaponMatch::Unmodeled(WeaponEffect::MindControl)));
        assert_eq!(c.target_high_flying,Some(false));
        assert!(q.weapon_effect_against(hidden,0,own).value.is_none());
        assert!(q.weapon_effect_against(cloaked,0,own).value.is_none());
        assert!(q.weapon_effect_against(low,0,high).value.is_none());
        assert!(q.weapon_effect_against(low,usize::MAX,own).value.is_none());
        assert_eq!(sim.state_hash(),before);
    }

    #[test]
    fn l0_03_hazard_budget_preserves_unfinished_source_and_empty_is_partial() {
        let rules=test_rules();
        let mut sim=rival_arena(&rules,0xA304);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let actor=sim.spawn_object("LOW","Americans",10,10,255,&rules).unwrap();
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(3));
        assert_eq!(q.hazard_sources(&[]).coverage,Coverage::Partial);
        let exhausted=q.hazard_sources(&[actor]);
        assert_eq!(exhausted.coverage,Coverage::BudgetExhausted);
        let page=exhausted.value.unwrap();
        assert_eq!(page.completed_candidates,0);
        assert_eq!(page.next_candidate,Some(0));
        assert_eq!(page.sources.len(),1);
        assert_eq!(page.sources[0].inspected_slots,0);
        assert!(page.sources[0].slot_count>0);
        assert_eq!(q.remaining(),0);
        assert_eq!(q.effect_state(actor).coverage,Coverage::BudgetExhausted);
        assert_eq!(q.radiation_at((10,10)).coverage,Coverage::BudgetExhausted);
        assert_eq!(q.weapon_effect_against(actor,0,actor).coverage,Coverage::BudgetExhausted);
    }

    #[test]
    fn l0_03_radiation_and_own_effect_facts_respect_fog() {
        let rules=test_rules();
        let mut sim=rival_arena(&rules,0xA305);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let actor=sim.spawn_object("LOW","Americans",10,10,255,&rules).unwrap();
        let enemy=sim.spawn_object("LOW","Russians",20,20,255,&rules).unwrap();
        {
            let entity=sim.substrate.entities.get_mut(actor).unwrap();
            entity.berserk_mut().start(25);
            entity.attachments_mut().emp_mut().run_for(13);
            entity.install_capture_manager(Box::new(
                crate::sim::capture_manager_state::CaptureManagerState::constructed(2,false)));
        }
        for (rx,ry) in [(10,10),(25,25)] {
            sim.apply_radiation_detonation_for_test(crate::sim::radiation::RadDetonation{
                rx,ry,rad_level:80,spread:2,rad_type:None,firing_house:None,invoker:None,
            },"TEMPERATE",&rules);
        }
        sim.fog=crate::sim::vision::FogState::new(32,32);
        for (x,y) in [(10,10),(20,20),(16,16)] {sim.fog.mark_visible_for_owner(owner,x,y);}
        let before=sim.state_hash();
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(32));
        let rad=q.radiation_at((10,10)).value.expect("visible retained radiation");
        assert!(rad.raw_level>0.0);
        assert_eq!(rad.raw_level,sim.radiation().cell_level((10,10)));
        if rules.phobos() {assert_eq!(rad.stock_clamped_level,None);}
        else {assert_eq!(rad.stock_clamped_level,
            Some(sim.radiation().damaging_level((10,10),rules.radiation.level_max)));}
        assert!(sim.radiation().cell_level((25,25))>0.0);
        assert_eq!(q.radiation_at((25,25)).coverage,Coverage::Unknown);
        assert_eq!(q.radiation_at((16,16)).value.unwrap().raw_level,0.0);
        let state=q.effect_state(actor).value.unwrap();
        assert_eq!(state.cell,Some((10,10)));
        assert!(state.berserk_active);
        assert_eq!(state.berserk_timer,25);
        assert_eq!(state.emp_remaining,13);
        assert_eq!(state.controller,Some(ControlManagerFacts{node_count:0,max_control:2,infinite:false}));
        assert!(q.effect_state(enemy).value.is_none()); // even visibly foreign
        assert!(q.effect_state(u64::MAX).value.is_none());
        assert_eq!(sim.state_hash(),before);
    }
}
