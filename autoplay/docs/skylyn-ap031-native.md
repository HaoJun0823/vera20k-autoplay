# SkyLyn AP031 — Live L1 strategic objectives and purchase authority

Base: AP030 (`015732b8544abc53a599f7dfab29baf6bb5ce7e9`).
Third engineering milestone of AP029–AP034, not a standalone win-rate
candidate. AP031 runs the new decisions in the native strategic director,
but AP032 must make those decisions the *exclusive* admission authority for
native procurement. The legacy producers remain active in this milestone.

## Ownership and call sequence

* L0 (AP030) answers caller-local questions from observations and rules.
  AP031 asks it for actual prices, provider eligibility, ordinary prerequisites,
  conditional time/economy and target-relative fire, not a universal strategy.
* L1 consists of the existing native objective director plus its new private
  `mandates::State` and portable `decision::Council<Provider>`.
  `AssistBrain::think` observes the L1 epoch after the native budget
  reserve/floor calculation and before the existing production passes.
  Normal review is every 120 simulation ticks; changed work scope, objective,
  emergency or recovery evidence bypasses that interval. Scope uses the
  observed seat authorization; it is not a second human-control switch.
* L2 may read `State::council()`, check the exact goal and revision,
  and request review through `State::request_review`. No mutable Mandates
  access is provided. Allocation, real wallet, producer and placement,
  native command admission, pending delivery and actual effects belong to L2
  and the host. L3/L4 continue to own existing job and micro execution.
* The portable core accepts only typed values and opaque ordered, copyable
  product identities. Native rules, sightings, map/route and seat semantics
  stay in the adapter; no simulation/UI/clock/import of native rules in core.
  It is a migration boundary, not a stable serialized ABI or tested WASM.

## Objectives, quantities and bounded grants

| Objective | Threshold / decision policy | Typical priority |
|---|---|---|
| Yard, power, refinery, harvester | Recovery of working income; optional workers/bays only from known capacity and no stalled fleet | 120 / 118 / 116 / 114 |
| Home protection | Separate actual ground pressure and air threats; entry blockers are not all considered identical | 119 / 117 |
| Intercept | Existing compatible stock only for a nearby visible enemy engineer; no speculative transient purchase | 113 |
| Capture / contest / survey asset | One selected economic opportunity; one engineer for safe entry or a controlled contest/survey before it | 112 / 111 / 96 |
| Production chain | First infantry/vehicle delivery lines after income; no unconditional lab | 106 / 103 |
| Force recovery | Explicit coherent rebuilding threshold, with capped purchase tranche | 102 |
| Breach | Evidence of ineffective attacks or existing campaign preparation/obstruction; three long-range members, at most two per tranche | 95 |
| Attack / muster | Group size rounded to four, 4–16; at most three new approvals per tranche. Isolated field force can use existing stock only. | 90 / 87 |
| Raid / expansion | Existing native specialist evidence or bounded exact purchase, optional expansion only when objective warrants it | 88 / 85 |
| Exploratory scout | One, current need | 81 |
| Strategic reserve | Positive L1 decision, production-only scope, no emergency/recovery; two early or four later, capped new approvals | 72 |

These are initial experimental policy thresholds in simulation ticks, not
empirical optimums. L1 can keep a goal even when no purchasable candidate
exists. Each logical goal has one AP029 decision and requirement slot, with
threshold, purpose, optional deadline, quantity and total-cost envelope.
A grant has at most three exact product substitutes, each with a price ceiling;
the highest admitted price constrains total quantity. Ready candidates must
have current native eligibility and a producer; time-limited goals also need
a base-build quote smaller than the window. This is not a delivery ETA.
Stock hints are coarse native observations, never L2 allocations or leases.
A zero purchase allowance still represents a duty to use existing stock.

Budget allocation is priority ordered and conservatively accounts for other
still-needed live authorizations. This is a proposed expenditure envelope,
not debiting the wallet, charging pending queue twice, or letting L1 own
actual cash. AP032 must always reconcile real available cash and liabilities.
Cash changes and unchanged periodic observations never refill a previously
granted mandate. A formerly unfunded decision can get its first qualified
grant explicitly. Changed need/authority produces a new revision. Observed
ownership completes the target capture/contest/survey goal. Expiration
invalidates the exact decision, and no periodic auto-renewal occurs.

## Native evidence and trade-offs

