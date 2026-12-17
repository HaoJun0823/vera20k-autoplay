# Integrated simulation server: 120-house prototype

**Status:** experimental design and baseline measurement tooling, not an implemented
replacement for the simulation host. No change to default gameplay or lockstep.

## Decision

The immediate goal is a smoother **offline skirmish of one human and 119 AI
houses** on a single machine. Treat an integrated authority and a standalone
dedicated authority as two deployments of the same simulation service, rather
than independently implementing two game engines. Start with a local,
in-process runtime; the user should not have to run a network daemon to play
alone. Preserve the existing traditional and network modes.

The earlier mention of 1,200 players was illustrative. Even approximately
1,024 connected players is a future capacity question, not a requirement or
promise for this prototype. A network connection and a House are distinct.
The current 120 offline House slots, signed-byte native House IDs, and
30-source lockstep mask must not be repurposed as a specification for that
future service.

## Minimal design and sequencing

```text
                  shared SimRuntime (rules, AI, movement, combat)
                                     |
                      authoritative simulation owner
                         /                        \
             integrated host                  standalone host
             local command/view              remote command/view
                         \                        /
                        existing input / presentation
```

- Reuse the existing frame transaction, headless loader, worker pool, SimHost,
  presentation records and world copy. Do not duplicate rules or mutate the
  runtime from client reads. SimHost already lends the runtime to a separate
  simulation thread and retains a local presentation view. Before extracting
  an interface, measure the actual cost of that seam.
- The local transport should be an in-process, bounded command handoff and
  immutable/reusable presentation state, not serialized saves through localhost.
  Preserve singleplayer pause, lifecycle, game speed and command semantics.
- In the eventual standalone mode, only the authority advances the game clock.
  Missing input is empty; late commands are validated and assigned to a legal
  future frame or refused. Slow viewers may discard superseded pictures or
  reconnect; they must not drive global pacing. Server overrun remains a
  separate performance problem. Do not change the existing relay/lockstep
  protocol for this experiment.
- Reuse the existing order-preserving worker pool and deterministic commits.
  First profile and improve the expensive stages; spatial regions may aid
  local queries and divide jobs, with one authority resolving cross-region
  conflicts. Do not permanently assign one thread per chunk, redefine world
  coordinates, or introduce independent region clocks until measured load
  justifies it.
- Snapshot for persistence and projection for presentation are different
  contracts. A local reader should not pay for serialization and a remote
  reader should not receive a full save at frame rate. Security, fog filtering,
  reconnect, and 24-hour round rotation are later server responsibilities.

## P0: establish the measurement, without engine changes

`tools.large_skirmish_bench` uses the existing deterministic map generator,
`sim-bench --scenario skirmish` and the client spawn helpers. There are no
new dependencies, modules in the simulation, changes to default rules,
or new network behavior. Its generated large-map AI settings are explicit
and local to the fixture (`AINearestEnemy=yes`, `AIMassTeamPhase=yes`);
`--stock-ai-rules` omits those two keys.

The two principal measurements are the same headless skirmish with and
without `--presentation-frame`. The latter measures what the existing
world copy adds, not the complete render/scene capture or a new server
implementation. Both use the client's step duration, the same seed,
roster and map, and compare final simulation hashes for each worker
count and capture mode. CSV rows exclude the requested warm-up when
computing the distribution. They and the original logs remain available.
The headless local seat sits out, so treat this as an AI-load baseline,
not a human command/latency test.

The client option uses the existing hidden-window spawn benchmark; the
prepared spawn folder can also be played normally by a human. Headless
and client spawn launch rosters/identities are not guaranteed
byte-for-byte identical, so do not compare their hashes or subtract
their mean tick times as if they were the same trace.

Record the actual computer House rows (not the total reported House
count, which also includes special Houses), end-state population,
defeats, built objects and losses to identify idle/disappearing loads.
For mature load tests compare the population/time-series and use a
separate controlled combat audit as well. A 119-AI launch and an equal
hash by themselves do not establish a sustained 120-House battle.

## Running

From the engine checkout, Python 3.12+, with the local game assets:

```sh
export RA2_DIR="/path/to/game"
# Prepare an ordinary playable, offline 120-house test launch.
python -m tools.large_skirmish_bench prepare
# Baseline: simulation only versus simulation + presentation copy.
python -m tools.large_skirmish_bench compare --houses 120 --pools 4,all
# Capture actual client costs too (requires a supported client graphics environment).
python -m tools.large_skirmish_bench client --houses 120
# Quick smoke test; does not represent a mature full-scale war.
python -m tools.large_skirmish_bench compare --houses 120 --ticks 600 --warmup 100 --pools 4 --runs 1
# Compare an already built shipping binary rather than building again.
python -m tools.large_skirmish_bench compare --no-build --houses 120 --pools 4,all
```

Windows PowerShell: set `$env:RA2_DIR = 'C:\Games\YR'` and use the same Python
commands. `prepare` produces a new run directory under `target/large-skirmish`,
with `launch/spawn.ini`, `spawnmap.ini` and a local `VERA.INI`. Launch your
normal built game from that folder with `-SPAWN` for a manual playtest.
On a slower machine the 9,000-tick runs can take substantially longer
than their simulated time; limit ticks or thread cases for early smoke tests.

