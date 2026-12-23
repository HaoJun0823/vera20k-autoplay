# SkyLyn Native development plan

## Authority and baseline

This is the active, behavior-preserving AutoPlay migration plan. The earlier
numbered development line is retired; its commits, reports and benchmark
identifiers remain historical evidence. Do not continue that numbering for
new code, commits, diagnostics or candidates.

- Frozen behavior reference: `deba49cf56e331b8f012960c86539d642d02708f` (historical AP022).
- Reference tree: `9f04698e520578830c650ac44d0461e107d6ed62`.
- Read-only donor: `46e9df58764072cc172a8b0f28756c454531cff9` (archived AP120 line).
  Its supplied working-tree patch is separate evidence, not part of donor HEAD.
- Design authority: SkyLyn v2.0 ARCHITECTURE, CONTRACTS, INVARIANTS,
  CONFORMANCE and INTERACTION, with SkyLyn-REF as research guidance.
- Product boundaries remain in [spec.md](spec.md), implementation ownership in
  [architecture.md](architecture.md), and capability inventory in
  [coverage.md](coverage.md). Their legacy three-layer descriptions are
  current/historical implementation descriptions, not v2.0 conformance.
  Reconcile those documents as each real ownership boundary migrates.
- Use the same intelligence for full offline autonomy and human delegation.
  No new execution path bypassing the ControlBoard, no engine rule changes,
  no added online authority. Native and WASM are deployment modes, not
  different decision policies.

Source archives for this migration (SHA-256):

| Archive | SHA-256 |
|---|---|
| `SkyLyn-REF-research-digest.zip` | `2bfe22292cadebd296f1e09102e79d72ad420647c482ddc98cfb43481bbd7cfe` |
| `skylyn.zip` | `a10711a46a69e1db545f2eae182418b520230731152dcfe4abd8a68f6515ee6a` |
| `vera20k-120-Break.mmx-ap022-vs-ap106.zip` | `eee50e0b584964498799ece7d519976da1b9830d36ec13a4b9ce56988fbbad84` |
| `vera20k-autoplay-ap120-shallow.zip` | `f2a5d90e6b8be46dc36a99f5a59a5753786403460d64c866857a0d9fac6d5cd3` |

## Work sequence and gates

| Milestone | Work | Exit evidence |
|---|---|---|
| Foundation | Freeze reference/donor; audit existing code, terminology and host coupling; mechanically clean code in reversible slices. | Exact reference tree; reviewable diffs; focused checks on affected interfaces. |
| Selective Integration | Import small, host-independent donor contracts and useful diagnostics/test infrastructure; map to existing native identities and receipts before activation. | Isolated contract tests, native build and relevant scenario tests; no duplicate command issuer or task/resource owner. |
| First Benchmark | Freeze first integrated candidate; run Smoke24 screening, then Dev120 at milestone if behavior is acceptable. | Raw results, provenance, production/organization/offense and runtime observations, not just wins. |
| Portable Core | Extract policy from engine-bound types through versioned ports, preserve decision order and state; exercise a minimal real WASM path early. | Dependency guard; portable target compile; identical recorded inputs produce equivalent native/WASM output; bounded host interactions. |
| SkyLyn Conformance | Migrate whole vertical behavior loops to L0–L4 responsibilities; review authority, persistence, feedback and autonomy. | Per-loop native effects and requirement-linked tests; no missing fallback or parallel ownership. |
| Native Validation | Validate capability, gameplay, delegation, determinism, performance, MODs and independent holdout. | Paired experiments and raw diagnostics; report failures. |
| WASM Integration | Deploy the same core using a replaceable adapter and verify lifecycle, capabilities, cost and native effects. | Native/WASM replay/effect comparison and measured boundary overhead. |
| Research Release | Freeze code, toolchain, protocol, rules, benchmark manifests and analysis. | Reproducible evidence and scoped research claims. |

The organization increment completed its first full Dev120 validation with no outcome change. Subsequent semantic increments use focused tests and the lightweight gate below before a milestone-scale benchmark. Do not waive broken authority, native effects or invalid evidence to advance.

## Foundation audit and preservation ledger

The following is a static inventory at the frozen reference, not proof of
runtime equivalence or v2.0 conformance.

| Behavior or boundary | Existing source | Action |
|---|---|---|
| Investment and production | `assist/build.rs`, `composition.rs`, `regional_production.rs`, `plan.rs`, `economy.rs` | Preserve priorities, reserve/spend semantics, factory routing and invocation order. |
| Expansion and continuity | `assist/expand.rs`, `asset_recovery.rs`, `factory_handoff.rs` | Preserve recovery and deployment paths; test actual lineage. |
| Organization and reinforcements | `assist/squads.rs`, `joint_ops.rs`, `mission.rs`, `tasks.rs`, `tracked.rs`, `asset_ops.rs` | Preserve persistent assignments, regrouping and reinforcement, not merely command counts. |
| Offensive action and local combat | `assist/advance.rs`, `advance/ordinary.rs`, `advanced.rs`, `micro.rs`, `kite.rs`, `dodge.rs`, `avoidance.rs` | Preserve target selection, threat response, local autonomy and execution ordering. |
| Native authority and feedback | `src/sim/control/brain.rs`, `observation.rs`, `src/sim/command_feedback` | Keep existing ControlBoard and native dispatch/receipt chain authoritative; inspect overlap before importing donor contracts. |
| Host coupling | `Observation<'a>` borrows `Simulation`; `Brain::think` takes `RuleSet`, `Observation`, `Outbox` | Introduce explicit portable inputs/queries/actions without requiring a whole-world copy or a new intelligence policy. |
| Platform coupling | `assist/mod.rs` reads environment settings and mod knowledge paths; `assist/perf.rs` reads host clocks | Resolve settings at host construction; keep I/O and measured wall time outside policy. Preserve defaults and rollback behavior. |
| Historical naming | `AUTOPLAY_P1_*`, `AUTOPLAY_P2_*`, `AUTOPLAY_P3_*`, historical event names and candidate receipt | Inventory consumers before rename; preserve old aliases and fixture compatibility until coordinated migration. |