* Oil and other income assets use base rule startup/cash terms through AP030,
  a scenario over 1800 ticks, and an engineer price. Travel range is a
  distance-scaled heuristic plus procurement/entry margin, not path ETA.
  A nearby observed hostile engineer on a passive asset adds a separately
  bounded rival-startup denial counterfactual; this is not cash in our wallet.
  Immediate capability (such as airport support) precedes services, and
  hospital/repair only qualifies for a relevant damaged force without that
  service. Recovering construction/income assets can outrank income. A
  positive lower-bound relative gain outranks ordinary service. A priority
  stickiness margin (500 credits, eight cells) prevents minor rank oscillation.
* Capture requires a current visible entry witness with compatible zone and
  the same start for route-risk assessment. Existing native capture safety
  rules and the asset retry gate inform the decision, but local pressure no
  longer means the strategic opportunity must disappear: L1 can request
  bounded control/escort or reconnaissance instead. A contest never evaluates
  fire against the very prize to be captured. AP033 must perform actual
  assignment, approach, escape, backup tasks and progress feedback.
* A legacy ineffective-fire retry record can become a strategic stalemate
  witness only with two distinct owned actors, live hostile building
  intelligence, current HP at least the recorded HP and a nonexpired retry.
  No new damage or repair estimate is fabricated. Campaign preparation and
  the existing obstruction witness also inform the breach objective.
* Ordinary combat candidates are sampled by role, price and range, and
  when a target is known AP030 exact-category prospective weapon compatibility
  and cost-normalized fire select candidates; partial/unknown fire is not
  asserted effective. Native parasite purchase qualification and existing
  raider safety are reused for an exact eligible miner target, because direct
  DPS cannot model a parasite. An engineer interception uses existing
  qualified raiders. In an opening without a known target, low-cost useful
  units are preferred to expensive specialized global rankings.
* If a breach has no Ready candidate, the AP030 bounded prerequisite route
  tool can justify **one** immediately producible exact support step. Only a
  complete modeled conditional path within the present envelope and time
  window is considered; unknown, negative or blocked support remains blocked.
  The full siege force is not guaranteed affordable from this one-product
  feasibility quote. It cannot authorize a native placement or a prerequisite
  chain without new strategic evaluation.
* Bounds: up to 192 catalog samples/category, 12 expensive product queries
  per role, 256 work per role; up to 32 candidate assets/192 L0 work;
  uncertain risk above 512 visible contacts cannot qualify safe capture.
  Support investigations use capped AP030 budgets. These are work limits,
  not frame-time guarantees. All evidence comes from observation and existing
  native strategic/census state.

## AP032 handoff: demand-driven procurement

Use `Council::records()`, `demand(now, goal)` and `mandates()` read-only.
Check `allows_product(now, demand, provider, price)` **and** AP029
`DemandBook` gap, qualification, stock reservation, exact quantity/cost
receipt, live scope, budget and native admission. Existing stock can satisfy
the threshold; pending or allocated stock cannot be counted for another
goal. A consumed/revoked grant is not a reason to cancel accepted native
production or misattribute its delivery. Legacy categories and spending
passes must ultimately enter the same authority gate.

L2 may submit an exceptional review with exact predecessor, reason,
uncovered gap, pending and unallocated supply through the bounded 16-goal
queue. On the next strategic epoch, L1 rechecks the objective and independently
re-queries candidates and funds, then rejects stale revision, free stock,
fully covered gap, unauthorized scope or premature deadline. An accepted
review explicitly revises the grant, or creates a new linked ID after expiry.
L2's request cannot itself set product, purpose, priority or allowance.
AP032 should deduplicate actual queue/pending/receipt facts before submitting
reviews; AP033 should supply task outcomes and fallback/availability.
AP034 must exercise scope, contention and cross-layer lifecycles together.

## Tracing and verification

`ap031_l1_decision`: JSON with tick, house, goal, old/new ID and revision,
cause, need, priority, threshold, purpose, deadline, coarse stock hint,
allowance and exact substitutes. `ap031_l1_review`: rejected reviews and cause.
`ap031_l1_epoch`: occasional compact epoch sample, explicitly proposal-only.

Added 18 portable contract tests and two native fixture tests covering
priority, income vs service, safe/contested capture, sticky targets, scope
changes, substitutes, AP029 stock prerequisite, explicit review/deadline,
tech support, completion, coherent muster, and transient interception.
No Rust compiler/Cargo in the delivery environment; tests are authored,
not executed. No matches, performance benchmark or WASM build were run.
The package only verifies source diff integrity and applies cleanly to AP030.