Use `--houses 30`, `60`, `120` and the same `--size` (default 450), seed,
AI profile and build for comparisons. The generator changes starting
positions with count; report the map hash and both House and unit counts.
Use the existing 20k/70k benchmark for a more controlled unit-load
comparison. A passing result denotes complete measurement, not a
speed target. Compare mean, p95, p99, budget overrun, copy cost, active
Houses, work and final hashes on the same build/hardware. Repeated
run spread above 5% is flagged as noisy, not an engine regression.

## Next steps and merge gate

1. Collect baseline CSVs and actual rendered/input observations on the
   user's machine. Define the desired simulation rate and frame-time targets
   using those data, not an arbitrary promised speedup.
2. If simulation is the bottleneck, profile AI, pathing, scans, combat,
   and vision; optimize the measured work with existing deterministic
   stage jobs. If capture blocks the main thread, experiment on the host
   boundary with reusable latest views and bounded commands. Change one
   factor at a time, repeat the same benchmark, keep the default route.
3. Only after the local host moves autonomously and its command/presentation
   boundary is proven, extract the minimal shared runner. Keep no duplicated
   gameplay. Validate pause/resume, save/restore, input and default modes.
4. Extend that runner through a separate standalone transport. Test that
   frozen/slow/disconnected clients cannot lower or stop the authority's
   clock; bound queues. Add per-view projections and test 24-hour soak
   and recovery only after the local 120-house gate.

No performance result is claimed until a real build with game assets runs.
No experimental gameplay or server code is admitted upstream just because
this baseline tooling runs.

## Slow-frame diagnostic pass

The first supplied 120-house baseline (8 physical cores, 16 logical threads,
9,000 ticks, fixed seed/map) had low mean tick cost but repeatable long ticks
at one-based CSV ticks 2237, 2405, 2573, 2581 and 2741. The last was over 400 ms
in every pure-simulation and capture run. These repeatable positions do not
identify a specific phase; they motivate an opt-in per-tick diagnostic.

Use the same checkout, map generation settings, seed, difficulty, CPU affinity
and thread count as the baseline. To avoid confounding baseline timing with
instrumentation, run a separate profiling pass:

```sh
python -m tools.large_skirmish_bench sim --houses 120 --pools 16 --ticks 3000 --warmup 300 --runs 1 --slow-frame-ms 22
```

With the user's existing affinity wrapper, substitute
`python target/bench_8c.py` for `python -m tools.large_skirmish_bench`. Do
**not** use `--no-build` the first time; this flag automatically builds the
shipping-profile sim-bench with its existing `telemetry` feature. That may
replace the non-telemetry shipping binary. For an uninstrumented baseline,
build again without the profiling flag. For repeat instrumented runs only,
`--no-build` reuses the telemetry-enabled executable.

Direct invocation is also available: use `sim-bench --slow-frame-ms 22`
with the original simulation arguments, after building with
`--features telemetry`.

- The profiler reuses `FrameProfile::last_frame()`. A one-based tick at or
  above the threshold produces a `slow_frame_profile` JSON receipt in the
  benchmark log, outside timed advance. It includes the existing phase
  ledger (all 30 named spans), simulation span, world-copy time (if enabled),
  unmarked time and residual outer time. No per-frame telemetry output or
  gameplay changes occur without the explicit flag.
- `report.json` contains `sim_runs[].slow_frames` with all receipts, aggregate
  phase totals across slow ticks and the worst twelve ticks. The CSV and
  receipt IDs are cross-checked; incomplete or duplicate receipts fail the
  run. An absent/ambiguous phase sample is explicitly recorded, not attributed
  to the previous frame. Warm-up frames are intentionally included in the
  diagnostic receipts, independently of the measured-window summary.
- A dominant named phase is a lead for further profiling, not proof of the
  exact hot function. Compare unmarked/outer time as well, and account for
  instrumentation overhead; these times must not be treated as new shipping
  baseline scores.

The 120-house diagnostic pass (3000 ticks, 300 warm-up, eight physical
cores / 16 SMT threads) identified BUILDINGS as 97.5% of the 22 over-budget
measured ticks' total wall time. At tick 2741, BUILDINGS alone was 509.094 ms.
This attributes the bottleneck, not its exact function.

The second diagnostic pass uses the same command and adds a **building-only
exclusive subdivision** to each valid slow receipt:

- `building_phases_ms`: animation/income, common AI, mission, repair/power,
  factory dispatch/start/exit, building exit, ordinary/ore/tech/open/safe
  site searches, placement, navigation publication, follow-up dispatch and
  residual `other`. These values sum to `phases_ms.buildings`, not an
  additional cost; a nested coarse phase (e.g. TARGETING) retains its time.
- `building_phase_calls`: entries into the measured scopes, including
  unsuccessful attempts. They are not counts of unique buildings.
- `building_detail_count`, `building_phase_totals_ms`, and
  `building_phase_calls` in the slow-frame summary, with the dominant
  building subphase attached to each valid slow receipt.

The wrapper checks the new binary marker and the exclusive sum, refusing an
older executable or incoherent detailed receipts. Retest the same seed and
map and compare the 3000-tick final hash with `a678855fd9a6def6`; the
instrumentation introduces no gameplay change, so the observer-only change
should preserve it for the identical scenario. Use a longer uninstrumented run to measure any subsequent
optimization. The 3000-tick run had no unit losses and is not a mature battle.

The additional instrumentation is derived-only and activated by the existing
slow-frame flag in sim-bench. It does not modify the dashboard's 30-key
report, gameplay state, saves/hashes, frame pacing or network protocol.