Paths abbreviated as `assist/` are under `src/sim/strategy/assist/`.
The original source has valuable native receipt and observation work; do not
replace it with a parallel system simply because a donor type has a similar name.

### Mechanical cleanup rules

- Start with misleading comments and dead documentation. Remove code only
  after checking call sites, feature gates, external configuration, tests and
  runtime reachability; do not infer deadness from a failed text search.
- Rename one concept at a time, including tests, tools and docs. Preserve
  external environment keys and log schemas via explicit compatibility maps.
- Separate mechanical refactors from semantic changes; do not tune thresholds,
  change scheduling, reorder actions or remove fallback during a refactor.
- Use SkyLyn v2.0 terminology for new semantics. Do not rename existing Mission,
  Task, Duty or Order types to imply authority they do not yet possess.
- Existing historical candidate receipt is a known migration item. Before the
  first integrated candidate runs, replace its hard-coded old identity with a
  meaningful build identity and update the benchmark/test tooling together.
  Never present a changed candidate as the frozen reference.

### Donor intake register

All paths below are in `crates/skylyn-core/src/` of the donor unless noted.
These are candidates, not certified code. Each intake commit must record exact
donor revision/path, old/new ownership, dependency closure, differences,
validation and rollback boundary.

| Candidate | Intake decision | Required review |
|---|---|---|
| `evidence.rs` | First small contract candidate | Observed vs estimated vs missing, tick domain, freshness, future samples; rename numbered test. No policy activation. |
| `contracts.rs` | Extract minimal identities as needed, not wholesale | Separate identity lifetimes and native entity generations; do not introduce a second task allocator or carry capital policy with identity vocabulary. |
| `execution.rs` | Review individual feedback primitives | Depends on navigation/time knowledge; retry constants and stall policy are behavior, not neutral infrastructure. |
| `integration.rs` | Reference only until decomposed | Contains garrison readiness and reserve rules; despite its name, it is not a neutral host protocol. |
| `history.rs`, `task_record.rs`, `commitment.rs`, `assignment.rs`, `asset_memory.rs` | Later scoped intake | Map one owner; preserve continuity; do not activate mass task reassignment. |
| `budget.rs`, `procurement.rs`, `demand.rs`, `decision.rs`, `strategy.rs` | No wholesale intake | Candidate behavior changes require separate hypotheses and tests. |
| `knowledge/`, `combat_value.rs`, `advantage.rs`, `opportunity.rs`, `tempo.rs` | Import verified fact/rule tools first | Keep model predictions distinct from authoritative observations; new scoring is independent policy. |
| Existing benchmark/contract tests and tools | Selectively adapt | Preserve native result provenance and legacy archives; test parser/fixture changes before comparison. |

The donor's separate uncommitted patch is not applied to this branch. Review
each hunk independently if a later intake needs it.

## Portability constraints

SkyLyn's five responsibilities are logical, not five required processes or
crates. Start with the smallest host-independent crate that has an actual
consumer; introduce a distinct protocol crate only if the dependency boundary
requires it. Do not create unused abstractions as a conformance claim.

The target core must not depend on Vera20k engine types, host private state,
platform time, file I/O or environment reads. Native and WASM adapters must
translate facts and requests, not own strategic/task decisions. Record session
and entity generations, legal scope, observation epoch, unknown fields,
capability support and explicit refusal. Batch bounded queries and action
requests; keep static processed rules cached and use incremental observations
where equivalence can be proven. Separate proposal, admission, native execution
and observed effect. Existing native commands remain the authority.

Make timing instrumentation observational only. Do not change policy cadence
based on wall-clock measurements. Compile a minimal portable target and run
a small real WASM host interaction before expanding the full migration; this
is a technical gate, not a gameplay benchmark.

## First benchmark acceptance

Use a frozen candidate commit and a frozen reference. Compare common map/seed,
rules, AI profile, configuration, runner and hardware; preserve raw receipts,
logs, binary hashes and exclusions. The supplied historical AP022 run is
reference evidence, not a substitute for same-runner paired measurements.
As agreed after the organization validation, ordinary iterations use the
existing fixed **Smoke24** (a subset of Dev120, not a newly selected winning
sample). The verified organization tree is
`792b3b4647d5bb66255ffe8bd24647700f03aa7e` (user-side commit `c5ead09aae`).
Its Dev120 outcomes are 96/21/3, identical by seed to historical AP022.
The historical Smoke24 subset is 18/5/1. Across all 96 historical Dev120
wins, median victory tick is 59,280 (historical wall time median 313.844 s,
not a portable hardware target). The relaxed daily cap is 100,000 ticks
(1.69 times that median, half the original 200,000). All 18 historical
Smoke24 wins finished before it. The shorter-cap reference is a projection
from the historical receipts, not a new matched experiment.
A provisional relaxed floor of 16/24 wins, established before new candidate
results, screens for major
regressions; it is not a statistical proof of non-inferiority. The full
Dev120 and independent holdout become milestone evidence, not routine
iteration blockers. Report timeouts, crashes and invalid runs separately.
Wall-clock caps are incomplete evidence; a simulated match timeout is a
non-win. Never treat missing/incorrect receipts as losses or a passing gate.

Use the semantic candidate stamp and recorded source tree and binary hash.
Start with `--suite smoke --tick-limit 100000` for ordinary iterations.
A shortened run is a separate experiment and cannot be extended/reused as
full-cap Dev120. When preparing a milestone instead, use the original
`--suite dev --stage smoke` (200,000 ticks) and later extend the same run.
Run `python -m tools.skylyn_regression_gate --run-dir <run-dir>` after Smoke24.
The gate checks the original opponent profile, receipt/log integrity, fixed
seeds, terminal results and opening, and reports median observed tick rate,
median victory ticks, paired common-win tick delta, individual lost/gained
reference wins, and observed asset acquisition counters. Throughput
is a separate diagnostic until compared on the same host, inputs, settings
and concurrency. Neither a high win count nor a fast match excuses a broken
authority or capability invariant. The archived benchmark gate remains
available for historical reports.

