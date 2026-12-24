# SkyLyn Native development plan

## Current development milestone: integrated native autonomy and knowledge

**Active plan (2026-12-24).** G01–G07 are work checkpoints, not new numbered
runtime revision IDs. The actual starting snapshot is the maintainer-supplied
`vera20k-current.zip` (archive comment `64a0b56a3c1a4b0ee9577762df33ca3fa85bcdcf`;
SHA-256 `078d9877de2296f36bf553ee6e8bd79cddd716c8cc13af91b9cb5cdf36e810e7`).
The archive contains no Git metadata. It includes Actor06, L0-01–09 and
R01–03 source/tests; neither old runtime stamp nor CAP-003 documentation
identified that entire snapshot. AP022 remains the historical behavior
reference; AP120 is a read-only failure/donor reference, never the base.

Authority: SkyLyn v2.0, umbrella commit
`0a44fc14dfa63895e2c2a3e9413716a9b8d2d416`, Skill 0.5.0, DR-002 0.2
(D01–D08; proposed A/P/M contracts remain candidates). Use the local
AGENTS adoption instructions and the [mechanism inventory](skylyn-l0-mechanisms.md).
The real command boundary is still ControlBoard/Host. No rules, combat,
production or scheduling defaults change in the knowledge-baseline patch.

| Checkpoint | Scope and expected evidence (not completed by the plan) |
|---|---|
| G01: knowledge baseline | Reconcile source stamp, test manifest and coverage; keep both legacy and snapshot tests. Record actual control owners and L0 gaps. |
| G02: combat continuity | Trace competing soft writers; preserve useful native fire, local risk recovery and existing hard admission. Test ready fire, invalid/unsafe fire, local recovery and scope withdrawal. |
| G03: capture and service continuity | Use existing tasks, stock/commitment and exact delivery; prepare engineers/carriers and support concurrently when authorized, retain task identity and avoid indefinite low-value prize protection. |
| G04: economy and resources | Legally observed ore stock/type/growth and effective bay/miner capacity, production/money/power evidence; preserve native mining cycle, repair only observed stalls. |
| G05: front and base organization | Persistent regional pressure/raid, deployable reserves, site risk and real garrison capacity; define purposeful defense and endgame cleanup. |
| G06: special mechanisms | Highest-impact evidenced effects (air sortie/dock, carrier combos, special weapons and building interactions); extend typed L0 tools with actual consumers and verified native effects. Keep residual specialist gaps explicit. |
| G07: integration | One candidate for maintainer visual gameplay testing. Fix rigid behavior issues first; check valid controls and actual outcomes. Only after maintainer approval run the standard full Dev120 manually. |

No mandatory Smoke24 or Dev120 between these checkpoints; run focused
native checks as available. Historical Smoke24/Dev120 parameters and early
evidence below are retained for reproduction, not a requirement to run
matches now. Full benchmarks retain frozen seed/map/config/runner identity;
do not tune the gate or change the 200,000-tick Dev120 limit. A visual
test does not establish formal statistical non-inferiority. Record actual
capture/ownership, miner work, combat effects, production delivery, wasted
orders, task churn and tick cost separately from wins.

### G07 implementation: integrated observation candidate

Candidate `skylyn-native-integrated-observation`, parent
`skylyn-native-special-continuity` (G06). Cumulative delivery starts at
archive `64a0b56a3c1a4b0ee9577762df33ca3fa85bcdcf`; do not apply the
cumulative patch on top of G01–G06. All six original patches replayed
in sequence without conflicts.

**Cross-pass resource lifecycle.** `repair_ifv_pending` was pruned only
inside `advanced::combat_carriers`, after its recovery, attack and retry
early returns. `orders::specialist_transports` runs earlier and read map
membership as a reservation even after expiry. Reconcile the existing
speculative seat map at the beginning of `AssistBrain::think`, before
production/readiness/transport consumers. Expiry, lost ownership,
hand/team scope and revoked forces delegation release the reservation.
Player handoff and forces-scope callbacks also release it; read-side
checks require an unexpired deadline. Live cargo, native missions and
other task owners are not rewritten. No new owner, scheduler, approval,
timeout or resource target was added. Direction: DR2-D01/D03/D04 and
candidate DR2-A05/P03/P05; frozen v2.0 unchanged.

