# 12C.1 — Native seam atlas and journey accounting

Base: 12A.3 plus 12B tooling (commit d592f83). This is the first executable
increment of 12C. It deliberately does **not** claim a physically continuous
map or cross-seam combat. No upstream simulation, AI rules, save format,
client protocol or default game code is changed.

## Changes

- At boot, retain **all** equal-tangent gate pairs independently accepted by
  both native terrain/occupancy preflights, rather than one gate per each of
  sixteen tangent bands. Candidate origins, deterministic tie order, native
  admission, reservation exclusivity, freeze/admit/retire and the strict
  frame/identity fence remain unchanged. A native preflight is not a path
  or successful movement guarantee.
- Preserve the historical sixteen-band sample for the controlled fixture
  and Halo scan. This avoids creating a much larger per-frame combat query
  workload merely by opening more routes.
- Choose a free pair by the projected L1 distance from the known actor
  position and/or explicit cell target; that metric is twice native
  Chebyshev distance in the isometric lattice. It is not native path cost.
  Use committed origin hints for pressure AI and observed strategic/pursuit
  AI, destination hint for cell-target journeys, and the actual admitted
  gate position on a subsequent hop/retry. Unknown origins fall back to
  the existing deterministic ordering when there is no cell target.
- For the optional pressure driver, rank eligible candidates by distance
  from the selected horizontal seam, rather than low object IDs. Select
  at most four times the requested number before queuing. No change to
  ordinary Hard AI planning or continuous world scanning.
- Give a bounded queue wait and a bounded first movement window separately.
  Failed destination retries do not extend the hop's deadline. Count
  region-only journeys as finished after committed admission; cell
  destinations still require a native final-leg movement.
- Retain the overall 128-journey cap and three blocked retries. A 100-pair
  reservation regression proves the intended data-structure capacity when
  run; it is **not** an actual 100-unit native migration test.
- Export `travel-audit.csv` and `seam-atlas.csv`, without altering legacy
  CSV headers. Verify queued = active + finished + cancelled + pruned +
  rejected, and that the terminal reject buckets sum to rejected. Record
  denied queue attempts separately, gate-wait actor-frames, resting/engaged
  away from the gate, projectile waits, destination block attempts, freeze
  refusal reasons, pressure profile first-refusal reasons (including team/trigger
  relationships), and exact cardinal seam pairing distances. These actor-
  frame observations are not unique actors or reasons for every timeout.
  12A/12B analyzers check the new counters and include them in parity when
  present; historic runs without either new CSV remain readable.

## Physical geometry — verified offline, not activated

Run:

```powershell
python -m tools.federation_seam_geometry --size 500 --axis 2
```

The offline geometry proof uses the current synthetic flat map's exact
allocation diamond and height-zero LocalSize rules. It counts playable
source cells, not screen pixels or full allocated cells.

| Metric | 500x500 source, 2x2 |
|---|---:|
| Native source playable cells | 486581 |
| Missing from unpadded local allocation | 491 |
| Additional playable-guard loss | 12766 |
| Legacy covered source playable cells | 473324 |
| Padded-coordinate covered source playable cells | 486581 |
| Extra playable left-column cells per padded tile | 250 |

The proposed padded native Size is logical tile Size n + 16 (266 for a
250 tile). Add 16 to each native x/y coordinate relative to the unpadded
projection. In padded lattice coordinates, the logical tile occupies
[16, 16+2n) in both axes. Stock-normalized LocalSize
(left=7, top=8, width=n+1, height=n-1) contains the whole logical tile
plus one playable column on its left. The **owner rectangle**, not native
LocalSize alone, must control membership. The exterior of the global
playable map must also remain excluded. At 12C.1, padded allocation was not yet consumed by the existing Grid, impact window, renderer or map splitter. See [12C.2/12C.3](federation-12c23-padded-owners.md) for the opt-in headless implementation and its limitations.

12C.2 should implement the owner rectangle/projection and derive real
world source content in a padded native map, followed by native boundary
movement admission and safe handoff. Never simulate extra-column actors
twice or silently discard them; retain one authoritative native object.
Corner/diagonal movement and cross-owner interaction are distinct
acceptance scenarios. No change to stock LocalSize by globally weakening
the engine's playfield test. Team/trigger-linked and actively targeted
actors still fail closed under the current migration payload restrictions;
do not strip their state. This is part of later native migration/12D work.

## Minimal local verification

Rust toolchain and retail assets were unavailable during development.
Run the focused Rust tests and build once via the shared build runner:

```powershell
python -m tools.cargo_run -- test -p vera20k-authority --lib playable::travel::tests
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
```

Use the *new* executable, existing 120-seat source and exact layout (no
regeneration required). Set the actual path returned by the build runner:

```powershell
$EXE = "E:/path/to/new/vera20k-federation.exe"
$RA2 = "I:/SteamLibrary/steamapps/common/Command & Conquer Red Alert II"
$SOURCE = "C:/path/to/federation-120-source.map"
$LAYOUT = "C:/path/to/federation-120-regions/layout.json"
$COMMON = @(
  "--exe", $EXE, "--ra2-dir", $RA2,
  "--source-map", $SOURCE, "--layout", $LAYOUT,
  "--cpus", "24,25,26,27,28,29,30,31", "--workers", "3",
  "--difficulty", "hard", "--cases", "serial", "parallel"
)
# Real native march + handoff smoke (two native cases).
python -m tools.federation_12a $COMMON --ticks 800 --warmup 60 --fixture march:x:80:80:1:1 --require fixture_crossed=2 --out evidence/12c-march
# Same duration/pressure as the previously recorded 12A.3 sustained test.
# Changed selection/routing can change work and trajectory; do not claim
# a like-for-like speedup versus the old pressure driver.
python -m tools.federation_12a $COMMON --ticks 8000 --warmup 300 --window 200 --pressure 1200:7200:128:32 --require crossed=10 --out evidence/12c-sustained
```

Return both zip archives, even if a case fails. Inspect the new travel
rejection counters and min/max seam gaps. The prior 16 real crossings
are a reference count, not a guaranteed lower bound or a speed claim.
Only complete paired parity-checked results qualify. For the 12C stage,
there is no need to repeat the full 12B 18k, 8T/16T suite yet.
