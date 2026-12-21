# Federation 12A — Evidence-first regional simulation

**Status:** opt-in headless experiment, based on frozen 11R.2.1 at `100cd6dd`. No client work, no upstream integration request, no claim that the current federation is a seamless RA2 battlefield.

## 1. Reassessment of 11G–11R.2.1

The review is materially correct. Source audit:

- `tools/federation_split.py::playable`: region-local guard requires 4 < u < 2n−4, 8 ≤ v ≤ 2n−11. Across a horizontal seam the nearest playable columns are separated by at least 10 lattice steps; vertical seam at least 19. `playable_combat.rs::in_contact` caps sight at 6 native cells, or sqrt(72) ≈ 8.49 lattice steps. Native AI contact cannot initiate across these ordinary split guards. Increasing the cap would not fix native movement/targeting semantics.
- `playable_combat.rs::commit_halos`: every 16 frames, gate-local samples of at most 256 rows/4096 members; partial halos are excluded. At most 16 candidate AI rows inspected, one pursuit per region/sample; active pursuit cap 128. Strategic raids every 128 frames, `playable_players.rs::raid_regions` suppresses raids while qualifying opponents remain in the local region. So natural four-way traffic is not demonstrated.
- `playable_travel.rs`: transfers require reserved gate pairs, bounded 128 concurrent journeys, existing native payload restrictions. `native_probe/transfer.rs` restricts eligible units and states. This is not ordinary open-map movement. `federation_impact.rs` restricts cross-border warheads to AP/HE; non-supported effects must not be counted as equivalent.
- Each owner holds its local native objects, not the entire world's objects; global directory and player ledger are shared metadata; a foreign native House is lazily provisioned for a migrated entity. Coordinator is not a substitute combat engine. Fixed FFA explicitly changes stock diplomacy. Splitter is limited to synthetic flat TEMPERATE maps. Unit/building/terrain/path/trigger equivalence remains unproven.
- 11R.2 final audit reportedly saw zero crossings, pursuit, impact deliveries, foreign income and eliminations. **That remains an idle-partition result.** The archive includes 11G raw CSVs, not the raw 11R.2 evidence; do not present 3.038× as independently reproduced.

### Historical CSV verification (actually recomputed)

Run `python -m tools.federation_12a_recheck` from this repository. Uses the checked-in 11G CSVs, minimum common prefix 8,790 ticks. For a window W, sum mono host time M; sum all owner host time S; sum per-frame maximum regional host time C. M/S is relative work, M/C is a hypothetical strict critical-path estimate without additional synchronization cost. Neither is measured strict run wall time. 11G had independent owners with 29 AI + one unattended local seat each; not the later true 1+119 roster.

| Window | Mono/sum joint_idle owners | Mono/max joint_idle estimate | Mono/max partition_plain estimate |
|---|---:|---:|---:|
| 1–8790 | 0.953× | 2.526× | 2.518× |
| 301–8790 | 0.916× | 2.419× | 2.410× |
| 4396–8790 | 0.842× | 2.314× | 2.312× |
| 301–8790 excluding tick % 8 == 5 | — | 1.917× | 1.899× |

Phase 5: 1,062 of 8,490 post-warmup frames, 38.186% of monolith host time, 113 of 123 frames over 22 ms. Investigate with profiler before naming the cause; publish both all-frame and non-phase-5 scores. Do not extrapolate the 8790-frame natural finish to 9000.

## 2. Research: adopt proven principles, not another game's assumptions

