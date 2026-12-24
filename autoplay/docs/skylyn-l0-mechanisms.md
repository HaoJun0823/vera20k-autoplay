# L0 domain mechanism inventory — RA2 / YR / MOD

Scope: engineering requirements and static source audit, not an alternate
ruleset or a capability certificate. Maintainer-supplied `ra2机制.txt`
(SHA-256 `f7249e0ae70a9af3b1d8922e5a493caa0c7115b3bdbcf8abd388fa7c0a493889`)
is the requirements source; the original is retained privately by the
maintainer, not reproduced or licensed here. IDs refer to the section and
number in that submission (S01–S04 are the four successive superweapon
lines). Compound entries are tracked together; each claim still needs its
own native verification. The source may describe retail, extensions,
map settings or desired game behavior, not an unconditional engine fact.

Baseline: supplied VERA20K archive comment
`64a0b56a3c1a4b0ee9577762df33ca3fa85bcdcf`; SkyLyn v2.0 + DR-002 0.2
(D05/D07, CAP-04/05, ENG-05/14/15). Native mechanics are read from the
actual processed RuleSet and authorized Observation. Do not infer by
unit name or hard-code the supplied map, faction, threshold or value.
Separate rules, current conditions, implementation support, candidate
effects, authority and native observed results. Unknown portions must not
suppress independently supported attributes.

## Reading this inventory

- **Q**: a relevant typed L0 query exists in this tree; the listed scope is
  only a relevant component and may be partial. Not a proven full
  implementation or evidence of a policy consumer.
- **P**: generic observations/weapon/rule models cover some dimensions,
  but no dedicated complete query for the requested behavior was found.
- **G**: a specific mechanism/effect/interaction query gap to investigate;
  do not infer absence of Host support. A suggested source is a review
  entry point, not a claim that every setting is implemented.
- Every row is **UNTESTED** for actual Host outcome in this handoff.
  Source inspection is not a Rust compile or game test.
- G02–G06 below indicate the intended first related development slice.
  More specialized cases may remain open after G07 if the core gameplay
  milestone has passed. Do not expose unknown effects as supported.

All `Query::` method names below are existing entries in
[src/sim/control/knowledge_query/registry.rs](../../src/sim/control/knowledge_query/registry.rs)
unless marked "gap"; `Query::` is omitted in compact cells. Review their
actual implementation, not just descriptors. In particular, the
[mechanism adapter](../../src/sim/control/knowledge_query/mechanism.rs)
normalizes 12 existing typed queries without selecting an action or
proving joint feasibility. The
[diagnostic adapter](../../src/sim/control/knowledge_query/diagnostic.rs)
samples/compares explicit evidence, not actual command attribution by itself.

## Buildings (B01–B23)

Relevant sources:
[economic](../../src/sim/control/knowledge_query/economic.rs) (cash, power,
production), [special](../../src/sim/control/knowledge_query/special.rs)
(pair effects), [advisor](../../src/sim/control/knowledge_query/advisor.rs)
(role and placement), [object_type](../../src/rules/object_type.rs)
(processed flags), [prism forwarding](../../src/sim/world/techno_ai/ares_prism_forwarding.rs),
[gap generator](../../src/sim/world/gap_generator.rs),
[secret lab](../../src/sim/secret_lab.rs). These are sources to trace,
not universal guarantees for all MODs.

