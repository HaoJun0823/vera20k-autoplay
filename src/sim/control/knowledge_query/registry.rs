//! L0-01: stable discovery metadata for implemented, read-only Host tools.
//!
//! This registry never executes a tool, reads the world, or grants authority.
//! The typed Query methods are the only call path. Descriptor limits describe
//! a supported interface, not a declaration that a specific actor is supported.

use crate::rules::capabilities::Tag;
use crate::rules::combat_capability::WeaponEffect;

pub const REGISTRY_VERSION: u16 = 10;
pub const PROVIDER: &str = "vera20k.native";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind { Interpret, Observe, Calculate, Predict, Advise }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidencePolicy { ResolvedRules, NativeRead, CurrentOrRemembered, Model }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access { Public, Internal }

/// Required input evidence boundary; never additional visibility permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationScope {
    ProcessedRules, OwnSeat, CurrentContact, CurrentOrRemembered,
    VisibleCells, AuthoredMap, OwnActor,
    /// A typed composition delegates the scope of each explicit item to
    /// its existing source descriptor/predicate; never a broader grant.
    PerSource,
}

/// Nominal explicit work charging, not host CPU time or a wall-clock promise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work { Fixed(usize), Variable(&'static str) }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolDescriptor {
    pub id: ToolId,
    pub stable_id: &'static str,
    pub function: &'static str,
    pub provider: &'static str,
    pub version: u16,
    pub kind: ToolKind,
    pub evidence: EvidencePolicy,
    pub access: Access,
    pub scope: ObservationScope,
    pub input: &'static str,
    pub output: &'static str,
    pub work: Work,
    pub limitations: &'static str,
}

/// One declaration owns the descriptor order, IDs and names. The private
/// ordinal is only an in-process index, never a persistent/wire identity.
macro_rules! define_tools {
    ($($variant:ident, $name:literal, $kind:ident, $evidence:ident, $access:ident, $scope:ident,
        $input:literal, $output:literal, $work:expr, $limitations:literal;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum ToolId { $($variant,)* }

        static TOOLS: &[ToolDescriptor] = &[
            $(ToolDescriptor {
                id: ToolId::$variant,
                stable_id: concat!("l0.host.", $name),
                function: concat!("Query::", $name),
                provider: PROVIDER,
                version: 1,
                kind: ToolKind::$kind,
                evidence: EvidencePolicy::$evidence,
                access: Access::$access,
                scope: ObservationScope::$scope,
                input: $input,
                output: $output,
                work: $work,
                limitations: $limitations,
            },)*
        ];

        impl ToolId {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];
            pub fn descriptor(self) -> &'static ToolDescriptor {
                &TOOLS[self as usize]
            }
            pub fn stable_id(self) -> &'static str { self.descriptor().stable_id }
        }
    };
}

use Work::{Fixed, Variable};