| Reference | Relevant mechanism | RA2 application / important limit |
|---|---|---|
| [PaperMC Folia overview](https://docs.papermc.io/folia/reference/overview/) and [region rules](https://docs.papermc.io/folia/reference/region-logic/) | Regions are independent non-adjacent ticking groups; ownership includes buffer chunks, merges/splits manage dependency changes. Independent tick deadlines. | Prefer dependency groups over permanent hard map walls. RA2 strict globally committed frames are stronger than Folia's independent clocks. Do not copy independent clocks for standard RA2. |
| [Create KineticNetwork.java](https://github.com/Creators-of-Create/Create/blob/mc1.21.1/dev/src/main/java/com/simibubi/create/content/kinetics/KineticNetwork.java), [TorquePropagator.java](https://github.com/Creators-of-Create/Create/blob/mc1.21.1/dev/src/main/java/com/simibubi/create/content/kinetics/TorquePropagator.java) | Mechanical assemblies are logical networks with members, sources and aggregate demand/capacity, including unloaded-member bookkeeping. Networks are registered per level. | A mechanically/causally connected set may span chunk geometry. Use identity-based ownership for persistent relationships. This is not evidence that Create safely ticks arbitrary adjacent chunks on separate threads; chunk loading is not concurrency. |
| [LAMMPS owned and ghost objects](https://docs.lammps.org/latest/Developer_atom.html), [forward/reverse exchange](https://docs.lammps.org/stable/Developer_par_comm.html), [balance](https://docs.lammps.org/balance.html) | One authoritative owner, read-only ghost snapshots within interaction cutoff, return partial results to owner, rebalance based on cost. | Halo size must be derived from real movement/sight/weapon/splash/footprint dependencies, not fixed 3-cell gates. Native recipient code applies globally ordered events exactly once. Unlike forces, RTS state transitions may be noncommutative; do not blindly sum damage. |
| [OMNeT++ parallel simulation](https://doc.omnetpp.org/manual/ch-parallel-exec) | Conservative synchronization requires lookahead; optimistic rollback adds complexity and can perform badly. | Keep strict (0 frame global committed skew) until causality is proven. A one/two-frame delay is a separate optional gameplay policy, not a correctness shortcut. |

### Recommended follow-up design (not implemented in 12A)

Maintain a single logical coordinate map and global terrain/occupancy contract. Each mutable entity has exactly one writer and stable global ID; halos are read-only snapshots with frame/epoch and cannot mutate real objects. Use two-stage exchange: freeze relevant observations from F−1, perform independent work, collect addressed ordered native effects/claims, validate ownership and apply before publishing F. When effects must resolve *within* F, use a deterministic dependency island (a contiguous group of adjacent active regions); do not pretend a next-frame delivery is identical.

For 100 tanks vs 100 tanks at a boundary: represent their positions and targeting across the same logical world, exchange local observations and native results, and use dependency grouping for coupled collision/impact/occupancy decisions. Keep the rest of the map parallel. If a coupled island becomes too dense to safely split, temporarily assign it to one native authority; shrink/re-split only on quiescent commit after a cooldown. This requires actual native Simulation migration/merge support and shared geometry; current independent cropped native Simulations cannot simply merge by moving a mutex. Prototype carefully with local native battle as correctness oracle, including diagonal seams, projectiles, air, buildings, resource and trigger effects. No dropped unsupported effects: reject unsupported fixture or use an explicitly validated fallback.

Record interaction density in rolling windows, active fraction, longest contiguous active span, and native/frame costs. Heavy border combat is a **possible transient**, not necessarily permanent; also test deliberately sustained and widespread seams as worst cases, never assert real games' duty cycle without telemetry. Prediction: localized hot seams should not serialize the entire map. If dense combat spans all owners, benefit may be small; report that rather than excluding it.

Maintain upstream burden by keeping all experiments in sim-server + tools until reuse of native rules is demonstrable. Shared terrain, global queries, dependency phases and ownership are the hard pieces; target small engine interfaces rather than duplicated AI/combat. Dynamic merge/split is a later high-cost experiment, not a 12A feature.

## 3. What 12A implements

- `--serial-native-steps`: Same strict playable simulator, same owner count, pool, maps, roster, seed/rules, global fence, handoffs/impacts and telemetry. Only `driver.step()` is permitted in owner ID order. Native steps do not overlap, but pre/post work and internal shared-pool tasks can overlap within the stated design. Not a one-thread benchmark. No coordinator lock is held during simulation. Abort releases waiting owners; no owner moves to F+1 before F commits.
- `--activity-frames`: memory-buffered per-commit CSV; no per-frame file writes. Counters (crossings, pursuit starts, dispatched attacks, delivered/unsupported impacts, partial halos, strategic raids, applied foreign income, eliminations) and gauges (active journeys/pursuits). Separate native permit wait. Evidence options off in default client/ordinary paths.
- `--pressure-window START:END:INTERVAL:UNITS`: explicit non-stock stress. Every configured interval while window active, collect up to 4×UNITS eligible native AI tanks in stable ID order per region (including units away from seam). After the global lifecycle/ledger commit, enqueue at most UNITS valid real native journeys per owner towards a horizontal adjacent owner. Existing travel limits/gates/revalidation apply. No spawned armies, fake damage, artificial sleeps, raised attack range, or client. Pending journeys may outlive the injection window. Count candidates, queued, real crossing/attack/delivery receipts independently. More pressure requests do NOT guarantee more real traffic. At most 32 requested per owner per interval and 128 total concurrent journeys. This cannot yet guarantee 100v100 cross-seam combat. Label active attempts separately from delivered effects.
- `tools.federation_12a`: same-partition native scheduling control; optional monolith contextual comparison (different problem). Validates exact source and split, affinity, seat assignments, fixed frames, native ticks, global ledger and activity counters, final native hashes, final ledger rows, per-frame object counts and traffic trace. Refuses to rank mismatching regional pairs. These are strong necessary checks, **not a complete per-frame entity/RNG equivalence proof**. Windows start after warmup; frame 1 omitted from both for aligned inter-commit comparison. All raw CSVs retained. Reverses order across repeat/seed trials; records medians/ranges, no invalid successful-prefix extrapolation. Includes time phase buckets, phase-5-excluded estimate, actual global commit timing P95/P99/budget misses, activity windows and active/inactive/real-combat-event subsets. Explicit minimum traffic gates. Zero receipts cannot meet a positive gate. Unsupported/partial evidence is surfaced, not success.

## 4. Run on one build, no GUI

Use the existing 11R fixture OR generate one (heavy maps may require time). For 8 logical CPUs use 4 regions + 3 shared workers, monolith 1 owner + 7 shared workers. Match physical topology/CCD; keep CPU mask and power settings fixed, identify exact CPU. On Windows PowerShell, from repository root:

```powershell
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
# Resolve the built executable in this repository's configured build cache:
python -c "from pathlib import Path; from tools.cargo_run import resolve_binary; print(resolve_binary(Path.cwd(),'vera20k-federation','release'))"
# Set actual paths. Existing fixture filenames may differ.
$exe = "PATH_TO_VERIFIED_RELEASE_EXE"
$retail = "PATH_TO_RA2_ASSETS"
$source = "PATH_TO_120_SOURCE_MAP"
$layout = "PATH_TO_2X2_LAYOUT_JSON"
$common = @("--exe",$exe,"--ra2-dir",$retail,"--source-map",$source,"--layout",$layout,"--cpus","24,25,26,27,28,29,30,31","--workers","3","--mono-workers","7")
# Start with small correctness/compile smoke. No minimum traffic claim.
python -m tools.federation_12a @common --ticks 600 --warmup 60 --window 60 --out evidence/12a-smoke
# Natural workload; run fixed frame limit below natural termination if necessary.
python -m tools.federation_12a @common --ticks 8000 --seed 24301 --seed 24311 --repeat 2 --out evidence/12a-natural
# Short forced travel burst; same exact artificial input for serial/parallel only.
python -m tools.federation_12a @common --cases serial parallel --ticks 8000 --pressure 2400:3200:128:8 --require crossed=1 --window 200 --out evidence/12a-burst
# Sustained travel pressure; do not label as combat if impacts/dispatch are zero.
python -m tools.federation_12a @common --cases serial parallel --ticks 8000 --pressure 1200:7200:128:32 --require crossed=10 --window 200 --out evidence/12a-sustained
# Optional separate threshold for actual cross-region combat effects:
# append --require impact_delivered=1 or --require combat_dispatched=1
```

Each invocation writes an exclusive ZIP even if a run fails. Return ZIPs, not screenshots. A zero exit means requested fixed-run and configured parity/traffic gates passed, not gameplay equivalence. If any real threshold fails, preserve the failure as evidence; do not relax it retroactively. Use a new output directory for reruns. Select `--dry-run` to preview commands without executing or pinning. To generate new fixture use:

```powershell
python -m tools.federation_split fixture --out 12a-120.map --size 500 --axis 2 --seats-per-tile 30
python -m tools.federation_split split --source 12a-120.map --out 12a-120-regions --axis 2
```

48 seats on 4 owners: use --seats-per-tile 12 and adequate spacing. 3×3 regions need at least 10 logical CPUs (9 owner threads + shared pool): not an 8T benchmark. Smaller 2×2 maps or lower seat count support scaling; always use the same source and exact regional derivatives. Separate uneven-load fixtures and open seam maps require additional authoring/solver support.

## 5. Evaluation matrix and staged gates

| Round | Workload | Scoring and decision |
|---|---|---|
| 12A smoke | 600 ticks, serial/parallel + monolith | Full frame count, parity and telemetry. |
| 12A natural | 8T, several seeds/repeats, 48 and 120 seats, 2×2 | S/P paired ratio isolates schedule with same split. M/S comparison shows partition and coordinator changes (not causal equivalence); M/P descriptive total. |
| 12A transient | pressure windows of 8 units/owner | Real crossings >0, active and inactive windows, actual counts and timings. No combat credit without receipts. |
| 12A sustained | repeated 32-unit requests; optional actual combat gate | Verify load, budget misses, partial/unsupported and rejected transfers; current gate caps likely dominate. |
| 12B open geometry | scripted crossings through ordinary positions, horizontal/vertical/corner | Native geometry/path/ownership oracle; no missing or duplicated entities. |
| 12C combat | local 100v100 versus seam 100v100; low, brief, sustained and multiple seams; melee/ranged/splash/projectile/air/building | Same scripted workload and initial state, lifecycle/hits/kills/RNG and exact commit evidence; coverage of warheads, no silent drops; only after correctness report throughput. |
| 12D hotspot | concentrated battle vs distributed battle, burst duty-cycle sweep (10/25/50/100% *specified*, not measured natural frequency) | Compare strict barrier, dependency islands and load-aware assignment, including worst cases. |
| 12E decision | 120-player representative full map; stock rules and retail map coverage | Real measured strict global performance across seeds including worst tails; no 2× guarantee. Continue only if meaningful and maintenance bounded. |

12A–12C answer whether the approach is worthwhile; 12D–12E require larger engine work. Explicit non-goals: client integration, 1024-player promise, changing the network protocol, weakening normal frame sync, wholesale rewrite.

## 6. Validation status

Local Python analyzer tests and earlier 11R parser tests run without retail assets. New Rust fence test is included. The execution environment does not have a Rust toolchain or RA2 content; no native compile, 120-player timing, or actual pressure result is claimed. The first real hardware smoke must precede the larger matrix. Do not publish hypothetical scores as measurements.