| ID | Mechanism requirement | L0 seam/status | Remaining knowledge + behavior; slice |
|---|---|---|---|
| B01 | Periodic and initial income structures | Q: economic_asset_quote, economy_forecast | Conditional own cash timers vs actual balance/operational status; G04 |
| B02 | Health-restoring services and MOD variants | P: service_quote, describe | Dock/repair vs infantry hospital and eligibility, cost, actual recovery; G06 |
| B03 | Cloning and infantry recycling | Q: economic_asset_quote | Distinct cloning/grinding roles vs concrete eligibility, count, refunds; G04/G06 |
| B04 | Passenger-powered generator | Q: power_passenger_quote, power_forecast | Legal passenger choices, remaining capacity, price/real contribution; G03/G04 |
| B05 | Category-specific discounts | Q: economic_asset_quote, production_capacity, build_quote | Cost bonus bits vs actual house cost and category/producer applicability; G04 |
| B06 | Ore processing bonus | Q: economic_asset_quote | Purifier flag is not realized bonus; derive rule-specific delivery benefit; G04 |
| B07 | Satellite / occupation-granted map reveal | P: base_template, describe, garrison_quote | Native vision/occupation/power effect and lawful access; never force visibility; G06 |
| B08 | Gap generator and deploy-dependent radius | G: native gap generator path | Current mode, radius, legal information scope; G06 |
| B09 | Structure destruction explosion | P: hazard_sources, weapon_effect_against | Death effect trigger/footprint, owner/allied consequences not modeled as ordinary fire; G02/G06 |
| B10 | Infiltration variants / MOD facilities | Q: infiltration_effect_quote, infiltration | Stock priority arm vs Ares combined arms, already-acquired status and actual target-side effect; G06 |
| B11 | Prism chain / support | P: effective_weapons, fire | Support topology, eligibility, range, effect timing without double counting; G02/G06 |
| B12 | Tesla charging / overpowered mode | P: effective_weapons, hazard_sources, power_forecast | Link, charge count, secondary weapon, own actual loaded power state; G06 |
| B13 | Mind-control tower capacity | P: hazard_sources, effect_state, instance_capability | Manager counts/immunity vs live remaining capacity/duration and range; G02/G06 |
| B14 | Garrison weapon / MOD occupant variants | Q: garrison_effect_quote, garrison_quote | Occupant/weapon source alternative, count differs by rules, native relation and actual firing; G05/G06 |
| B15 | Tank bunker | Q: service_quote | Eligible own service pair, retained link vs completed entry and combat effect; G05/G06 |
| B16 | Building upgrade | Q: upgrade_effect_quote | Candidate vs installed slots, native gate, actual changed ability; G06 |
| B17 | Secret laboratory grant | P: describe, build_quote | Secret grant identity, legal own available tech and actual production eligibility; G03/G06 |
| B18 | Captured structure extends build area | Q: sites, capture_effect_quote, building_site_advice | Ownership vs placement radius/negative candidates and real new buildability; G03/G05 |
| B19 | Construction-yard repack | Q: deployment_quote, action_admission | Native scenario gate, footprint, retained actor vs real conversion; G03/G05 |
| B20 | Map-specific build limit changes | Q: build_quote, production_capacity | Current native CanBuild under effective map rules, not assumed unlimited; G04 |
| B21 | Power consumption | Q: power_forecast, economic_asset_quote | Live grid vs hypothetical changes; organizational promises remain L2; G03/G04 |
| B22 | Powered-unit controller / outage | P: power_forecast, instance_capability, movement_state | Native controller-unit relation and actual mobility/power latch; G04/G06 |
| B23 | Veteran-training armory | G: processed armory/academy rule path | Native entry/exit, rank grant (which may not be an INI value), eligibility; G06 |

## Infantry (I00–I18)

Relevant sources:
[instance](../../src/sim/control/knowledge_query/instance.rs),
[hazard](../../src/sim/control/knowledge_query/hazard.rs),
[combat capabilities](../../src/rules/combat_capability.rs),
[special](../../src/sim/control/knowledge_query/special.rs), and existing
[combat autonomy](../../src/sim/strategy/assist/micro.rs) /
[missile dodge](../../src/sim/strategy/assist/dodge.rs). A legal
movement/attack proposal is not a fulfilled execution.