Measure factory utilization/production delivery, miner progression, unused
combat stock, reinforcement latency, cohesion by intended group, attack
initiation/effective combat, task churn, actual native effects and tick cost
(distribution as well as mean). Account for intentional scouting and defense.
Use existing instrumentation where reliable; new diagnostic events require a
stable schema and parser tests. Do not assert a metric exists until implemented.

Initial engineering goal is to preserve or improve the reference's behavior
and win rate without a substantial runtime or authority regression. The 16/24 screening floor is provisional engineering guidance; any formal
statistical non-inferiority margin still requires maintainer agreement before
inspecting candidate results. A win count does not override visible broken behavior or safety.
Independent holdout and full portability/conformance claims belong to later
validation, not the first benchmark.

## Completed increment: Evidence contract and wallet projection

- Donor provenance: `46e9df58764072cc172a8b0f28756c454531cff9:crates/skylyn-core/src/evidence.rs`.
  Retain observed/estimated/missing distinctions and inclusive tick freshness;
  preserve future-sample rejection. Adapt comments to make session/epoch and
  causal-effect boundaries explicit. Rename the donor's historical test and
  add zero/missing and tick-boundary coverage.
- Introduce `vera20k-skylyn-core` as a dependency-free `no_std` Rust library.
  Only `Tick = u64` is imported from the donor identity vocabulary. No new
  actor/task/decision allocator, capital policy, serialization ABI or engine
  dependency. Runtime actor and receipt identities remain native.
- First actual read-only consumer: `Observation::credits_evidence` projects
  the existing authorized native wallet during the immutable decision borrow.
  The historical `credits()` API, budget inputs, command scheduling and
  allocation remain unchanged. The existing periodic `v57_income_state`
  record retains its exact field names, order and scalar fallback. A separate
  `economy.wallet_unavailable` diagnostic marks missing evidence only.
- Guard the dependency-free slice with an architecture test and compiler
  `no_std`/`forbid(unsafe_code)` attributes. This is not a complete future
  dependency-closure or WASM ABI guarantee.
- New Rust tests cover freshness, estimates, missing versus zero, and the
  native observation projection. Source/manifest/patch checks are separate
  from compilation; the supplied offline authoring environment has no Rust
  toolchain. Run the gates below before treating the increment as validated.

### Pending local gates

```powershell
python -m tools.cargo_run -- test -p vera20k-skylyn-core --locked
python -m tools.cargo_run -- test -p vera20k-arch-guards --locked portable_skylyn_core_has_no_dependencies_or_platform_build_script
python -m tools.cargo_run -- test -p vera20k-sim-runtime --locked --features test-focus,tests-sim-c-g wallet_evidence_preserves_native_balance_and_marks_missing_house
python -m tools.cargo_run -- check -p vera20k-skylyn-core --target wasm32-unknown-unknown --locked
python -m tools.cargo_run -- check -p vera20k-sim-runtime --locked
```

The WASM target must be installed in the local toolchain. The portable
target check is not a WASM runtime integration test. No formal matches
are requested at this increment.

## Completed increment: Native dispatch feedback and identity

- Review donor `46e9df58764072cc172a8b0f28756c454531cff9:crates/skylyn-core/src/execution.rs`.
  Its separation of native evidence from retry/stall policy is useful, but
  `TravelEvidence`, `Motion`, `Recovery`, `RetryWindow`, `FrontWatch` and
  `ApproachWatch` are not activated. They require actual matching native
  samples and independent behavior validation. Do not transfer their limits
  or create an extra task allocator.
- Preserve the reference's existing transient native feedback owner:
  `src/sim/command_feedback.rs` allocates attempt IDs, stores dispatches,
  associates conversion evidence, and drains by owner. `ControlBoard`
  rejects receipts from withdrawn authority generations. Admission,
  actual dispatch, exact native product binding and later delivery are
  different events. Native command decoding and queue handling stay unchanged.
- Move the existing `AttemptId` and `ExecutionStatus` definitions into
  `skylyn-core::feedback` and re-export through the old native path. This is
  an extraction of the AP022 contract, informed by the donor's feedback
  boundaries, not a wholesale copy of donor execution policy.
- `Execution::dispatch_observation` projects the existing attempt, issue
  tick, dispatch tick, authority generation, status and optional exact
  native product. Owner/session scope must already have been established
  by the host; the projection is neither a globally unique token nor a
  wire ABI. The engine remains the only allocator and authority.
- Two active consumers: `ControlBoard` applies the identical generation
  equality filter; regional production uses the identical applied-and-known
  product predicate. Preserve route matching, mutation/log order, delivery
  ownership, and all retry/review policy. No task completion can follow from
  a dispatch result alone.
- Add portable predicate tests, a synthetic native ledger projection test,
  and assertions in the existing actual-dispatch refusal test. Historical
  numbered test identifiers remain temporarily because
  `tools/autoplay_candidate_check.py` explicitly validates them; rename
  them only with a coordinated checker and manifest migration. New tests
  use semantic names.

### Pending local gates (in addition to the previous increment)

```powershell
python -m tools.cargo_run -- test -p vera20k-skylyn-core --locked
python -m tools.cargo_run -- test -p vera20k-sim-runtime --locked --features test-focus,tests-sim-a-b ap022_native_dispatch_receipt_distinguishes_admission_from_execution
python -m tools.cargo_run -- test -p vera20k-sim-runtime --locked --features test-focus,tests-sim-c-g dispatch_projection_retains_exact_native_product_and_attempt
python -m tools.cargo_run -- test -p vera20k-sim-runtime --locked --features test-focus,tests-sim-c-g ap022_conversion_is_bound_to_exact_attempt_owner_and_native_source
python -m tools.cargo_run -- test -p vera20k-sim-runtime --locked --features test-focus,tests-sim-p-s ap021_delivery_quantity_survives_loss_of_undelivered_holders
python -m tools.cargo_run -- check -p vera20k-sim-runtime --locked
python -m tools.cargo_run -- check -p vera20k-skylyn-core --target wasm32-unknown-unknown --locked
```

The offline authoring environment cannot execute Rust builds or tests.
The first formal benchmark remains deferred. This increment is not proof
of runtime equivalence or portable actor/session identity.

## Completed increment: Organization identity and delivery accounting

