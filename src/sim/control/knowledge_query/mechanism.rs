//! L0-08: typed read-only interpretation and caller-owned, bounded composition.
//! The adapters NEVER issue commands, simulate effects, merge snapshots, rank
//! candidates, search the world, or change an existing native predicate.
//! A condition is a labelled claim about ONE field, not an aggregate verdict.

use super::{Answer,Coverage,Evidence,Query,Stamp,ToolId,
    ActionCheck,AdmissionQuote,CheckOutcome,CheckReason,WeaponEffectQuote,
    DeploymentCheck,DeploymentQuote,DeploymentStatus,ServiceCheck,ServiceQuote,ServiceEvidence,
    CombinationQuote,GarrisonEffectQuote,GarrisonWeaponSource,InfiltrationEffectQuote,
    CaptureEffectQuote,PowerPassengerQuote,UpgradeEffectQuote,SpyMechanism,
    ProductionLine,ProductionForecast,ProductionPhase,EconomicAssetSubject,EconomicAssetQuote};
use crate::rules::combat_capability::WeaponMatch;
use crate::rules::ruleset::RuleSet;
use crate::sim::control::observation::{ActorState,Observation};
use crate::sim::intern::InternedId;
use crate::sim::world::EngineerBuildingAction;
use std::fmt;

/// This is a native typed adapter catalog, not a wire protocol or dynamic
/// function dispatcher. Each source tool remains independently callable.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum MechanismKind {
    Action, WeaponAgainst, Deployment, Service, CarrierCombination, GarrisonFire,
    Espionage, Engineer, AbsorberPower, BuildingUpgrade, Production, EconomicAsset,
}

