# 11D.2 — Native indexed viewport (bounded, explicit coverage)

Parent c3d29fa (11D.1). No edits to upstream sim/gameplay, render,
network, or map format. This is a trusted server-side diagnostic, not
a player-visible or authenticated world projection.

## Native index audit

- `src/sim/occupancy.rs`: OccupancyGrid::get borrows the native cell lists
  (all layers); CellOccupancy::iter yields CellOccupant.entity_id.
  Membership represents native Mark, not every stored entity. The rebuild
  comments explicitly distinguish alive, limbo, passenger and marked
  state. Structure foundations may list the same ID in multiple cells
  (occupancy_state.rs).
- `src/sim/entity_store/indexes.rs`: airborne_ids borrows the separate
  AircraftTracker set, in no promised order. It is not every air-related
  object. airborne_in_query_order is a native attack/radius query, has
  deliberately repeated buckets and optional whole-store debug validation;
  it is not a precise rectangular camera query. Avoid using it here.
- EntityStore::get revalidates identity; actual current anchor is used,
  not occupancy cell or stale tracker coordinates. No full-list allocation
  or new per-frame index maintenance.

## Implemented

Two explicit modes (no silent replacement of semantics):
- Stored: existing subscribe_viewport, physical slot prefix with 16,384
  slot cap. All kinds of stored entities with projectable anchors qualify.
- Indexed: subscribe_indexed_viewport, each intersecting tile clips the
  projected rectangle; visit valid native cells through Grid::unproject.
  Check both cell layers via native occupancy, and independently scan the
  native AircraftTracker IDs. Resolve candidates by stable ID, deduplicate
  cell footprint/air overlap, filter to the actual current anchor in the
  query. No map-wide slot traversal. Transported / limbo / unmarked /
  non-tracked actors may be absent even from a complete indexed sample.
  A building is included only when an intersecting list provides its ID
  AND its actual anchor is inside the rectangle; this is not sprite
  intersection. Terrain objects, animations and projectiles outside these
  entity indexes are not promised. Do not treat absence as deletion.

Each subscribed owner captures only after committed frames at the prior
6-frame cadence and final configured limit. No subscriptions, no queries;
no overlap, no scans. No global tick barrier or change to owner scheduling.
The normal benchmark path doesn't invoke the observer.

### Work bounds (per owner/sample)

| Limit | Indexed |
| --- | ---: |
| Projected lattice positions, including holes | 4096 |
| Native cell member references | 8192 |
| AircraftTracker member references | 4096 |
| Returned deduplicated rows | 2048 |

Oversized query rectangles are rejected atomically (generation unchanged).
Membership loops may inspect one extra reference each to identify truncation.
Ground and air scan budgets are separate; row cap is shared. Both scans may
have a stable-prefix truncation bias; tracker iteration order is not a
client contract. At most 12288 visited IDs are deduplicated in a temporary
HashSet. No extra resident entity index; no historical snapshots retained.
The global tracker walk is bounded, not a spatially filtered airborne query.
For a small entity population, a physical scan can be cheaper than querying
many cells; the operator explicitly chooses a scope. Do not claim a speedup
from the caps alone. Coverage and work counters differ between the scopes.

### Metrics and checks

view-query.csv records the generation, scope and exact bounds.
view-{live,final}-regions.csv include lattice positions, cell queries,
cell/air member counts and cap flags. 'scanned' means physical slots in
Stored mode and member refs in Indexed mode (including duplicates). 'partial'
means truncated within the declared scope, not a full entity-world guarantee.
view-stats.csv has aggregate indexed captures, cell and air work, partial
counts and capture durations (not simulation speed or frame rate).
Tests enforce independent region samples, generation, caps, unique IDs,
native projection, query containment, zero work outside subscribed regions
and parity/diamond count for complete indexed view.

## One combined smoke, not another full benchmark

Incremental patch on c3d29fa or cumulative series on abbb7a1 (not both).
Default control smoke now uses a small camera around an actual local
starting actor, clipped to its tile. All owners still run the same
60 paced frames and verify prior command/economy tests; only the camera
owner supplies viewport samples. This tests the new index path without
extra builds/runs. The pre-start Stored query is replaced by Indexed;
live query switching under load remains an explicit later test.
If you need whole-grid Stored regression, add --stored-view-smoke to
the Python command, but no need to run both for this increment.

```powershell
git am vera20k-federation-11d2.git.patch
python -m tools.cargo_run -- test -p vera20k-authority --lib
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11d2-smoke --cpus 0,1,2,3,4,5,6,7 --control-smoke-only
```

Use actual path/CPU IDs, omit .exe on Linux. Return the output folder ZIP;
only control-summary.json and control.log needed if minimizing upload.
nonempty_observation indicates whether actual entity rows were seen (empty
camera sample remains legal). Timings are diagnostic cost, not claims of
game speed improvement. Larger scenarios require a matched benchmark.

## Next priority

Avoid spending more rounds on diagnostic view refinements before fighting
the real 120-player bottleneck. Define a minimal owner-to-owner border
exchange: immutable border summaries, explicit handoff transaction with
ownership epoch and idempotent acknowledgement, no global synchronization.
Audit native entity lifecycle/transfer prerequisites before moving actual
units. Do not pretend a projected view is a cross-region playable battle.
No changes to native protocol width or frame synchronisation in 11D.2.

## Local validation

27 federation and 3 authority Python tests passed. Added Rust unit tests
for duplicate memberships, cap handling, generation rejection and clipping;
Cargo unavailable, Rust tests/build and real retail 120-player smoke not run.
