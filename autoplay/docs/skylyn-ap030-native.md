# SkyLyn AP030 — Shared L0 knowledge and caller-local computation

Base: AP029 (`fcaa92a2bba921199ede7a5d13fa1994cdc08e00`).
Second engineering milestone of the integrated AP029–AP034 sequence. This is
not a win-rate candidate. Strategy and procurement authorization are AP031/032;
persistent assignments and fallback execution are AP033.

## Ownership

L0 answers a question in the requesting layer's context. It has no persistent
global optimizer, scheduler, command issuer, wallet, or demand authority.
`vera20k-skylyn-core::knowledge` consumes plain values and caller-owned work
allowances; native `control::knowledge_query::Query` owns the conversion from an
immutable observation/rules epoch. The native host alone validates commands.
No engine pointers, interner, UI, wall clock, file, thread, ABI, or network
dependency in the portable module. The type layout is not claimed as a stable
serialized protocol or checked WASM ABI.

| Tool | Scope |
|---|---|
| time | tick ranges, inclusive deadlines, lower-bound travel, hold durations, conditional serial/parallel composition |
| economy | signed startup and periodic receipts, arrival/hold bounds, costs and separately supplied counterfactual denial, measured income, liquidity/funding gap |
| requirements | native atom observation, AND/OR clause and branch structure, provider candidates, bounded conditional dependency/acquisition routes |
| combat | native-resolved armor compatibility, base-rank prospective fire, alternative modes (not additive), distinct independent actors, net effect vs repair, exchange including approach and retreat |
| risk | conditional damage ranges, task-owned loss tolerance; no universal safety/admission threshold |
| query | evidence, stamp, coverage and per-caller work counter shared with existing native queries |

## Mechanism notes

* All durations are simulation ticks, not wall time or replay playback FPS.
  The historical income meter keeps 45-tick samples, 900-tick nominal window
  and 150-tick minimum observation window. The cumulative earned counter is
  the wrapping native wallet + expenditure figure, not a wallet delta.
* Capture quote only accepts a current observed foreign capturable structure.
  Startup is the actual base `ProduceCashStartup` rule for a passive old
  owner; recapture from a hostile house receives no new startup. For an oil
  derrick with startup 1000, passive capture yields 1000 conditional own
  receipt; preventing a rival's receipt is a separate counterfactual and
  requires evidence supplied by caller. A hospital with no cash rule does
  not acquire fictitious oil income. Benefits of other facilities are not
  monetized here.
* Stock recurring payment fires at remaining timer == 1: normal freshly
  armed positive delay D greater than 1 yields period D−1. Ares restarts at
  D+1 and first normal payment at D; installed upgrade cash is explicitly
  excluded. Existing phase, degenerate timer values, interruptions, power,
  destruction and capture admission are not guessed. Recapture is unknown
  unless the caller explicitly chooses the conditional operating scenario.
  Startup requires arrival strictly before horizon; recurring pulses at
  the end of the supplied positive hold span count. All values are
  signed scenario bounds, not wallet funds.
* Native prerequisite atom evaluation is reused, including on-map upgrade
  evidence and PROC alternate; Ares generic members and alternate categories
  are projected without recursive interpretation of unsupported codes.
  Ares ordinary list 0 and extra lists are disjunctions of conjunctions
  of provider alternatives. Stock override direct facts are explicitly
  Unknown instead of assuming the ordinary upgrade predicate is the same as
  active-building-count qualification. Negative/override conditions and
  actual CanBuild/producer/cost/base ticks are separate. A base tick quote
  is not a production ETA. A provider's existence does not prove legal
  acquisition, producer availability, placement or affordability.
* Routes consume caller-projected recipes (including any necessary extra
  conditions). A bounded DFS rejects cycles, deduplicates shared facilities,
  exposes unresolved and impossible branches, sorts deterministically by
  quote cost/serial time and reports truncation. Internal frontier/work/result
  caps are 64/128/32; caller work units limit attempted operations, not CPU.
  A partial route is no proof of minimality. Quantity/parallel factory
  allocation is outside this existence model.
* `prospective_fire` uses processed base slots, target armor and observed
  airborne state. It is a conditional compatibility estimate, not a native
  shot. Special, naval, deploy/passenger/gunner modes remain unknown/partial.
  The live exchange uses observed own durability, visible hostile
  durability and native sustained output, avoiding a fictitious union of
  independent maximum volley and rate. Local incoming pressure, recovery
  and uptime must be supplied explicitly. Unknown repair is not zero repair;
  finishing takes longer than the supplied horizon or may have no net effect.
  Risk includes approach and withdrawal, and the task owner supplies tolerance.

## Existing behavior and migration

* Existing native Evidence/Coverage/QueryBudget interfaces are preserved
  through a re-export from the core.
* Native income sampler, direct prerequisite helper and conservative
  support-clause helper now consume the core tools. The historical AP028
  capture-prize score retains its cap, synthetic denial behavior and original
  intervals for compatibility. It is not the new projection. Actual policy
  uses the same legacy gates pending AP031/AP032 migration.
* Optional existing `AUTOPLAY_INTELLIGENCE_SHADOW` adds `ap030_l0_build` and
  `ap030_l0_capture` records (separate 128-work budget, up to 4 queued types
  and 24 visible structures per existing sample); no order, RNG, production
  or budget authority is added. Does not instrument all events or hidden
  areas; no assertion that missing records mean missing assets.
* `Query::prerequisites` / `prerequisites_for` (category-qualified provider key),
  `capture_income`, `capture_projection`,
  `prospective_fire` and `combat_projection` are read-only native adapters.
  AP031/032 will translate the resulting knowledge into explicit L1 decisions
  and L2 authorized acquisition. AP033 will consume recovery and fallback
  scopes in live task lifecycle; L4 still uses its existing native controls.

## Validation and next work

New portable tests cover timing boundaries, signed cash and recapture phase,
wallet separation, measured income reset, AND/OR, shared dependencies,
cycles/unknown/budget exhaustion, coherent alternatives, distinct actors,
repair stalemate, exposure and loss tolerance. Native tests cover hidden
contacts, passive/hostile oil startup quotes, prerequisite observation vs
producer availability, and budgets. No Rust compiler or game execution was
used for this milestone (owner will compile and test the integrated cycle).
No claim of a win-rate or performance gain.

AP031: L1 explicit economic advantage, defense and reserve mandates, product
capability thresholds, deadlines and allowance constraints; AP030 supplies
local facts and calculations, not the decision. Then AP032 migrates production
authority and AP033 migrates persistent fallback actions; AP034 verifies
integration and cleans remaining legacy owners.
