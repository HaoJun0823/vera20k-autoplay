# 12C.2 / 12C.3: padded native owners and adjacent handoffs

**Experimental headless-only increment, based on 12C.1 (`0fcb1aa`).**
No client, network protocol, ordinary skirmish mode, frame-relaxation or AI
difficulty change is introduced. The original layout v1 and 12B test path
remain available. Hard is the stock AI reference; VERA AI is not frozen.

## 12C.2 — exact map ownership

The previous split creates artificial interior native LocalSize margins and
allocation holes. A 500×500 source is still a logical 500×500 world. Four
250×250 logical owners now optionally each load a native Size 266×266
(`--tile-padding 8`, two eight-cell margins). Native coordinates are shifted
by +16 in **both** x and y. Projection subtracts the corresponding lattice
offset; half-open world rectangles make the owner unique. Uniform padding
cancels when translating signed native lepton coordinates between owners.
The native impact window also subtracts the correct padded offset; this
does not expand the existing supported warheads or effect coverage.

The source's original exterior margins remain. Stock normalized LocalSize
has an asymmetric strict lateral predicate and cannot exactly express an
even-width half-open internal rectangle: the right-hand owner's native
LocalSize includes one extra left column. On boot only, the experimental
feature marks those clear native cells outside-playfield/blocked and
rebuilds native navigation and zones. Before publishing every padded
frame, the owner independently checks the native guard and path view,
the two-lattice-position outer ring's actual occupancy (including
multi-cell footprints), and live actor anchors. A violation aborts the
run. It is not repaired by deleting or teleporting objects and is not
counted as a valid result. A terrain recalculation that reopens the guard
likewise aborts. This is a deliberately conservative first implementation,
not a claim that all native logic consults the guard (e.g. air/off-map
movement and exceptional native placement may still bypass it).

The native map hook and feature forwarding are limited to the existing
`region-authority` build and the padded boot path; no general playfield
predicate, save format, player record, event ABI or network width changes.
The Python compiler only accepts its supported flat TEMPERATE fixture
profile; the headless runner revalidates original source hashes, every
regional map, starts, ore, trees, and exact routes.

### Offline verification on the existing 120-seat, Size 500 source

| Metric | Legacy / source | Padded |
| --- | ---: | ---: |
| Source allocation cells | 499,500 | 499,500 mapped |
| Source playable cells | 486,581 | 486,581 mapped |
| Legacy playable cells recovered | 473,324 covered | 13,257 recovered |
| Source starts | 120 | 120 |
| Source ore overlays | 13,080 | 13,080 |
| Source trees | 11,503 | 11,503 |
| Native allocation across four instances | 499,000 | 564,984 |

The new allocation is approximately 13.2% larger than the legacy regional
allocation. This is a real memory and initialization cost, not a speedup
claim. The per-frame invariant checks cost O(live actors + perimeter)
on each owner; the timing measurements include their overhead. Avoid
comparing new and old trajectory timings as identical gameplay.

## 12C.3 — adjacent real native handoff

Padded routing retains only native-accepted candidate pairs whose
world lattice Manhattan gap is exactly 2. This corresponds to one native
cardinal or diagonal cell step, not the former multi-cell guard jump.
Prefer cardinal adjacency (normal and tangent each change by one) when
available, then diagonal adjacency. A blocked cut cannot be skipped by
picking a distant endpoint. Existing reservation, movement order,
native arrival, freeze, destination materialization, source retirement,
stable global identity and strict commit phases remain authoritative.
Movement to the edge uses the native locomotor; the transfer itself is a
discrete frame-boundary admission at the adjacent cell, **not** seamless
preservation of sub-cell locomotor momentum or arbitrary object state.
Native diagonal side-cell collision checks across owners are not reproduced;
the admitted endpoint must pass the existing conservative destination check.

A new `crossing-audit.csv` records each successfully finalized padded
handoff's frame, global identity, both native actor IDs, both native
coordinates and both global coordinates. The benchmark independently
reconstructs the projection, requires one native neighbor step, checks
identity continuity and checks every frame's count against
`strict-activity.csv`. The audit is bounded at 262,144 handoffs; overflow
fails closed. `travel-audit.csv` contains `adjacent_crossed`, which must
equal all committed crossings in padded runs. All eight directed seams
in a 2×2 map must have at least one accepted gate; each accepted pair
must be adjacent. Serial and parallel controls compare the complete
crossing ledger as well as sampled state, fixture receipts and traffic.