impl MechanismKind {
    pub const ALL:&'static [Self]=&[
        Self::Action,Self::WeaponAgainst,Self::Deployment,Self::Service,
        Self::CarrierCombination,Self::GarrisonFire,Self::Espionage,Self::Engineer,
        Self::AbsorberPower,Self::BuildingUpgrade,Self::Production,Self::EconomicAsset,
    ];
    pub fn stable_id(self)->&'static str {
        match self {
            Self::Action=>"l0.mechanism.action",
            Self::WeaponAgainst=>"l0.mechanism.weapon_against",
            Self::Deployment=>"l0.mechanism.deployment",
            Self::Service=>"l0.mechanism.service",
            Self::CarrierCombination=>"l0.mechanism.carrier_combination",
            Self::GarrisonFire=>"l0.mechanism.garrison_fire",
            Self::Espionage=>"l0.mechanism.espionage",
            Self::Engineer=>"l0.mechanism.engineer",
            Self::AbsorberPower=>"l0.mechanism.absorber_power",
            Self::BuildingUpgrade=>"l0.mechanism.building_upgrade",
            Self::Production=>"l0.mechanism.production",
            Self::EconomicAsset=>"l0.mechanism.economic_asset",
        }
    }
    pub fn source_tool(self)->ToolId {
        match self {
            Self::Action=>ToolId::ActionAdmission,
            Self::WeaponAgainst=>ToolId::WeaponEffectAgainst,
            Self::Deployment=>ToolId::DeploymentQuote,
            Self::Service=>ToolId::ServiceQuote,
            Self::CarrierCombination=>ToolId::CombinationQuote,
            Self::GarrisonFire=>ToolId::GarrisonEffectQuote,
            Self::Espionage=>ToolId::InfiltrationEffectQuote,
            Self::Engineer=>ToolId::CaptureEffectQuote,
            Self::AbsorberPower=>ToolId::PowerPassengerQuote,
            Self::BuildingUpgrade=>ToolId::UpgradeEffectQuote,
            Self::Production=>ToolId::ProductionForecast,
            Self::EconomicAsset=>ToolId::EconomicAssetQuote,
        }
    }
    pub fn source_descriptor(self)->&'static super::registry::ToolDescriptor {
        self.source_tool().descriptor()
    }
}
/// Exact typed-adapter kind; other registered tools remain callable directly.
pub fn resolve_mechanism(id:&str)->Option<MechanismKind> {
    MechanismKind::ALL.iter().copied().find(|kind|kind.stable_id()==id)
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum MechanismQuestion {
    Action{actor:u64,action:ActionCheck},
    WeaponAgainst{actor:u64,slot:usize,target:u64},
    Deployment{actor:u64,check:DeploymentCheck},
    Service{actor:u64,check:ServiceCheck},
    CarrierCombination{passenger:u64,carrier:u64},
    GarrisonFire{infantry:u64,building:u64},
    Espionage{spy:u64,building:u64},
    Engineer{engineer:u64,building:u64},
    AbsorberPower{building:u64,passenger:Option<u64>},
    BuildingUpgrade{building:u64,upgrade_type:InternedId},
    Production{line:ProductionLine},
    EconomicAsset{subject:EconomicAssetSubject,horizon_frames:u32},
}
impl MechanismQuestion {
    pub fn kind(self)->MechanismKind {
        use MechanismKind as K;
        match self {
            Self::Action{..}=>K::Action,
            Self::WeaponAgainst{..}=>K::WeaponAgainst,
            Self::Deployment{..}=>K::Deployment,
            Self::Service{..}=>K::Service,
            Self::CarrierCombination{..}=>K::CarrierCombination,
            Self::GarrisonFire{..}=>K::GarrisonFire,
            Self::Espionage{..}=>K::Espionage,
            Self::Engineer{..}=>K::Engineer,
            Self::AbsorberPower{..}=>K::AbsorberPower,
            Self::BuildingUpgrade{..}=>K::BuildingUpgrade,
            Self::Production{..}=>K::Production,
            Self::EconomicAsset{..}=>K::EconomicAsset,
        }
    }
}

/// Retain the entire underlying typed value without JSON conversion, loss of
/// sentinels, invented defaults, or a second lookup. Conditions/effects point
/// to fields in this payload; callers may pattern-match it for actual values.
#[derive(Debug,Clone)]
pub enum MechanismDetail {
    Action(AdmissionQuote),
    WeaponAgainst(WeaponEffectQuote),
    Deployment(DeploymentQuote),
    Service(ServiceQuote),
    CarrierCombination(CombinationQuote),
    GarrisonFire(GarrisonEffectQuote),
    Espionage(InfiltrationEffectQuote),
    Engineer(CaptureEffectQuote),
    AbsorberPower(PowerPassengerQuote),
    BuildingUpgrade(UpgradeEffectQuote),
    Production(ProductionForecast),
    EconomicAsset(EconomicAssetQuote),
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct SourceTrace {
    pub tool:ToolId,
    pub stamp:Stamp,
    pub evidence:Evidence,
    pub coverage:Coverage,
    /// Nominal budget consumed by the original query, not elapsed time.
    pub work_spent:usize,
}

/// The roles prevent treating a factual "false" (e.g. not currently linked)
/// as native refusal, or treating a rule flag as present-instance admission.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ConditionRole { Rule, CurrentFact, NativePredicate, ModelPredicate, FutureAssumption }

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ConditionState { Yes, No, Unknown, NotEvaluated, Deferred, PreconditionsOnly, Assumed, NotApplicable }

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum ConditionKey {
    ActorOrderable, ActorOutsideProtection, NativeAction, NativeEntry, Occupiable,
    CargoMembership, OwnOccupantMembership, Linked, Gunner, OpenTopped,
    Occupier, OccupationFire, SpyAgent, Infiltrate, Spyable,
    EngineerActionAvailable, TargetNotControlImmune, OrdinaryMatch,
    HasConversion, NativePlacement, CompatibleServiceType, ServiceContact,
    RetainedDock, ServiceMission, NativeService, RepairBayAvailable, SiteRadioContact, Absorber,
    CargoEntry, OnlineLatch, NotWarped, NoEmp, HostTypeMatches, NativeHostGate,
    HeldProduct, ProducerNotFrozen, NotSuspended, CanAffordNextCharge,
    LiveAsset, OperationalAsset, NonpassiveOwner, FutureEntrySucceeds,
    FutureFireAdmitted, FutureConversionSucceeds, FutureInstallationSucceeds,
    FutureProductionContinuity, FutureAssetContinuity, FutureInfiltrationSucceeds,
    FutureEngineerInteractionSucceeds, FutureServiceSucceeds,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct ConditionFact {
    pub key:ConditionKey,
    pub role:ConditionRole,
    pub state:ConditionState,
    pub evidence:Evidence,
    /// Diagnostic field label in MechanismDetail; not a dynamic accessor.
    pub field:&'static str,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum EffectKey {
    CurrentWeaponRecord, OrdinaryWeaponModel, WeaponReplacement, OpenTopPermission,
    CargoLink, OccupantLink, OccupationWeapon, OccupationReach, Conversion,
    ServiceRelation, RadarReset, Blackout, StolenTech, UndoReverseEngineering,
    ResetSuper, GrantSuper, StolenCash, ProductionVeterancy, Sabotage,
    RevealProduction, RevealRadar, OwnershipTransfer, EngineerDamage,
    EngineerRepair, EngineerOtherEntry, RatedExtraPower, RatedExtraAfterEntry,
    InstalledUpgradeSlots, CandidateUpgradePower, CandidateUpgradeCash,
    CandidateUpgradeSuper, CandidateUpgradeWeapon, HeldProduct,
    ConditionalProductionCompletion, StartupCash, PeriodicCash, EconomicRuleProfile,
}
/// Retained describes an existing native record, not evidence that an
/// attack/transfer/installation/service was performed by this query.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum EffectPhase {
    Configured, Retained, CurrentModel, Conditional, Unknown,
    /// Inapplicable to this specific model/branch, not global native denial.
    NotApplicable,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct EffectFact {
    pub key:EffectKey,
    pub phase:EffectPhase,
    pub evidence:Evidence,
    pub field:&'static str,
    /// For array/vector fields only; no target is dereferenced.
    pub component:Option<usize>,
}

/// Composition semantics, not a general effect algebra. Never sum two
/// alternative weapon modes, apply a conditional result to another query,
/// or choose between valid alternatives.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum CompositionMode {
    SeparateClaims, GunnerReplacementNotSum, GarrisonSourceAlternative,
    StockSpyPriority, AresSpyConfiguredArms, EngineerExclusiveAction,
    RatedComponentNotMeter, UpgradeCandidateNotInstalled,
    ConditionalCompletionNotDelivery, NominalCashNotWallet,
}

#[derive(Debug,Clone)]
pub struct MechanismReport {
    pub question:MechanismQuestion,
    pub source:SourceTrace,
    pub composition:CompositionMode,
    pub conditions:Vec<ConditionFact>,
    pub effects:Vec<EffectFact>,
    /// None on an unknown/unavailable source or no payload before exhaustion.
    /// Never treat empty conditions/effects as satisfied, complete, or safe.
    pub detail:Option<MechanismDetail>,
}
impl MechanismReport {
    pub fn kind(&self)->MechanismKind {self.question.kind()}
}

fn condition_state(v:Option<bool>)->ConditionState {
    match v {Some(true)=>ConditionState::Yes,Some(false)=>ConditionState::No,None=>ConditionState::Unknown}
}
fn action_state(v:CheckOutcome)->ConditionState {
    match v {
        CheckOutcome::Satisfied=>ConditionState::Yes,
        CheckOutcome::Rejected=>ConditionState::No,
        CheckOutcome::Deferred=>ConditionState::Deferred,
        CheckOutcome::PreconditionsOnly=>ConditionState::PreconditionsOnly,
        CheckOutcome::Unknown=>ConditionState::Unknown,
        CheckOutcome::NotEvaluated=>ConditionState::NotEvaluated,
    }
}

struct Facts {
    composition:CompositionMode,
    conditions:Vec<ConditionFact>,
    effects:Vec<EffectFact>,
}
impl Facts {
    fn new()->Self {
        Self{composition:CompositionMode::SeparateClaims,conditions:Vec::new(),effects:Vec::new()}
    }
    fn check(&mut self,key:ConditionKey,role:ConditionRole,state:ConditionState,evidence:Evidence,field:&'static str) {
        self.conditions.push(ConditionFact{key,role,state,evidence,field});
    }
    fn rule(&mut self,key:ConditionKey,v:bool,field:&'static str) {
        self.check(key,ConditionRole::Rule,condition_state(Some(v)),Evidence::ResolvedRules,field);
    }
    fn current(&mut self,key:ConditionKey,v:Option<bool>,field:&'static str) {
        self.check(key,ConditionRole::CurrentFact,condition_state(v),Evidence::NativeRead,field);
    }
    fn gate(&mut self,key:ConditionKey,v:Option<bool>,field:&'static str) {
        self.check(key,ConditionRole::NativePredicate,condition_state(v),Evidence::NativeRead,field);
    }
    fn assumption(&mut self,key:ConditionKey,field:&'static str) {
        self.check(key,ConditionRole::FutureAssumption,ConditionState::Assumed,Evidence::Model,field);
    }
    fn effect(&mut self,key:EffectKey,phase:EffectPhase,evidence:Evidence,field:&'static str,component:Option<usize>) {
        self.effects.push(EffectFact{key,phase,evidence,field,component});
    }
    fn actor(&mut self,a:&ActorState) {
        self.current(ConditionKey::ActorOrderable,Some(a.scope.orderable),"actor.scope.orderable");
        self.current(ConditionKey::ActorOutsideProtection,Some(!a.scope.excluded_by_hand_or_team),"actor.scope.excluded_by_hand_or_team (negated)");
    }
    fn transport(&mut self,t:&super::TransportQuote) {
        use ConditionKey as C;
        self.current(C::CargoMembership,t.cargo_member,"transport.cargo_member");
        self.current(C::Linked,Some(t.linked_to_carrier),"transport.linked_to_carrier");
        self.gate(C::NativeEntry,t.native_can_enter,"transport.native_can_enter");
        if t.linked_to_carrier && t.cargo_member==Some(true) {
            self.effect(EffectKey::CargoLink,EffectPhase::Retained,Evidence::NativeRead,"transport.cargo_member",None);
        }
    }
    fn optional_effect(&mut self,key:EffectKey,available:bool,phase:EffectPhase,evidence:Evidence,field:&'static str) {
        self.effect(key,if available{phase}else{EffectPhase::Unknown},evidence,field,None);
    }
}

fn spy_key(s:&SpyMechanism)->EffectKey {
    match s {
        SpyMechanism::RadarReset=>EffectKey::RadarReset,
        SpyMechanism::PowerOutage{..}=>EffectKey::Blackout,
        SpyMechanism::StockTech{..}|SpyMechanism::AresTech{..}=>EffectKey::StolenTech,
        SpyMechanism::UndoReverseEngineering=>EffectKey::UndoReverseEngineering,
        SpyMechanism::ResetStockSuper{..}|SpyMechanism::ResetAresBuildingSupers=>EffectKey::ResetSuper,
        SpyMechanism::GrantAresSuper{..}=>EffectKey::GrantSuper,
        SpyMechanism::Cash{..}=>EffectKey::StolenCash,
        SpyMechanism::Veterancy(_)=>EffectKey::ProductionVeterancy,
        SpyMechanism::Sabotage{..}=>EffectKey::Sabotage,
        SpyMechanism::RevealProduction=>EffectKey::RevealProduction,
        SpyMechanism::RevealRadar=>EffectKey::RevealRadar,
    }
}

/// Only normalizes already obtained fields. All variable-size vectors
/// touched here are bounded by the corresponding special/economic contract
/// (spy arms <= 11; candidate upgrade slots <= 3). No new world reads.
fn normalize(question:MechanismQuestion,detail:&MechanismDetail)->Facts {
    use ConditionKey as C;
    use EffectKey as E;
    use EffectPhase as P;
    use Evidence as V;
    use CompositionMode as M;
    let mut f=Facts::new();
    match detail {
        MechanismDetail::Action(q)=>{
            f.current(C::ActorOrderable,Some(q.scope.orderable),"scope.orderable");
            f.current(C::ActorOutsideProtection,Some(!q.scope.excluded_by_hand_or_team),"scope.excluded_by_hand_or_team (negated)");
            // Preserve exact outcome and reason in the payload. A MoveCell
            // precondition is not the same thing as a native complete gate.
            let role=if matches!(q.reason,CheckReason::NativePredicateTrue|CheckReason::NativePredicateFalse|
                CheckReason::NativeFireError(_)|CheckReason::NativeFireUnavailable) {
                ConditionRole::NativePredicate
            }else{ConditionRole::CurrentFact};
            f.check(C::NativeAction,role,action_state(q.outcome),V::NativeRead,"outcome");
        }
        MechanismDetail::WeaponAgainst(q)=>{
            if q.weapon.effect==crate::rules::combat_capability::WeaponEffect::MindControl
                || q.weapon.warhead_flags.is_some_and(|flags|flags.mind_control) {
                f.current(C::TargetNotControlImmune,q.target_control_immune.map(|v|!v),"target_control_immune (negated)");
            }
            let regime=match q.ordinary_match.as_ref() {
                Some(WeaponMatch::Direct(_))=>ConditionState::Yes,
                Some(WeaponMatch::Incompatible)=>ConditionState::No,
                Some(WeaponMatch::Unmodeled(_))|None=>ConditionState::Unknown,
            };
            f.check(C::OrdinaryMatch,ConditionRole::ModelPredicate,regime,V::Model,"ordinary_match");
            f.effect(E::CurrentWeaponRecord,P::Retained,V::NativeRead,"weapon",None);
            // Unmodeled special effects are not HP, even when an authored
            // damage number or an immune flag is present.
            let phase=match regime {
                ConditionState::Yes=>P::Conditional,
                ConditionState::No=>P::NotApplicable,
                _=>P::Unknown,
            };
            f.effect(E::OrdinaryWeaponModel,phase,V::Model,"ordinary_match",None);
            f.assumption(C::FutureFireAdmitted,"fire admission/impact not evaluated by this model");
        }
        MechanismDetail::Deployment(q)=>{
            f.actor(&q.actor);
            let has=match q.check {
                DeploymentCheck::AtCell{..}=>q.deploys_into.is_some(),
                DeploymentCheck::Repack=>q.undeploys_into.is_some(),
            };
            f.rule(C::HasConversion,has,"deploys_into / undeploys_into");
            let state=match q.status {
                DeploymentStatus::PredicateEvaluated=>condition_state(q.native_predicate),
                DeploymentStatus::NotOrderable|DeploymentStatus::BudgetExhausted=>ConditionState::NotEvaluated,
                _=>ConditionState::Unknown,
            };
            f.check(C::NativePlacement,ConditionRole::NativePredicate,state,V::NativeRead,"native_predicate");
            f.optional_effect(E::Conversion,has,P::Configured,V::ResolvedRules,"deploys_into / undeploys_into");
            f.assumption(C::FutureConversionSucceeds,"conversion/arrival/placement execution");
        }
        MechanismDetail::Service(q)=>{
            f.actor(&q.actor);
            match q.service {
                ServiceEvidence::RepairBay{available_for_actor,mutual_contact,service_mission_observed,native_can_visit}=>{
                    f.current(C::ServiceContact,Some(mutual_contact),"service.mutual_contact");
                    f.current(C::ServiceMission,Some(service_mission_observed),"service.service_mission_observed");
                    f.current(C::RepairBayAvailable,Some(available_for_actor),"service.available_for_actor");
                    f.gate(C::NativeService,native_can_visit,"service.native_can_visit");
                    if mutual_contact {f.effect(E::ServiceRelation,P::Retained,V::NativeRead,"service.mutual_contact",None);}
                }
                ServiceEvidence::AirDock{compatible_type,retained_dock_matches,actor_radio_slot0_matches,
                    site_radio_checked,site_radio_slot,..}=>{
                    f.rule(C::CompatibleServiceType,compatible_type,"service.compatible_type");
                    f.current(C::RetainedDock,retained_dock_matches,"service.retained_dock_matches");
                    f.current(C::ServiceContact,Some(actor_radio_slot0_matches),"service.actor_radio_slot0_matches");
                    f.current(C::SiteRadioContact,site_radio_checked.then_some(site_radio_slot.is_some()),"service.site_radio_slot");
                    // This service variant deliberately has no native free-pad
                    // predicate. Radio contact is not admission.
                    f.check(C::NativeService,ConditionRole::NativePredicate,ConditionState::NotEvaluated,V::NativeRead,"no free-pad predicate");
                    if retained_dock_matches==Some(true) {
                        f.effect(E::ServiceRelation,P::Retained,V::NativeRead,"service.retained_dock_matches",None);
                    }
                }
                ServiceEvidence::TankBunker{mutual_contact,installed,native_can_enter}=>{
                    f.current(C::ServiceContact,Some(mutual_contact),"service.mutual_contact");
                    f.current(C::Linked,Some(installed),"service.installed");
                    f.gate(C::NativeService,native_can_enter,"service.native_can_enter");
                    if installed {f.effect(E::ServiceRelation,P::Retained,V::NativeRead,"service.installed",None);}
                }
            }
            f.assumption(C::FutureServiceSucceeds,"service/landing/refill not performed");
        }
        MechanismDetail::CarrierCombination(q)=>{
            f.composition=M::GunnerReplacementNotSum;
            f.transport(&q.transport);
            f.rule(C::Gunner,q.transport.gunner,"transport.gunner");
            f.rule(C::OpenTopped,q.open_topped,"open_topped");
            f.rule(C::Absorber,q.power_absorber,"power_absorber");
            if q.open_topped {f.effect(E::OpenTopPermission,P::Configured,V::ResolvedRules,"open_topped",None);}
            if let Some(g)=&q.gunner_mode {
                f.optional_effect(E::CurrentWeaponRecord,g.current_weapon.is_some(),P::Retained,V::NativeRead,"gunner_mode.current_weapon");
                f.optional_effect(E::WeaponReplacement,g.conditional_weapon.is_some(),P::Conditional,V::Model,"gunner_mode.conditional_weapon");
            } else if q.transport.gunner {
                f.effect(E::WeaponReplacement,P::Unknown,V::Model,"gunner_mode",None);
            }
            f.assumption(C::FutureEntrySucceeds,"successful entry and, for replacement, receipt of the gunner seat");
        }
        MechanismDetail::GarrisonFire(q)=>{
            f.composition=M::GarrisonSourceAlternative;
            let g=&q.garrison;
            f.rule(C::Occupier,g.occupier,"garrison.occupier");
            f.rule(C::Occupiable,g.can_be_occupied,"garrison.can_be_occupied");
            f.rule(C::OccupationFire,q.source!=GarrisonWeaponSource::Disabled,"source");
            f.current(C::OwnOccupantMembership,g.own_occupant_member,"garrison.own_occupant_member");
            f.current(C::Linked,Some(g.linked_to_building),"garrison.linked_to_building");
            f.gate(C::NativeEntry,g.native_can_garrison,"garrison.native_can_garrison");
            if g.linked_to_building && g.own_occupant_member==Some(true) {
                f.effect(E::OccupantLink,P::Retained,V::NativeRead,"garrison.own_occupant_member",None);
            }
            if q.source!=GarrisonWeaponSource::Disabled {
                f.optional_effect(E::OccupationReach,q.conditional_base_reach_cells.is_some(),P::Conditional,V::Model,"conditional_base_reach_cells");
                match q.source {
                    GarrisonWeaponSource::YRInfantryRecord=>f.optional_effect(E::OccupationWeapon,
                        q.conditional_occupant_weapon.is_some(),P::Conditional,V::Model,"conditional_occupant_weapon"),
                    GarrisonWeaponSource::Ra2BuildingSlots=>{
                        for (i,slot) in q.ra2_building_weapon_slots.iter().enumerate() {
                            if slot.is_some(){f.effect(E::OccupationWeapon,P::Configured,V::ResolvedRules,"ra2_building_weapon_slots",Some(i));}
                        }
                    }
                    GarrisonWeaponSource::Disabled=>{}
                }
            }
            if q.own_current_slot0.is_some(){f.effect(E::CurrentWeaponRecord,P::Retained,V::NativeRead,"own_current_slot0",None);}
            f.assumption(C::FutureEntrySucceeds,"occupation and selection of the firing occupant");
            f.assumption(C::FutureFireAdmitted,"actual weapon/target admission");
        }
        MechanismDetail::Espionage(q)=>{
            if q.agent && q.infiltrate && q.spyable {
                f.composition=if q.ares_custom{M::AresSpyConfiguredArms}else{M::StockSpyPriority};
            }
            f.actor(&q.actor);
            f.rule(C::SpyAgent,q.agent,"agent");
            f.rule(C::Infiltrate,q.infiltrate,"infiltrate");
            f.rule(C::Spyable,q.spyable,"spyable");
            f.gate(C::NativeEntry,q.native_entrance,"native_entrance");
            // Authored arms, including ones with live parameters unknown.
            // Do NOT turn native entry or configured amount into a receipt.
            for (i,arm) in q.conditional_mechanisms.iter().enumerate(){
                f.effect(spy_key(arm),P::Configured,V::ResolvedRules,"conditional_mechanisms",Some(i));
            }
            f.assumption(C::FutureInfiltrationSucceeds,"successful infiltration and relevant live effect gates");
        }
        MechanismDetail::Engineer(q)=>{
            f.composition=M::EngineerExclusiveAction;
            let state=if q.native_action_evaluated {
                condition_state(q.native_action.map(|a|!matches!(a,EngineerBuildingAction::NoEnter|EngineerBuildingAction::Repair(false))))
            }else{ConditionState::NotEvaluated};
            // Existence of an action arm is not the generic Capture click.
            f.check(C::EngineerActionAvailable,ConditionRole::NativePredicate,state,V::NativeRead,"native_action");
            match q.native_action {
                Some(EngineerBuildingAction::Capture) if q.conditional_ownership_transfer=>
                    f.effect(E::OwnershipTransfer,P::Conditional,V::NativeRead,"conditional_ownership_transfer",None),
                Some(EngineerBuildingAction::Damage)=>f.effect(E::EngineerDamage,P::Conditional,V::NativeRead,"native_action",None),
                Some(EngineerBuildingAction::Repair(true))=>f.effect(E::EngineerRepair,P::Conditional,V::NativeRead,"native_action",None),
                Some(EngineerBuildingAction::EnterHospital|EngineerBuildingAction::EnterGrinder)=>
                    f.effect(E::EngineerOtherEntry,P::Conditional,V::NativeRead,"native_action",None),
                _=>{}
            }
            f.assumption(C::FutureEngineerInteractionSucceeds,"completion of the selected native action arm");
        }
        MechanismDetail::AbsorberPower(q)=>{
            f.composition=M::RatedComponentNotMeter;
            f.rule(C::Absorber,q.infantry_absorb||q.unit_absorb,"infantry_absorb / unit_absorb");
            f.current(C::OnlineLatch,Some(q.online_latch),"online_latch");
            f.current(C::NotWarped,Some(!q.warped_out),"warped_out (negated)");
            f.current(C::NoEmp,Some(q.emp_remaining<=0),"emp_remaining");
            if let Some(t)=&q.passenger {
                // Use the nested payload's exact fields. The selected click
                // row and CanEnterTransport remain independent predicates.
                f.current(C::CargoMembership,t.cargo_member,"passenger.cargo_member");
                f.gate(C::CargoEntry,t.native_can_enter,"passenger.native_can_enter");
            }
            if matches!(question,MechanismQuestion::AbsorberPower{passenger:Some(_),..}) {
                if q.passenger.is_none() {
                    f.current(C::CargoMembership,None,"passenger.cargo_member");
                    f.gate(C::CargoEntry,None,"passenger.native_can_enter");
                }
                f.gate(C::NativeEntry,q.native_absorb_entry,"native_absorb_entry");
                f.optional_effect(E::RatedExtraAfterEntry,q.conditional_rated_extra_after_entry.is_some(),P::Conditional,V::Model,"conditional_rated_extra_after_entry");
                f.assumption(C::FutureEntrySucceeds,"one distinct passenger successfully absorbed");
            }
            // A calculation of current rated output remains a Model even
            // with live cargo/online facts. It is not actual metered output.
            f.optional_effect(E::RatedExtraPower,q.current_rated_extra.is_some(),P::CurrentModel,V::Model,"current_rated_extra");
        }
        MechanismDetail::BuildingUpgrade(q)=>{
            f.composition=M::UpgradeCandidateNotInstalled;
            f.rule(C::HostTypeMatches,q.host_type_matches,"host_type_matches");
            f.gate(C::NativeHostGate,Some(q.native_host_accepts),"native_host_accepts");
            f.effect(E::InstalledUpgradeSlots,P::Retained,V::NativeRead,"installed_types",None);
            f.effect(E::CandidateUpgradePower,P::Configured,V::ResolvedRules,"upgrade_rated_power",None);
            f.effect(E::CandidateUpgradeCash,P::Configured,V::ResolvedRules,"upgrade_cash_startup / upgrade_cash_amount / upgrade_cash_delay",None);
            for (i,weapon) in q.upgrade_weapon_slots.iter().enumerate(){
                if weapon.is_some(){f.effect(E::CandidateUpgradeWeapon,P::Configured,V::ResolvedRules,"upgrade_weapon_slots",Some(i));}
            }
            for (i,sup) in q.authored_supers.iter().enumerate(){
                if sup.is_some(){f.effect(E::CandidateUpgradeSuper,P::Configured,V::ResolvedRules,"authored_supers",Some(i));}
            }
            f.assumption(C::FutureInstallationSucceeds,"purchase, placement and installation not evaluated");
        }
        MechanismDetail::Production(q)=>{
            f.composition=M::ConditionalCompletionNotDelivery;
            f.current(C::HeldProduct,Some(q.type_id.is_some()),"type_id");
            f.current(C::ProducerNotFrozen,q.producer_frozen.map(|v|!v),"producer_frozen (negated)");
            f.current(C::NotSuspended,Some(!q.suspended),"suspended (negated)");
            f.check(C::CanAffordNextCharge,ConditionRole::ModelPredicate,condition_state(q.can_afford_next_step_now),V::Model,"can_afford_next_step_now");
            if q.type_id.is_some(){f.effect(E::HeldProduct,P::Retained,V::NativeRead,"type_id / held_entity",None);}
            if q.phase==ProductionPhase::HeldComplete {
                f.effect(E::ConditionalProductionCompletion,P::Retained,V::NativeRead,"phase / progress (held, not delivered)",None);
            } else if q.phase==ProductionPhase::Empty {
                f.effect(E::ConditionalProductionCompletion,P::NotApplicable,V::NativeRead,"phase (no held product)",None);
            } else {
                f.optional_effect(E::ConditionalProductionCompletion,q.conditional_completion_frames.is_some(),P::Conditional,V::Model,"conditional_completion_frames");
                f.assumption(C::FutureProductionContinuity,"unchanged cadence, active timer, all costs paid");
            }
        }
        MechanismDetail::EconomicAsset(q)=>{
            f.composition=M::NominalCashNotWallet;
            f.current(C::LiveAsset,q.live_now,"live_now");
            f.current(C::OperationalAsset,q.operational_now,"operational_now");
            f.current(C::NonpassiveOwner,q.passive_owner.map(|v|!v),"passive_owner (negated)");
            f.current(C::NotWarped,q.warped_now.map(|v|!v),"warped_now (negated)");
            f.effect(E::EconomicRuleProfile,P::Configured,V::ResolvedRules,"mechanisms",None);
            f.effect(E::StartupCash,P::Configured,V::ResolvedRules,"mechanisms.produce_cash_startup / startup_condition",None);
            f.optional_effect(E::PeriodicCash,q.conditional_nominal_cash.is_some(),P::Conditional,V::Model,"conditional_nominal_cash");
            f.assumption(C::FutureAssetContinuity,"every future native visit, continuously live, nonpassive, operational and unwarped");
        }
    }
    f
}

/// Constant nominal allowance for the dispatch and bounded field projection.
/// The source tool charges its own work against the SAME budget. No deadline
/// or measured wall-clock claim is made.
pub const MECHANISM_ADAPTER_WORK:usize=2;
/// Caller can ask for fewer items; larger page limits are clamped here.
pub const MAX_MECHANISM_PAGE_ITEMS:usize=32;
pub const MECHANISM_PAGE_WORK:usize=1;

impl<'a,'world> Query<'a,'world> {
    pub fn mechanism_quote(&mut self,question:MechanismQuestion)->Answer<MechanismReport> {
        if !self.budget.take(MECHANISM_ADAPTER_WORK) {
            return self.answer(ToolId::MechanismQuote,Evidence::Model,Coverage::BudgetExhausted,None);
        }
        let before=self.budget.remaining();
        let obs=self.obs;
        // Keep every adapter under the existing isolated native dummy scope,
        // even tools originally called only inside Board scope. No new
        // predicate, direct entity accessor or foreign read is introduced.
        macro_rules! read {
            ($call:expr,$variant:ident)=>{{
                let a=obs.with_l0_advisor_dummy_scope(||$call);
                (SourceTrace{tool:a.tool,stamp:a.stamp,evidence:a.evidence,coverage:a.coverage,
                    work_spent:before-self.budget.remaining()},a.value.map(MechanismDetail::$variant))
            }};
        }
        let (source,detail)=match question {
            MechanismQuestion::Action{actor,action}=>read!(self.action_admission(actor,action),Action),
            MechanismQuestion::WeaponAgainst{actor,slot,target}=>read!(self.weapon_effect_against(actor,slot,target),WeaponAgainst),
            MechanismQuestion::Deployment{actor,check}=>read!(self.deployment_quote(actor,check),Deployment),
            MechanismQuestion::Service{actor,check}=>read!(self.service_quote(actor,check),Service),
            MechanismQuestion::CarrierCombination{passenger,carrier}=>read!(self.combination_quote(passenger,carrier),CarrierCombination),
            MechanismQuestion::GarrisonFire{infantry,building}=>read!(self.garrison_effect_quote(infantry,building),GarrisonFire),
            MechanismQuestion::Espionage{spy,building}=>read!(self.infiltration_effect_quote(spy,building),Espionage),
            MechanismQuestion::Engineer{engineer,building}=>read!(self.capture_effect_quote(engineer,building),Engineer),
            MechanismQuestion::AbsorberPower{building,passenger}=>read!(self.power_passenger_quote(building,passenger),AbsorberPower),
            MechanismQuestion::BuildingUpgrade{building,upgrade_type}=>read!(self.upgrade_effect_quote(building,upgrade_type),BuildingUpgrade),
            MechanismQuestion::Production{line}=>read!(self.production_forecast(line),Production),
            MechanismQuestion::EconomicAsset{subject,horizon_frames}=>read!(self.economic_asset_quote(subject,horizon_frames),EconomicAsset),
        };
        debug_assert_eq!(source.tool,question.kind().source_tool());
        debug_assert_eq!(source.stamp,self.stamp());
        let facts=detail.as_ref().map(|d|normalize(question,d)).unwrap_or_else(Facts::new);
        self.answer(ToolId::MechanismQuote,source.evidence,source.coverage,Some(MechanismReport{
            question,source,composition:facts.composition,conditions:facts.conditions,
            effects:facts.effects,detail}))
    }
}

/// Opaque local continuation: holds the exact immutable input slice and the
/// exact observation and rule borrows. No pointer value is serialized or
/// exposed; caller cannot forge an index or resume across observations even
/// if their cheap Stamp fields happen to be equal.
#[derive(Clone,Copy)]
pub struct MechanismCursor<'q,'a,'world> {
    questions:&'q [MechanismQuestion],
    next_index:usize,
    stamp:Stamp,
    observation:&'a Observation<'world>,
    rules:&'a RuleSet,
}
impl MechanismCursor<'_,'_,'_> {
    pub fn next_index(&self)->usize {self.next_index}
    pub fn total_questions(&self)->usize {self.questions.len()}
    pub fn stamp(&self)->Stamp {self.stamp}
}
impl fmt::Debug for MechanismCursor<'_,'_,'_> {
    fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result {
        f.debug_struct("MechanismCursor").field("next_index",&self.next_index)
            .field("total_questions",&self.questions.len()).field("stamp",&self.stamp).finish()
    }
}

