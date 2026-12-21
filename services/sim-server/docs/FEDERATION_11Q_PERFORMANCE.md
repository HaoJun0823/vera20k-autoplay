# 11Q — strict-mode critical path and 11R performance gate

## Design and source changes

Keep one authoritative native Simulation per region, the authoritative
global player ledger and exactly one global commit watermark. The strict
condition-variable gate already parks early owners; it does not spin or
wait for a graphical client. Four dedicated owner threads run alongside
the shared Rayon pool. Nothing in this change parallelizes mutations
inside a Simulation, introduces speculative frames, changes the v2 wire
protocol or changes ordinary skirmish/network entry points.

11Q removes avoidable work rather than throttling fast owners:

- Cache immutable next-hop routing at boot with the exact previous
  deterministic BFS tie-break. Current native occupancy/eligibility checks,
  crossing reservations and transaction fences remain live.
- Cache ordered, projectable combat halo scan cells at boot. The same
  bounded native occupancy scan still runs at its original frame cadence.
- Use a region-key range scan for the global House roster, instead of
  probing every global player for every region on every commit. Proxies
  are visible immediately through the authoritative binding directory.
  Double-buffer player state, reuse the expected payment allocation,
  and preserve exact roster, receipt, conservation and elimination checks.
- Combine the view query/sight batch lock and the final owner staging lock.
  Native sampling/capture still occurs outside coordinator lock; all
  stages must complete before commit. Reuse view stages in place and
  query sorted fog rows for effect visibility without another tree.
- Client delta validation is transactional without copying the entire
  actor map. All actor, epoch, baseline, fog, production and effect checks
  succeed before mutation; 4096-cell interest bounds permit fixed
  visibility masks. Move the remaining immutable replica copy and the
  old picture's release outside the client mailbox lock. No wire format
  change and no visibility relaxation.
- Record per-owner pre-step, pre-step phase, native step, post-step,
  fence and last-owner commit callback durations. At the last-owner
  commit record the actual wall-clock time since the previous commit.
  Every owner's sample records the same interval, first interval zero.
  Old region CSV columns and strict-sync tick/wait fields are preserved.

These optimizations avoid allocations, repeated static graph traversal
and unnecessary critical-section work. Their actual size and effect on
P95/P99 are unmeasured. A real hot owner may still dominate total frame
time; none of the changes promise to solve an irreducibly serial native
Simulation step.

### CPU budget and balancing policy

Headless default: 4 dedicated regional owners + 3 shared job threads,
versus 1 ordinary owner + 7 shared job threads for the monolithic case.
The interactive launch retains 11P's default 3 server shared job threads
and 1 client Rayon thread, plus 4 owners, render/network/auxiliary threads;
all processes use the same hard eight-logical-CPU affinity. This is not
a promise of exactly eight OS threads.

Static region ownership, existing shared-pool jobs and parking remain in
place. The optional one-run pool control (e.g. 2 vs 3 workers) uses the
same actual playable workload; report its wall ratio only if final
native hashes, object total and global audits agree. This is a final-state
check, not a deterministic full replay proof. Per-owner critical path
counts and actual inter-commit P95/P99 determine future balancing work.
No dynamic ownership reassignment, OS priority manipulation, extra pool
or speculative 1/2-frame lead is enabled. Without native evidence these
changes would add risk or maintenance cost unnecessarily; a safe policy
can only be chosen after the strict reference is validated.

## 11R: one consolidated test, performance first

From the project checkout, build the two targets through the shared
runner. Use release for timing; do not mix profile results. For the
initial headless gate only the first target is needed:

```text
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
```

Focused native correctness tests when a toolchain is available (default
test profile, no CI):

```text
python -m tools.cargo_run -- test -p vera20k-authority frame_gate
python -m tools.cargo_run -- test -p vera20k-authority playable
python -m tools.cargo_run -- test -p vera20k-core --features region-authority federation_wire
```

Use the actual absolute server executable path, installed retail directory,
and file fixture supplied with the source kit. These are one-line commands
suitable for Windows/PowerShell as well as Linux (replace CPU IDs with the
eight logical CPUs of the desired CCD; use a new output directory):