define_tools! {
    Describe, "describe", Interpret, ResolvedRules, Public, ProcessedRules,
        "Type profile / processed rule identity", "CapabilityProfile", Fixed(1),
        "A type profile is static; unknown weapon records and live instance conditions remain unresolved.";
    Contact, "contact", Observe, CurrentOrRemembered, Public, CurrentOrRemembered,
        "Actor id; optional seat-local memory", "Contact", Fixed(1),
        "Current contact or aged memory. Missing is not proof of absence or a valid live target.";
    Economy, "economy", Calculate, NativeRead, Public, OwnSeat,
        "Own seat and current economy", "EconomyQuote", Fixed(4),
        "Current wallet and outstanding costs, not forecast revenue or spending authority.";
    BuildQuote, "build_quote", Observe, NativeRead, Public, OwnSeat,
        "Native type id", "BuildQuote", Fixed(3),
        "Native CanBuild result, price and producer. Not a reservation or guarantee of delivery.";
    EffectiveWeapons, "effective_weapons", Interpret, NativeRead, Public, CurrentContact,
        "Current legally observable actor id", "EffectiveWeapons", Variable("1 + one per inspected slot"),
        "Alternative modes are not summed; complex carrier, deployment, occupation, spawns and naval cases can be partial.";
    Fire, "fire", Calculate, Model, Public, CurrentContact,
        "Current actor and target ids; at least one own", "FireQuote", Fixed(3),
        "Conditional direct fire and engagement; special effects and missing weapon records may be unmodeled.";
    RegionalFire, "regional_fire", Calculate, Model, Public, CurrentContact,
        "Lead, target, center, radius, supplied allied actors", "RegionalFireQuote", Variable("one per listed actor, plus nested fire quotes"),
        "Only distinct supplied committed attackers and the lead; no assumption of complete enemy coverage.";
    Corridor, "corridor", Calculate, Model, Public, VisibleCells,
        "Surface and two cells", "CorridorQuote", Variable("visible corridor probes; air endpoints cost 2"),
        "Conservative visible terrain corridor; not the native path, damage forecast or safe route guarantee.";
    Sites, "sites", Observe, NativeRead, Public, VisibleCells,
        "Type id, candidate cells, offset", "SitePage", Variable("one per candidate; bounded footprint visibility probes"),
        "Caller-supplied ordered candidates; pages are snapshot-specific, hidden/unsupported footprints unknown.";
    Infiltration, "infiltration", Observe, NativeRead, Public, CurrentContact,
        "Own infiltrator and current hostile target", "InfiltrationQuote", Fixed(3),
        "Native entrance check and distance lower bound; not detection, exposure, timing or complete effect.";
    ActorState, "actor_state", Observe, NativeRead, Public, OwnActor,
        "Own actor id", "ActorState", Fixed(1),
        "Owned actor snapshot; mission slots, live cell, control and lifecycle facts are separate. No authority.";
    InstanceCapability, "instance_capability", Interpret, NativeRead, Public, OwnActor,
        "Own actor id and compiled Knowledge", "InstanceCapability", Variable("four own/type/rank/immunity units plus nested describe and effective_weapons"),
        "Static profile and current instance evidence; composite coverage partial, never proof of all current abilities.";
    WeaponCycle, "weapon_cycle", Observe, NativeRead, Public, OwnActor,
        "Own actor id", "WeaponCycle", Fixed(1),
        "Own native core timer, ammunition and target pointer; not fire admission, burst completion, hit or spawn forecast.";
    MovementState, "movement_state", Observe, NativeRead, Public, OwnActor,
        "Own actor id", "MovementState", Fixed(1),
        "Native mission slots, nav pointer and locomotor Is_Moving, not progress or arrival.";
    ActionAdmission, "action_admission", Observe, NativeRead, Public, OwnActor,
        "Own actor, explicit action; current target evidence when applicable", "AdmissionQuote", Fixed(5),
        "Selected native predicate facts; scope and visibility restrictions retained. Not Board admission or a command.";
    HazardSources, "hazard_sources", Observe, NativeRead, Public, CurrentContact,
        "Caller-supplied current candidate IDs", "HazardSourcePage", Variable("three per candidate, including duplicate or unknown; one per inspected slot"),
        "Bounded current source facts and authored per-slot effects; empty/partial is not safe. No global or remembered source scan.";
    WeaponEffectAgainst, "weapon_effect_against", Calculate, Model, Public, CurrentContact,
        "Current source + explicit slot + current target; at least one own", "WeaponEffectQuote", Fixed(6),
        "Conditional ordinary component per slot with separate special-effect facts; isolated native high-flight fact. Not damage, effect, or fire admission.";
    RadiationAt, "radiation_at", Observe, NativeRead, Public, VisibleCells,
        "One currently visible allocated map cell", "RadiationAt", Fixed(1),
        "One native retained-cell read; Phobos sums sites, no global site scan/attribution. Level is not damage or future dose.";
    EffectState, "effect_state", Observe, NativeRead, Public, OwnActor,
        "Own actor id", "EffectState", Fixed(4),
        "Selected own retained effect states, raw manager count and immunity facts; no hidden pointer dereference or full damage forecast.";
    TransportQuote, "transport_quote", Observe, NativeRead, Public, OwnActor,
        "Own passenger and own cargo carrier IDs", "TransportQuote", Variable("five fixed plus retained cargo list length"),
        "Own current cargo, size, relation and selected gunner facts; isolated cargo entry predicate only. No seats reserved or boarding forecast.";
    GarrisonQuote, "garrison_quote", Observe, NativeRead, Public, CurrentContact,
        "Own infantry and current legally observable building", "GarrisonQuote", Variable("five fixed plus own occupant vector length"),
        "Own separate occupant vector, link and selected native garrison predicate; foreign counts private. No occupation success proof.";
    DeploymentQuote, "deployment_quote", Observe, NativeRead, Public, OwnActor,
        "Own actor and explicit AtCell or Repack question", "DeploymentQuote", Variable("four fixed plus at most 4096 prechecked cells and paid native footprint pass"),
        "Vehicle DeploysInto visible footprint or building player-click repack gate; not simple deploy toggle, path, placement execution or conversion receipt.";
    ServiceQuote, "service_quote", Observe, NativeRead, Public, OwnActor,
        "Own actor and explicit own repair bay, air dock or tank bunker", "ServiceQuote", Variable("seven fixed plus actual air-dock radio list capacity"),
        "Current cargo-independent service/contact/installation facts and selected predicates; dock type/pointer/radio slot not an available pad or completed refill.";
    RoutePrefix, "route_prefix", Observe, NativeRead, Public, OwnActor,
        "Own actor ID", "RoutePrefixQuote", Fixed(26),
        "Existing bounded adjacent Foot queue, no path recomputation; empty is not arrival, route safety or ETA.";
    BaseTemplate, "base_template", Advise, ResolvedRules, Public, ProcessedRules,
        "Ordered explicit type IDs, offset", "BaseTemplatePage", Variable("one per type plus all authored weapon slots"),
        "Role relationships, all inspected types including unknown and non-buildings; not construction eligibility, desired quantities or a final layout.";
    BuildingSiteAdvice, "building_site_advice", Advise, Model, Public, VisibleCells,
        "Building type, ordered candidate origins, offset, explicit reference list", "BuildingSitePage", Variable("type plus slots, one per reference, each candidate plus references and nested sites"),
        "Visible native placement predicate and origin distances to supplied observed references; no ranking, lane/path, safe site or complete threat/resource field.";
    AirSortieAdvice, "air_sortie_advice", Advise, NativeRead, Public, OwnActor,
        "Own aircraft, explicit hostile target, ordered own dock IDs, offset", "AirSortieAdvice", Variable("three initial plus weapon_cycle, effective_weapons, optional fire and one plus service per dock"),
        "Own current fire errors, timers/ammo, alternatives and candidate dock facts; no guarantee of launch, drop, impact, return, air route or free pad.";
    ProductionForecast, "production_forecast", Predict, Model, Public, OwnSeat,
        "Explicit own shared, independent or native computer holder", "ProductionForecast", Fixed(3),
        "Retained product, balance, cadence, next native charge and conditional paid future completion; held-complete is not delivery.";
    ProductionCapacity, "production_capacity", Calculate, Model, Public, OwnSeat,
        "Native prospective type ID", "ProductionCapacity", Fixed(5),
        "Native current/one-extra-MFB/single-factory duration and eligible producers. Independent player slots add lanes, shared slots add rate; no computer throughput claim.";
    EconomicAssetQuote, "economic_asset_quote", Advise, Model, Public, OwnSeat,
        "Building type or own building, future-frame horizon", "EconomicAssetQuote", Variable("two for type plus four for own base and up to three upgrade timers"),
        "Authored economic mechanisms; nominal periodic transactions from own native timers only under continuous live/operational/no-warp/unchanged conditions. Not startup, mine or actual wallet profit.";
    EconomyForecast, "economy_forecast", Predict, Model, Public, OwnSeat,
        "Explicit horizon, other inflow/outflow assumptions, own periodic asset IDs", "EconomyForecast", Variable("one initial + each own holder, queue, demand, repair and asset; nested asset quote"),
        "All retained own commitments and explicit assumed transactions; no income clairvoyance, time-of-payment, actual balance prediction or spending permission.";
    PowerForecast, "power_forecast", Calculate, Model, Public, OwnSeat,
        "Explicit building additions, foreign current acquisitions, own removals", "PowerForecast", Variable("one initial plus each proposed change"),
        "Retained/effective meter with conditional demand and rated output-at-risk; no captured/unfinished generation credit in reserve, no exact native re-assessment or command admission.";
    CombinationQuote, "combination_quote", Interpret, NativeRead, Public, OwnActor,
        "Own passenger and own carrier", "CombinationQuote", Variable("four fixed plus nested transport_quote"),
        "Separate cargo, open-top, absorber and conditional ordinary Gunner mode. Does not choose a gunner or predict actual boarding/fire/temporal transfer.";
    GarrisonEffectQuote, "garrison_effect_quote", Interpret, NativeRead, Public, CurrentContact,
        "Own infantry and current building", "GarrisonEffectQuote", Variable("four fixed plus nested garrison_quote"),
        "Native occupation facts, conditional infantry weapon or RA2 building slots and base reach. Foreign count/IDs private; no selected shooter or actual DPS forecast.";
    InfiltrationEffectQuote, "infiltration_effect_quote", Interpret, NativeRead, Public, CurrentContact,
        "Own spy and current hostile building", "InfiltrationEffectQuote", Fixed(6),
        "Isolated direct spy entrance branch; stock priority vs Ares custom configured effects. No foreign wallet, hidden upgrade, super state, detection or success claim.";
    CaptureEffectQuote, "capture_effect_quote", Interpret, NativeRead, Public, CurrentContact,
        "Own engineer and current building", "CaptureEffectQuote", Fixed(6),
        "Native engineer action distinction and base authored economic/production facts; only Capture is conditional ownership transfer. No bridge execution, damage, transfer receipt or credited income.";
    PowerPassengerQuote, "power_passenger_quote", Calculate, Model, Public, OwnActor,
        "Own building and optional own proposed passenger", "PowerPassengerQuote", Variable("six fixed plus optional nested transport_quote"),
        "Native cargo count, positive ExtraPower before scaling, online/warp/EMP and selected entry gate. Not garrison count, exact house meter or forecast of successful absorption.";
    UpgradeEffectQuote, "upgrade_effect_quote", Interpret, NativeRead, Public, OwnActor,
        "Own building and processed candidate upgrade type", "UpgradeEffectQuote", Fixed(6),
        "Native host/type admission, installed slots and candidate rated power/cash/super/weapon facts. No CanBuild, placement, effective installed weapon or power delta guarantee.";
    MechanismQuote, "mechanism_quote", Interpret, Model, Public, PerSource,
        "One explicit typed MechanismQuestion (12 supported adapters)", "MechanismReport", Variable("two fixed plus the original typed source query"),
        "Retains original typed payload and source stamp/evidence/coverage; bounded field normalization, no aggregate admission, chosen outcome or new native read.";
    MechanismBatch, "mechanism_batch", Interpret, Model, Public, PerSource,
        "Caller-owned immutable question slice or same-snapshot cursor, nonzero page item limit", "MechanismPage", Variable("one per nonempty page plus nested mechanism_quote; maximum 32 attempted rows"),
        "Ordered independent questions on one immutable observation/rules borrow; budget retry replaces unfinished index. No snapshot mixing, dependent execution, global search, wall-clock deadline or authority.";
    DiagnosticSample, "diagnostic_sample", Interpret, Model, Public, PerSource,
        "Caller run/rules epoch/case scope plus explicit seat-local DiagnosticCase", "DiagnosticSample", Variable("two fixed plus at most three original source probes"),
        "Preserves independent coverage, actual nominal work and typed payloads. No implicit history, receipts, global scan, orders, or effect attribution.";
    MineralCell, "mineral_cell", Observe, NativeRead, Public, VisibleCells,
        "One currently visible cell", "MineralCell", Variable("two plus processed mineral type count"),
        "Native overlay/type mapping, current density, nominal bale value and authored growth/spread inputs. No future growth, live hidden scheduler, cargo delivery or admission.";
    DiagnosticCompare, "diagnostic_compare", Interpret, Model, Public, PerSource,
        "Two strictly ordered scoped samples; optional caller-bound native dispatch receipt", "DiagnosticComparison", Fixed(4),
        "Requires current after stamp, same scope/seat/source hash/case; compares same-object observations. No missing-as-false, receipt-as-effect, or causal proof.";
}

