//! L0-05: role/space and aircraft composition advisors.
//! A template is a set of optional spatial relationships, not an order,
//! fixed build list, reservation, or universally optimal base layout.
//! Inputs bound the search; output retains rejected/unknown candidates.
use super::{
    ActionCheck, ActorState, AdmissionQuote, Answer, Coverage, EffectiveWeapons, Evidence, Query,
    ServiceCheck, ServiceQuote, ToolId, WeaponCycle,
};
use crate::rules::object_type::{BuildCategory, FactoryType, ObjectCategory, ObjectType};
use crate::sim::control::observation::CurrentContact;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseRole {
    Core,
    Power,
    ResourceDelivery,
    EconomySupport,
    Production,
    Defense,
    Service,
    Technology,
    Utility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpatialRelation {
    ProtectInterior,
    NearObservedResources,
    PreserveAccess,
    CoverApproaches,
    SeparateVulnerableFacilities,
    Flexible,
}

/// Standard role -> composition suggestions. The caller supplies priorities;
/// e.g. a combined power/defense structure may legitimately serve either role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoleTemplate {
    pub role: BaseRole,
    pub relations: &'static [SpatialRelation],
}

pub const BASE_TEMPLATE: &[RoleTemplate] = &[
    RoleTemplate { role: BaseRole::Core, relations: &[SpatialRelation::ProtectInterior, SpatialRelation::PreserveAccess] },
    RoleTemplate { role: BaseRole::Power, relations: &[SpatialRelation::ProtectInterior, SpatialRelation::SeparateVulnerableFacilities] },
    RoleTemplate { role: BaseRole::ResourceDelivery, relations: &[SpatialRelation::NearObservedResources, SpatialRelation::PreserveAccess] },
    RoleTemplate { role: BaseRole::EconomySupport, relations: &[SpatialRelation::ProtectInterior, SpatialRelation::Flexible] },
    RoleTemplate { role: BaseRole::Production, relations: &[SpatialRelation::ProtectInterior, SpatialRelation::PreserveAccess] },
    RoleTemplate { role: BaseRole::Defense, relations: &[SpatialRelation::CoverApproaches, SpatialRelation::PreserveAccess] },
    RoleTemplate { role: BaseRole::Service, relations: &[SpatialRelation::PreserveAccess, SpatialRelation::ProtectInterior] },
    RoleTemplate { role: BaseRole::Technology, relations: &[SpatialRelation::ProtectInterior, SpatialRelation::SeparateVulnerableFacilities] },
    RoleTemplate { role: BaseRole::Utility, relations: &[SpatialRelation::Flexible] },
];

/// Processed type evidence, independent of the seat's current CanBuild.
/// Raw flags document why a candidate was recognized, not that it is active.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildingRoleProfile {
    pub roles: Vec<BaseRole>,
    pub foundation: (u16,u16),
    pub bib: bool,
    pub base_normal: bool,
    pub adjacent: i32,
    pub power: i32,
    pub construction_yard: bool,
    pub build_category: Option<BuildCategory>,
    pub factory_rtti: i32,
    pub factory: Option<FactoryType>,
    pub naval: bool,
    pub refinery: bool,
    pub resource_destination: bool,
    pub dock_unload: bool,
    pub produce_cash_amount: i32,
    pub produce_cash_delay: i32,
    pub ore_purifier: bool,
    pub factory_plant: bool,
    pub is_base_defense: bool,
    pub occupation_fire: bool,
    pub configured_weapon: bool,
    pub unit_repair: bool,
    pub bunker: bool,
    pub wall: bool,
    pub armory: bool,
    pub grinding: bool,
    pub infantry_gain_self_heal: i32,
    pub units_gain_self_heal: i32,
    pub number_of_docks: i32,
    pub radar: bool,
    pub spy_sat: bool,
    pub gap_generator: bool,
    pub has_superweapon: bool,
    pub explodes: bool,
}