**Acceptance tooling.** Require the G07 parent/contract and pinned
integration suite; preserve all 100 G06 semantic definitions and add
two native tests for expiry, ownership, scope and handoff. Validate
invalid benchmark P3 environment switches before reading manifest
configuration, matching the pre-existing pre-launch regression test.
Valid benchmark configuration, protocol, cases and parameters remain
unchanged.

**Evidence boundary.** Source integration is not AP022 parity or
gameplay acceptance. Run native build and focused tests on the
supported Rust toolchain. Confirm the loaded `skylyn_revision` before
visual play; retain logs/replays and record map, faction, seed if
available, tick, actor and actual effect. Observe attack continuity and
retreat; engineer capture/ferry/escort; harvest/unload and recovery;
raid/front succession; garrison capacity; refinery placement; aircraft
rearm; IFV/fortress combinations; manual takeover and tick cost.
Unencountered mechanisms are unobserved, not passed. Stop before Dev120
on rigid behavior, crashes, authorization errors or material performance
regression. Only the maintainer runs the existing full Dev120 protocol
after observation approval. No benchmark is run in G07 integration.

### G06 implementation: aircraft service and actual carrier combinations

Candidate `skylyn-native-special-continuity`, parent
`skylyn-native-front-continuity` (G05).

**Aircraft service.** The old protection compared native Enter's actual
destination with the single preferred dock of a sortie planner. Native
docking can choose another compatible own airfield, so this comparison
could permit a new attack or idle reset during landing. Expose exact
live own compatible dock evidence in Observation and reuse it for
the preferred-dock query. Protect actual Enter to that dock (also final
landing when NavCom has cleared and mutual own radio contact remains)
and the native Guard low-ammo wait at a compatible UnitReload site.
The latter uses the existing stock `type Ammo / 2` threshold from
`aircraft/guard_mission.rs`; do not invent a full-reload requirement.
Use the same evidence in sortie selection, final air review and
unused-loaded telemetry. Empty aircraft cannot receive a new offensive
or AttackCell proposal. Active service also preserves its native posture
against new Guard/Stop. An empty aircraft without observed service can
still Guard to initiate native dock search. Explicit emergency movement
and service commands retain their owners. Existing AA/outbound/return
safety and native docking search/radio/capacity remain unchanged.
Revalidate current fixed-wing attack targets against actual G03 capture
prize commitments and liberation protection, as with new targets.
No hidden target, fabricated pad capacity, extra ammo or direct native
state edits.

**Combinations.** Existing G03 free-engineer predicate is the shared
source for optional mechanic borrowing. The two-free-engineer policy
is unchanged; a capture-assigned actor cannot become a mechanic or
justify unloading another vehicle. Preserve the existing engineer
procurement cap and anti-air floor. Discretionary combat boarding and
passenger-purchase demand use the same read of task, entry, shuttle,
joint operation, asset/cover, hand and active-fire commitments. A
pending entrant or repair seat is not new passenger demand. For actual
pairs, use the existing `Query::combination_quote`, paying its nine
fixed work units plus observed cargo count; require native pair
predicate and own order scope. Use current and conditional gunner
records at actual chassis rank, including native bounds/fallback and
the charge-turret unknown distinction, rather than type-only IFVMode
scoring. A conditional repair weapon stays a separate mechanic
service, not ordinary DPS; loaded repair classification reads actual
native weapon and cargo. Open-topped additive scoring remains a
type-level estimate with native live pair fit. Choose already-near
useful infantry before optional far rendezvous; only one accepted
boarding/rendezvous proposal per pass. Prospective type purchases
remain conditional, and unusual charge-turret/unknown effect modes
are not projected as ordinary weapon replacements. Native Board/Enter,
cargo, weapon switching and actual damage own the results.

**Design direction:** DR-002 D01/D03/D04/D07/D08; keep one actual
owner for each service or operation. Reuse L0 native facts without
a new tool registration, mandatory query chain or approval step.
No new strategic quotas, weapon constants, growth/native mechanic
changes, benchmark settings or frozen design changes. Existing
two-free-engineer/AA policy, repair and boarding timers and type-level
open-top damage estimates are not recalibrated here.