- Donor provenance: `46e9df58764072cc172a8b0f28756c454531cff9:crates/skylyn-core/src/contracts.rs`
  (`TaskId` and `TaskIds` only). The donor's checked allocator is identical
  to the existing AP022 `TaskLedger::claim` counter: start at one, never
  wrap, never return the exhausted maximum ID, and do not reuse IDs after
  rejected proposals. Replace the old counter in its original owning
  ledger rather than adding a second allocator. No change to `Job::same`,
  counter-post adjustment, proposal rollback, scope release or native
  conversion witnesses.
- Extract AP022's existing `DeliveryProgress` from `assist/operations.rs`
  into `skylyn-core::organization`. Both strategic commitments and
  `regional_production` continue to use the same algorithm, with the same
  ordered sets, quantities, insertion/removal order and return values.
  Native ownership, product lineage, handoff, route selection, production
  and delivery decisions stay in their original owners. This is not a
  global stock lease or cross-operation exclusivity claim.
- Keep `no_std`, use the portable `alloc` crate for the existing `BTreeSet`
  implementation. No external dependency, build script or host API. Final
  WASM runtime must supply allocation; the current extraction does not
  define its ABI or memory budget.
- Review donor `commitment.rs`, `task_record.rs`, `assignment.rs` and
  `history.rs`. The proposed task lifecycle vocabulary is useful as design
  reference, but its identities and scope cannot substitute for the native
  job/proposal journal. Retain the reference's special-case progress and
  rollback semantics. Do not activate donor reversal cooldowns, force
  thresholds, assignment or demand/lease rules. History is a candidate
  only when a bounded actual consumer is justified.
- Portable Rust tests cover allocator exhaustion and rejected IDs, unknown
  deliveries, lost holders, duplicate deliveries and exhaustive short
  delivery sequences against an independent three-state model. Existing
  host tests remain in place. No formal match benchmark is run.

### Pending local gates (in addition to previous increments)

```powershell
python -m tools.cargo_run -- test -p vera20k-skylyn-core --locked
python -m tools.cargo_run -- test -p vera20k-sim-runtime --locked --features test-focus,tests-sim-p-s ap021_persistent_task_identity_survives_refresh_and_rollback_not_reacquisition
python -m tools.cargo_run -- test -p vera20k-sim-runtime --locked --features test-focus,tests-sim-p-s ap022_batch_distinct_delivery_and_lost_holder_conserve_quantity
python -m tools.cargo_run -- test -p vera20k-sim-runtime --locked --features test-focus,tests-sim-p-s ap021_delivery_quantity_survives_loss_of_undelivered_holders
python -m tools.cargo_run -- test -p vera20k-sim-runtime --locked --features test-focus,tests-sim-p-s ap022_cross_operation_target_change_retires_old_attempt
python -m tools.cargo_run -- check -p vera20k-sim-runtime --locked
python -m tools.cargo_run -- check -p vera20k-skylyn-core --target wasm32-unknown-unknown --locked
```

The authoring environment still lacks Rust/Cargo. Source equality and
a Python state-model check are not execution of these Rust tests.

## Next increment: semantic build identity and benchmark preparation

The current `assist/mod.rs` still emits a hard-coded
`skylyn_revision ... candidate=AP-022 parent=AP-021 contract=1`. This must
not misidentify an integrated candidate as the frozen reference.

Migrate producer, parser and test plan together. Relevant consumers:
`tools/autoplay_candidate_check.py`, `tools/autoplay_test_plan.json`,
`tools/autoplay_benchmark.py` and their `tools/tests/` fixtures. The
current candidate checker enforces numbered test names and its pinned
client/architecture guards depend on the numeric candidate. The benchmark
parser and `--require-candidate` also enforce numbered values. Preserve
legacy archive reading, pinned required tests and fail-closed candidate
matching; do not merely relax the regex. New candidates need semantic
identity plus exact build/source provenance, including dirty-tree status
and binary hash. Keep historical tests until their discovery contract has
migrated. Run Python tooling tests and native gates before the first
benchmark. Do not represent the uncompiled candidate as validated.

After that, review actual host build/test results before additional
runtime integration. Prioritize the first meaningful benchmark over
accumulating untested changes. A minimal WASM compile gate is not a
runtime integration test.


## Strategic Asset Acquisition: first vertical increment

**Candidate:** `skylyn-native-capital-acquisition`. Parent source is the
validated organization tree; the regression tooling increment is separate.
This is an intentional policy change, not a behavior-preserving refactor or
a claim of full V-02/host conformance.

Historical V33 aimed to leave useful enemy infrastructure in human hands.
The native baseline already has capture assignment, guarded clearance,
related-prize windows, ownership verification and foreign-technology use.
The remaining gap is that a generic standby engineer establishes no purpose,
and ordinary procurement requires a safe site and complete route **before**
purchasing the specialist. The first pilot reuses those owners:

- Policy (L1 responsibility, still in native integration): a visible, hostile,
  rule-defined unarmed yard/factory/barracks/lab with four locally available
  land combatants can justify a preparatory purchase. No shrouded asset,
  armed installation, superweapon, home emergency or essential economy debt
  receives the new treatment. Four combatants, 24 cells, one vehicle's spare
  quote and up to two preparatory engineers are initial scoped tuning choices,
  not requirements of SkyLyn or proof of tactical superiority.
- Execution planning (L2 responsibility): when immediate safe acquisition
  and repair choices do not supply the line, select a concrete preparation
  purpose using the safe producer-side exit, connected entrance, existing
  wallet and line. The second preparation requires a distinct live primary
  purchase/actual engineer claim. Existing safe acquisition can still use
  its original four-engineer limit. The generic standby remains a fallback.
- Existing tracker: attach the preparatory purpose to the same transactional
  purchase window; rollback on refusal/unconfirmed production, no repeated
  renewal from sightings. The 900..2250 tick lease ends and has retry backoff.
  Losing local controllable support or either delegated work scope removes
  the preparation-only fire hold while an actual claim may have its existing
  separate protection. No second task or ownership ledger.
- Native action admission (L0 boundary): no bypass of `ControlBoard`, capture
  legality, visibility, safety, task reservation or ownership verification.
  The real engineer dispatch still uses `orders::captures`. No speculative
  unsafe Capture request is created by the preparation.