fn building_profile(ty: &ObjectType) -> BuildingRoleProfile {
    use BaseRole::*;
    let mut roles = Vec::new();
    let factory = ty.factory_type();
    let configured_weapon = (0..ty.weapon_mode_count())
        .any(|n| ty.weapon_at(n).is_some() || ty.elite_weapon_at(n).is_some());
    if ty.construction_yard || factory == Some(FactoryType::BuildingType) { roles.push(Core); }
    if ty.power > 0 { roles.push(Power); }
    if ty.refinery || ty.resource_destination || ty.dock_unload { roles.push(ResourceDelivery); }
    if ty.produce_cash_amount > 0 || ty.ore_purifier || ty.factory_plant { roles.push(EconomySupport); }
    if factory.is_some_and(|f| f != FactoryType::BuildingType) { roles.push(Production); }
    if ty.is_base_defense || ty.can_occupy_fire || ty.bunker || ty.wall
        || (configured_weapon && ty.build_cat == Some(BuildCategory::Combat)) { roles.push(Defense); }
    if ty.unit_repair || ty.number_of_docks > 0 || ty.armory() || ty.grinding
        || ty.infantry_gain_self_heal > 0 || ty.units_gain_self_heal > 0 { roles.push(Service); }
    if ty.radar || ty.spy_sat || ty.super_weapon.is_some() || ty.super_weapon2.is_some()
        || ty.gap_generator || ty.build_cat == Some(BuildCategory::Tech) { roles.push(Technology); }
    if roles.is_empty() { roles.push(Utility); }
    BuildingRoleProfile {
        roles, foundation: ty.foundation.dimensions(), bib: ty.bib, base_normal: ty.base_normal,
        adjacent: ty.adjacent, power: ty.power, construction_yard: ty.construction_yard, build_category: ty.build_cat,
        factory_rtti: ty.factory_rtti(), factory, naval: ty.naval, refinery: ty.refinery,
        resource_destination: ty.resource_destination, dock_unload: ty.dock_unload,
        produce_cash_amount: ty.produce_cash_amount, produce_cash_delay: ty.produce_cash_delay,
        ore_purifier: ty.ore_purifier, factory_plant: ty.factory_plant,
        is_base_defense: ty.is_base_defense, occupation_fire: ty.can_occupy_fire,
        configured_weapon, unit_repair: ty.unit_repair, bunker: ty.bunker, wall: ty.wall,
        armory: ty.armory(), grinding: ty.grinding, infantry_gain_self_heal: ty.infantry_gain_self_heal,
        units_gain_self_heal: ty.units_gain_self_heal, number_of_docks: ty.number_of_docks,
        radar: ty.radar, spy_sat: ty.spy_sat, gap_generator: ty.gap_generator,
        has_superweapon: ty.super_weapon.is_some() || ty.super_weapon2.is_some(), explodes: ty.explodes,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildingCandidate {
    Building(BuildingRoleProfile),
    NotBuilding,
    UnknownType,
}

#[derive(Debug, Clone)]
pub struct TemplateCandidate {
    pub type_id: InternedId,
    pub candidate: BuildingCandidate,
}

#[derive(Debug, Clone)]
pub struct BaseTemplatePage {
    pub template: &'static [RoleTemplate],
    pub candidates: Vec<TemplateCandidate>,
    /// Offset into the same caller-supplied ordered type list.
    pub next: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteReference {
    OwnStructure(u64),
    OwnCore(u64),
    HostileContact(u64),
    VisibleOre((u16,u16)),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteReferenceFact {
    pub reference: SiteReference,
    /// Only legally current own/hostile/ore positions; None includes hidden
    /// and stale objects, non-ore cells and unsupported evidence.
    pub cell: Option<(u16,u16)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteAdvice {
    pub cell: (u16,u16),
    /// The existing native placement gate, not a final build order.
    pub admits: Option<bool>,
    /// Origin-to-reference Chebyshev distances (cells), not travel lengths,
    /// attack range, coverage, path width, or a guarantee of safe placement.
    pub nearest_own_structure_cells: Option<u16>,
    pub nearest_own_core_cells: Option<u16>,
    pub nearest_hostile_cells: Option<u16>,
    pub nearest_observed_ore_cells: Option<u16>,
}

#[derive(Debug, Clone)]
pub struct BuildingSitePage {
    pub profile: BuildingRoleProfile,
    pub references: Vec<SiteReferenceFact>,
    pub sites: Vec<SiteAdvice>,
    /// Offset into the same candidate list. Keep references/stamp with page.
    pub next: Option<usize>,
}

fn cell_distance(a: (u16,u16), b: (u16,u16)) -> u16 {
    a.0.abs_diff(b.0).max(a.1.abs_diff(b.1))
}

fn min_distance(old: &mut Option<u16>, distance: u16) {
    *old = Some(old.map_or(distance, |previous| previous.min(distance)));
}

fn site_advice(cell: (u16,u16), admits: Option<bool>, refs: &[SiteReferenceFact]) -> SiteAdvice {
    let mut site = SiteAdvice { cell, admits, nearest_own_structure_cells: None,
        nearest_own_core_cells: None, nearest_hostile_cells: None, nearest_observed_ore_cells: None };
    for reference in refs {
        let Some(at) = reference.cell else { continue; };
        let output = match reference.reference {
            SiteReference::OwnStructure(_) => &mut site.nearest_own_structure_cells,
            SiteReference::OwnCore(_) => &mut site.nearest_own_core_cells,
            SiteReference::HostileContact(_) => &mut site.nearest_hostile_cells,
            SiteReference::VisibleOre(_) => &mut site.nearest_observed_ore_cells,
        };
        min_distance(output, cell_distance(cell, at));
    }
    site
}

#[derive(Debug, Clone)]
pub struct AirDockCandidate {
    pub site: u64,
    /// Explicit service evidence, including retained dock / radio link.
    /// None is unknown; not an incompatible or occupied pad finding.
    pub service: Option<ServiceQuote>,
    /// Physical live structure (not construction or Selling); None unknown.
    /// Even true does not prove power, free pad, or operational service.
    pub live_completed_structure: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct AirSortieAdvice {
    pub actor: ActorState,
    pub target: Option<CurrentContact>,
    pub airport_bound: bool,
    pub type_ammo: i32,
    pub reload: i32,
    pub has_configured_dock_types: bool,
    pub cycle: Option<WeaponCycle>,
    pub weapons: Option<EffectiveWeapons>,
    pub weapon_coverage: Option<Coverage>,
    pub fire_admission: Option<AdmissionQuote>,
    pub docks: Vec<AirDockCandidate>,
    pub next_dock: Option<usize>,
}

impl<'a,'world> Query<'a,'world> {
    /// Standard relationship template and roles for ALL inspected types.
    /// No type-name/faction assumptions, type availability or hidden world scan.
    pub fn base_template(&mut self, types: &[InternedId], offset: usize) -> Answer<BaseTemplatePage> {
        let e = Evidence::ResolvedRules;
        if offset > types.len() { return self.answer(ToolId::BaseTemplate,e,Coverage::Unknown,None); }
        let mut page = BaseTemplatePage {template: BASE_TEMPLATE, candidates: Vec::new(), next: None};
        let mut partial = false;
        for (i,&type_id) in types.iter().enumerate().skip(offset) {
            if !self.budget.take(1) {
                page.next=Some(i);
                return self.answer(ToolId::BaseTemplate,e,Coverage::BudgetExhausted,Some(page));
            }
            let candidate = match self.obs.object_type(self.rules,type_id) {
                None => { partial=true; BuildingCandidate::UnknownType }
                Some(ty) if ty.category != ObjectCategory::Building => BuildingCandidate::NotBuilding,
                Some(ty) => {
                    if !self.budget.take(ty.weapon_mode_count()) {
                        page.next=Some(i);
                        return self.answer(ToolId::BaseTemplate,e,Coverage::BudgetExhausted,Some(page));
                    }
                    BuildingCandidate::Building(building_profile(ty))
                }
            };
            page.candidates.push(TemplateCandidate{type_id,candidate});
        }
        self.answer(ToolId::BaseTemplate,e,if partial {Coverage::Partial}else{Coverage::Complete},Some(page))
    }

    /// Evaluate caller-provided candidate origins, not a global site search.
    /// References are resolved once per page; no ranking or candidate removal.
    pub fn building_site_advice(&mut self, type_id: InternedId, candidates: &[(u16,u16)],
        offset: usize, references: &[SiteReference]) -> Answer<BuildingSitePage> {
        let e = Evidence::Model;
        if offset > candidates.len() {return self.answer(ToolId::BuildingSiteAdvice,e,Coverage::Unknown,None);}
        if !self.budget.take(1) {return self.answer(ToolId::BuildingSiteAdvice,e,Coverage::BudgetExhausted,None);}
        let Some(ty)=self.obs.object_type(self.rules,type_id) else {
            return self.answer(ToolId::BuildingSiteAdvice,e,Coverage::Unknown,None);
        };
        if ty.category!=ObjectCategory::Building || !ty.foundation.valid() {
            return self.answer(ToolId::BuildingSiteAdvice,e,Coverage::Unknown,None);
        }
        if !self.budget.take(ty.weapon_mode_count()) || !self.budget.take(references.len()) {
            return self.answer(ToolId::BuildingSiteAdvice,e,Coverage::BudgetExhausted,None);
        }
        let profile=building_profile(ty);
        let obs=self.obs;
        let facts=obs.with_l0_advisor_dummy_scope(|| references.iter().map(|&reference| {
            let cell=match reference {
                SiteReference::OwnStructure(actor) | SiteReference::OwnCore(actor) =>
                    obs.current_contact(self.rules,actor)
                        .filter(|c| c.own && c.health>0 && obs.object_type(self.rules,c.type_id)
                            .is_some_and(|ty|ty.category==ObjectCategory::Building &&
                                (!matches!(reference,SiteReference::OwnCore(_))
                                    || ty.construction_yard || ty.factory_type()==Some(FactoryType::BuildingType))))
                        .map(|c|c.cell),
                SiteReference::HostileContact(actor) => obs.current_contact(self.rules,actor)
                    .filter(|c| !c.own && c.health>0 && obs.is_hostile(actor)).map(|c|c.cell),
                SiteReference::VisibleOre(cell) => obs.l0_visible_ore_at(self.rules,cell).then_some(cell),
            };
            SiteReferenceFact {reference, cell}
        }).collect::<Vec<_>>());
        let mut page = BuildingSitePage{profile,references:facts,sites:Vec::new(),next:None};
        for (i,&cell) in candidates.iter().enumerate().skip(offset) {
            // Pay both the bounded site predicate and all distance probes
            // before reading any native state for this candidate.
            if self.budget.remaining() <= page.references.len() || !self.budget.take(page.references.len()) {
                page.next=Some(i);
                return self.answer(ToolId::BuildingSiteAdvice,e,Coverage::BudgetExhausted,Some(page));
            }
            let admits=if cell.0>i16::MAX as u16 || cell.1>i16::MAX as u16 {
                // Keep the same per-site charge for an unsupported input.
                let _=self.budget.take(1);
                None
            }else{
                let result=obs.with_l0_advisor_dummy_scope(|| self.sites(type_id,&[cell],0));
                result.value.and_then(|p|p.sites.first().and_then(|s|s.admits))
            };
            page.sites.push(site_advice(cell,admits,&page.references));
        }
        // Even a fully evaluated candidate set cannot prove complete base
        // safety, route accessibility or coverage of every resource/threat.
        self.answer(ToolId::BuildingSiteAdvice,e,Coverage::Partial,Some(page))
    }

    /// Aircraft condition/mechanism composition. Returns retained mission,
    /// ammo/rearm, effective weapons, current fire errors, and every inspected
    /// explicit own dock candidate. Never predicts a hit, drop, or free pad.
    pub fn air_sortie_advice(&mut self, actor:u64, target:u64, docks:&[u64], offset:usize)
        -> Answer<AirSortieAdvice> {
        let e=Evidence::NativeRead;
        if offset>docks.len() {return self.answer(ToolId::AirSortieAdvice,e,Coverage::Unknown,None);}
        if !self.budget.take(3) {return self.answer(ToolId::AirSortieAdvice,e,Coverage::BudgetExhausted,None);}
        let obs=self.obs;
        let Some(state)=obs.with_l0_advisor_dummy_scope(||obs.own_actor_state(actor)) else {
            return self.answer(ToolId::AirSortieAdvice,e,Coverage::Unknown,None);
        };
        let Some(ty)=obs.object_type(self.rules,state.type_id) else {
            return self.answer(ToolId::AirSortieAdvice,e,Coverage::Unknown,None);
        };
        if ty.category!=ObjectCategory::Aircraft {return self.answer(ToolId::AirSortieAdvice,e,Coverage::Unknown,None);}
        let contact=obs.with_l0_advisor_dummy_scope(||obs.current_contact(self.rules,target)
            .filter(|c|!c.own && c.health>0 && obs.is_hostile(target)));
        let mut q=AirSortieAdvice {actor:state,target:contact,airport_bound:ty.airport_bound,
            type_ammo:ty.ammo,reload:ty.reload,has_configured_dock_types:!ty.dock.is_empty(),
            cycle:None,weapons:None,weapon_coverage:None,fire_admission:None,docks:Vec::new(),
            next_dock:None};
        let cycle=obs.with_l0_advisor_dummy_scope(||self.weapon_cycle(actor));
        q.cycle=cycle.value;
        if cycle.coverage==Coverage::BudgetExhausted {
            q.next_dock=Some(offset);
            return self.answer(ToolId::AirSortieAdvice,e,Coverage::BudgetExhausted,Some(q));
        }
        let weapons=obs.with_l0_advisor_dummy_scope(||self.effective_weapons(actor));
        q.weapon_coverage=Some(weapons.coverage);
        q.weapons=weapons.value;
        if weapons.coverage==Coverage::BudgetExhausted {
            q.next_dock=Some(offset);
            return self.answer(ToolId::AirSortieAdvice,e,Coverage::BudgetExhausted,Some(q));
        }
        if contact.is_some() {
            let fire=obs.with_l0_advisor_dummy_scope(||self.action_admission(actor,ActionCheck::AttackObject{target}));
            q.fire_admission=fire.value;
            if fire.coverage==Coverage::BudgetExhausted {
                q.next_dock=Some(offset);
                return self.answer(ToolId::AirSortieAdvice,e,Coverage::BudgetExhausted,Some(q));
            }
        }
        for (i,&site) in docks.iter().enumerate().skip(offset) {
            // One extra lifecycle probe only after payment; service_quote
            // owns the bounded native radio scan and explicit own-site check.
            if !self.budget.take(1) {
                q.next_dock=Some(i);
                return self.answer(ToolId::AirSortieAdvice,e,Coverage::BudgetExhausted,Some(q));
            }
            let service=obs.with_l0_advisor_dummy_scope(||self.service_quote(actor,ServiceCheck::AirDock{site}));
            let complete_structure=service.value.as_ref().and_then(|s| {
                let health=s.site.health?;
                let in_limbo=s.site.in_limbo?;
                let mission=s.site.mission?.effective.known()?;
                Some(s.site.cell.is_some() && health > 0 && !in_limbo
                    && !obs.building_under_construction(site) && mission != MissionType::Selling)
            });
            if service.coverage==Coverage::BudgetExhausted {
                // Retain the partially obtained service facts, but the same
                // candidate must be resumed/requeried at the next snapshot.
                if service.value.is_some() {
                    q.docks.push(AirDockCandidate{site,service:service.value,live_completed_structure:complete_structure});
                }
                q.next_dock=Some(i);
                return self.answer(ToolId::AirSortieAdvice,e,Coverage::BudgetExhausted,Some(q));
            }
            q.docks.push(AirDockCandidate{site,service:service.value,live_completed_structure:complete_structure});
        }
        self.answer(ToolId::AirSortieAdvice,e,Coverage::Partial,Some(q))
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use super::super::QueryBudget;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::arena_fixture::{clear_ground_ini,rival_arena};
    use crate::sim::control::observation::Observation;

    fn rules() -> RuleSet {
        RuleSet::from_ini(&clear_ground_ini(concat!(
            "[BuildingTypes]\n0=COREMOD\n1=COMBIMOD\n2=PADMOD\n3=PLAINMOD\n",
            "[AircraftTypes]\n0=PLANEMOD\n",
            "[COREMOD]\nStrength=500\nFoundation=1x1\nFactory=BuildingType\nBaseNormal=yes\nAdjacent=3\n",
            "[COMBIMOD]\nStrength=500\nFoundation=2x2\nPower=100\nProduceCashAmount=25\nProduceCashDelay=50\n",
            "[PADMOD]\nStrength=500\nFoundation=1x1\nNumberOfDocks=1\nFactory=AircraftType\n",
            "[PLAINMOD]\nStrength=500\nFoundation=1x1\n",
            "[PLANEMOD]\nStrength=100\nSpeed=10\nAmmo=4\nLandable=yes\nAirportBound=yes\nDock=PADMOD\n",
            "Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n",
            "[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n"
        ))).expect("synthetic rules")
    }

    #[test]
    fn l0_05_template_roles_are_nonexclusive_and_unknown_is_retained() {
        let rules=rules();
        let mut sim=rival_arena(&rules,0xA501);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let unknown=sim.interner.intern("L0_05_MISSING");
        let ids=[sim.interner.intern("COREMOD"),sim.interner.intern("COMBIMOD"),
            sim.interner.intern("PADMOD"),sim.interner.intern("PLANEMOD"),unknown];
        let obs=Observation::new(&sim,owner);
        let before=sim.state_hash();
        let mut q=Query::new(&obs,&rules,QueryBudget::new(8192));
        let answer=q.base_template(&ids,0);
        assert_eq!(answer.tool,ToolId::BaseTemplate);
        assert_eq!(answer.coverage,Coverage::Partial);
        let page=answer.value.unwrap();
        assert_eq!(page.candidates.len(),ids.len());
        let BuildingCandidate::Building(core)=&page.candidates[0].candidate else {panic!("core")};
        assert!(core.roles.contains(&BaseRole::Core));
        let BuildingCandidate::Building(combi)=&page.candidates[1].candidate else {panic!("combi")};
        assert!(combi.roles.contains(&BaseRole::Power));
        assert!(combi.roles.contains(&BaseRole::EconomySupport));
        assert!(!combi.roles.contains(&BaseRole::ResourceDelivery));
        assert_eq!(combi.produce_cash_amount,25);
        let BuildingCandidate::Building(pad)=&page.candidates[2].candidate else {panic!("pad")};
        assert!(pad.roles.contains(&BaseRole::Production));
        assert!(pad.roles.contains(&BaseRole::Service));
        assert_eq!(page.candidates[3].candidate,BuildingCandidate::NotBuilding);
        assert_eq!(page.candidates[4].candidate,BuildingCandidate::UnknownType);
        assert_eq!(page.next,None);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(1));
        let answer=q.base_template(&ids[3..],0);
        assert_eq!(answer.coverage,Coverage::BudgetExhausted);
        let page=answer.value.unwrap();
        assert_eq!(page.candidates.len(),1);
        assert_eq!(page.next,Some(1));
        assert_eq!(sim.state_hash(),before);
    }

    #[test]
    fn l0_05_distances_do_not_turn_missing_references_into_safety() {
        let refs=[
            SiteReferenceFact{reference:SiteReference::OwnCore(1),cell:Some((3,3))},
            SiteReferenceFact{reference:SiteReference::HostileContact(2),cell:None},
            SiteReferenceFact{reference:SiteReference::VisibleOre((9,7)),cell:Some((9,7))},
        ];
        let a=site_advice((7,7),Some(false),&refs);
        assert_eq!(a.admits,Some(false));
        assert_eq!(a.nearest_own_core_cells,Some(4));
        assert_eq!(a.nearest_hostile_cells,None);
        assert_eq!(a.nearest_observed_ore_cells,Some(2));
        assert_eq!(a.nearest_own_structure_cells,None);
    }

    #[test]
    fn l0_05_sites_keep_hidden_and_rejected_candidates_and_isolate_dummy() {
        let rules=rules();
        let mut sim=rival_arena(&rules,0xA502);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let building=sim.interner.intern("COMBIMOD");
        let core=sim.spawn_object("COREMOD","Americans",10,10,0,&rules).unwrap();
        let enemy=sim.spawn_object("PLAINMOD","Russians",24,24,0,&rules).unwrap();
        sim.fog=crate::sim::vision::FogState::new(32,32);
        for y in 8..=14 {for x in 8..=14 {sim.fog.mark_visible_for_owner(owner,x,y);}}
        let refs=[SiteReference::OwnCore(core),SiteReference::HostileContact(enemy),SiteReference::VisibleOre((24,24))];
        let candidates=[(10,10),(12,12),(24,24)];
        let before=sim.state_hash();
        let dummy=sim.resolved_terrain().expect("arena terrain").shared_cell_dummy();
        let words=dummy.state_words();
        let _guard=dummy.guard_canonical_writes();
        let obs=Observation::new(&sim,owner);
        let terrain=sim.resolved_terrain().unwrap();
        obs.with_l0_advisor_dummy_scope(|| {
            assert_eq!(terrain.native_cell_identity((100,100)),crate::map::cell_index::NativeCellIdentity::Dummy);
            assert_eq!(terrain.native_cell_coord(crate::map::cell_index::NativeCellIdentity::Dummy),(100,100));
        });
        assert_eq!(dummy.state_words(),words);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(8192));
        let answer=q.building_site_advice(building,&candidates,0,&refs);
        assert_eq!(answer.tool,ToolId::BuildingSiteAdvice);
        assert_eq!(answer.coverage,Coverage::Partial);
        let page=answer.value.unwrap();
        assert_eq!(page.sites.iter().map(|s|s.cell).collect::<Vec<_>>(),candidates.to_vec());
        assert_eq!(page.references[0].cell,Some((10,10)));
        assert_eq!(page.references[1].cell,None);
        assert_eq!(page.references[2].cell,None);
        assert_eq!(page.sites[0].admits,Some(false));
        assert_eq!(page.sites[2].admits,None);
        assert_eq!(page.sites[1].nearest_own_core_cells,Some(2));
        assert_eq!(page.sites[1].nearest_hostile_cells,None);
        assert_eq!(page.next,None);
        assert_eq!(dummy.state_words(),words);
        assert_eq!(sim.state_hash(),before);
        let budget=1+rules.object("COMBIMOD").unwrap().weapon_mode_count()+refs.len();
        let mut q=Query::new(&obs,&rules,QueryBudget::new(budget));
        let answer=q.building_site_advice(building,&candidates,0,&refs);
        assert_eq!(answer.coverage,Coverage::BudgetExhausted);
        let p=answer.value.unwrap();
        assert_eq!(p.next,Some(0));
        assert!(p.sites.is_empty());
    }

    #[test]
    fn l0_05_aircraft_dock_and_hidden_target_are_separate_conditions() {
        let rules=rules();
        let mut sim=rival_arena(&rules,0xA503);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let plane=sim.spawn_object_limbo_at_height("PLANEMOD","Americans",12,12,0,0,&rules).unwrap();
        let pad=sim.spawn_object("PADMOD","Americans",12,12,0,&rules).unwrap();
        let foreign=sim.spawn_object("PADMOD","Russians",20,20,0,&rules).unwrap();
        let enemy=sim.spawn_object("PLAINMOD","Russians",24,24,0,&rules).unwrap();
        sim.fog=crate::sim::vision::FogState::new(32,32);
        for (x,y) in [(12,12),(20,20)] {sim.fog.mark_visible_for_owner(owner,x,y);}
        let before=sim.state_hash();
        let dummy=sim.resolved_terrain().expect("arena terrain").shared_cell_dummy();
        let words=dummy.state_words();
        let _guard=dummy.guard_canonical_writes();
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(8192));
        let answer=q.air_sortie_advice(plane,enemy,&[pad,foreign],0);
        assert_eq!(answer.tool,ToolId::AirSortieAdvice);
        assert_eq!(answer.coverage,Coverage::Partial);
        let advice=answer.value.unwrap();
        assert!(advice.airport_bound);
        assert!(advice.has_configured_dock_types);
        assert_eq!(advice.target,None);
        assert!(advice.fire_admission.is_none());
        assert_eq!(advice.cycle.unwrap().ammo,Some(4));
        assert_eq!(advice.docks.len(),2);
        let service=advice.docks[0].service.as_ref().unwrap();
        assert!(matches!(service.service,super::super::ServiceEvidence::AirDock{compatible_type:true,..}));
        assert!(advice.docks[1].service.is_none());
        assert_eq!(advice.next_dock,None);
        assert_eq!(dummy.state_words(),words);
        assert_eq!(sim.state_hash(),before);
        let mut q=Query::new(&obs,&rules,QueryBudget::new(0));
        assert_eq!(q.air_sortie_advice(plane,enemy,&[pad],0).coverage,Coverage::BudgetExhausted);
    }
}
