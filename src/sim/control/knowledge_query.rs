//! Read-only L0 query port over native processed rules and seat facts.
//! No command, reservation, strategic choice or wall clock is owned here.
//! Work units count explicit attempted operations, not host CPU instructions.
//! A caller must not treat missing/partial/model output as rule admission.

use crate::rules::ai_knowledge::{CapabilityProfile, Knowledge};
use crate::rules::combat_capability::{FireEstimate, WeaponEffect, WeaponMatch, weapon_effect};
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::control::observation::{CurrentContact, Engage, Observation};
use crate::sim::control::perception::{Perception, Remembered};
use crate::sim::intern::InternedId;
use crate::sim::production::CanBuild;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub viewer: InternedId,
    pub tick: u64,
    /// Cheap source identity for per-snapshot diagnostics. Full processed
    /// rules identity is checked explicitly by describe(), not recomputed
    /// inside every hot query.
    pub rule_source_hash: u64,
}

// Same native API, shared portable vocabulary and local work counter.
pub use vera20k_skylyn_core::knowledge::{Source as Evidence, Coverage, QueryBudget};
use vera20k_skylyn_core::knowledge::{
    economy::{CashTerms, CaptureScenario, Liquidity, Periodic, Projection, project_capture},
    time::TickRange,
    combat::{Exchange, WeaponOption, best_alternative, exchange},
};
use vera20k_skylyn_core::knowledge::requirements::{Branch, Clause, Condition, Report};
use crate::rules::prerequisite::{Prerequisite, PrerequisiteGroup};
use vera20k_skylyn_core::combat_value::Fire;

#[derive(Debug, Clone)]
pub struct Answer<T> {
    pub stamp: Stamp,
    pub evidence: Evidence,
    pub coverage: Coverage,
    pub value: Option<T>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Contact {
    Current(CurrentContact),
    Remembered(Remembered),
}

#[derive(Debug, Clone, Copy)]
pub struct BuildQuote {
    pub eligibility: CanBuild,
    pub producer: Option<u64>,
    pub price: i32,
}

/// Category disambiguates names that exist in more than one rule array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Provider {
    pub category: ObjectCategory,
    pub type_id: InternedId,
}

