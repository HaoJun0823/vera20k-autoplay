//! L0-01: stable discovery metadata for implemented, read-only Host tools.
//!
//! This registry never executes a tool, reads the world, or grants authority.
//! The typed Query methods are the only call path. Descriptor limits describe
//! a supported interface, not a declaration that a specific actor is supported.

use crate::rules::capabilities::Tag;
use crate::rules::combat_capability::WeaponEffect;

pub const REGISTRY_VERSION: u16 = 4;
pub const PROVIDER: &str = "vera20k.native";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind { Interpret, Observe, Calculate, Predict }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidencePolicy { ResolvedRules, NativeRead, CurrentOrRemembered, Model }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access { Public, Internal }

/// Required input evidence boundary; never additional visibility permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationScope {
    ProcessedRules, OwnSeat, CurrentContact, CurrentOrRemembered,
    VisibleCells, AuthoredMap, OwnActor,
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
        assert_eq!(REGISTRY_VERSION, 4);
        assert_eq!(all_tools().len(), ToolId::ALL.len());
        assert_eq!(all_tools().len(), 24);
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