- Cooperation: preserve the selected capital's actual footprint by vetoing direct attacks while the preparation is live; continue attacks
  on defenders, including splash by cell away from the footprint. A real
  specialist claim keeps the previous stronger protection. This is a fire
  preference, not a promise that collateral/native auto-fire cannot destroy
  the target. Never force a global truce or touch player-owned commands.

New diagnostic counters in the match receipt distinguish proposal, observed
native production, unobserved production, and actual hostile capital ownership.
A later ownership observation of the same target is correlation, not proof
which engineer caused it. Missing schema markers mean unavailable evidence.
The older native ownership markers remain accepted. This adaptation uses the
semantic regression-governance guidance independently; no reference-kit
source or license-pending implementation is copied.

### Focused validation and next steps

`python -m unittest tools.tests.test_skylyn_regression_gate tools.tests.test_autoplay_benchmark tools.tests.test_autoplay_candidate_check tools.tests.test_autoplay_recovery_report`

`python -m tools.cargo_run -- test --locked -j 2 -p vera20k-sim-runtime --lib --features test-focus,tests-sim-p-s capital_preparation`

The Rust tests cover preparation stock, transaction rollback and bounded
window, and a synthetic native observation/fire review fixture with an
armed defender, loss of work scope and manual reservation. Real-host tests
still needed: RG-B13 early preparation under siege, RG-B14 distinct targets,
RG-B15 defend while preserving the prize, RG-B16 infeasible release,
RG-B17 player takeover, RG-B18 effect without false attribution. Verify
V-02 actual enemy capital ownership and subsequent factory/tech use, not
merely orders and engineer purchases. Run Smoke24 after compile; inspect
the acquisition counters and representative logs regardless of gate pass.
If necessary compare paired same-host shortened Smoke24 with the frozen
organization binary (its old stamp is AP-022), then tune/expand the local
acquisition policy without changing engine rules. The first increment does
not promise V33-equivalent acquisition rate, a complete combined-arms
capture campaign, or faster wall-clock simulation.

## Strategic Asset Acquisition: local coordinated continuation

**Candidate:** `skylyn-native-capital-coordination`, based on
`skylyn-native-capital-acquisition` (tree
`aa8900000ebd6d94767afa0a1d84ec619fe6b4d1`).
This increment is intentional behavior work; the parent has not yet been
native-compiled or match-validated in the supplied environment.

Two local coordination gaps are addressed:

- **Distinct specialist assignments.** A small transient matching preference
  is evaluated only for an existing primary acquisition or screened joint
  objective, at least two uncommitted engineers, and a cluster of currently
  safe same-owner hostile capital buildings. Up to four spare engineers and
  six targets are considered within 16 cells of the anchor. The actual
  actor-target checks are the same function used by the ordinary capture
  selector: current native capture legality, TaskLedger reservations,
  visible safety, route and retry limits. Prioritize the screened prize,
  paid primary goals and value; only rematch a useful earlier pairing if
  this unlocks another attainable target. Never retask a committed engineer.
  The preference evaporates with this think call; existing Capture proposals,
  TaskLedger, admission receipts and observed ownership remain the single
  authority for dispatch and effect. Infeasible suggestions never hold the
  ordinary fallback hostage.
- **Local screen continuation.** Once a hostile capital's ownership is
  observed, the captured-site defence owner receives first claim on the
  screen for actual visible contacts. Only if the resulting local defence
  demand is met may the existing joint director reuse surviving eligible
  members for another nearby live purchase/related window. Retire the
  completed operation's exact admitted orders as before, preserve membership
  for the new assignment, and do not take fresh members from the main army.
  No home-rally round trip is forced. Each successor uses the current
  original native clearance/assembly/strength/route checks, with the last
  owned site as its local origin. If any check fails, release to ordinary
  work. A remembered Owned phase without current ownership is not success.
  Scope, recovery, core emergency and an active separate high-priority
  operation block a new continuation. A chain may hand off at most twice
  (three distinct objective attempts including the initial one), within
  6,000 ticks of its start; the extended chain also withdraws at this limit.
  A normal independent operation retains its established deadlines.

These are bounded L2 preferences under the existing strategic acquisition
purpose, not a new L1 decision per actor and not conformance claims. The
local distance, capacity and time limits are early engineering choices, not
SkyLyn invariants. A related prize is not proof of a paid engineer. The
existing native target safety and legal action boundaries, direct-only
preparation windows, tactical owners and user takeover remain in force.

The report adds per-match distinct pair requests, distinct paired targets,
later observed ownership of those targets, screen handoffs and later observed
ownership of successor prizes. Later ownership is correlation and is not
an individual-engineer or screen causality receipt. Old candidates with no
coordination schema marker remain unmeasured, not zero.

Focused native tests:
`python -m tools.cargo_run -- test --locked -j 2 -p vera20k-sim-runtime --lib --features test-focus,tests-sim-p-s capital_coordination`.
Cover scarce-edge matching and priority, nearby live windows versus retry
and stale ownership, and the finite continuation conditions. Retain the
previous `capital_preparation` tests. The Python diagnostic/benchmark tests
require no native executable. Next real-host gate: build, run the fixed
100,000-tick Smoke24 under the new semantic candidate stamp, review actual
acquisition and handoff effects and inspect lost reference wins. Broader
capital exploitation (foreign producer/technology utilization and
organizational reinforcement) follows native results; do not silently
interpret preparation or handoffs as proof of V33-equivalent play.

## Strategic Asset Acquisition: exploit observed capital

**Candidate:** `skylyn-native-capital-exploitation`, parent
`skylyn-native-capital-coordination` (tree
`5ac1a41d3011d306db5a13ce3118d974c7fab7dd`). The parent and this
increment still need native compilation and real-match evaluation.

