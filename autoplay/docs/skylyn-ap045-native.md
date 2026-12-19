# SkyLyn AP045 — native mining work and economic investment evidence

Baseline: AP044 (a633970eeecb900c1f04b539f59fbda938983e8a).
Research candidate; no new gameplay records supplied for this increment.
The objective is advantage through productive service, not a larger nominal
miner fleet or more issued clicks.

## Ownership and portability

| Layer | Responsibility in AP045 |
|---|---|
| L0 | Portable activity/diagnosis, observed cargo changes, route progress, finite recovery cooldown, fleet evidence, relative bay selection. Host adapter resolves Dock=, current own radio/tether/nav, current ore, connectivity and live threat. |
| L1 | First worker/refinery recovery remains possible. Optional extra worker requires a positive, recent spare-capacity witness, adequate ore density, stable economy, no emergency or congestion. Optional bay requires a sustained healthy service queue and estimated stock capacity. |
| L2 | Existing mandate, allowance, commitment, receipt and order admission remain authoritative. No local mining code allocates money or chooses a production order. |
| L3 | One mining director observes present ordinary trucks and chooses work/recovery for controllable ones only. Bounded field/bay evaluation; exact pending proposal required for delegated native service Enter. |
| L4 | Native Harvest/Enter/Unload, cargo transfer, radio and path execution remain authoritative. Immediate compatible-fire avoidance uses existing safety path, never interrupts tethered or native Dock/Unload by the miner-specific escape pass. |

`crates/skylyn-core/src/knowledge/mining.rs` has plain values, simulation
ticks, cargo bale counts and no engine, platform, scheduler or game asset
dependencies. A future WASM adapter can project its own observation into
these samples, without copying native entity store internals. No WASM
build, engine rule, asset, game version, or production permission changed.
Removed the obsolete AP028 MinerWatch and its duplicate tests.

## Semantics

- Read every 15 simulation ticks before L1, including production-only
  assistance. Human-driven trucks remain observable, not orderable. An
  observation gap invalidates cargo-delta and delivery continuity.
- Separate idle, native outbound, cutting, loaded return, generic transit,
  actual dock/entry, local queue, suspension, unknown, and stalled/no-route.
  A mission or target change is not progress. A stable-leg best distance
  and actual cargo change are progress; unbounded walking around is not.
  Cargo decreases with adjacent native dock evidence are unload **candidates**,
  not measured credits. Unexplained decreases remain a distinct counter.
- Keep native service first. Normal collection/travel/docking is not
  restarted. Long route allowance is bounded and distance-based; it is
  not exact native ETA. Tether and native Enter/Unload are protected even
  when slow. Report long stalls rather than repeatedly interrupt a dock.
- Idle recovery waits 150 ticks; active stall requires lack of progress
  over 900, with a separate no-effect bound (1800 plus up to 1800 route
  slack). Retry cooldown 450 after queued/standing, 60 after refusal or
  deferral, 150 after no viable recovery result. Real failed field evidence
  excludes nearby cells temporarily (up to three remembered fields,
  1200-tick leases). A blind native scan from a serviceable origin is only
  allowed once without a cargo effect; field discoveries can still recover
  the truck. Queue evidence must persist at one bay for 180 ticks.
  These are starting hypotheses to validate, not calibrated universal
  gameplay constants.
- On recovery, compare at most 128 visible ore candidates, actual live
  compatible Dock= bays (nearest 16), route connectivity, both legs,
  local customers and remembered raid exposure. Bay cost includes an
  observed customer penalty; an inferred field/bay candidate never owns a
  native docking slot. For a loaded stalled or idle ground truck, a normal
  Enter click on a compatible reachable own bay may resume service
  directly. It remains a native click, not a forced docking handshake.
  Chrono/full trucks can retain native Harvest return/teleport behavior.
  A partially loaded stranded truck is not sent to distant fields just
  to produce an order. No safe service -> defer and report; engine changes
  are not part of this release.
- `Queued`, `Standing`, `Refused`, `Deferred`, `Suppressed` are separately
  observed. Rejection neither blacklists a route nor resets production
  progress. Do not delete tracked intent before admission.