/// A rule explanation, not a second CanBuild implementation. Ordinary lists
/// and alternative grants/negative gates remain separate.
#[derive(Debug, Clone)]
pub struct PrerequisiteQuote {
    pub build: BuildQuote,
    pub base_build_ticks: Option<u64>,
    pub ordinary: Report<Provider>,
    pub overrides: Vec<Clause<Provider>>,
    pub negatives: Vec<Clause<Provider>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapturePhase {
    RearmedByCapture,
    ExistingPhaseUnknown,
    NoPeriodic,
    Unmodeled,
}

/// Base-type terms only; existing upgrade cash, timer phase or future
/// operational interruptions are not guessed. `if_operating` is a separate
/// conditional scenario for recapture, not evidence that the timer is armed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureIncomeQuote {
    pub passive: bool,
    pub hostile: bool,
    pub phase: CapturePhase,
    pub base_terms: CashTerms,
    pub if_operating: Periodic,
    pub base_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EconomyQuote {
    pub credits: i32,
    pub spent: i32,
    pub unpaid_production: i32,
    pub remaining_repairs: i32,
}

impl EconomyQuote {
    pub fn committed(self) -> i32 {
        self.unpaid_production.saturating_add(self.remaining_repairs)
    }
    pub fn liquidity(self, protected: i64) -> Liquidity {
        Liquidity { wallet:i64::from(self.credits), unpaid:i64::from(self.unpaid_production)
            +i64::from(self.remaining_repairs), protected }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WeaponRecord {
    pub slot: usize,
    pub effect: WeaponEffect,
    pub reach_leptons: i32,
}

#[derive(Debug, Clone)]
pub struct EffectiveWeapons {
    /// Resolved records for this instance. Except a gunner's selected turret,
    /// these may be alternatives, not simultaneously usable weapons.
    pub records: Vec<WeaponRecord>,
    pub selected_gunner: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct FireQuote {
    pub engagement: Engage,
    pub model: FireEstimate,
    /// Conditional direct-fire finish estimate; not a time or success promise.
    pub finish_ticks: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CombatScenario {
    pub incoming:Fire,
    pub approach:u64,
    pub firing:u64,
    pub withdrawal:u64,
    pub recovery_per90:Option<u64>,
    pub uptime_permille:u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RegionalFireQuote {
    /// Only matching current native attacks of distinct own actors, plus
    /// the explicitly evaluated lead. No hypothetical soldiers or spawn slots.
    pub ready_actors: usize,
    pub unresolved_actors: usize,
    pub output90_milli: u64,
    pub lead_ready: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteAssessment {
    pub cell: (u16, u16),
    /// None means incomplete visibility or an unsupported foundation.
    pub admits: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct SitePage {
    pub sites: Vec<SiteAssessment>,
    /// Offset into the caller's unchanged ordered candidates. The stamp
    /// identifies each page independently; a new tick is a new observation.
    pub next: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
pub struct InfiltrationQuote {
    pub native_entrance: bool,
    pub from: (u16, u16),
    pub target: (u16, u16),
    /// Only a distance lower bound, not a navigable route or exposure model.
    pub distance_cells: u16,
}

/// A visible-only, conservative terrain corridor, not an actor pathfinder.
/// No occupancy, diagonal clearance, bridge deck, zone or special locomotor
/// capability is certified by this model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorridorSurface { Ground, Water, Air }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CorridorQuote {
    pub distance_cells: u16,
    pub inspected_cells: usize,
}

fn observed_corridor(
    budget: &mut QueryBudget, from: (u16,u16), to: (u16,u16),
    mut sample: impl FnMut((u16,u16))->Option<bool>,
) -> (Coverage, Option<CorridorQuote>) {
    use std::collections::{BTreeSet,VecDeque};
    let mut seen=BTreeSet::new();
    let mut queue=VecDeque::from([(from,0u16)]);
    seen.insert(from);
    let mut inspected=0;
    while let Some((cell,distance))=queue.pop_front() {
        if !budget.take(1) {return (Coverage::BudgetExhausted,None);}
        inspected+=1;
        if sample(cell)!=Some(true) {continue;}
        if cell==to {return (Coverage::Partial,Some(CorridorQuote{distance_cells:distance,inspected_cells:inspected}));}
        for (dx,dy) in [(0i32,-1),(1,0),(0,1),(-1,0)] {
            let (Ok(x),Ok(y))=(u16::try_from(i32::from(cell.0)+dx),u16::try_from(i32::from(cell.1)+dy))
                else {continue;};
            if seen.insert((x,y)) {queue.push_back(((x,y),distance.saturating_add(1)));}
        }
    }
    // Even a fully observed failed search cannot certify native unreachability:
    // a wall may be destroyed or a special locomotor may cross this surface.
    (Coverage::Unknown,None)
}

/// Resolved single prerequisite clause. Native evaluation owns current
/// satisfaction (including upgrades, on-map alternates and Ares semantics).
/// Provider projection is advisory and deliberately not recursive through
/// generic groups that native itself does not recurse into.
fn project_clause(
    obs:&Observation<'_>, rules:&RuleSet, budget:&mut QueryBudget, entry:Prerequisite,
    stock_override:bool,
) -> Option<Clause<Provider>> {
    if !budget.take(1) {return None;}
    let observed=if stock_override {
        // Stock override tests active building counts rather than ordinary
        // upgrade/group qualification. Do not infer it from that evaluator.
        if matches!(entry,Prerequisite::Building(_)) {Condition::Unknown}
        else {Condition::Missing}
    } else {
        match obs.prerequisite_entry_met(rules,entry) {
            Some(true)=>Condition::Met,Some(false)=>Condition::Missing,None=>Condition::Unknown,
        }
    };
    let mut providers=Vec::new();
    let mut complete=true;
    let add=|providers:&mut Vec<Provider>,complete:&mut bool,category:ObjectCategory,name:Option<&str>| {
        if let Some(id)=name.and_then(|n|obs.type_id(n)) {
            providers.push(Provider{category,type_id:id});
        }else{*complete=false;}
    };
    if let Prerequisite::Building(index)=entry {
        add(&mut providers,&mut complete,ObjectCategory::Building,rules.type_array_at(ObjectCategory::Building,index).map(|ty|ty.id.as_str()));
    } else if stock_override {
        complete=false;
    } else if rules.ares_form() {
        if let Some(group)=rules.ares_prerequisite_group(entry) {
            for member in group.members() {
                if !budget.take(1){return None;}
                if let Prerequisite::Building(index)=*member {
                    add(&mut providers,&mut complete,ObjectCategory::Building,rules.type_array_at(ObjectCategory::Building,index).map(|ty|ty.id.as_str()));
                }
            }
            for alternate in group.alternates() {
                if !budget.take(1){return None;}
                add(&mut providers,&mut complete,alternate.category(),Some(alternate.id()));
            }
        } else if let Prerequisite::Group(group)=entry {
            // Native falls back to the stock generic list if no Ares group.
            for member in rules.prerequisite_list(group) {
                if !budget.take(1){return None;}
                if let Prerequisite::Building(index)=*member {
                    add(&mut providers,&mut complete,ObjectCategory::Building,rules.type_array_at(ObjectCategory::Building,index).map(|ty|ty.id.as_str()));
                }
            }
            if group==PrerequisiteGroup::Proc {
                if let Some(name)=rules.general.prerequisite_proc_alternate.as_deref() {
                    if !budget.take(1){return None;}
                    add(&mut providers,&mut complete,ObjectCategory::Vehicle,rules.object_in_category(ObjectCategory::Vehicle,name).map(|ty|ty.id.as_str()));
                }
            }
        } else {complete=false;}
    } else if let Prerequisite::Group(group)=entry {
        for member in rules.prerequisite_list(group) {
            if !budget.take(1){return None;}
            if let Prerequisite::Building(index)=*member {
                add(&mut providers,&mut complete,ObjectCategory::Building,rules.type_array_at(ObjectCategory::Building,index).map(|ty|ty.id.as_str()));
            }
        }
        if group==PrerequisiteGroup::Proc {
            if let Some(name)=rules.general.prerequisite_proc_alternate.as_deref() {
                if !budget.take(1){return None;}
                add(&mut providers,&mut complete,ObjectCategory::Vehicle,rules.object_in_category(ObjectCategory::Vehicle,name).map(|ty|ty.id.as_str()));
            }
        }
    }else{complete=false;}
    providers.sort_unstable();providers.dedup();
    Some(Clause{observed,providers,providers_complete:complete})
}

pub struct Query<'a, 'world> {
    obs: &'a Observation<'world>,
    rules: &'a RuleSet,
    budget: QueryBudget,
}

impl<'a, 'world> Query<'a, 'world> {
    pub fn new(obs: &'a Observation<'world>, rules: &'a RuleSet, budget: QueryBudget) -> Self {
        Self { obs, rules, budget }
    }
    pub fn stamp(&self) -> Stamp {
        Stamp { viewer: self.obs.house(), tick: self.obs.tick(), rule_source_hash: self.rules.source_ini_hash() }
    }
    pub fn remaining(&self) -> usize { self.budget.remaining() }
    fn answer<T>(&self, evidence: Evidence, coverage: Coverage, value: Option<T>) -> Answer<T> {
        Answer { stamp: self.stamp(), evidence, coverage, value }
    }

    /// Describe a type from a previously compiled table. Mismatched effective
    /// rules are rejected against the actual processed RuleSet identity.
    pub fn describe<'k>(&mut self, knowledge: &'k Knowledge, key: &str)
        -> Answer<&'k CapabilityProfile>
    {
        let evidence = Evidence::ResolvedRules;
        if !self.budget.take(1) { return self.answer(evidence, Coverage::BudgetExhausted, None); }
        if knowledge.rule_identity != self.rules.simulation_config_hash() {
            return self.answer(evidence, Coverage::Unknown, None);
        }
        let value = knowledge.profile(key);
        self.answer(evidence, if value.is_some() { Coverage::Complete } else { Coverage::Unknown }, value)
    }

    pub fn contact(&mut self, memory: Option<&Perception>, actor: u64) -> Answer<Contact> {
        let e = Evidence::CurrentObservation;
        if !self.budget.take(1) { return self.answer(e, Coverage::BudgetExhausted, None); }
        if let Some(value) = self.obs.current_contact(self.rules, actor) {
            return self.answer(e, Coverage::Complete, Some(Contact::Current(value)));
        }
        if let Some(sighting) = memory.and_then(|p| p.last_sighting(self.obs.house(), actor, self.obs.tick()))
            .filter(|s| !self.obs.is_cell_visible(s.entity.cell.0, s.entity.cell.1))
        {
            return self.answer(Evidence::RememberedObservation, Coverage::Partial,
                Some(Contact::Remembered(sighting)));
        }
        self.answer(e, Coverage::Unknown, None)
    }

    pub fn economy(&mut self) -> Answer<EconomyQuote> {
        let e = Evidence::NativeRead;
        if !self.budget.take(4) { return self.answer(e, Coverage::BudgetExhausted, None); }
        self.answer(e, Coverage::Complete, Some(EconomyQuote {
            credits: self.obs.credits(), spent: self.obs.spent_credits(),
            unpaid_production: self.obs.production_commitment(self.rules),
            remaining_repairs: self.obs.repair_commitment(self.rules),
        }))
    }

    pub fn build_quote(&mut self, type_id: InternedId) -> Answer<BuildQuote> {
        let e = Evidence::NativeRead;
        if !self.budget.take(3) { return self.answer(e, Coverage::BudgetExhausted, None); }
        let Some(ty) = self.obs.object_type(self.rules, type_id) else {
            return self.answer(e, Coverage::Unknown, None);
        };
        self.answer(e, Coverage::Complete, Some(self.read_build_quote(ty)))
    }

    fn read_build_quote(&self,ty:&crate::rules::object_type::ObjectType)->BuildQuote {
        BuildQuote {
            eligibility: self.obs.can_build(self.rules, ty, true),
            producer: self.obs.current_producer(self.rules, ty),
            price: self.obs.cost_of(self.rules, ty),
        }
    }

    /// Native prerequisite facts plus bounded rule-defined provider choices.
    /// Do not interpret the ordinary-list condition as the complete build
    /// gate: Secret Labs, reverse-engineering, stolen tech, room bans,
    /// factory eligibility and build limits still belong to CanBuild.
    pub fn prerequisites(&mut self,type_id:InternedId)->Answer<PrerequisiteQuote> {
        self.prerequisites_impl(type_id,None)
    }

    /// Exact registry-aware form for expanding a provider returned in a clause.
    pub fn prerequisites_for(&mut self,provider:Provider)->Answer<PrerequisiteQuote> {
        self.prerequisites_impl(provider.type_id,Some(provider.category))
    }

    fn prerequisites_impl(&mut self,type_id:InternedId,category:Option<ObjectCategory>)
        ->Answer<PrerequisiteQuote> {
        let e=Evidence::NativeRead;
        if !self.budget.take(4){return self.answer(e,Coverage::BudgetExhausted,None);}
        let ty=match category {
            Some(category)=>self.obs.object_type_in_category(self.rules,type_id,category),
            None=>self.obs.object_type(self.rules,type_id),
        };
        let Some(ty)=ty else{return self.answer(e,Coverage::Unknown,None);};
        let build=self.read_build_quote(ty);
        let base_build_ticks=u64::try_from(self.obs.base_build_ticks(self.rules,ty)).ok().filter(|v|*v>0);
        let lists=ty.ares_prerequisite_lists().take(if self.rules.ares_form(){usize::MAX}else{1});
        let mut branches=Vec::new();
        for list in lists {
            if !self.budget.take(1){return self.answer(e,Coverage::BudgetExhausted,None);}
            let mut clauses=Vec::new();
            for &entry in list {
                let Some(clause)=project_clause(self.obs,self.rules,&mut self.budget,entry,false)
                    else{return self.answer(e,Coverage::BudgetExhausted,None);};
                clauses.push(clause);
            }
            branches.push(Branch{clauses});
        }
        let mut overrides=Vec::new();
        for &entry in &ty.prerequisite_override {
            let Some(clause)=project_clause(self.obs,self.rules,&mut self.budget,entry,!self.rules.ares_form())
                else{return self.answer(e,Coverage::BudgetExhausted,None);};
            overrides.push(clause);
        }
        let mut negatives=Vec::new();
        if self.rules.ares_form() {
            for &entry in ty.techno_combat().prerequisites().negatives() {
                let Some(clause)=project_clause(self.obs,self.rules,&mut self.budget,entry,false)
                    else{return self.answer(e,Coverage::BudgetExhausted,None);};
                negatives.push(clause);
            }
        }
        let ordinary=Report{branches};
        let incomplete=!ordinary.providers_complete() || base_build_ticks.is_none()
            || ordinary.branches.iter().flat_map(|b|b.clauses.iter())
                .chain(overrides.iter()).chain(negatives.iter())
                .any(|c|!c.providers_complete||c.observed==Condition::Unknown);
        self.answer(e,if incomplete{Coverage::Partial}else{Coverage::Complete},
            Some(PrerequisiteQuote{build,base_build_ticks,ordinary,overrides,negatives}))
    }

    /// Visible, current foreign structure only. No guessed enemy cash timer
    /// or upgrade inventory. Ares and stock have different recurring clocks.
    pub fn capture_income(&mut self,actor:u64)->Answer<CaptureIncomeQuote> {
        let e=Evidence::Model;
        if !self.budget.take(3){return self.answer(e,Coverage::BudgetExhausted,None);}
        let Some(contact)=self.obs.current_contact(self.rules,actor)else{return self.answer(e,Coverage::Unknown,None);};
        if contact.own{return self.answer(e,Coverage::Unknown,None);}
        let Some(ty)=self.obs.object_type(self.rules,contact.type_id)else{return self.answer(e,Coverage::Unknown,None);};
        if ty.category!=ObjectCategory::Building||!ty.capturable{return self.answer(e,Coverage::Unknown,None);}
        let passive=self.obs.visible_passive_structure(actor);
        let hostile=self.obs.is_hostile(actor);
        if !passive&&!hostile{return self.answer(e,Coverage::Unknown,None);}
        self.capture_terms(ty,passive,hostile)
    }

    /// Rule-only quote for a map-authored passive site not yet witnessed.
    /// The caller must invalidate it when current observation supersedes it.
    pub(crate) fn authored_capture_income(&mut self,site:u64)->Answer<CaptureIncomeQuote>{
        let e=Evidence::Model;
        if !self.budget.take(3){return self.answer(e,Coverage::BudgetExhausted,None);}
        let Some(row)=self.obs.initial_map_intel().and_then(|m|m.buildings.iter()
            .find(|b|b.site.entity_id==site&&b.initially_passive))else{return self.answer(e,Coverage::Unknown,None);};
        let Some(ty)=self.obs.object_type(self.rules,row.site.type_id)else{return self.answer(e,Coverage::Unknown,None);};
        if !ty.capturable||ty.can_be_occupied{return self.answer(e,Coverage::Unknown,None);}
        self.capture_terms(ty,true,false)
    }

    fn capture_terms(&self,ty:&crate::rules::object_type::ObjectType,passive:bool,hostile:bool)->Answer<CaptureIncomeQuote>{
        let e=Evidence::Model;
        let ares=self.rules.ares_form();
        let startup=if passive{i64::from(ty.produce_cash_startup)}else{0};
        let delay=ty.produce_cash_delay;
        let amount=i64::from(ty.produce_cash_amount);
        // Stock fires at D-1; Ares restarts at D+1 and fires at D.
        // D<=1 in stock is degenerate and not modeled as a 1-tick stream.
        let period=if ares{u64::try_from(delay).ok().filter(|d|*d>0&&*d<i32::MAX as u64)}
            else{u64::try_from(delay).ok().and_then(|d|d.checked_sub(1)).filter(|d|*d>0)};
        let (phase,periodic,if_operating)=if amount==0 || (ares&&delay<=0) {
            (CapturePhase::NoPeriodic,Periodic::None,Periodic::None)
        } else if let Some(period)=period {
            let conditional=Periodic::Known{amount,period,first:TickRange::new(0,period).expect("valid interval")};
            if passive && (ares||ty.produce_cash_startup!=0) {
                let fresh=Periodic::Known{amount,period,first:TickRange::exact(period)};
                (CapturePhase::RearmedByCapture,fresh,fresh)
            } else {
                // Ares positive-delay timers restart without pay; stock can
                // remain dead after a skipped expiry. Keep base model unknown.
                (CapturePhase::ExistingPhaseUnknown,Periodic::Unknown,conditional)
            }
        } else {(CapturePhase::Unmodeled,Periodic::Unknown,Periodic::Unknown)};
        self.answer(e,Coverage::Partial,Some(CaptureIncomeQuote{passive,hostile,phase,
            base_terms:CashTerms{startup:Some(startup),periodic},if_operating,base_only:ares}))
    }

    /// Only the base rule quote can be projected. Explicitly estimated and
    /// conditional on capture/continued operation; not a wallet receipt.
    pub fn capture_projection(&mut self,actor:u64,scenario:CaptureScenario)->Answer<Projection> {
        let quote=self.capture_income(actor);
        let Some(value)=quote.value else{return self.answer(quote.evidence,quote.coverage,None);};
        if !self.budget.take(1){return self.answer(Evidence::Model,Coverage::BudgetExhausted,None);}
        self.answer(Evidence::Model,Coverage::Partial,Some(project_capture(value.base_terms,scenario)))
    }

    /// Read processed slots of one visible instance, including elite and the
    /// native gunner selection. A missing record is not a zero-effect weapon.
    pub fn effective_weapons(&mut self, actor: u64) -> Answer<EffectiveWeapons> {
        let e = Evidence::NativeRead;
        if !self.budget.take(1) { return self.answer(e, Coverage::BudgetExhausted, None); }
        let Some(contact) = self.obs.current_contact(self.rules, actor) else {
            return self.answer(e, Coverage::Unknown, None);
        };
        let Some(ty) = self.obs.object_type(self.rules, contact.type_id) else {
            return self.answer(e, Coverage::Unknown, None);
        };
        let count = if ty.gunner { 1 } else { ty.weapon_mode_count().max(
            if ty.category == ObjectCategory::Building { 2 } else { 0 }) };
        let mut value = EffectiveWeapons { records: Vec::new(), selected_gunner: ty.gunner };
        let mut coverage = if ty.open_topped || ty.bunker || ty.can_occupy_fire || ty.deploy_fire
            || ty.spawns.is_some() || ty.naval { Coverage::Partial } else { Coverage::Complete };
        for slot in 0..count {
            if !self.budget.take(1) {
                return self.answer(e, Coverage::BudgetExhausted, Some(value));
            }
            if let Some(weapon) = self.obs.observed_actor_weapon(self.rules, actor, slot) {
                let effect = weapon_effect(self.rules, weapon);
                if effect == WeaponEffect::Unknown { coverage = Coverage::Partial; }
                value.records.push(WeaponRecord { slot, effect, reach_leptons: weapon.range_leptons });
            } else if ty.gunner {
                coverage = Coverage::Partial;
            }
        }
        self.answer(e, coverage, Some(value))
    }

    /// Estimate / forecast against a current contact, not remembered coordinates.
    /// The underlying native estimate uses mutually exclusive weapon modes.
    pub fn fire(&mut self, actor: u64, target: u64) -> Answer<FireQuote> {
        let e = Evidence::Model;
        if !self.budget.take(3) { return self.answer(e, Coverage::BudgetExhausted, None); }
        let (Some(firer), Some(victim)) =
            (self.obs.current_contact(self.rules, actor), self.obs.current_contact(self.rules, target)) else {
            return self.answer(e, Coverage::Unknown, None);
        };
        if !firer.own && !victim.own { return self.answer(e, Coverage::Unknown, None); }
        let model = self.obs.fire_estimate(self.rules, actor, target);
        let engagement = self.obs.engage(self.rules, actor, target);
        let finish_ticks = if model.uncertain || engagement == Engage::Cannot { None } else { model.finish_ticks(victim.health) };
        self.answer(e, if model.uncertain { Coverage::Partial } else { Coverage::Complete },
            Some(FireQuote { engagement, model, finish_ticks }))
    }

    /// Prospective base-rank product against a current hostile target. No
    /// native admission, range, line of sight or future unit is invented.
    /// Static multipliers use the native armor/projectile evaluator. Complex
    /// deployment, naval, gunner, passenger and special modes remain partial.
    pub fn prospective_fire(&mut self, type_id:InternedId, target:u64)->Answer<Fire> {
        self.prospective_fire_impl(type_id,None,target)
    }
    /// Exact category-aware quote used by L1's substitute registry.
    pub fn prospective_fire_for(&mut self,provider:Provider,target:u64)->Answer<Fire> {
        self.prospective_fire_impl(provider.type_id,Some(provider.category),target)
    }
    fn prospective_fire_impl(&mut self,type_id:InternedId,category:Option<ObjectCategory>,target:u64)->Answer<Fire> {
        let e=Evidence::Model;
        if !self.budget.take(2){return self.answer(e,Coverage::BudgetExhausted,None);}
        let Some(contact)=self.obs.current_contact(self.rules,target)else{return self.answer(e,Coverage::Unknown,None);};
        if contact.own||!self.obs.is_hostile(target){return self.answer(e,Coverage::Unknown,None);}
        let ty=match category{
            Some(category)=>self.obs.object_type_in_category(self.rules,type_id,category),
            None=>self.obs.object_type(self.rules,type_id)
        };
        let (Some(ty),Some(victim))=(ty,self.obs.object_type(self.rules,contact.type_id))
            else{return self.answer(e,Coverage::Unknown,None);};
        let airborne=victim.category==ObjectCategory::Aircraft||victim.balloon_hover
            ||(victim.jumpjet&&!self.obs.is_deployed(target));
        let mut choices=Vec::new();
        if ty.gunner||ty.open_topped||ty.bunker||ty.can_occupy_fire||ty.deploy_fire
            ||ty.naval||victim.underwater||ty.spawns.is_some()||ty.c4||ty.explodes {
            choices.push(WeaponOption::Unknown);
        }
        for slot in 0..ty.weapon_record_count() {
            if !self.budget.take(1){return self.answer(e,Coverage::BudgetExhausted,None);}
            let Some(name)=ty.weapon_at(slot)else{continue;};
            let Some(weapon)=self.rules.weapon(name)else{choices.push(WeaponOption::Unknown);continue;};
            choices.push(match self.obs.cached_weapon_match(self.rules,weapon,victim,airborne){
                WeaponMatch::Direct(shot)=>WeaponOption::Direct(Fire{
                    volley:shot.volley_milli,per90:shot.output90_milli,unknown:false}),
                WeaponMatch::Incompatible=>WeaponOption::Incompatible,
                WeaponMatch::Unmodeled(_)=>WeaponOption::Unknown,
            });
        }
        self.answer(e,Coverage::Partial,Some(best_alternative(choices)))
    }

    /// Explicit local exchange scenario. Incoming is a caller's own bounded
    /// visible-pressure estimate (not an enemy command/intent query); unknown
    /// recovery or pressure is retained. Native sustained output is used
    /// without joining it to the independent maximum opening volley.
    pub fn combat_projection(&mut self, actor:u64, target:u64, scenario:CombatScenario)
        -> Answer<Exchange> {
        let e=Evidence::Model;
        if !self.budget.take(2){return self.answer(e,Coverage::BudgetExhausted,None);}
        let (Some(own),Some(enemy))=(self.obs.current_contact(self.rules,actor),
            self.obs.current_contact(self.rules,target))else{return self.answer(e,Coverage::Unknown,None);};
        if !own.own || enemy.own || !self.obs.is_hostile(target)
            || own.health<=0 || enemy.health<=0 {
            return self.answer(e,Coverage::Unknown,None);
        }
        let answer=self.fire(actor,target);
        let Some(fire)=answer.value else{return self.answer(e,answer.coverage,None);};
        let outgoing=Fire{volley:0,per90:fire.model.output90_milli,
            unknown:fire.model.uncertain||fire.engagement==Engage::Cannot};
        self.answer(e,Coverage::Partial,Some(exchange(
            u64::from(own.health as u32)*1000,u64::from(enemy.health as u32)*1000,
            outgoing,scenario.incoming,scenario.approach,scenario.firing,scenario.withdrawal,
            scenario.recovery_per90,scenario.uptime_permille)))
    }

    /// Estimate direct committed fire in a caller-selected area. This does
    /// not grant a task or predict losses. Incomplete inputs are not evidence
    /// that all opponents have been considered.
    pub fn regional_fire(
        &mut self, lead: u64, target: u64, center: (u16, u16), radius: u16,
        allies: impl Iterator<Item = u64>,
    ) -> Answer<RegionalFireQuote> {
        let e = Evidence::Model;
        let mut quote = RegionalFireQuote::default();
        let mut seen = std::collections::BTreeSet::new();
        for actor in std::iter::once(lead).chain(allies) {
            if !self.budget.take(1) {
                return self.answer(e, Coverage::BudgetExhausted, Some(quote));
            }
            if !seen.insert(actor) { continue; }
            let Some(contact) = self.obs.current_contact(self.rules, actor) else {
                quote.unresolved_actors += 1;
                continue;
            };
            if !contact.own || contact.cell.0.abs_diff(center.0).max(contact.cell.1.abs_diff(center.1)) > radius
                || (actor != lead && self.obs.attack_target(actor) != Some(target))
                || self.obs.out_of_ammo(actor)
            { continue; }
            let answer = self.fire(actor, target);
            if answer.coverage == Coverage::BudgetExhausted {
                return self.answer(e, Coverage::BudgetExhausted, Some(quote));
            }
            let Some(fire) = answer.value else {
                quote.unresolved_actors += 1; continue;
            };
            if fire.model.uncertain {
                quote.unresolved_actors += 1; continue;
            }
            if fire.engagement != Engage::Ready || !self.obs.can_hurt(self.rules, actor, target)
                || fire.model.output90_milli == 0 { continue; }
            quote.ready_actors += 1;
            quote.output90_milli = quote.output90_milli.saturating_add(fire.model.output90_milli);
            if actor == lead { quote.lead_ready = true; }
        }
        self.answer(e, if quote.unresolved_actors == 0 { Coverage::Complete } else { Coverage::Partial },
            Some(quote))
    }

    /// Traverse only currently visible cells. Unknown boundaries do not
    /// reveal the live path projection, and failure is never an admission.
    pub fn corridor(&mut self, surface: CorridorSurface, from:(u16,u16), to:(u16,u16))
        -> Answer<CorridorQuote> {
        let evidence=Evidence::Model;
        if surface==CorridorSurface::Air {
            if !self.budget.take(2) {return self.answer(evidence,Coverage::BudgetExhausted,None);}
            if ![from,to].into_iter().all(|(x,y)|self.obs.is_cell_in_playfield(x,y)
                &&self.obs.is_cell_visible(x,y)) {return self.answer(evidence,Coverage::Unknown,None);}
            return self.answer(evidence,Coverage::Partial,Some(CorridorQuote{
                distance_cells:from.0.abs_diff(to.0).max(from.1.abs_diff(to.1)),inspected_cells:2}));
        }
        if surface==CorridorSurface::Ground && !self.obs.has_ground_grid() {
            return self.answer(evidence,Coverage::Unknown,None);
        }
        let obs=self.obs;
        let (coverage,value)=observed_corridor(&mut self.budget,from,to,|(x,y)|{
            if !obs.is_cell_in_playfield(x,y) || !obs.is_cell_visible(x,y) {return None;}
            Some(match surface {CorridorSurface::Ground=>obs.is_ground_walkable(x,y),
                CorridorSurface::Water=>obs.known_water_cell(x,y),CorridorSurface::Air=>false})
        });
        self.answer(evidence,coverage,value)
    }

    /// Search explicit candidate cells; do not call the native placement
    /// predicate on a hidden footprint. The caller chooses strategic ranking.
    pub fn sites(&mut self, type_id: InternedId, candidates: &[(u16, u16)], offset: usize)
        -> Answer<SitePage>
    {
        let e = Evidence::NativeRead;
        let Some(ty) = self.obs.object_type(self.rules, type_id) else {
            return self.answer(e, Coverage::Unknown, None);
        };
        if ty.category != ObjectCategory::Building || !ty.foundation.valid() || offset > candidates.len() {
            return self.answer(e, Coverage::Unknown, None);
        }
        let mut sites = Vec::new();
        let mut partial = false;
        for (i, &cell) in candidates.iter().enumerate().skip(offset) {
            if !self.budget.take(1) {
                return self.answer(e, Coverage::BudgetExhausted, Some(SitePage { sites, next: Some(i) }));
            }
            let mut visible = true;
            // One candidate unit costs at most this many local geometry
            // probes, independent of MOD-authored foundation dimensions.
            // Large footprints remain unknown rather than retrying forever.
            const MAX_FOOTPRINT_PROBES: usize = 4096;
            let (w, h) = ty.foundation.dimensions();
            if w > i16::MAX as u16 || h > i16::MAX as u16 {
                sites.push(SiteAssessment { cell, admits: None });
                partial = true;
                continue;
            }
            let bib = (0..w).filter(|_| ty.bib).map(|x| (x as i16, h as i16));
            for (probe, (dx, dy)) in ty.foundation.cell_offsets().chain(bib).enumerate() {
                if probe >= MAX_FOOTPRINT_PROBES { visible = false; break; }
                let x = u16::try_from(i32::from(cell.0) + i32::from(dx));
                let y = u16::try_from(i32::from(cell.1) + i32::from(dy));
                if !matches!((x, y), (Ok(x), Ok(y)) if self.obs.is_cell_visible(x, y)) {
                    visible = false; break;
                }
            }
            let admits = if visible {
                Some(self.obs.placement_admits(self.rules, ty, cell.0, cell.1))
            } else { partial = true; None };
            sites.push(SiteAssessment { cell, admits });
        }
        self.answer(e, if partial { Coverage::Partial } else { Coverage::Complete },
            Some(SitePage { sites, next: None }))
    }

    /// Check a spy's native target entry condition. Disguise exposure, route,
    /// detection and timing require additional domain models: partial result.
    pub fn infiltration(&mut self, actor: u64, target: u64) -> Answer<InfiltrationQuote> {
        let e = Evidence::NativeRead;
        if !self.budget.take(3) { return self.answer(e, Coverage::BudgetExhausted, None); }
        let (Some(spy), Some(site)) =
            (self.obs.current_contact(self.rules, actor), self.obs.current_contact(self.rules, target)) else {
            return self.answer(e, Coverage::Unknown, None);
        };
        if !spy.own || !self.obs.is_hostile(target) { return self.answer(e, Coverage::Unknown, None); }
        let Some(ty) = self.obs.object_type(self.rules, spy.type_id) else {
            return self.answer(e, Coverage::Unknown, None);
        };
        let Some(building) = self.obs.object_type(self.rules, site.type_id) else {
            return self.answer(e, Coverage::Unknown, None);
        };
        let native_entrance = ty.agent && ty.infiltrate && building.spyable
            && building.category == ObjectCategory::Building
            && self.obs.can_take_building(self.rules, actor, target);
        self.answer(e, Coverage::Partial, Some(InfiltrationQuote {
            native_entrance, from: spy.cell, target: site.cell,
            distance_cells: spy.cell.0.abs_diff(site.cell.0).max(spy.cell.1.abs_diff(site.cell.1)),
        }))
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    #[test]
    fn ap022_corridor_hidden_boundary_and_budget_stay_unknown() {
        let mut budget=QueryBudget::new(64);
        let (coverage,quote)=observed_corridor(&mut budget,(0,0),(2,0),|(x,y)|
            (y==0 && x<2).then_some(true));
        assert_eq!(coverage,Coverage::Unknown);
        assert!(quote.is_none());
        let mut budget=QueryBudget::new(32);
        let (coverage,quote)=observed_corridor(&mut budget,(0,0),(2,0),|(x,y)|
            (y==0 && x<=2).then_some(true));
        assert_eq!(coverage,Coverage::Partial);
        assert_eq!(quote.unwrap().distance_cells,2);
        let mut budget=QueryBudget::new(1);
        assert_eq!(observed_corridor(&mut budget,(0,0),(2,0),|_|Some(true)).0,Coverage::BudgetExhausted);
    }

    #[test]
    fn ap021_hidden_worlds_do_not_reveal_live_contact_or_fire() {
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nSpeed=5\nPrimary=Gun\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [Gun]\nDamage=30\nROF=20\nRange=6\nWarhead=Hit\nProjectile=Bullet\n\
             [Bullet]\nAG=yes\nAA=no\nInviso=yes\n\
             [Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )).expect("synthetic rules");
        for hidden_cell in [(20, 20), (25, 25)] {
            let mut sim = rival_arena(&rules, 0xA21);
            sim.intern_rule_type_ids(&rules);
            sim.resolve_type_handles(&rules);
            let owner = sim.interner.intern("Americans");
            let actor = sim.spawn_object("TANK", "Americans", 10, 10, 255, &rules).unwrap();
            let target = sim.spawn_object("TANK", "Russians", hidden_cell.0, hidden_cell.1, 255, &rules).unwrap();
            sim.fog = crate::sim::vision::FogState::new(32, 32);
            sim.fog.mark_visible_for_owner(owner, 10, 10);
            let observation = Observation::new(&sim, owner);
            let mut query = Query::new(&observation, &rules, QueryBudget::new(8));
            let contact = query.contact(None, target);
            assert_eq!(contact.coverage, Coverage::Unknown);
            assert!(contact.value.is_none());
            assert!(query.fire(actor, target).value.is_none());
            let mut hidden=Query::new(&observation,&rules,QueryBudget::new(12));
            let actor_type=observation.current_contact(&rules,actor).unwrap().type_id;
            assert_eq!(hidden.prospective_fire(actor_type,target).coverage,Coverage::Unknown);
            assert_eq!(hidden.combat_projection(actor,target,CombatScenario{
                incoming:Fire{unknown:true,..Fire::default()},approach:0,firing:90,withdrawal:0,
                recovery_per90:None,uptime_permille:1000}).coverage,Coverage::Unknown);
            assert!(matches!(query.contact(None, actor).value, Some(Contact::Current(_))));
            // A revealed current contact is observable; same API, no raw
            // host-world read or hidden actor-state side channel.
            sim.fog.mark_visible_for_owner(owner, hidden_cell.0, hidden_cell.1);
            let observation = Observation::new(&sim, owner);
            let mut query = Query::new(&observation, &rules, QueryBudget::new(1));
            let Some(Contact::Current(contact)) = query.contact(None, target).value else {
                panic!("current sighting");
            };
            assert_eq!(contact.cell, hidden_cell);
        }
    }

    #[test]
    fn ap030_prerequisite_observation_is_not_full_production_admission() {
        use crate::sim::arena_fixture::{clear_ground_ini,rival_arena};
        let rules=RuleSet::from_ini(&clear_ground_ini(
            "[BuildingTypes]\n0=LAB\n[LAB]\nStrength=500\n[VehicleTypes]\n0=PRODUCT\n[PRODUCT]\nStrength=100\nTechLevel=1\nCost=1000\nPrerequisite=LAB\n"
        )).expect("synthetic prerequisites");
        let mut sim=rival_arena(&rules,0xA31);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let product=sim.interner.intern("PRODUCT");
        {
            let obs=Observation::new(&sim,owner);
            let mut query=Query::new(&obs,&rules,QueryBudget::new(32));
            let q=query.prerequisites(product).value.expect("quote");
            assert_eq!(q.ordinary.condition(),Condition::Missing);
            assert_eq!(q.ordinary.branches[0].clauses[0].providers.len(),1);
        }
        sim.spawn_object("LAB","Americans",10,10,255,&rules).expect("lab");
        let obs=Observation::new(&sim,owner);
        let mut query=Query::new(&obs,&rules,QueryBudget::new(32));
        let q=query.prerequisites(product).value.expect("quote");
        assert_eq!(q.ordinary.condition(),Condition::Met);
        // A lab without a factory is not a delivery admission.
        assert!(q.build.producer.is_none());
        assert_eq!(Query::new(&obs,&rules,QueryBudget::new(3)).prerequisites(product).coverage,
            Coverage::BudgetExhausted);
    }

    #[test]
    fn ap030_visible_capture_base_cash_and_budget() {
        use crate::sim::arena_fixture::{clear_ground_ini,rival_arena};
        let rules=RuleSet::from_ini(&clear_ground_ini(
            "[BuildingTypes]\n0=OIL\n[OIL]\nStrength=500\nCapturable=yes\nProduceCashStartup=1000\nProduceCashAmount=100\nProduceCashDelay=100\n"
        )).expect("synthetic oil rules");
        let mut sim=rival_arena(&rules,0xA30);
        let owner=sim.interner.intern("Americans");
        let passive=sim.interner.intern("Neutral");
        let mut house=crate::sim::house_state::HouseState::new(passive,0,None,false,0,10);
        house.set_multiplay_passive_for_test(true);
        sim.houses.register(house);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let oil=sim.spawn_object("OIL","Neutral",10,10,255,&rules).expect("oil");
        let enemy_oil=sim.spawn_object("OIL","Russians",20,20,255,&rules).expect("enemy oil");
        sim.fog=crate::sim::vision::FogState::new(32,32);
        {
            let obs=Observation::new(&sim,owner);
            let mut query=Query::new(&obs,&rules,QueryBudget::new(8));
            assert_eq!(query.capture_income(oil).coverage,Coverage::Unknown);
        }
        sim.fog.mark_visible_for_owner(owner,10,10);
        sim.fog.mark_visible_for_owner(owner,20,20);
        let obs=Observation::new(&sim,owner);
        let mut query=Query::new(&obs,&rules,QueryBudget::new(8));
        let neutral=query.capture_income(oil).value.expect("visible oil");
        assert_eq!(neutral.base_terms.startup,Some(1000));
        assert_eq!(neutral.phase,CapturePhase::RearmedByCapture);
        assert_eq!(neutral.base_terms.periodic,Periodic::Known{
            amount:100,period:99,first:TickRange::exact(99)});
        let enemy=query.capture_income(enemy_oil).value.expect("visible enemy oil");
        assert_eq!(enemy.base_terms.startup,Some(0));
        assert_eq!(enemy.base_terms.periodic,Periodic::Unknown);
        assert_eq!(query.capture_income(oil).coverage,Coverage::BudgetExhausted);
    }

    #[test]
    fn ap021_query_budget_never_spends_partial_cost_or_underflows() {
        let mut budget = QueryBudget::new(3);
        assert!(!budget.take(4));
        assert_eq!(budget.remaining(), 3);
        assert!(budget.take(3));
        assert!(!budget.take(1));
        assert_eq!(budget.remaining(), 0);
    }
}