| ID | Mechanism requirement | L0 seam/status | Remaining knowledge + behavior; slice |
|---|---|---|---|
| I00 | Weapon-cycle movement / firing position | Q: weapon_cycle, fire, route_prefix, hazard_sources | Compose actual readiness and safe approach/escape, preserve in-range fire, local autonomy not global veto; G02 |
| I01 | Infantry deploy/un-deploy modes | P: instance_capability, effective_weapons, deployment_quote | Current deploy toggles not covered by conversion-only deployment quote; G02/G06 |
| I02 | Crush immunity and movement interactions | P: describe, instance_capability, action_admission | Specific crush/locomotor eligibility and observed native response, not class names; G02/G06 |
| I03 | Counter-infiltrator detection | P: infiltration, contact, describe | Actual visibility/disguise/detector and native attack eligibility; G06 |
| I04 | Non-instant projectiles | P: hazard_sources, weapon_cycle, weapon_effect_against | Native projectile travel/impact timing, not damage on submission; G02 |
| I05 | Deployed radiation and friend/foe effects | Q: radiation_at, hazard_sources, effect_state | Existing visible-cell readings not future dose; evaluate own immunity, allied exposure, mode and time; G02/G06 |
| I06 | Bomb attachment | P: hazard_sources, effect_state | Bomb-specific target, attachment/time/detonation/disarm and native action; G06 |
| I07 | Engineer disarms bomb | P: hazard_sources, capture_effect_quote | Building interaction is not bomb-disarm predicate; explicit native support required; G06 |
| I08 | Area-effect deploy ability | P: hazard_sources, weapon_effect_against | Infantry/vehicle applicability and deployed mode under effective MOD rules; G06 |
| I09 | Self-sacrificing effect | P: hazard_sources, weapon_effect_against | Sacrifice cost vs legal target, actual effect and authorized risk; G06 |
| I10 | Sustained indirect airstrike request | P: effective_weapons, action_admission | Spawn/ongoing request condition, interruption and real impact; G06 |
| I11 | Airborne reinforcement landing | P: hazard_sources, sites, corridor | Native superweapon/drop legality, flight/air defense and landing effects; G06 |
| I12 | Disguise/relations and once-only infiltration results | Q: infiltration_effect_quote, infiltration | Record actual one-time per-seat/faction/technology semantics, re-use valid history; recognition/detection not proven, money/power effects conditional; G06 |
| I13 | Temporal weapon and warp mobility | P: movement_state, weapon_cycle, effect_state, hazard_sources | Continuous effect, warp cooldown and crate reach/eligibility; G02/G06 |
| I14 | Tesla infantry support and elite weapon | P: effective_weapons, instance_capability, hazard_sources | Actual support charge/elite weapon and split effects, not summed alternatives; G06 |
| I15 | Passenger-dependent vehicle armament/repair | Q: combination_quote, transport_quote, effective_weapons | Explicit pair/selector not broad combination optimization; verified entry, actual replacement, supported repair/charge/sacrifice; G06 |
| I16 | Mind-controlled building, sale/repack/production | P: hazard_sources, effect_state, build_quote, deployment_quote | Current native owner/control, transfer/restoration, sale and repack gates; no synthesized access; G03/G06 |
| I17 | Mind-control immunity | Q: instance_capability, weapon_effect_against, effect_state | Native own immunity separate from unknown foreign properties; capacity/eligibility not inferred; G02/G06 |
| I18 | Limited-production units | Q: build_quote, production_capacity | Current native restriction vs strategic priority (L1); G04/G06 |

## Vehicles and naval/air units (V01–V18)

Relevant sources:
[special](../../src/sim/control/knowledge_query/special.rs),
[composite](../../src/sim/control/knowledge_query/composite.rs),
[hazard](../../src/sim/control/knowledge_query/hazard.rs),
[advisor](../../src/sim/control/knowledge_query/advisor.rs) and
[combat capabilities](../../src/rules/combat_capability.rs). No foreign
cargo, concealed position, timer or target is inferred from hidden state.