#[derive(Debug,Clone,Copy)]
pub enum MechanismBatchRequest<'q,'a,'world> {
    Start(&'q [MechanismQuestion]),
    Continue(MechanismCursor<'q,'a,'world>),
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum BatchStop {
    /// Every question in the original slice visited, including unavailable
    /// results; does NOT claim all mechanisms are known or all gates passed.
    Finished,
    PageLimit,
    BudgetExhausted,
    SnapshotMismatch,
    InvalidPageLimit,
}

#[derive(Debug,Clone)]
pub struct MechanismBatchItem {
    pub index:usize,
    pub question:MechanismQuestion,
    pub answer:Answer<MechanismReport>,
    /// A partial result belonging to this exact index is preserved. Retry
    /// the item in full on continuation; callers replace this index rather
    /// than adding its effect to the prior partial result.
    pub retry_required:bool,
}

#[derive(Debug,Clone)]
pub struct MechanismPage<'q,'a,'world> {
    pub start_index:usize,
    /// All earlier input indices in this page were visited and not stopped
    /// by budget; Unknown results remain represented as Unknown.
    pub visited_end_exclusive:usize,
    pub total_questions:usize,
    pub effective_page_limit:usize,
    pub items:Vec<MechanismBatchItem>,
    pub stop:BatchStop,
    pub next:Option<MechanismCursor<'q,'a,'world>>,
    pub work_spent:usize,
    pub remaining_work:usize,
}

impl<'a,'world> Query<'a,'world> {
    /// Bounded traversal of exactly the caller's ordered list. No speculative
    /// or dependent execution: each item sees precisely the same world.
    /// The envelope's Model evidence describes mixed-source packaging only;
    /// preserve and inspect each item's original source evidence/coverage.
    pub fn mechanism_batch<'q>(&mut self,request:MechanismBatchRequest<'q,'a,'world>,max_items:usize)
        ->Answer<MechanismPage<'q,'a,'world>> {
        let e=Evidence::Model;
        let before=self.budget.remaining();
        let stamp=self.stamp();
        let obs=self.obs;
        let rules=self.rules;
        let (questions,start,valid)=match request {
            MechanismBatchRequest::Start(questions)=>(questions,0,true),
            MechanismBatchRequest::Continue(cursor)=>(cursor.questions,cursor.next_index,
                cursor.stamp==stamp && std::ptr::eq(cursor.observation,obs) && std::ptr::eq(cursor.rules,rules)),
        };
        let cap=max_items.min(MAX_MECHANISM_PAGE_ITEMS);
        let mut page=MechanismPage{start_index:start,visited_end_exclusive:start,total_questions:questions.len(),
            effective_page_limit:cap,items:Vec::new(),stop:BatchStop::Finished,next:None,
            work_spent:0,remaining_work:before};
        // Validate without using the old observation. No native work, no
        // result payload from the old snapshot, and no continuation on error.
        if !valid || start>questions.len() {
            page.stop=BatchStop::SnapshotMismatch;
            return self.answer(ToolId::MechanismBatch,e,Coverage::Unknown,Some(page));
        }
        if cap==0 {
            page.stop=BatchStop::InvalidPageLimit;
            return self.answer(ToolId::MechanismBatch,e,Coverage::Unknown,Some(page));
        }
        // Empty traversal is complete as input iteration only; no world
        // conclusion is implied by zero items. No header work is charged.
        if start==questions.len() {
            return self.answer(ToolId::MechanismBatch,e,Coverage::Complete,Some(page));
        }
        if !self.budget.take(MECHANISM_PAGE_WORK) {
            page.stop=BatchStop::BudgetExhausted;
        } else {
            let end=start.saturating_add(cap).min(questions.len());
            for index in start..end {
                let question=questions[index];
                let answer=self.mechanism_quote(question);
                let retry_required=answer.coverage==Coverage::BudgetExhausted;
                page.items.push(MechanismBatchItem{index,question,answer,retry_required});
                if retry_required {
                    page.stop=BatchStop::BudgetExhausted;
                    break;
                }
                // Unknown is a completed inspection, not absence or native
                // rejection. Do not loop forever retrying unknown contacts.
                page.visited_end_exclusive=index+1;
            }
            if page.stop!=BatchStop::BudgetExhausted && page.visited_end_exclusive<questions.len() {
                page.stop=BatchStop::PageLimit;
            }
        }
        if matches!(page.stop,BatchStop::PageLimit|BatchStop::BudgetExhausted) {
            page.next=Some(MechanismCursor{questions,next_index:page.visited_end_exclusive,
                stamp,observation:obs,rules});
        }
        page.remaining_work=self.budget.remaining();
        page.work_spent=before-page.remaining_work;
        let coverage=match page.stop {
            BatchStop::BudgetExhausted=>Coverage::BudgetExhausted,
            BatchStop::PageLimit=>Coverage::Partial,
            BatchStop::Finished if page.items.iter().all(|item|item.answer.coverage==Coverage::Complete)=>Coverage::Complete,
            BatchStop::Finished=>Coverage::Partial,
            BatchStop::InvalidPageLimit|BatchStop::SnapshotMismatch=>Coverage::Unknown,
        };
        self.answer(ToolId::MechanismBatch,e,coverage,Some(page))
    }
}