Scope is still the five currently transferable ground tank types and
their supported detached payload. Existing refusals for linked,
targeted or unsupported actors remain. There is no direct diagonal-owner
handoff; a corner route currently uses two orthogonal owner hops. There
is not yet a general cross-owner native pathfinder, distributed spatial
query or comprehensive ownership of projectiles, aircraft, infantry,
structures, transports, team references, fog and effects. Cross-owner
AI pursuit and splash remain partial, and unsupported effects remain a
known obstacle to gameplay equivalence. The perimeter guard detects
violations instead of declaring them impossible.

## Minimal real-machine acceptance (one build, one returned zip)

The native Rust toolchain and the retail game assets were not available
in the development workspace. Python tests and a full offline compile
of the reference 120-seat map are development evidence only. Run the
Rust tests/build locally. Start on the **same** 120-seat source map used
for 12B and 12C.1; do not regenerate it for this first acceptance.

```powershell
python -m tools.cargo_run -- test -p vera20k-authority --lib padded
python -m tools.cargo_run -- test -p vera20k-sim-world --features region-authority --lib padded_window
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation

$EXE = "E:/path/to/new/vera20k-federation.exe"
$RA2 = "I:/SteamLibrary/steamapps/common/Command & Conquer Red Alert II"
$SOURCE = "C:/path/to/federation-120-source.map"
$REGIONS = "C:/path/to/federation-120-padded"
python -m tools.federation_split split --source $SOURCE --out $REGIONS --axis 2 --padded
$LAYOUT = "$REGIONS/layout.json"
New-Item -ItemType Directory -Force evidence | Out-Null
python -m tools.federation_12a1_suite --exe $EXE --ra2-dir $RA2 --source-map $SOURCE --layout $LAYOUT --cpus "24,25,26,27,28,29,30,31" --workers 3 --scenario march-x --scenario march-y --fail-fast --out evidence/12c23-smoke
```

Use the actual executable path from your build runner and a fresh output
folder. Return `evidence/12c23-smoke.zip`, **including failures**.
This runs two short 800-frame serial/parallel pairs (one per axis) with
a real march and at least two verified fixture crossings after warmup.
An early native ownership error is useful evidence: it identifies the
first unsupported case and must not be hidden to pass performance gates.
No need to repeat the five-fixture or 12B long matrix yet.

Once both axes pass, run a single sustained 8T pair (same controlled
pressure as the prior 12A.3 run). Use the 16T/18k Hard matrix only after
ownership and adjacent handoff stability have been established.

```powershell
python -m tools.federation_12a --exe $EXE --ra2-dir $RA2 --source-map $SOURCE --layout $LAYOUT --cpus "24,25,26,27,28,29,30,31" --workers 3 --difficulty hard --cases serial parallel --ticks 8000 --warmup 300 --window 200 --pressure 1200:7200:128:32 --require crossed=10 --out evidence/12c23-sustained
```

For a later seam-content workload, author a separate matched source with
`python -m tools.federation_split fixture --size 500 --axis 2 --seats-per-tile 30 --padded --out ...`
and compile it with `split --padded`. Unlike the legacy fixture author,
this keeps decoration and ore across internal cuts. It is a different
workload: report independent results, never silently replace the old
source fixture. The monolithic ratio remains descriptive; same-layout
serial vs parallel is the controlled performance comparison.

## Decision gate for the next increment

* Both directions of native march must show exact adjacent crossings,
  zero unowned actors/footprint violations, complete frame counts and
  serial/parallel equality before sustained testing.
* Measure the guard and migration overhead as part of actual total frame
  time (including staging/barrier); no performance number is assumed.
* Next focus: native border interaction (visibility/target availability,
  cross-owner combat and larger state-transfer coverage), then representative
  long Hard matches and hotspot vs low-contact phases. Do not describe 12C
  as a full shared RA2 battlefield or an upstream-ready standard mode.
