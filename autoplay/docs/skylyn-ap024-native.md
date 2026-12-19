# SkyLyn AP-024 — economic advantage, native candidate

Base: AP-023 candidate 10359d13703bb2706e4c9a9204cb331b6fbfe325.
No upstream update, WASM ABI, native simulation changes or retail assets.
AP-023 was not newly compiled/validated in this workspace; AP-024 is based on
that candidate source. User will perform the native build and play tests.

## Hypothesis

Advantage is more useful than blindly maximizing short-term victory:
retain the economic engine, spend where it can compound, deny some opposing
income at limited risk, and apply pressure when actual opportunity exists.
The earlier Arena comparison is observational and not a paired controlled
experiment (different start, opponent, seed and rule fingerprint). Replays
record commands; they do not certify money, damage or successful infection.
No Arena, faction or retail unit-name special cases were added.

| Slice | Implementation | What is / is not proved |
|---|---|---|
| L0 | Own wallet windows, cargo changes, visible parasite-source witness, existing legal route/stock facts | gross receipts include transfers and sales; unloading candidate is not money; hidden targets are unknown |
| L1 | Portable flow/strain, round-trip ranking, bounded economy-front distance preference, blocked-corridor and specialist-screen policy | advisory ranking only, not an ETA or victory prediction |
| L2 | Existing TaskLedger EconomicRaid, normal Budget and existing income investment | one leased specialist, exact native proposal reconciliation, no additional purse |
| L3 | Existing mining expeditions, bounded specialist raid, existing ordinary-front supervisor | live native collecting/docking protected; no giant-wave prerequisite for a locally safe specialist |
| L4 | Existing tracked admission, Outbox, native click, scope, safety and receipt owners | an accepted Attack is not damage; matched visible parasite = observed effect; activity is not a kill |

The engine's original dependency numbering is not the SkyLyn L0–L4 logical
numbering. Pure policy and value contracts remain in the portable core.
Native capability and route projections are in assist/advantage.rs and the
existing owners. No host/ABI assumptions are introduced into the core.

## New behavior and guardrails

- A 600-tick sampled wallet window separates recorded spending from gross
  receipts. Reset or negative ambiguous windows become unknown. Cargo changes
  are independently recorded every 15 ticks. Missing miners are not counted
  as cargo loss; inferred individual payments are not claimed.
- When receipts are poor, cash is tight, ore supports more workers and the
  existing mining chain shows activity, try existing economic investment
  before discretionary capital projects. Prefer extraction/unloading capacity
  over optional capital in that situation; existing emergency/recovery,
  power, first factory, legality, site and budget gates remain.
- New/idle ore assignment uses a stronger return-trip proxy, known stock
  stage and estimated worker/bay crowding; return paths to owned refinery
  perimeters must be safe when there is evidence and native zone data.
  Chrono return remains native. Existing productive Harvest or a live dock
  is not redirected merely for a higher rank. An empty scanner with no
  actual cargo/approach progress recovers sooner (600 vs 900 ticks).
- A natural scout can intercept an engineer or nearby infantry near observed
  economy; a parasite unit can pursue a currently visible compatible miner
  without waiting for a main-force threshold. The home economy must exist,
  at least two other eligible ground fighters must remain near home and
  there must be no core raid. One specialist at a time; finite 900-tick
  lease, no progress 300 ticks, 180-tick proposal/end cooldown. Exact
  target, native compatibility, visible route risk and scope checked.
  Production may fund one inexpensive compatible parasite with a visible
  nearby miner and a reachable factory perimeter after existing essentials,
  if two vehicle-sized operating floors remain. Purchase is a proposal.
- Bridge demand is not distance-to-hut. Require a confirmed blocked cross
  region objective or actual mining expedition, and a plausible geometric
  corridor; the native engineer path and repair authority still apply.
  The hut might not actually connect both endpoints: record this as an
  opportunity hypothesis, not a proof of reconnection. It is intentionally
  conservative and may miss worthwhile unknown bridge routes.
