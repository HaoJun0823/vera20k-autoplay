# 11B.1 — Global lattice and final diagnostic viewport

Base 11A: 472962fc98ddd6f275b15eb3170253cb8c571211.
This increment does not alter core Simulation, networking or the default
authority server's behavior. It adds optional topology to the federation
binary and its existing automatic serial/parallel comparison.

## Implemented
- A bounded rectangular arrangement of 1..32 independent native square maps,
  given by --grid COLSxROWS and --tile-size N (native [Map] Size width/height).
  Loaded map playfield sizes are checked before releasing any owner.
- Logical isometric lattice: for native cell (x,y) within the generated
  Size=0,0,N,N allocation diamond, projected local u=x-y+N,
  v=x+y-N-1. Offset by (column*2N,row*2N) to obtain global (u,v).
  Inverse checks parity, exact round trip, allocation and ownership.
  Region rectangles are half-open, so no two workers own a coordinate.
  Native padding and odd/even holes are NOT traversable; LocalSize, slopes,
  blockers and movement across seams are not solved by this transform.
- Optional final diagnostic viewport (U,V,W,H), default whole logical grid.
  Each owner reads its real final entity store once, in native stable ID order,
  returning only local coordinates and stable IDs, not the world. The
  coordinator projects the records and writes a CSV. Identity is
  (region, local_id), not a migration-safe global entity identity.
- No per-frame cross-region synchronization, entity scan or global full-world
  copy is added. Old 11A invocation still works with no grid and no entity
  snapshot. Grid-mode batch wall time includes the one-time final cell scan,
  but excludes CSV output. This is an offline, trusted diagnostic view,
  including hidden/limbo records when their cell can be projected; never send
  it to remote players as a fog-of-war filtered viewport.
- Serial/parallel comparison validates topology, counts, region IDs, ticks,
  coordinate conversions, and projected row equality in addition to 11A
  state hashes and object trajectories.

## Boundary of this increment
A topology-ready instance is NOT a real continuous partitioned battle:
regional maps are still independent authored fixtures. Not a cropper of
arbitrary existing maps, composed terrain renderer, live visual viewport,
client integration, transfer/migration, global economy or global trigger
executor. No terrain/state is transferred between workers. A 2x2 grid of
N=250 maps occupies 1000x1000 projected lattice coordinates, not a
512x512 native map. The 11A generator rejected N=125 with 30 starts due to
minimum start spacing; the synthetic workload therefore uses N=250. Native
coordinates and cell keys never widen, even when global lattice spans more
than the native map.

Next: 11B.2 restricted offline map compiler for a single authored source,
with explicit handling of terrain/overlays, starting locations and objects;
reject unsupported bridges/trigger references instead of silently dropping
them. Reserve guard padding in each local map and document seam behavior.
Only then assess cross-seam entity handoff and command routing, and add live
bounded projection if justified. Stop and revisit this route if the map
compiler or ownership seams require pervasive core changes.

## One build, one test run
Apply incremental Git patch on 11A, or the cumulative patch on 10B fix.
The bundle is an incremental Git history artifact; do not apply both patch
variants.

PowerShell, from repo root:

```powershell
git am vera20k-federation-11a-11b.git.patch
python -m tools.cargo_run -- test -p vera20k-authority --lib
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --map region30-11a-fixture.map --ra2-dir "E:/RA2" --out federation-11b-results --cpus 0,1,2,3,4,5,6,7 --grid 2x2 --tile-size 250
```

If already at 11A use `git am vera20k-federation-11b.git.patch` instead.
Use actual binary path printed by cargo_run and actual eight CPU IDs.
Linux omits .exe. For a short smoke run add --ticks 60 --warmup 0;
the default is 3000 frames. Optional --viewport 450,450,100,100 tests
a diagnostic window crossing all four tile rectangles. Full view recommended
for first correctness comparison. Return a ZIP of the single results
directory (comparison.json and both per-mode output folders/logs).

New output: topology.csv, viewport-bounds.csv, viewport.csv,
projection-audit.csv and comparison.json projection_equal. Audit columns
separate nonprojectable records from records outside requested view.
Projection equality is necessary, but not full state isolation proof.

## Validation
10 Python tests passed (3 new projection tests plus 7 existing tests).
Rust focused tests were attempted with the prescribed cargo_run wrapper;
Cargo binary absent in delivery environment. Rust compilation and real
retail-asset tests not verified. No speedup claim. No upstream push/PR.
