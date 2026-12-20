# 11A — Independent region simulation owners

Base: `abbb7a1ec717b543e05589246959a43b1315b5d1` (10B fix).
Separate experimental executable, no rules-engine, renderer, protocol,
traditional lockstep or existing server changes. No new dependency.

## What is real in 11A

- Coordinator constructs one logical global seat directory, then launches one
  persistent named OS thread **per region**. Each thread loads its own ordinary
  `SimRuntime` with its own map, houses, RNG, AI, occupancy and entities, and
  calls the complete ordinary frame loop through `AuthorityHost`.
- Loading is sequential on those owner threads, not in measured time.
  Once loaded, all parallel owners receive one startup signal; they do not
  wait on another region (or client) on every frame. Serial mode uses the same
  owners but releases them one at a time. All are joined before reporting.
- The process has ONE existing global Rayon pool, not a pool per world.
  Four simulation threads plus four shared computation threads target an
  eight-logical-CPU affinity mask (the coordinator/OS also use those CPUs).
  Existing intra-instance parallel helpers are still active.
- All 16 prior experimental region toggles are false. The benchmark's passive
  local seats, existing batch path/target, idle sleep and hash options remain.
- No retail content is bundled. The host reads user-supplied retail assets.
  Independent runtimes currently load independent resources and have independent
  local tick sequences. Memory scaling and shared-pool TLS behavior are open.

This is four games, NOT an already partitioned 120-player continuous game.
One passive local + 29 AI per region is 120 seats but 116 AI, not the original
119 AI. Do not compare absolute performance with 10B as an apples-to-apples
correctness or speedup measurement. No online state, remote authentication,
entity transfer, border attacks, common house/economy, trigger execution or
cross-region AI is implemented by this directory.

## Why centralize global metadata rather than mutate all Simulation systems

The coordinator should own PlayerId, session attachment, selected faction,
alliance/victory metadata, and eventually global economy and global event
ordering. Region owners should keep their ordinary AI/pathfinding/combat/entity
lifecycles and authoritative local cells. A fast global player directory does
not make native House references globally interchangeable. Native code reads
and writes local House balances and ownership frequently (including AI,
production and triggers), so shared balances need an explicit authority
contract (e.g. regional escrow with idempotent ordered debit/grant requests).
Do not put a mutex around whole Simulation or RPC on each entity action.
Keep local triggers local; globally meaningful trigger effects are explicit
coordinator events. Cross-border combat and migration need a defined commit
boundary; no peer client is allowed to stall ordinary regional simulation.
Traditional modes remain unchanged.

## First evaluation: one new build and one automated comparison

From repository root (PowerShell examples; substitute paths / CPU IDs):

```powershell
git am /path/to/vera20k-federation-11a.git.patch
python -m tools.cargo_run -- test -p vera20k-authority --lib federation::tests
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
python -m tools.scale_map region30.map --size 250 --starts 30 --battle
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --map region30.map --ra2-dir "E:/RA2" --out federation-11a-results --cpus 0,1,2,3,4,5,6,7
```

Use the executable path printed by cargo_run if the shared target path differs.
On Linux omit .exe. On Windows choose eight logical CPU IDs within one group;
the Python runner validates and sets the mask before spawning each process.
Choose a map generated with the same army density / rule options as the prior
120-seat map if possible. The generated 500x500-cell diamond is a synthetic
region fixture, not a cutout of the old map. The generator rejected size 125 for 30 starts (minimum base spacing 52 cells); this round tests instance isolation, not area reduction. Reusing one map with independent
seed offsets is deliberate. To specify distinct fixtures, give --map four
times (one per owner), with 30 starts each.

If only a very short check is needed, append `--ticks 60 --warmup 0`. The
default 3000-frame test includes its first 300 frames in makespan but excludes
them from per-region host p95/p99. An early match end is a failed comparison,
not a faster result. Use --parallel-first with a fresh output path if a repeat
is warranted. No need to rebuild classic or 10B to run this matched experiment.

Send the single results directory as a ZIP (inputs.json, both logs, both
output folders and comparison.json). The script compares final native hashes
and per-frame object counts and world ticks for each matched region, and fails
on divergence or incomplete runs. Timing uses full batch wall-clock makespan
(excluding map load and CSV I/O), total region-frames/sec, worst region host
p95 and individual tails. It measures independent-world scheduling throughput,
not displayed FPS or seamless world performance. Matching hashes are necessary
evidence, not a proof of isolation of all engine state.

### Proposed go/no-go (not measured)

- All regions complete, matching hashes/object trajectories, no crash,
  no one-region stall or runaway memory. Review 22 ms region p95 and tail.
- Suggested at least 1.5x batch makespan speedup on eight logical CPUs
  before moving into actual map division. If <1.2x or unstable, inspect global
  pool contention, allocator, TLS, RSS and serial tail before further work.
- An eventual same-world performance acceptance test must hold active AI,
  entity workload, map cells, player-visible rules and cross-region activity
  as comparable as possible. The 10B baseline remains the reference for it.

## Next increment after evidence

11B: map topology and coordinate transforms, first static independent region
maps from one logical map; read-only viewport projection. Keep the local
ordinary sim intact. 11C: global identities and command routing with ownership
validation, local House mapping; then economy authority / global trigger
messages. 11D: comparable workload and end-to-end timing. 11E: transfer and
border semantics (only after measured benefit), including duplicate/loss
protection and bounded cross-region ordering. If these seams demand pervasive
changes to ordinary simulation, stop and reevaluate rather than imposing
them on upstream.

## Validation on the delivery environment

Python benchmark parsing tests and prior authority benchmark tests passed (7).
Rust test command attempted through cargo_run: unavailable local Cargo binary;
Rust compilation/retail run, isolation, memory and speed remain unverified.
No PR opened or pushed.