/// All actually implemented registrations, including explicitly internal tools.
/// This is a discovery API, not a dynamic dispatcher.
pub fn all_tools() -> &'static [ToolDescriptor] { TOOLS }

/// Exact stable ID only. Unknown is distinct from a known tool's Unknown
/// result, and from refusal of a native action. Do not guess aliases.
pub fn resolve_tool(stable_id: &str) -> Option<&'static ToolDescriptor> {
    TOOLS.iter().find(|descriptor| descriptor.stable_id == stable_id)
}

/// Rule tags are type-level possibilities. IDs do not describe live actors.
pub fn tag_id(tag: Tag) -> &'static str {
    match tag {
        Tag::Armed => "l0.tag.armed",
        Tag::Crusher => "l0.tag.crusher",
        Tag::Gunner => "l0.tag.gunner",
        Tag::Transport => "l0.tag.transport",
        Tag::Occupier => "l0.tag.occupier",
        Tag::Deployer => "l0.tag.deployer",
        Tag::DeployFire => "l0.tag.deploy_fire",
        Tag::Engineer => "l0.tag.engineer",
        Tag::Infiltrator => "l0.tag.infiltrator",
        Tag::Spy => "l0.tag.spy",
        Tag::Cloakable => "l0.tag.cloakable",
        Tag::Detector => "l0.tag.detector",
        Tag::Spawns => "l0.tag.spawns",
        Tag::Parasite => "l0.tag.parasite",
        Tag::MindControl => "l0.tag.mind_control",
        Tag::Repair => "l0.tag.repair",
        Tag::Harvester => "l0.tag.harvester",
        Tag::Refinery => "l0.tag.refinery",
    }
}
pub fn resolve_tag(stable_id: &str) -> Option<Tag> {
    Tag::ALL.iter().copied().find(|&tag| tag_id(tag) == stable_id)
}