| ID | Mechanism requirement | L0 seam/status | Remaining knowledge + behavior; slice |
|---|---|---|---|
| V01 | Gunner-based weapon replacement | Q: combination_quote, effective_weapons, transport_quote | Native selector, rank and occupancy; no sum of alternative weapons; G06 |
| V02 | Camouflage | P: describe, contact, effect_state | Native visibility/disguise conditions; no live coordinates from memory; G06 |
| V03 | Open-top carrier firing synergy and control/death/exit | Q: combination_quote, transport_quote, effective_weapons | Distinct occupant identities/ownership, seat and firing eligibility, actual transfer/death/exit effects; G03/G06 |
| V04 | Warp miner return and parasite release | P: movement_state, effect_state, corridor | Preserve native harvester cycle; distinguish return warp topology, reachability, docking and real parasite clearance; G04/G06 |
| V05 | Very short-range air attack / mobility | Q: effective_weapons, weapon_cycle, action_admission, fire | Actual aircraft mode and reachable firing geometry, no generic kite assumption; G02/G06 |
| V06 | Missile trajectory and evasion | P: hazard_sources, weapon_effect_against, movement_state | Native projectile flight/impact prediction and meaningful evasion; G02 |
| V07 | Harvester immunity | Q: instance_capability, effect_state, weapon_effect_against | Actual immunity from processed type/instance, never infer by name; G02/G04 |
| V08 | Mind-control over-capacity costs/recycling | P: effect_state, hazard_sources, economic_asset_quote | Current manager capacity and excess health cost, lawful release/recycle options and L1 value; G06 |
| V09 | Sustained gattling ramp | P: weapon_cycle, effective_weapons, weapon_effect_against | Actual stage/timer and reset conditions, not steady nominal DPS; G02/G06 |
| V10 | Berserk/confusion effects | P: hazard_sources, effect_state | Native psychic/psychedelic conditions, temporary control and observed effect; G06 |
| V11 | Aircraft economic/power suppression | P: hazard_sources, action_admission, economic_asset_quote, power_forecast | Native target-linked continuous effect and termination, not nominal damage; G06 |
| V12 | Locomotor lift/drop combination | P: hazard_sources, effect_state, weapon_effect_against | Occupancy, release geometry and crush/damage effect; retain unknown feasibility; G06 |
| V13 | Submarine surface/submerge | P: contact, effective_weapons, weapon_effect_against | Native detection/targetability and mode transitions; G06 |
| V14 | Naval carrier/escort spawn systems | P: effective_weapons, describe, weapon_cycle | Actual spawn capacity/status, range and commands; direct gun model not equivalent; G06 |
| V15 | Parasite latch and removal | P: hazard_sources, effect_state, weapon_effect_against | Native attachment, allied counter interaction and actual release; G06 |
| V16 | Submarine structure attack | Q: effective_weapons, weapon_effect_against, fire | Current legal target and effect mode; naval surface/terrain reach, actual fire; G06 |
| V17 | Air transport vs attack role | Q: transport_quote, combination_quote, effective_weapons, air_sortie_advice | Transport capacity distinct from damage, landing/route and actual delivery; G03/G06 |
| V18 | Indirect-fire friendly splash | P: hazard_sources, weapon_effect_against, effect_state | Actual projectile timing, elite alternatives and owner/allied footprint; G02/G06 |

## Superweapons (S01–S04)

Host entry [superweapon](../../src/sim/superweapon/mod.rs),
[force shield](../../src/sim/superweapon/force_shield.rs),
[iron curtain](../../src/sim/superweapon/iron_curtain.rs);
legacy callers [super_ops](../../src/sim/strategy/assist/super_ops.rs) and
[orders](../../src/sim/strategy/assist/orders.rs). No complete registered
typed superweapon planner was found in registry v9. Candidate footprints
must come from effective rules, real visible input and current permission.