- **Production capability:** the existing bounded foreign reinforcement
  selector used to require a foreign construction yard, even when a
  captured production plant could expose legal foreign types. Recognize
  live acquired producers through the existing capture receipt, current
  ownership, and their rule-defined yard-side mask; associate a candidate
  with that mask or an explicit producer prerequisite. Also recognize a
  direct Building prerequisite naming a currently acquired lab on the
  rules' technology list. Do not add a second prerequisite evaluator or
  treat generic prerequisites as evidence of a particular acquired lab.
  An acquired capital does not need to be rediscovered by a second
  strategic survey. The existing foreign-yard path, quality/air stock,
  economy, price, doctrine and stock protections remain. The native
  CanBuild and online producer check still decide each offered type. No
  new bank, queue, obligatory foreign purchase or forced research step.
  Losing an asset removes its preference; ordinary production continues.
  No change to established foreign-yard construction and safe local
  placement, defensive or mobile-yard recovery owners.
- **Local production-to-front continuity:** formerly only a primary
  switch could create a routed combat delivery. A currently selected
  acquired factory can now associate an affordable normal purchase with
  a compatible, reachable, underfilled visible ordinary front within
  24 cells, even if it is the only eligible producer. Retain the existing
  specialist hint priority and first-viable-front switch decision. Never
  toggle an already-selected plant. Use the same admission, attempt and
  native product identity in RegionalProduction; wait for the physical
  delivery owner to release the unit. If the acquired producer is lost,
  reserved for a player, or the front's deficit is gone by delivery,
  discard the optional hint, not the real unit. No extra queue or new
  actor owner. Ordinary tactics still decide whether and how to fight.
  The 24-cell radius is a trial preference, not a universal obligation.
- **Evidence:** separate candidate selection from native applied product
  identity, factory release from a native observed contact, and front
  hint from a delivered actor's handoff to ordinary allocation. The
  candidate/native-product join is by proposal tick and exact type ID;
  it is not a counterfactual demonstration that the asset alone unlocked
  the type. A factory release means the contact was observed while the
  factory was acquired, then ended with a live orderable unit; it does
  not prove the unit was purchased after capture or quantify its damage.
  The requested producer of a regional route is not necessarily its
  physical exit. A front handoff is a planner hint, not arrival or attack
  success. Old candidates lacking the schema marker are unmeasured.

Validation on the target host:
```sh
python -m unittest tools.tests.test_skylyn_regression_gate tools.tests.test_autoplay_benchmark tools.tests.test_autoplay_candidate_check tools.tests.test_autoplay_recovery_report
RUST_MIN_STACK=134217728 python -m tools.cargo_run -- test --locked -j 2 -p vera20k-sim-runtime --lib --features test-focus,tests-sim-p-s capital_
```

Focused scenarios include the synthetic ownership fixture with a foreign
factory, no foreign yard, an acquired lab, and actual subsequent ownership
loss even with stale capture memory; and the local front deficit boundary.
Run on the user's native host (this patch-generation environment lacks
Cargo/Rust) before treating the new candidate as a good baseline.
Build the benchmark binary and use the existing Smoke24 100,000-tick
gate and exact candidate stamp. Compare actual ownership and exploitation
metrics against the parent, and inspect any lost wins. No change to the
gate's frozen baseline or the longer confirmation plan.

The next experiment should be selected from actual match evidence:
if captured production exits remain rare, inspect eligibility/placement
and source selection; if exits happen but reinforcements do not join
fronts, inspect route/ownership and ordinary assignment. If captures
are still rare, return to preparation/clearance rather than adding
more exploitation heuristics. Do not infer V33 parity from the code or
from request/holder counts.

## Stage checkpoint: daily native verification (no gameplay change)

The behavioral candidate remains `skylyn-native-capital-exploitation`.
The old native candidate check only discovered the `ap0` suite, so the
eight new preparation/coordination/exploitation tests were not required
by its existing plan. Pin them in `tools/autoplay_test_plan.json` and
run their exact discovery/result checks in both the full candidate gate
and the new short workflow. Zero tests, missing/duplicate required tests,
skips and ignored tests do not count as native verification. The tests
are synthetic, not a substitute for player-visible match outcomes.

From the committed checkout, with Cargo and Rust installed:

```sh
# Only tests (no playable binary or matches):
python -m tools.skylyn_daily --stage tests --out target/skylyn-daily/tests

# Build and preserve the headless binary but run no matches:
python -m tools.skylyn_daily --stage build --out target/skylyn-daily/build

# The ordinary short development loop:
python -m tools.skylyn_daily --ra2-dir "/path/to/retail" --jobs 8 --build-jobs 2 --out target/skylyn-daily/exploitation
```

Use a new ignored or external output directory for each new experiment.
The default stage is smoke. The RA2_DIR environment variable is also
accepted. No game files are downloaded by this tool. The jobs defaults
(8 matches, 2 compile workers) are engineering defaults, not performance
claims. Use the same jobs and policy inputs for a timing comparison.
The daily build uses the fast profile for iteration; milestone throughput
claims require controlled same-host release runs.

The Python automation checks precede the native tests; the Cargo steps
use the shared-lock runner. A unique build label preserves and resolves
the exact fast-profile executable, rather than borrowing the latest
binary from a shared target directory. Before and after the steps verify
the clean source snapshot, and before and after smoke verify the preserved
binary's SHA-256. Smoke uses the existing fixed 24 cases, original opponent
profile, semantic candidate receipt and 100,000-tick limit. The 16-win floor
and historical 59,280-tick median are unchanged. No new decision gate or
minimum capture count is introduced.

If interrupted after a successful build, resume the *same* smoke
experiment, without another native compile or a changed binary:

```sh
python -m tools.skylyn_daily --resume --out target/skylyn-daily/exploitation
```

Resume uses the original source, build label, inputs and jobs; the
benchmark's writer lock and identity checks still apply. Completed
receipts remain, including invalid/nonterminal ones; resume only fills
missing seeds. Start a new experiment after fixing a genuinely invalid
match or changing policy/configuration. Never remove a lock before verifying
that its owner and children are no longer running.

Send `receipt.json` (tests, build, source and binary identities, stage
and blocker), `smoke-gate.json` (24-seed results, per-case acquisition
event counts and descriptive review tags), and `smoke/results.csv`
after a smoke run. The raw per-seed receipts and logs remain in
`smoke/results` and `smoke/logs`; inspect the actual logs for flagged
cases before modifying policy. No observed event does not establish
that a tactic was available or missed; a captured lab does not have an
infantry or vehicle exit, and a bound product is not yet a delivered
combatant. Unknown instrumentation stays null. Invalid/nonterminal
matches are not credited as losses and cannot pass the screening gate.