/// Native interpretation includes a meaningful Unknown. An identifier for
/// an effect does not imply a complete damage/control/area prediction.
pub const EFFECTS: &[WeaponEffect] = &[
    WeaponEffect::Disabled, WeaponEffect::Direct, WeaponEffect::Repair,
    WeaponEffect::MindControl, WeaponEffect::Temporal, WeaponEffect::Locomotor,
    WeaponEffect::Parasite, WeaponEffect::Bomb, WeaponEffect::Indirect,
    WeaponEffect::Area, WeaponEffect::Sacrifice, WeaponEffect::Unknown,
];
pub fn effect_id(effect: WeaponEffect) -> &'static str {
    match effect {
        WeaponEffect::Disabled => "l0.effect.disabled",
        WeaponEffect::Direct => "l0.effect.direct",
        WeaponEffect::Repair => "l0.effect.repair",
        WeaponEffect::MindControl => "l0.effect.mind_control",
        WeaponEffect::Temporal => "l0.effect.temporal",
        WeaponEffect::Locomotor => "l0.effect.locomotor",
        WeaponEffect::Parasite => "l0.effect.parasite",
        WeaponEffect::Bomb => "l0.effect.bomb",
        WeaponEffect::Indirect => "l0.effect.indirect",
        WeaponEffect::Area => "l0.effect.area",
        WeaponEffect::Sacrifice => "l0.effect.sacrifice",
        WeaponEffect::Unknown => "l0.effect.unknown",
    }
}
pub fn resolve_effect(stable_id: &str) -> Option<WeaponEffect> {
    EFFECTS.iter().copied().find(|&effect| effect_id(effect) == stable_id)
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn l0_01_registry_current_tools_round_trip_and_exact_ids() {
        assert_eq!(REGISTRY_VERSION, 10);
        assert_eq!(all_tools().len(), ToolId::ALL.len());
        assert_eq!(all_tools().len(), 43);
        let mut seen = BTreeSet::new();
        for &id in ToolId::ALL {
            let descriptor = id.descriptor();
            assert_eq!(descriptor.id, id);
            assert_eq!(descriptor.provider, PROVIDER);
            assert_eq!(descriptor.version, 1);
            assert!(seen.insert(id.stable_id()));
            assert!(descriptor.function.starts_with("Query::"));
            assert!(!descriptor.input.is_empty());
            assert!(!descriptor.output.is_empty());
            assert!(!descriptor.limitations.is_empty());
            assert_eq!(resolve_tool(id.stable_id()), Some(descriptor));
        }
        assert_eq!(resolve_tool("l0.host.fire").map(|d|d.id), Some(ToolId::Fire));
        assert_eq!(resolve_tool("l0.host.hazard_sources").map(|d|d.id), Some(ToolId::HazardSources));
        assert_eq!(resolve_tool("l0.host.transport_quote").map(|d|d.id), Some(ToolId::TransportQuote));
        assert_eq!(resolve_tool("l0.host.hazard_at"), None);
        assert_eq!(resolve_tool("L0.host.fire"), None);
        assert_eq!(resolve_tool("l0.host.fire "), None);
    }

    #[test]
    fn l0_01_registry_native_tags_and_effects_are_distinct() {
        let mut ids = BTreeSet::new();
        assert_eq!(Tag::ALL.len(), 18);
        assert_eq!(EFFECTS.len(), 12);
        for &tag in Tag::ALL {
            assert!(ids.insert(tag_id(tag)));
            assert_eq!(resolve_tag(tag_id(tag)), Some(tag));
        }
        for &effect in EFFECTS {
            assert!(ids.insert(effect_id(effect)));
            assert_eq!(resolve_effect(effect_id(effect)), Some(effect));
        }
        assert_eq!(resolve_effect("l0.effect.unknown"), Some(WeaponEffect::Unknown));
        assert_eq!(resolve_effect("l0.effect.unregistered"), None);
        assert_eq!(resolve_tag("l0.tag.unknown"), None);
    }
}