**Evidence and limits.** Four new `skylyn_special_` Rust definitions:
exact air dock/ownership, air service command classification, actual
live mod-name gunner pair, and engineer commitment. Also discovered
two existing runtime-simplification tests in observation.rs and brain.rs
outside earlier scan roots; pin both, giving 100 source definitions
(94 previous + 4 new + 2 previously unpinned). Source-only inventory
PASS; 184 focused Python engineering tests PASS (including transport
and mission continuity). Native Rust compile/test and host behavior
BLOCKED/UNTESTED without the toolchain. Native reloading, payload release,
dock contention, actual new weapon selection and passenger-entry
completion need G07 verification. Open-topped per-passenger modifiers,
special suicide/control/temporal/radiation, charge/chain, spy effects,
building upgrades and superweapon combinations remain partly covered
by existing knowledge but are not fully operationally validated by
this slice. No Smoke24/Dev120 executed.

### G05 implementation: regional front, raid, garrison and base continuity

Candidate `skylyn-native-front-continuity`, parent
`skylyn-native-economic-continuity` (G04).

**Confirmed source gaps and changes.** A regional front could reanchor to a
visible, nominally attackable contact that no current member could safely
approach; the ordinary planning pass could also discard a bounded fogged
front merely because a nearby contact was visible. Reuse the existing
ordinary `route_possible` and per-actor retry gates for the replacement
candidate. Preserve the same region, member assignments and progress
rules through a legal replacement; native Attack still names the new
current contact and requires the existing admission. No hidden Attack
authorization or independent front owner.

The Harass selector cleared its current target preference on any empty
review and a single withdrawn member cleared the whole squad's focus.
Keep the existing bounded focus lease through transient gaps (no renewal
for a gap); discard it at expiry or economic/military recovery. Only a
currently observed, revalidated raid target can generate an Attack.
Remove the obsolete remembered navigation hint when it is visible but
no eligible raid target is found. Count neither withdrawn/held actors nor
actors already commanded this frame or committed to ferry service toward
a new raid's local strength. A single actor's necessary withdrawal no
longer cancels the group's target preference. Preserve actual fire,
local safety and final admission.

Garrison production previously counted TaskLedger entries only, while
actual allocation reserved both native and ledger entry commitments.
Use the same per-site actor-set union in both; do not add a separate
seat ledger. Count each actor/site once; real native room and installed
occupants still bound capacity. For mineral cover, use positive
collectible stages and the existing lawful ore memory (G04); density-zero
markers do not independently justify new occupants. Contacts, strategic
assets, quiet preparation and restored cover retain their previous
criteria. Existing mobile reserve and local trade policy are unchanged.

Ordinary resource delivery buildings (after the first bay and outside
income recovery) now use the existing `Placement::serving_known_ore`
ranking, just as slave refineries did. Share the selector between
pre-purchase feasibility and placement of a paid product. Rank positive
known patches near the home/secured-yard anchors, discount already-served
patch stock by half and retain at most 24 candidates. The radius uses the
native long scan converted to cells, bounded to 8..24. Exclude current
quarantine at patch representative; the underlying G04 survey is already
workable territory. These weights and radius are engineering heuristics,
not exact service reach, sustainable income or a native route guarantee.
Keep existing opening/recovery placement, specialist slave scan radius,
native foundation legality, service-yard and strike checks, spacing
and exit preservation. No new placement veto.

**Design route:** existing v2.0 TASK/RES/ACTOR contracts and DR-002's
local autonomy, durable organization and L0 evidence directions.
Existing ordinary front, Harass, TaskLedger/garrison and building/site
owners remain unchanged; L0 evidence informs the decisions without
owning them. No new global policy switches, command owner, benchmark
parameters or frozen design changes. The placement score change is a
reversible delegated choice. Real sustained economic pressure, defense
density, front advances, safe building sites and endgame cleanup remain
gameplay validation gaps; this is not proof that all G05 goals are met.

**Evidence:** 5 new `skylyn_front_` Rust test definitions (replacement
selection with an unavailable/occupied contact, raid focus lease,
garrison seat union, zero-density cover, refinery patch preference);
94 pinned semantic definitions in total. Source-only inventory PASS;
169 focused Python engineering tests PASS. Rust compilation and native
execution BLOCKED (toolchain absent). Native play, performance, Smoke24
and Dev120 NOT RUN. G07 is still the maintainer's concentrated visual
test checkpoint, before the manually initiated standard Dev120.

### G04 implementation: mineral evidence and economic continuity

Candidate `skylyn-native-economic-continuity`, parent
`skylyn-native-capture-continuity` (G03).