- Optional extra truck needs every ordinary truck's recent unload-candidate
  evidence (2700-tick window), no blocked/unknown/queue, and bounded current
  visible uncrowded ore route witness (150-tick review, 48 field candidates,
  compatible current bay within 24 cells), plus original density survey.
  Thus new trucks must demonstrate useful work before additional expansion.
  More bays require at least one recent unloading witness, a healthy fleet,
  and sustained loaded local contention. Captured incompatible refinery
  cannot supply a route witness. Nonordinary/Enslaves economy retains its
  legacy evidence path. Portfolio's staged financing still requires
  measured wallet income, not assumed credits from cargo.
- Existing stock counts remain physical counts; no shortage is invented
  to bypass L1/L2. Recovery for zero workers is independent of growth
  evidence. Existing paid queues are not canceled by these changes.

## Review and evidence

From repository root after a native match:
```
python3 tools/skylyn_review/audit_ap045_mining.py <one-match-log> --output ap045-mining.json
python3 -m unittest discover -s tools/skylyn_review -p 'test_*.py'
python -m tools.cargo_run -- test -p vera20k-skylyn-core
```

Log rows:
- `ap045_miner_state`: native phase, cargo, diagnosis, actual bay, queue
  witness, observed destination, collected/unload-candidate/unexplained
  counters since last continuous witness; transition and 600-tick samples.
- `ap045_mining_fleet`: physical ordinary workers, coverage, recent healthy
  receipts, blocked/queue/docking, spare route and both expansion gates.
- `ap045_miner_recovery` + `ap045_miner_receipt`: exact request and result.
  No claim of execution/completion simply from admission.
- `ap045_miner_deferred`: no compatible safe action for current diagnosis.
- `ap035_opening_review`: L1 growth gates and foundation allowance.
- Retain AP044 economic ownership, AP042 portfolio, AP043 regional audit.
  `skylyn_advantage_economy` remains the measured cash/spend window.
  Do not convert bales to money or sum cumulative counters across gaps.

### User's manual validation

Use same map, factions, opponents, seed and game-speed setting when
comparing AP044/AP045. Start with early manual replay, not 120 matches.

1. Arena opening: first usable economy, first actual ore unload, first oil,
   first extra truck/bay, first army, wallet and accumulated spending at
   600/1200/1800/3600/5400 simulation ticks. Does cautious growth suppress
   profitable early extra truck too long? Does cash remain spendable?
2. Soviet/Allied: ordinary driving truck and Chrono truck on healthy
   native cycle. Observe idle, field depletion, return, queue, docking.
   A slow native dock must not be interrupted; repeated Harvest on
   active work is a regression.
3. Loaded truck with blocked return / a second compatible refinery: does
   explicit Enter safely initiate actual native service? Check rejected
   and standing receipts, and compare real unloading. Test incompatible
   captured refinery, no reachable bay and a partial hold.
4. Ore seam under enemy pressure: verify live threat avoidance, bounded
   recovery, alternate field, no persistent command spam; observe
   actual wealth/units lost, not just higher action count.
5. Two trucks contending for one bay vs depleted/unsafe ore: confirm
   that pressure doesn't buy another truck, and lack of proven production
   doesn't trigger a second optional refinery.
6. First income recovery, tight-wallet mod opening, player-controlled
   assistance, production-only assistance, no refinery, Yuri/slave economy,
   populated campaign/large opponents: check no unexpected policy bypass,
   no duplicate reserve, no human order.
7. Sample poor/strong cases manually; include AP045 JSON audit, native log
   and replay. Compare cash, net worth, actual oil control and combat loss,
   not just ore-truck count or outcome.

## Limitations / calibration risks

No Rust compiler available in the development environment; new Rust unit
tests and native build, replay and tactical performance remain unverified.
The Python audit tests are synthetic contract/log tests only. Native
radio contacts/perimeters and cargo sampling do not establish guaranteed
dock availability, real path length, unload credits or exact travel time.
A short unload could occur wholly between samples; intentionally missing
its evidence may delay optional purchases. A queue inference from a
staging cell near an occupied compatible bay is weaker than an object
contact and is not a reservation. Long native Enter/Unload is diagnosed,
not forcibly cleared. Stock/recovery accounting still counts existing
refineries physically; AP045 excludes incompatible bays from route
selection but does not create a special L1 alternative-building mandate
for a mod with only incompatible captured refineries. Shared survey and
wallet accounting remain approximate; placement/site optimization is
not replaced. Positive safe spare-route requirement can be conservative
for crowded seams or limited visibility. Validate these before tuning
thresholds or reclaiming native docking authority.