Do not make further gameplay policy changes merely because a trial
parameter looks theoretical or a new counter is zero. First establish
whether the native candidate compiles and the short run is complete.
Then decide from actual cases whether to improve acquisition, asset
utilization, or organization.

### Implemented observation increment (FERRY-001)

The first diagnostic slice is now implemented in the native shuttle owner
and daily report at code commit `e39dc9bab8cb82a2ffbbea30a8a6ee658f4015d6`.
See [FERRY-001](skylyn-contributions/transport-service-observation.zh-CN.md)
for evidence, route receipt, lifecycle schema, actual tests, and a candidate
contribution record adjacent to that report. This increment changes no
procurement or pool policy. The older CAP-001 gameplay result is still
pending; use a new output directory for this combined candidate, never
resume an older binary or claim the old match results as new execution.
The required host logs must provide consistent new protocol evidence in
observation mode; missing instrumentation or invalid trace is an evidence
blocker distinct from strength. Native tests/build and actual gameplay
remain pending in a capable host.

### Opportunity continuity (CAP-002; candidate, host validation pending)

**Candidate:** `skylyn-native-capital-opportunity-continuity`, parent
`skylyn-native-capital-opportunity-reconciled`. Input is the supplied
`vera20k-skylyn-native.zip`, Git archive comment
`bcb92eca79d8b709c5366e40786b945a143df45d`, SHA-256
`82c90ba09867a614f9b2f4989b0714711da7672bc049b86deb8bd8f627363a1b`.
The archive has no .git checkout; the comment is the advertised original
commit, not an independently fetched or verified remote HEAD. AP120 is
not used as an implementation donor in this increment.

The maintainer's previous host report records 24/24 CAP-001 and FERRY-001
observations, 18 wins / 5 losses / 1 timeout. Of 79 opened opportunities,
77 closed as unavailable, and only two reached expiry. Five preparation
proposals had observed procurement receipts but all five opportunities
closed early. These are reported historical observations, not newly
recomputed raw-log results. No strategic capital ownership or exploitation
was observed in that run.

- L2's existing `asset_ops::Director` now distinguishes active,
  suspended and closed prospects. Local controllable combat loss, lack of
  authorized engineering capability, stale survey, and missing legal
  contact/site suspend; a fresh legal contact and current eligibility at
  review permit resumption. Known ownership, non-hostility or invalid
  mechanism, expiry and withdrawal of the forces domain close. Unknown
  contact absence is not asserted to be destruction. A closed identity
  remains a session tombstone, so rediscovery cannot renew its window.
- The original 3600-tick hard deadline and maximum three retained
  prospects remain. Suspended windows count toward that cap but confer no
  prospective protection, purchase or follow-on eligibility; an active
  window must still pass the current legal contact and eligibility query.
  The original capture, repair, procurement and transport paths remain
  independently valid when their own conditions hold.
- `Tracker` retains the existing independent transactional purchase lease,
  duplicate-purchase prevention and task ownership. Losing opportunity
  eligibility does not create a new production request or cancel an already
  confirmed native purchase. Do not confuse the lease with a produced,
  delivered or acquired asset. No transport, budget, army-size or safety
  thresholds are changed. This is not a wholesale authority migration.
- `work_scope_changed` closes opportunity windows on actual forces-domain
  withdrawal even when the force survey is skipped. A valid force-only
  delegate can continue existing authorized work; it cannot purchase
  engineers without production authority. Resumption does not confer
  control of a withdrawn actor.
- Keep the CAP-001 and FERRY-001 metrics backwards compatible. A separate
  `skylyn_capital_opportunity_continuity_metrics schema=1` marker and
  paused/resumed lifecycle events distinguish missing measurement from
  zero events. The parser verifies each observed identity, original
  deadline, transition order and closure reason. CAP-002 requires that
  trace and the previous two observation families; win gate is unchanged.
  An opportunity may remain active or paused at match termination; that
  is not proof of completion or failure.

**Route receipt:** ORG-08, ORG-09, LIFE-01, LIFE-04, AUTH-01/02,
EXEC-01, ENG-03/04. Sources inspected: supplied SkyLyn v2.0 working
export (Git advertised HEAD `4c0a2e5`, not a clean checkout);
Skill 0.3.0 QUICK-REFERENCE, workflow, testing, maintenance;
INVARIANTS AUTH-01/02/04/05, KNOW-04/05, TASK-01–05, RES-01/03–07,
EFFECT-01/02 and ASYNC-02; CONTRACTS task lifecycle, 164–166 and
delegation/organization summaries; ARCHITECTURE L2; RM-020; DR-001
and relevant RM-018 service/commitment sections. Local call paths:
`asset_ops::observe/review_opportunities/opportunity_live`,
`orders::active_capture_prize`,
`composition::capital_opportunity_purchase`,
`joint_ops::follow_on`, `Tracker::reserve_capture_preparation`,
`AssistBrain::work_scope_changed` and `ControlBoard::set_domains`.
Host retains admission and effects; L2 retains the sole prospect and
task/production ledgers. No frozen design change or cross-project adoption.

**Current validation (local):** 69 Python tests PASS:

```sh
python -m unittest tools.tests.test_skylyn_regression_gate tools.tests.test_autoplay_benchmark tools.tests.test_autoplay_candidate_check tools.tests.test_autoplay_recovery_report tools.tests.test_skylyn_daily tools.tests.test_skylyn_ferry_service
```

The first run (68 pass / 1 fail) found the fixed count in the daily
orchestrator fixture still at 11; the plan and assertion now require all
13 pinned capital tests. The two new Rust tests exercise local-combat
suspension/recovery, missing survey entry, force-only engineering,
deadline and deduplication, and force-domain revocation/regrant; native
compile/test BLOCKED (cargo/rustc absent). Actual game effects, fog
transitions, host timing, and Smoke24 UNTESTED in this environment.
The slot-retention policy may displace new prospects until the original
deadline; quantify this rather than assume it is beneficial. Actual
ownership, authorized task effects and useful downstream production
remain separate outcome measures.