**Confirmed native distinctions.** `CellClass::Get_Tiberium_Value` uses
`Value * (OverlayData + 1)` (signed native arithmetic), but the ordinary
`Harvest_Ore_Tick` / `Reduce_Tiberium` cut removes a positive density
level and clears a density-zero overlay without adding a bale. The former
survey counted the nominal cell value's extra level as harvestable stock.
The dispatcher's remembered raid districts also did not reach the survey's
economic purchasing calculation. Its haul estimate used every refinery
anchor even if the actual miner had a different `Dock=` list.

**L0.** Add one typed `Query::mineral_cell` descriptor (`l0.host.mineral_cell`,
registry v10, 43 tools). Charge two plus the native mineral class count,
resolve the observed overlay via the processed rules' own native mapping,
and keep stage, type, removable bales, nominal cell value, value per bale,
authored growth/spread timer inputs and percentage bits distinct. Hidden,
out-of-grid and unavailable observations are Unknown; a visible empty
cell is explicitly Empty; unresolved type on a known resource is Partial.
Authored growth inputs are not evidence that a runtime scenario gate is
enabled, nor a forecast of queue timing or future yield. No hidden
scheduler reads, no native writes. The existing 300-tick survey consumes
this tool and retains only last-seen mineral facts behind fog. Initial
map density alone has unresolved type/value. Trace separately current
and remembered extractable credits and unknown cells.

**Consumers.** Use removable density, not density+1, for the existing
local stock and patch heuristics. Stage-zero locations remain in memory
and available for reconnaissance/regrowth observation, but do not create
instantaneous purchase capacity or new empty-truck expeditions.
Keep the existing per-bay and distance thresholds as heuristics, not
a certified sustainable throughput. Filter active raid districts and
hostile sites at the same survey cadence; reopening still belongs to
the existing observed-clearance/expiry owner. For new dispatches only,
use a bounded raw-value preference (0..12 score units; unknown neutral)
without overriding the local-vs-remote tier or existing risk/route
gates. Explicit Dock= lists use matching owned live building types for
haul estimates; empty Dock= lists keep the legacy fallback rather than
inventing compatibility. The estimate is not a native radio handshake,
route or dock-slot guarantee. Ordinary ore dispatch no longer includes
Weeder= vehicles, whose native resource mechanism is separate. Preserve
active safe loaded Harvest even beyond the new-expedition haul threshold;
native return/unload ownership and emergency escape remain unchanged.
No revised growth simulation, miner reassignment owner, new power rule,
new procurement cap or benchmark parameter.

**Design route:** SkyLyn v2.0 RES-01/06/07, KNOW, EFFECT; DR-002 D04/D05/D07.
ORG-04/11, CAP-04/05, ENG-15. The existing L0 observation/processed-rule
owner provides evidence; AssistBrain's survey/production/dispatch
consumes it; native harvest/docking still owns extraction and payment.
The fixed score cap and reuse of current scan interval are delegated,
reversible engineering decisions. Real capacity by miner type, compatible
bay congestion and travel time (including chrono return), scenario
growth gates, replenishment rates, purifier's realized delivery bonus,
weed/slave specialization and true idle/throughput calibration remain
explicit follow-up gaps. No claim of full economic capability restoration.

**Evidence:** seven new `skylyn_economy_` native test definitions pinned
with all 82 previous definitions (89 total). Source-only inventory PASS;
121 Python tests in candidate, daily, regression, ferry, task, asset,
acceptance, economy report, resource monitor and P3 economy suites PASS.
Rust compile/native execution/runtime cost BLOCKED (no toolchain);
in-game economy and actual regrowth UNTESTED. No Smoke24 or Dev120.
Inspect native load/unload and cash receipts, standby/recovery, ore
quarantine and cross-faction dock use in the G07 visual candidate.

### G03 implementation: capture and resource continuity

Candidate `skylyn-native-capture-continuity`, parent
`skylyn-native-combat-continuity` (G02). This is a reconstruction from
the supplied archive plus G01/G02; the interrupted G03 working tree
was not supplied. Do not infer equivalence to that lost patch.

**Confirmed source gaps.** The direct selector preferred an existing
engineering assignment but could fall through to a different prize when
the committed site was not presently approachable. The detour selector
could then issue a Move and release the original ledger row. Procurement
also counted some committed specialists as free stock. An obsolete native
Capture pointer alone could continue to protect an ordinary hostile prize
after the organization's task/primary had ended.