```text
python -m tools.federation_11r --exe SERVER --ra2-dir RA2_DIR --source-map ../federation-120-source.map --layout ../federation-120-regions/layout.json --out ../11r-120-8t --cpus 0,1,2,3,4,5,6,7 --ticks 9000 --warmup 300
```

Only two timed cases by default:
1. Ordinary native monolithic Simulation, 500x500, 1 active unattended
   human +119 AI, no distributed rules, no presentation demand.
2. Actual strict `--mode playable` with 120 competitive seats (one human,
   119 AI), four independent native regional Simulations, global coordination,
   lifecycle/AI/combat/travel/global economy enabled; no graphical socket.

Both on the exact same eight logical CPUs and same executable, same
source-map fixture, requested ticks and difficulty. The split map ports
terrain and starting positions but seed assignment, regional observer
House setup, restricted cross-region mechanics, AI and entity trajectories
differ. This is ordinary VERA20k native simulation versus the new
playable authority path; not an exact RA2 executable benchmark, not
equivalent gameplay, not GUI performance. No legacy independent-world or
idle-joint proxy is substituted for the new playable path.

The benchmark validates full matching 9000 frames, roster and local tick,
final hashes, global income/standing audit and strict per-owner commit
intervals before reporting fixed-work throughput. Natural monolithic
completion is recorded with actual frames/reasons and no fixed-work
ratio. Incomplete server or report errors preserve logs and fail the gate;
never fabricate a fixed 9000-frame result or extrapolate a shorter run.
Output has `summary.json`, `report.md`, bounded logs, native raw CSVs and
the exact commands, hashes, CPU IDs and declared profile.

Optional `--compare-workers 2` adds one same-playable pool budget control;
`--reverse` changes order for a follow-up confirmation, not the initial
requirement. `--dry-run` validates actual fixture and prints commands
without creating output, setting affinity or running native executables.

Target: >=2x full-frame throughput *on a representative workload*.
The report separately flags raw ratio and exploratory candidate (9000+
frames, late object ratio 0.8–1.25, no P95/P99 regression in max owner host
work). The raw elapsed ratio is not proof of equivalent-gameplay speedup.
Late global commit interval is a true server wall-clock measure for the
strict case; max owner host time is not the same statistic. Client render
time, latency and game feel are later independent acceptance gates.

After performance review, build the native GUI only if the candidate
is suitable; use the 11P launcher with the same CPU IDs:

```text
python -m tools.cargo_run -- build --release -p vera20k --bin vera20k --features federation-client
python -m tools.federation_playable --server SERVER --client CLIENT --ra2-dir RA2_DIR --source-map ../federation-120-source.map --layout ../federation-120-regions/layout.json --out ../11r-native --cpus 0,1,2,3,4,5,6,7
```

Use the same launcher with a new directory and `--gui-smoke` or
`--wire-smoke` (without client executable for wire smoke) only if we need
to diagnose a real blocker. Normal GUI play and optional video come after
the headless performance review; do not require a separate manual matrix.

## Source validation and remaining risks

- Python federation tests: 102 passed; authority tests: 3 passed.
- Six new benchmark analyzer tests cover true global ticks/s, critical owner
  attribution, malformed roster, incomplete frame count, ledger conservation,
  phase timing, shared commit intervals and pool-control signature checks.
- Dry-run validated the actual 500x500 source fixture and four 250x250
  maps (120 seats). The placeholder executable was not run.
- New Rust tests cover interval agreement, cached routing equivalence and
  atomic refusal of delta removals upon late packet validation failure.
  Actual Rust compilation/tests and native smoke are **not run** here:
  no Cargo/Rust toolchain or built VERA20k binaries available.
- No measured improvement, no native binary package and no claim of complete
  RA2 fidelity. Cross-owner continuous projectile flight, general triggers,
  teams and complete vision remain the previously documented limitations.
  11R is the first required real hardware gate; if build errors surface,
  record them for one focused 11R.1 repair before trying again.