#[cfg(all(test,tests_sim_c_g))]
mod tests {
    use super::*;
    use super::super::QueryBudget;
    use crate::sim::arena_fixture::{clear_ground_ini,rival_arena};
    use crate::sim::control::observation::Observation;
    use crate::sim::production::ProductionCategory;
    use crate::rules::combat_capability::WeaponEffect;

    fn rules()->RuleSet {
        let _stock=crate::rules::ares_switch::read_ares_way(false);
        RuleSet::from_ini(&clear_ground_ini(concat!(
            "[General]\nSpyPowerBlackout=120\n",
            "[InfantryTypes]\n0=RIDER\n1=SPYMOD\n2=ENGMOD\n",
            "[VehicleTypes]\n0=HULL\n",
            "[BuildingTypes]\n0=HOST\n",
            "[RIDER]\nStrength=100\nSpeed=4\nSize=1\nPrimary=GunA\n",
            "[SPYMOD]\nStrength=100\nSpeed=4\nAgent=yes\nInfiltrate=yes\n",
            "[ENGMOD]\nStrength=100\nSpeed=4\nEngineer=yes\n",
            "[HULL]\nStrength=400\nSpeed=6\nPassengers=3\nSizeLimit=2\nPrimary=GunA\n",
            "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
            "[HOST]\nStrength=500\nRepairable=yes\nCapturable=yes\nSpyable=yes\nPower=100\nFoundation=1x1\n",
            "[GunA]\nDamage=10\nROF=30\nRange=4\nWarhead=Hit\nProjectile=Bullet\n",
            "[Bullet]\nAG=yes\nInviso=yes\n[Hit]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            "[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n"
        ))).expect("synthetic rules")
    }

    fn no_actor()->MechanismQuestion {
        MechanismQuestion::Action{actor:u64::MAX,action:ActionCheck::MoveCell{cell:(0,0)}}
    }

    #[test]
    fn l0_08_catalog_and_missing_source_results_preserve_identity() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA801);
        let owner=sim.interner.intern("Americans");
        let unknown=sim.interner.intern("NO_SUCH_TYPE");
        let obs=Observation::new(&sim,owner);
        let miss=u64::MAX;
        let questions=[
            no_actor(),
            MechanismQuestion::WeaponAgainst{actor:miss,slot:0,target:miss},
            MechanismQuestion::Deployment{actor:miss,check:DeploymentCheck::Repack},
            MechanismQuestion::Service{actor:miss,check:ServiceCheck::AirDock{site:miss}},
            MechanismQuestion::CarrierCombination{passenger:miss,carrier:miss},
            MechanismQuestion::GarrisonFire{infantry:miss,building:miss},
            MechanismQuestion::Espionage{spy:miss,building:miss},
            MechanismQuestion::Engineer{engineer:miss,building:miss},
            MechanismQuestion::AbsorberPower{building:miss,passenger:None},
            MechanismQuestion::BuildingUpgrade{building:miss,upgrade_type:unknown},
            MechanismQuestion::Production{line:ProductionLine::ComputerBuilding(miss)},
            MechanismQuestion::EconomicAsset{subject:EconomicAssetSubject::Type(unknown),horizon_frames:10},
        ];
        let mut q=Query::new(&obs,&r,QueryBudget::new(256));
        let mut seen=std::collections::BTreeSet::new();
        assert_eq!(questions.len(),MechanismKind::ALL.len());
        for (&kind,question) in MechanismKind::ALL.iter().zip(questions) {
            assert_eq!(question.kind(),kind);
            assert!(seen.insert(kind.stable_id()));
            assert_eq!(resolve_mechanism(kind.stable_id()),Some(kind));
            assert_eq!(kind.source_descriptor().id,kind.source_tool());
            let before=q.remaining();
            let a=q.mechanism_quote(question);
            assert_eq!(a.tool,ToolId::MechanismQuote);
            assert_eq!(a.coverage,Coverage::Unknown);
            let rep=a.value.unwrap();
            assert_eq!(rep.question,question);
            assert_eq!(rep.source.tool,kind.source_tool());
            assert_eq!(rep.source.stamp,a.stamp);
            assert_eq!(rep.source.evidence,a.evidence);
            assert_eq!(rep.source.coverage,a.coverage);
            assert_eq!(before-q.remaining(),MECHANISM_ADAPTER_WORK+rep.source.work_spent);
            assert!(rep.detail.is_none());
            assert!(rep.conditions.is_empty()&&rep.effects.is_empty());
        }
        assert_eq!(resolve_mechanism("l0.mechanism.fake"),None);
    }

    #[test]
    fn l0_08_pagination_preserves_order_duplicates_and_unavailable_rows() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA802);
        let owner=sim.interner.intern("Americans");
        let obs=Observation::new(&sim,owner);
        let questions=[no_actor();MAX_MECHANISM_PAGE_ITEMS+2];
        let mut q=Query::new(&obs,&r,QueryBudget::new(1024));
        let a=q.mechanism_batch(MechanismBatchRequest::Start(&questions),usize::MAX);
        assert_eq!(a.tool,ToolId::MechanismBatch);
        assert_eq!(a.coverage,Coverage::Partial);
        let first=a.value.unwrap();
        assert_eq!(first.stop,BatchStop::PageLimit);
        assert_eq!(first.items.len(),MAX_MECHANISM_PAGE_ITEMS);
        assert_eq!(first.visited_end_exclusive,MAX_MECHANISM_PAGE_ITEMS);
        assert_eq!(first.work_spent,MECHANISM_PAGE_WORK+MAX_MECHANISM_PAGE_ITEMS*(MECHANISM_ADAPTER_WORK+5));
        for (index,item) in first.items.iter().enumerate() {
            assert_eq!(item.index,index);
            assert_eq!(item.question,questions[index]);
            assert_eq!(item.answer.coverage,Coverage::Unknown);
            assert!(!item.retry_required);
        }
        let next=first.next.unwrap();
        assert_eq!(next.next_index(),MAX_MECHANISM_PAGE_ITEMS);
        assert_eq!(next.total_questions(),questions.len());
        let a=q.mechanism_batch(MechanismBatchRequest::Continue(next),4);
        assert_eq!(a.coverage,Coverage::Partial); // Unknown rows were still visited.
        let last=a.value.unwrap();
        assert_eq!(last.stop,BatchStop::Finished);
        assert_eq!(last.items.len(),2);
        assert_eq!(last.items[0].index,MAX_MECHANISM_PAGE_ITEMS);
        assert_eq!(last.items[1].index,MAX_MECHANISM_PAGE_ITEMS+1);
        assert_eq!(last.visited_end_exclusive,questions.len());
        assert!(last.next.is_none());
    }

    #[test]
    fn l0_08_partial_nested_result_is_retained_and_retried_not_skipped() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA803);
        sim.intern_rule_type_ids(&r);
        sim.resolve_type_handles(&r);
        let owner=sim.interner.intern("Americans");
        let hull=sim.spawn_object("HULL","Americans",10,10,0,&r).unwrap();
        let outside=sim.spawn_object("RIDER","Americans",11,10,0,&r).unwrap();
        let loaded=sim.spawn_object_limbo_at_height("RIDER","Americans",10,10,0,0,&r).unwrap();
        sim.substrate.entities.get_mut(hull).unwrap().passenger_role_mut_for_test()
            .cargo_mut().unwrap().board_forced_chain(&[(loaded,1.0)]);
        sim.substrate.entities.get_mut(loaded).unwrap().set_passenger_role_for_test(
            crate::sim::passenger::PassengerRole::boarded_for_test(hull,true));
        let obs=Observation::new(&sim,owner);
        let questions=[MechanismQuestion::CarrierCombination{passenger:outside,carrier:hull},no_actor()];
        // Pay the page, adapter, combination and transport base. The
        // actual one-item cargo membership read has no work left.
        let limit=MECHANISM_PAGE_WORK+MECHANISM_ADAPTER_WORK+4+5;
        let mut q=Query::new(&obs,&r,QueryBudget::new(limit));
        let a=q.mechanism_batch(MechanismBatchRequest::Start(&questions),2);
        assert_eq!(a.coverage,Coverage::BudgetExhausted);
        let page=a.value.unwrap();
        assert_eq!(page.stop,BatchStop::BudgetExhausted);
        assert_eq!(page.items.len(),1);
        assert_eq!(page.visited_end_exclusive,0);
        assert_eq!(page.work_spent,limit);
        assert_eq!(page.remaining_work,0);
        let item=&page.items[0];
        assert!(item.retry_required);
        let partial=item.answer.value.as_ref().unwrap();
        assert_eq!(partial.source.coverage,Coverage::BudgetExhausted);
        let Some(MechanismDetail::CarrierCombination(partial_detail))=&partial.detail else{panic!("partial cargo payload");};
        assert_eq!(partial_detail.transport.cargo.unwrap().count,1);
        assert_eq!(partial_detail.transport.cargo_member,None);
        assert!(partial.conditions.iter().any(|c|c.key==ConditionKey::CargoMembership&&c.state==ConditionState::Unknown));
        let cursor=page.next.unwrap();
        assert_eq!(cursor.next_index(),0);
        // A caller may supply another work budget only against the same
        // observation/rules borrow; no implicit background work exists.
        let mut resumed=Query::new(&obs,&r,QueryBudget::new(128));
        let later=resumed.mechanism_batch(MechanismBatchRequest::Continue(cursor),2).value.unwrap();
        assert_eq!(later.stop,BatchStop::Finished);
        assert_eq!(later.items.len(),2);
        assert_eq!(later.items[0].index,0);
        let Some(MechanismDetail::CarrierCombination(full))=&later.items[0].answer.value.as_ref().unwrap().detail else{panic!("full cargo payload");};
        assert_eq!(full.transport.cargo_member,Some(false));
        assert!(!later.items[0].retry_required);
        assert_eq!(later.items[1].index,1);
    }

    #[test]
    fn l0_08_cursor_rejects_distinct_observation_or_rules_even_same_stamp() {
        let r=rules();
        let other_rules=rules();
        let mut sim=rival_arena(&r,0xA804);
        let owner=sim.interner.intern("Americans");
        let obs=Observation::new(&sim,owner);
        let other_obs=Observation::new(&sim,owner);
        let questions=[no_actor(),no_actor()];
        let mut q=Query::new(&obs,&r,QueryBudget::new(32));
        let cursor=q.mechanism_batch(MechanismBatchRequest::Start(&questions),1).value.unwrap().next.unwrap();
        let mut q2=Query::new(&other_obs,&r,QueryBudget::new(32));
        assert_eq!(q2.stamp(),cursor.stamp());
        let a=q2.mechanism_batch(MechanismBatchRequest::Continue(cursor),2);
        assert_eq!(a.coverage,Coverage::Unknown);
        let mismatch=a.value.unwrap();
        assert_eq!(mismatch.stop,BatchStop::SnapshotMismatch);
        assert!(mismatch.items.is_empty()&&mismatch.next.is_none());
        assert_eq!(q2.remaining(),32);
        let mut q3=Query::new(&obs,&other_rules,QueryBudget::new(32));
        let a=q3.mechanism_batch(MechanismBatchRequest::Continue(cursor),2);
        assert_eq!(a.value.unwrap().stop,BatchStop::SnapshotMismatch);
        assert_eq!(q3.remaining(),32);
    }

    #[test]
    fn l0_08_zero_budget_empty_and_bad_page_limit_are_distinct() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA805);
        let owner=sim.interner.intern("Americans");
        let obs=Observation::new(&sim,owner);
        let questions=[no_actor()];
        let mut q=Query::new(&obs,&r,QueryBudget::new(0));
        let a=q.mechanism_quote(no_actor());
        assert_eq!(a.coverage,Coverage::BudgetExhausted);
        assert!(a.value.is_none());
        let a=q.mechanism_batch(MechanismBatchRequest::Start(&questions),0);
        assert_eq!(a.coverage,Coverage::Unknown);
        assert_eq!(a.value.unwrap().stop,BatchStop::InvalidPageLimit);
        let empty=q.mechanism_batch(MechanismBatchRequest::Start(&[]),1).value.unwrap();
        assert_eq!(empty.stop,BatchStop::Finished);
        assert!(empty.items.is_empty()&&empty.next.is_none());
        let pending=q.mechanism_batch(MechanismBatchRequest::Start(&questions),1).value.unwrap();
        assert_eq!(pending.stop,BatchStop::BudgetExhausted);
        assert!(pending.items.is_empty());
        assert_eq!(pending.next.unwrap().next_index(),0);
        assert_eq!(q.remaining(),0);
    }

    #[test]
    fn l0_08_actual_batched_sources_preserve_native_hash_and_visibility() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA806);
        sim.intern_rule_type_ids(&r);
        sim.resolve_type_handles(&r);
        let owner=sim.interner.intern("Americans");
        let spy=sim.spawn_object("SPYMOD","Americans",10,10,0,&r).unwrap();
        let eng=sim.spawn_object("ENGMOD","Americans",10,11,0,&r).unwrap();
        let rider=sim.spawn_object("RIDER","Americans",11,10,0,&r).unwrap();
        let visible=sim.spawn_object("HOST","Russians",20,20,0,&r).unwrap();
        let hidden=sim.spawn_object("HOST","Russians",25,25,0,&r).unwrap();
        sim.fog=crate::sim::vision::FogState::new(32,32);
        for (x,y) in [(10,10),(10,11),(11,10),(20,20)] {
            sim.fog.mark_visible_for_owner(owner,x,y);
        }
        let obs=Observation::new(&sim,owner);
        let questions=[
            MechanismQuestion::Espionage{spy,building:visible},
            MechanismQuestion::Engineer{engineer:eng,building:visible},
            MechanismQuestion::WeaponAgainst{actor:rider,slot:0,target:visible},
            MechanismQuestion::Espionage{spy,building:hidden},
            MechanismQuestion::Action{actor:rider,action:ActionCheck::MoveCell{cell:(u16::MAX,u16::MAX)}},
        ];
        let before=sim.state_hash();
        let dummy=sim.resolved_terrain().unwrap().shared_cell_dummy();
        let words=dummy.state_words();
        let _guard=dummy.guard_canonical_writes();
        let mut q=Query::new(&obs,&r,QueryBudget::new(128));
        let page=q.mechanism_batch(MechanismBatchRequest::Start(&questions),32).value.unwrap();
        assert_eq!(page.stop,BatchStop::Finished);
        let spy_report=page.items[0].answer.value.as_ref().unwrap();
        assert_eq!(spy_report.composition,CompositionMode::StockSpyPriority);
        assert!(spy_report.effects.iter().any(|e|e.key==EffectKey::Blackout&&e.phase==EffectPhase::Configured));
        assert!(spy_report.conditions.iter().any(|c|c.key==ConditionKey::FutureInfiltrationSucceeds&&c.state==ConditionState::Assumed));
        // A blocked entrance does not turn the configured arm into a
        // receipt or erase it; changing this local copy is not a simulation.
        let Some(MechanismDetail::Espionage(mut spy_detail))=spy_report.detail.clone() else{panic!("spy detail");};
        spy_detail.native_entrance=Some(false);
        let f=normalize(questions[0],&MechanismDetail::Espionage(spy_detail));
        assert!(f.conditions.iter().any(|c|c.key==ConditionKey::NativeEntry&&c.state==ConditionState::No));
        assert!(f.effects.iter().all(|e|e.phase==EffectPhase::Configured));

        let eng_report=page.items[1].answer.value.as_ref().unwrap();
        let Some(MechanismDetail::Engineer(mut detail))=eng_report.detail.clone() else{panic!("engineer detail");};
        detail.native_action_evaluated=true;
        detail.native_action=Some(EngineerBuildingAction::Damage);
        detail.conditional_ownership_transfer=false;
        let f=normalize(questions[1],&MechanismDetail::Engineer(detail));
        assert!(f.effects.iter().any(|e|e.key==EffectKey::EngineerDamage&&e.phase==EffectPhase::Conditional));
        assert!(!f.effects.iter().any(|e|e.key==EffectKey::OwnershipTransfer));

        let fire_report=page.items[2].answer.value.as_ref().unwrap();
        let Some(MechanismDetail::WeaponAgainst(mut detail))=fire_report.detail.clone() else{panic!("weapon detail");};
        detail.weapon.effect=WeaponEffect::MindControl;
        detail.ordinary_match=Some(WeaponMatch::Unmodeled(WeaponEffect::MindControl));
        detail.target_control_immune=None;
        let f=normalize(questions[2],&MechanismDetail::WeaponAgainst(detail));
        assert!(f.conditions.iter().any(|c|c.key==ConditionKey::OrdinaryMatch&&c.state==ConditionState::Unknown));
        assert!(f.effects.iter().any(|e|e.key==EffectKey::OrdinaryWeaponModel&&e.phase==EffectPhase::Unknown));
        assert_eq!(page.items[3].answer.coverage,Coverage::Unknown);
        assert!(page.items[3].answer.value.as_ref().unwrap().detail.is_none());
        assert_eq!(dummy.state_words(),words);
        assert_eq!(sim.state_hash(),before);
    }

    #[test]
    fn l0_08_production_and_asset_keep_model_and_live_facts_separate() {
        let r=rules();
        let mut sim=rival_arena(&r,0xA807);
        sim.intern_rule_type_ids(&r);
        sim.resolve_type_handles(&r);
        let owner=sim.interner.intern("Americans");
        let ty=sim.interner.intern("HOST");
        let obs=Observation::new(&sim,owner);
        let mut q=Query::new(&obs,&r,QueryBudget::new(32));
        let p=q.mechanism_quote(MechanismQuestion::Production{line:ProductionLine::Shared(ProductionCategory::Building)});
        // Empty/missing holder is distinct from a ready delivered product.
        if let Some(rep)=p.value {
            assert!(!rep.effects.iter().any(|e|e.key==EffectKey::ConditionalProductionCompletion&&e.phase==EffectPhase::Retained));
        }
        let a=q.mechanism_quote(MechanismQuestion::EconomicAsset{subject:EconomicAssetSubject::Type(ty),horizon_frames:10});
        let report=a.value.unwrap();
        assert_eq!(report.source.evidence,Evidence::Model);
        assert_eq!(report.composition,CompositionMode::NominalCashNotWallet);
        assert!(report.conditions.iter().any(|c|c.key==ConditionKey::LiveAsset&&c.state==ConditionState::Unknown));
        assert!(report.effects.iter().any(|e|e.key==EffectKey::StartupCash&&e.phase==EffectPhase::Configured));
        assert!(report.effects.iter().any(|e|e.key==EffectKey::PeriodicCash&&e.phase==EffectPhase::Unknown));
    }
}