**Change.** Restrict the direct and detour candidates to the current
engineering assignment if one exists. Stage the exact detour post inside
the existing TaskLedger proposal journal, preserving target, TaskId and
progress age; new detours acquire a provisional assignment through that
same journal. Only observed movement towards the active leg refreshes
progress. The normal final Outbox/native admission settlement restores
the prior row on rejection; a genuine terminal or scope release cannot
restore an old job. The waypoint is an execution projection, not another
task owner. The existing 300/450-tick no-progress checks, local route
safety, native admission, power capacity and current player authority
remain in place. Filtered initial detours cannot retain an orphan prize
hold. Direct Capture remains a native command, not a claimed effect.

Separate field inventory from currently spare engineers, excluding tasks,
live native entry, held/returning actors, passengers, waypoints, repairs
and exact outstanding purchase offers from spare stock. Preserve the
existing total stock ceilings, budget and production priority. Separate
resource occupancy from bounded fire protection: an old native entry
can still consume a resource while no longer creating a permanent
ceasefire for an ordinary hostile building. Public-map technology,
receipt-backed finite preparation, valid spy and ferry protection and
joint operation policy are not removed. The actual ferry handoff owner
and its authorization are unchanged. No new resource pool, transport
quota, mandatory approval path or L0 authority.

**Design route:** SkyLyn v2.0 TASK/ACTOR/RES, DR-002 0.2 D01/D03/D04/D08;
ORG-01, LIFE-02, ENG-09. The relevant engineering candidates are
DR2-A01/A05 and P03/P05, not new frozen requirements. Existing owner
chain: composition/asset_ops -> TaskLedger -> orders::captures and
specialist waypoints -> final safety/power review -> Tracker/ControlBoard
native receipt -> observed task/effect reconciliation.

**Evidence:** four new `skylyn_capture_` definitions (identity and actual
progress, rejected detour rollback including scope release, assignment
selection/expired claim predicate, spare-stock accounting) are pinned
with all 78 previous semantic definitions (82 total). Source inventory
PASS; 76 Python tests in the candidate, daily, regression, ferry, task
report, asset and acceptance suites PASS. Rust compilation, native tests
and runtime cost BLOCKED (toolchain absent); real captures, taxi/ferry
delivery and combat behavior UNTESTED. No Smoke24 or Dev120. This slice
does not establish full G03 capture/escort/transport capability recovery;
observe actual deliveries, ownership and time spent waiting in G07.

### G02 implementation: combat continuity

Candidate `skylyn-native-combat-continuity`, parent
`skylyn-native-knowledge-baseline` (G01 source). The local repair covers one
conventional-ground engagement chain, not the entire combat system.

**Confirmed source conflict.** `micro::collect` deliberately includes an
actor with a losing nominal direct trade even if it already has a native
Attack. The early `micro::run` extraction checks direct trade, support and
the favourable-ready estimate, but not the existing one-volley finish
window or the final review context. Its Avoid proposal can install a
225-tick retreat reservation before `ordinary::run` evaluates the same
contact. `safety::review_isolated` already owns the final local losing-duel
decision and distinguishes a bad new proposal from a bad native duel;
it includes `finish_window` and local support. This is a source-level conflict,
not evidence that a particular historical match followed that branch.

**Change.** Share the final review's actor partition and the existing exact
native-attack observation. For ordinary, available, unreserved ground
combatants actually attacking a visible, hostile, natively admissible
reachable target, defer only the duplicate micro direct-duel retreat
to the existing final review. Keep old early extraction for other
actors and approaching attacks, and leave the controller response in the
same micro pass. No new command, task, approval, timer, owner or global
veto. Final isolated review retains its 15-tick per-actor cadence (or
a relevant proposal); a delegated check may therefore occur later
than the former micro branch. Explicit retreat, service, rotation,
casualty, front, psychic-control, blast, concentrated-fire and actual
native authority/admission paths are not relaxed. An eligible delegation
does not certify a safe attack, actual damage or a finished exchange.
No change to frozen SkyLyn, game rules, native movement/combat,
other specialists, economy or benchmarks.

**Design route:** SkyLyn v2.0, Skill 0.5.0, DR-002 0.2 D01–D03; AUTH-06,
ENG-15, ACTOR-04, EXEC-01/02. Reduce redundant cross-owner intervention
without changing delegated authority or native command effects. Actual
chain: census/ordinary roster -> micro -> ordinary -> finish_orders ->
existing safety review (front/isolated/control) -> ControlBoard/Host.

