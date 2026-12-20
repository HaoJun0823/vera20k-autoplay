# 11B.2 — Strict offline static map compiler

Previous commit: ad582716362f3ebc74dd7fcd17997f57d4c3a61c.
Python-only: no Rust changes, extra dependencies, protocol or core Simulation
changes. Reuse the 11B executable if already built.

## Actual source and actual cut

The supplied source `federation-120-source.map` is one synthetic ordinary
skirmish map (`Size=0,0,500,500`, 1000x1000 projected lattice). The source
authoring tool uses balanced 30-start tile geometry, then decorates the global
source once using the existing scale map routine. It reserves empty guards
before writing the source (0 ore cells and 1259 candidate trees were excluded
at authoring time). The compiler reads the written source bytes, verifies
each packed terrain record, decodes actual ore/density arrays and terrain
records, maps those cells and source waypoints into four disjoint native
Size=250 maps, renumbers local waypoints, writes new native packs, rereads
every output, and compares its data with the routed source.

Measured OFFLINE data conservation (not simulation performance):

| Item | Source | Region sum |
|---|---:|---:|
| Starts | 120 | 120 |
| Ore cells incl. growth data | 13080 | 13080 |
| Trees | 11503 | 11503 |
| Explicit clear tile records | 499500 | 499000 |
| Omitted clear seam cells | 500 | — |

The 500 cells are gaps in the native allocation geometry when a new native
diamond begins at an internal horizontal lattice coordinate. They contain
no authored ore/trees/starts. The compiler fails if a feature would fall
on an omitted seam or in any local nonplayable guard. No seamless terrain
rendering, adjacency/pathfinding or entity crossing is implemented. Each
region is an ordinary isolated match with its own local playfield margins.

## Supported input (fail closed)
Only the synthetic flat TEMPERATE profile from tools.scale_map without
--battle, or the seam-safe source produced by federation_split fixture:
zero-origin square Size 16..500, fixed normalized LocalSize and lighting,
complete explicit clear level terrain, literal LZO and literal/RLE LCW
packed chunks, stock ore overlay indexes 102..121 and data 0..11,
stock TREE01..TREE20, contiguous player-only Waypoints 0..N-1,
2..120 starts, square axis 2..5 dividing source Size, equal local seat counts.
No preplaced units, structures, infantry, houses, arbitrary terrain,
slopes/bridges, compressed LZO backreferences, custom types, global triggers,
teams, tunnels, cell tags or unknown sections/keys. Reject instead of
silently dropping those. Output map IDs are local; layout.json records
source waypoint to region/local waypoint **not actual player assignment**.
No globally shared AI, balance, or persistence implemented yet.

The existing synthetic scale_map --starts 120 often has an uneven 11x11
start grid and content in seam guards. Such an input is *rejected*, not
rebuilt or silently reassigned. Source fixture is purposefully authored with
balanced starts. Cutting standard 11B.1 maps with --battle is also rejected.

## Testing on eight logical CPUs

From repo root, unpack this archive preserving the map folder beside its
layout.json. If already at 11B.1:

```powershell
git am vera20k-federation-11b2.git.patch
```

Otherwise the cumulative patch applies on the 10B fix base (do not apply both):

```powershell
git am vera20k-federation-11a-11b2.git.patch
```

Only if 11B executable is not already built:

```powershell
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
```

Run one comparison, substituting actual paths including the executable path
printed by cargo_run (omit .exe on Linux):

```powershell
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --source-map federation-120-source.map --ra2-dir "E:/RA2" --out federation-11b2-results --cpus 0,1,2,3,4,5,6,7
```

The runner verifies each map SHA and compiler count totals, derives the grid
and 29 AI per tile, then runs the 11B serial and parallel cases. Optional
--source-map first verifies original source SHA and, only after paired
regional signatures match, runs the same binary with one full original map,
119 AI, one passive local seat and seven shared compute threads. The regional
case uses 4 x 29 AI and four passive local seats, four shared compute threads.
All run the same requested tick horizon on the same eight logical CPUs. The
optional reference is **not** hash-equivalent or an equal gameplay workload:
same authored terrain and player seats, differing active AI counts, random
streams, actual start assignment, boundaries and cross-region interactions.
source_reference_elapsed_ratio is descriptive only, not the measured
speedup of a seamless version of the game. Only serial vs parallel on
identical region maps qualifies for a matched speedup. Frame work and p95/p99
remain separately reported. The flat source has no scripted battle armies;
it relies on the ordinary game AI building and fighting, so do not compare
with the old heavily scripted 10B battle as a matched workload.

Short smoke check: add --ticks 60 --warmup 0. Standard default 3000 frames.
Omit --source-map to run only the matched regional comparison.
If reference fails, the matched regional comparison.json is already written.
Return a ZIP of the one results directory, no new independent build needed.

To regenerate original input and tiles (not required for testing):
```powershell
python -m tools.federation_split fixture --out federation-120-source.map
python -m tools.federation_split split --source federation-120-source.map --out federation-120-regions --axis 2
```

## Validation and limitations

15 Python tests passed, including real map write/read/split/manifest tests,
guard and unsupported-section rejection, hash mismatch detection,
coordinate checks and prior parsers. The full 120-seat source was generated
and compiled; a second compile produced byte-identical four maps and
manifest. Native retail load and simulation performance NOT verified here:
no Cargo/toolchain or retail game assets. Existing 11B Rust changes remain
untested in this environment. No PR/push.

Next: use compiler start-routing metadata to bridge local seat/house identity
and command routing (initially no transfer); live bounded viewport and global
metadata owner. Preserve native map guard boundaries until transfer protocol
and world continuity are designed. Restrict compiler extensions to
explicitly verified section/codec support, not an imitation of whole native
loader.