- New ordinary fronts prefer home response and nearby economic targets
  (8-cell bounded score discount); existing fronts, delivery/clearance,
  required points, actual reachability/assembly and safety checks still
  apply. No global main-fist threshold reduction or forced rush.

## Main risks to examine

1. More conservative bridge demand can defer a useful bridge.
2. Native zone/perimeter and straight-line safety are approximations; a
   safe eligible candidate may still fail pathfinding. Track blocked and
   idle miners and actual arrival.
3. Cargo bales are not money, bay load is assignment-derived (not a native
   dock queue), and one wallet interval can include a sale or transient event.
4. Early specialists may see no legal target (especially dense defended
   mines) or be refused by the execution gate. Never remove safety guards
   just to increase proposal counts. Dog effectiveness and victim deaths
   remain unconfirmed unless independently measured; only exact visible
   parasite source currently certifies an EconomicRaid effect.
5. Small-window capital ordering may be too conservative or too aggressive.
   Compare credits/commitments, income, unit cost and losses before tuning.
6. Numeric scores and lease windows are experimental defaults; not learned
   from a controlled sample. No full L4 combat/micro rewrite this turn.
7. Native Rust toolchain is unavailable in the editing environment. Native
   compilation, Rust tests and real match results are pending.

## A/B and test procedure

Keep AP-023 enabled in both arms. AP-024 defaults on; independently turn it
off using the runtime setting AUTOPLAY_SKYLYN_AP024=0. The same binary must
stamp AP-024 plus both policy values. Run the candidate checker on this tree
first, then smoke 24 and dev 120, then holdout if warranted.

PowerShell (set local paths to your existing binary / retail inputs):

```powershell
python -m tools.cargo_run -- test --locked -p vera20k-skylyn-core --lib
python -m tools.autoplay_candidate_check --require-clean --build-fast
$env:AUTOPLAY_SKYLYN_AP023 = "1"
$env:AUTOPLAY_SKYLYN_AP024 = "0"
python -m tools.autoplay_benchmark run --suite dev --stage smoke --binary $bin --ra2-dir $ra2 --jobs $jobs --ai-profile original --require-candidate AP-024 --label ap024-off --run-dir runs/ap024-off
$env:AUTOPLAY_SKYLYN_AP024 = "1"
python -m tools.autoplay_benchmark run --suite dev --stage smoke --binary $bin --ra2-dir $ra2 --jobs $jobs --ai-profile original --require-candidate AP-024 --label ap024-on --run-dir runs/ap024-on
python -m tools.autoplay_benchmark compare --suite dev --run-dir runs/ap024-on --before runs/ap024-off --skylyn-ap024-ab --output runs/ap024-pairs.csv --all-pairs-output runs/ap024-all-pairs.csv
```

Resume the same arms by replacing --stage smoke with --stage dev; use distinct run directories for holdout. Keep same opponent
profile, seeds, rules, binary hash, source HEAD, performance configuration
and physical machine; do not change AP-023 mid-comparison. Preserve each
loss, timeout and refusal. AP024 policy flag changes only at process start.

Read new events:
- skylyn_advantage_economy: cash, gross, spending, elapsed, owned miners,
  empty/no-destination count, load increases, dock-associated decreases,
  unexplained decreases.
- skylyn_advantage_income_first: early investment branch handled the pass;
  not proof of payment or completion.
- skylyn_advantage_raid_purchase / raid_proposed: proposed actions.
- skylyn_advantage_raid_activity: native weapon activity, no victim causal
  attribution.
- skylyn_advantage_raid_end: EffectObserved is the exact visible parasite
  source witness; all other terminal reasons are not certified success.
- existing stable_u1_miner_dispatch / dock_wait / native_stall, bridge
  engineer request and bridge repaired receipts; compare incidence and
  actual post-repair access. Confirm route needs using the replay.

Pair outcomes are secondary to front/mine/economic evidence. For future
manual Arena replays, record starting position, rules fingerprint, factions,
seed and key moments of miner placement, initial attack, safe retreat,
bridge necessity, and when the first clear advantage arose.