**Verification:** Three synthetic focused Rust definitions pinned under
`skylyn_combat_`: current one-volley finish vs nominal losing trade
(exercise micro and final isolated review), genuine losing duel still
recovers, and delegation excludes explicit native Move, player-held
actor, forces scope withdrawal and active withdrawal. G01's 75 semantic
definitions and all older AP, capital, client and architecture names
remain pinned, for 78 semantic definitions. Source-only inventory PASS;
77 Python tests PASS. The environment has no Rust toolchain: compilation,
native test execution and runtime cost BLOCKED; retail gameplay and
host receipt verification UNTESTED. No Smoke24/Dev120 run. Observe actor
target/mission continuity, actual firing cycles and safe real retreats in
the integrated G07 visual play test before the manually run standard
Dev120. This narrow source change does not establish that the reported
combat weakness is resolved; remaining interactions require real evidence.

### Source and validation identity (G01 baseline)

`skylyn-native-knowledge-baseline` is a **new source label**, not an assertion
that the supplied archive was a named parent build. The runtime `parent`
field is the archive commit identity, not the stale simplification label.
The candidate plan pins the same stamp, 187 legacy AP names, 16 capital,
43 L0, 21 runtime-simplification, 11 R01–03, 10 client and 6 architecture
guard names. Source-only validation detects drift/missing definitions but
cannot establish native discovery or PASS. Actual semantic groups use the
owner's `tools.cargo_run` with sim-c-g and sim-p-s, requiring discovery
and a real ok for every pinned name. Legacy groups remain mandatory.
The Actor continuity setting is recorded alongside other policy inputs.

```sh
python -m tools.autoplay_candidate_check --source-only
python -m tools.autoplay_candidate_check --require-clean
```

First command is a source/plan integrity check (no Git, Rust or games
required); second is the full native test gate on a real committed feature
checkout. For later per-slice testing select the focused owning Rust crate
and feature group through `python -m tools.cargo_run -- test ...`.
The daily capital loop now also requires pinned native semantic evidence
when the current plan is used; `--stage tests` does not run matches.
Do not use its default smoke mode during G01–G06. A missing Rust toolchain or
retail inputs is BLOCKED; static definitions are not discovered tests.

### Ownership audit for subsequent slices (static source reading)

| Actual code path | Existing writer / boundary | Next review constraint |
|---|---|---|
| `strategy::Director::observe`, `operations::observe` | Strategic goal and operation observation; distinguish them from `census` facts and production/actor ownership. | Do not give L0 or L2 new strategic authority. |
| `asset_ops::Director`, `tracked::Tracker` / `tasks::TaskLedger`, `squads`, `composition::fill_lines`, `plan::observe_task_power` | Existing capture/actor/production/power commitments in separate paths; not a unified verified L2 pool. | Reuse actual owners; resolve one allocation writer per resource; local failure must not release unrelated work. |
| `advance::ordinary`, `micro`, `avoidance`, `local_motion`, `mission::resume` | Multiple local proposals in AssistBrain, not independent new actor authorization. | Inspect identity and the proposed vs admitted vs actual command before modifying a controller. |
| `AssistBrain::finish_orders` then `mission::review_soft_fire`, `advance::finish_charge`, `safety::review`, `site_risk::review_makers`, `orders::review_capture_prizes`, later native/transit/factory filters | Real arbitration and subsequent different veto/restore layers; some implement hard mechanism/scope, some strategy. | G02 distinguish actual hard predicate checks from soft preference; preserve real native safety and explicit constraints. No global bypass. |
| `ControlBoard::step_with_current_authority` route, manual/group/domain filters and native command admission; `command_feedback` and observed effects | Player/Host authoritative; track generation, native applied/refused and effects separately. | Never bypass or equate a submitted command with an observed result. |
| `control::knowledge_query::{registry,instance,hazard,composite,advisor,economic,special,mechanism,diagnostic}` | 42 static typed tools at G01 (43 at G04), 12 mechanism adapters; read-only candidate support. | No second state owner, duplicate authority or mandatory bus. Provide semantic dimensions and limitations, then attach real consumers at each slice. |

This is a static path inventory, not an assertion that logical L1–L4 are
already cleanly separated. References in earlier historical entries
(e.g. CAP-003) are evidence of their own candidate only.

## Historical migration plan and evidence

## Authority and baseline

This was the behavior-preserving AutoPlay migration plan before the current milestone. The earlier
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