| ID | Mechanism requirement | L0 seam/status | Remaining knowledge + behavior; slice |
|---|---|---|---|
| S01 | Warp relocation and terrain-dependent consequence | G: native superweapon path | Legal source/destination, eligibility, relocation and observed result; G06 |
| S02 | Invulnerability/warp effect differences across object categories | G: native superweapon path | Actual category, immunity, optional extension and lethal/nonlethal effect; G06 |
| S03 | Area coverage / footprint | G: native area and rule parameters | Score actual legal candidate footprint; do not assume fixed 3x3 across MODs or force maximum count; G06 |
| S04 | Force shield power loss | P: power_forecast, native force shield path | Current and conditional duration, affected scope, restoration; allocate only by authorized policy; G04/G06 |

## Additional requirements (X01–X04)

| ID | Mechanism requirement | L0 seam/status | Remaining knowledge + behavior; slice |
|---|---|---|---|
| X01 | Deploy-to-defense conversion and capture power consequence | Q: deployment_quote, capture_effect_quote, power_forecast | Conditional type/mode conversion and grid effect; L1 tradeoff, L2 valid commitment; G03/G05 |
| X02 | Non-fixed garrison count and explicit building fire | Q: garrison_quote, garrison_effect_quote, action_admission | Current legal capacity/occupants and target class/fire gate; use granted local explicit action when needed; G05 |
| X03 | Engineer-only repair including allied/neutral relation | Q: capture_effect_quote, action_admission, service_quote | Current native interaction and actual repair vs capture, relationship and authorization; G03/G06 |
| X04 | Hostile neutral actor hazards | P: contact, hazard_sources, weapon_effect_against | Verify native relation and targetability, choose avoid/engage under granted task, not blanket neutral safety; G02 |

## Cross-cutting missing dimensions

- Ore (G04): registry v10 adds the typed visible-cell
  [mineral_cell](../../src/sim/control/knowledge_query/mineral.rs) query.
  It resolves actual overlay/type mapping, removable bales (stage), nominal
  native cell value (stage+1), authored growth/spread parameters and raw
  extractable value. [Assist ore survey](../../src/sim/strategy/assist/ore.rs)
  keeps observation age and unresolved facts separate, consumes the query
  on the existing scan, uses collectible density for capacity and excludes
  active raid districts. Dispatch uses bounded value preference and actual
  `Dock=` compatibility. The fixed per-bay policy remains a heuristic;
  no exact sustainable income, future refill, live scenario growth gate,
  purifier benefit or dock availability is certified. The
  [ore growth config/driver](../../src/sim/ore_growth.rs) is the native
  authority; never read hidden queues to forecast competitive ore.
- Control/risk: `hazard_sources` is caller-supplied source evidence, not
  a complete global threat grid; `corridor` is a conservative model, not a
  native route/safety promise. Reuse [spatial_field](../../src/sim/control/spatial_field.rs)
  only after checking its actual channels, semantics and invalidation.
- G06 consumers: actual combat-carrier pairs now use the registered
  `combination_quote` (native fit, current and conditional gunner records).
  Repair mode and direct damage remain distinct; OpenTopped scoring remains
  a type-level estimate, not a complete actual loaded DPS model. The
  fixed-wing planner/final review share exact native own-dock service
  observations, not a guarantee of availability or refill. Actual special
  weapon effects, upgrades and superweapon outcomes still require host
  validation.
- Consumers: the registry is not an active policy pipeline. Source
  calls to Query::new exist in census, composition, build, tactics,
  intelligence and orders. Mechanism/diagnostic adapters are available
  to callers, but the static audit did not find their direct use in
  AssistBrain behavior. Audit indirect calls before declaring unused.
  Extend the minimum necessary tool and a real owner/consumer together.
- L0 registry stays typed/static for these slices. No generic plugin ABI,
  central planner, parallel economic ledger, global veto or unbounded
  query is introduced to satisfy a count. Check rule-version, budget and
  lawful scope on every use; record source evidence, unsupported subeffects,
  observed actual result and caller-owned choice separately.