**Next host run:** commit only the reviewed patch on the matching base;
use a new output path and the existing observe-only mode.

```sh
python -m tools.skylyn_daily --observe-only --ra2-dir "RETAIL_PATH" --jobs 8 --out target/skylyn-daily/capital-opportunity-continuity
```

Require all pinned native tests discovered and passed, candidate/source
tree/binary identity verified, CAP-001/CAP-002/FERRY-001 evidence complete
24/24 and zero inconsistent lifecycle traces. Analyze pause causes,
resumption counts, elapsed ticks, existing purchase receipts and resulting
native task/transport handoffs and ownership. Compare against the same
historical 24 seeds; the strength check is descriptive in observe-only
mode. If all windows are held by unknown/suspended targets, investigate
slot pressure and legitimate terminal evidence before changing policy.
Do not increase transport pools or tune win rates until this chain is
measured. Useful transferable finding: temporary eligibility, independent
commitment, and actual host effect are three distinct states. Record
a cross-project contribution only after the real host run and review.

### CAP-003 — Exact engineer delivery and task lineage (observational)

Candidate: `skylyn-native-capital-delivery-evidence`. Parent:
`skylyn-native-capital-opportunity-continuity` (CAP-002).
CAP-002 host results are not yet available; this increment does not assume
the continuity change improves outcomes or alter production, transport,
resource, opportunity, attack, or capture policy.

The older engineer purchase receipt can settle the existing provisional
purchase lease, but a type-level production observation does not identify
the engineer that investment produced, its first field delivery, its
actual native task, or the investment's original target. Observe these
separately without assigning a new task or establishing an extra owner.

- At a target-specific engineering proposal, record the original purpose
  (capture or capital preparation), original target, house, proposal tick
  and type. Untargeted standby and repair purchases are intentionally
  outside this first instrument. Bind only the existing matching native
  admission (including authority generation) and exact applied product
  identity from the native execution receipt. No nearby/same-type actor
  matching. Refused, deferred, suppressed, unknown or conflicting receipt
  is not a proven delivery. The 450-tick unmatched-receipt observation
  window bounds pending evidence only; it never cancels actual work.
- Observe field delivery only through the reconciled own census: the
  product is a controllable engineer of the expected type, not the
  current infantry line holder, linked in factory handoff, or aboard.
  Capture the real existing engineer Job ID and target once per job;
  a different allocation is a separate fact, not rewritten origin.
- Domain withdrawal, actor scope, or loss of observed own availability
  closes this lineage without revoking any actual task or production.
  A closed identity cannot bind again. Absence is not confirmed death.
  Observation of target ownership is independent, may occur before
  delivery, and does not identify the causal capturing engineer.
- `skylyn_engineer_delivery_metrics schema=1` distinguishes zero
  proposals from missing measurement. Strict, house-scoped transition
  parsing checks the proposal, admission, attempt and product identity,
  monotonically ordered per-proposal events, task IDs and close reasons.
  Existing capture-queued and ferry landed/handoff records are joined
  by exact actor and original target within the observed bound interval;
  ferry additionally requires the same house. Match termination with
  an open observation is right-censoring, not failure.
- Smoke gate still evaluates strength separately in observe-only mode.
  In addition to existing CAP-001, CAP-002 and FERRY-001 evidence, it
  requires complete valid engineer delivery traces, includes a
  cross-check against the existing capital preparation proposal count,
  and writes each proposal's timeline under
  `case_review[].engineer_delivery` in the gate JSON. A valid zero is
  distinct from a missing or malformed trace.

**Design route receipt:** ORG-01/06/09, LIFE-03, EXEC-01, ENG-04/08/09,
AUTH-01/02/04/05. Read the supplied Skill 0.3.0 route guidance, frozen
v2.0 INVARIANTS (TASK-01–05, EFFECT-01/02, ASYNC-02), CONTRACTS,
ARCHITECTURE L2, RM-014 (production origin distinct from current
allocation), RM-020 (native adoption boundaries) and earlier
continuity/service design. Relevant native paths: composition's
target-specific `fill_lines`, typed `intent_receipts`, native
`admissions/executions`, factory handoff, `Census`, task reconciliation,
actor/domain scope callbacks, existing ferry and capture evidence.
`engineer_delivery::Observer` is instrumentation only. It is neither
an L1 objective, L2 task ledger, native command owner, nor an additional
transport or resource pool. No frozen design change.

**Local validation:** 73/73 Python tests PASS, using the same six unittest
modules listed in CAP-002. Additional parser coverage includes exact
product/task joins, retargeting, missing/invalid markers, rejected and
unbound events, right-censoring, per-proposal detail and daily acceptance.
The candidate test plan now pins 16 native capital tests, including
three added focused receipt/scope and census/task fixture tests.
The fixture's receipt is synthetic; it is not a real production run.
Rust toolchain unavailable: native compile and tests BLOCKED.
Real factory release, authority/transport timing, full game replay,
Smoke24 and memory/log overhead UNTESTED. The observer retains product
deduplication and observed task identities for the session.

**Next host validation:** apply the incremental patch only on CAP-002,
or the cumulative patch only on the original supplied archive (advertised
commit `bcb92eca79d8b709c5366e40786b945a143df45d`); do not apply both.
Review and commit in the intended feature checkout, not main. Run:

```sh
python -m tools.skylyn_daily --observe-only --ra2-dir "RETAIL_PATH" --jobs 8 --out target/skylyn-daily/capital-delivery-evidence
```

Require 16 discovered/passed native tests; matching candidate/source/
binary provenance; complete 24/24 valid, consistent evidence in all
four observation families. Return the daily receipt, Smoke gate JSON,
results CSV and matching per-seed logs/receipts. Examine the original
capital preparation proposals in the following order: native admission,
exact bound product, field delivery, same vs alternate engineer task,
same-target ferry handoff/capture queued, independent target ownership,
then downstream capital use. Each stage's elapsed ticks and censoring
are evidence for a subsequent policy decision, not proof of strategy
success. No further policy adjustment is justified merely by the
local parser tests. Compare the same seed set and historical outcomes;
do not report a changed win rate until actually measured.
