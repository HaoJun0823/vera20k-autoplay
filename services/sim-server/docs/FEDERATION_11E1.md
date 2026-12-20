# 11E.1 — Direct cardinal border observations

Parent: 6b14ea1 (11D.2). This is an opt-in foundation for crossing
transactions, NOT migration, proxy simulation, border combat, or a new
network architecture. No changes in upstream core simulation/protocol.

## Design

- One native SimRuntime per OS owner thread as before.
- Construct only cardinal neighbor pairs before startup; no diagonals,
  wrapping or self links. Each directed edge gets one latest-value
  `Arc<Mutex<Option<Arc<Summary>>>>` slot: source writes, destination
  reads. No coordinator per-frame forwarding or global queue.
- Each source extracts a four-lattice-position strip on its own side,
  using the native occupancy list and authoritative current anchor.
  Only cell-list members are sampled; AircraftTracker is deliberately
  not scanned here. Cell-listed aircraft may be present, but unlisted
  airborne, transported, limbo, terrain and effects are not promised.
  IDs and type indices remain source-local. Local house slot is optional.
  Shared corner strips may report the same actor to different neighbors;
  never infer migration intent or death from these records.
- Width 4 * pitch (pitch <= 1000) <= 4000 lattice positions per edge.
  Existing indexed scan caps apply (8192 membership refs, 2048 unique
  rows). No full-world list or new native index. Up to 4 strips per
  owner / capture. Same strip can overlap another at corners, but
  per-summary records are deduplicated. A native LocalSize margin may
  leave a logical border strip empty: topology does not imply a walkable
  seam. This must be audited before moving any native actor.
- Native owner builds boot snapshots before its ready gate. All boot
  captures are in place before release. Owners poll on startup, then
  capture and poll every 6 committed frames and at the configured limit.
  No new recurring synchronization. A reader never waits for a sender.
  try_lock drops a busy publication/read; latest successful value wins.
  Stale/regressing or wrong-route samples are not admitted to the local
  peer cache. Source tick/frame are separate from destination tick/frame.
  Last captured and last consumed samples are retained for reports.
- The cache is currently read-only and retained on the receiving owner;
  nothing is injected into native simulation. Do not use this lossy
  observation channel for ownership transfer or irreversible gameplay.
  Boot timing is included in border capture/poll metrics. Disabled in
  normal LiveFederation::prepare/launch and existing performance paths;
  enabled only via prepare_with_borders (combined smoke uses it).
- Link report keeps bounded last capture, last published slot and last
  received Arc only; no history. A slow owner never holds up another.
  No promise of fairness, simultaneous exchange, or freshest remote state.
  Failed/stopped owners may leave last-known data; frame stamps and
  owner lifecycle must be checked by later authoritative protocols.

## Combined test (same single smoke)

Apply incremental patch on 6b14ea1 or the cumulative series on abbb7a1,
not both. Existing map layout is included.

```powershell
git am vera20k-federation-11e1.git.patch
python -m tools.cargo_run -- test -p vera20k-authority --lib
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11e1-smoke --cpus 0,1,2,3,4,5,6,7 --control-smoke-only
```

Use actual paths/CPU IDs; Linux omit .exe. Same 60 paced frame control,
wallet and camera validation, plus direct boundary exchange reports.
2x2 grid has 4 undirected/8 directed links. Default captures and polls
per direction = 11 (boot + 10 cadence captures); exact local final stamp
required for captured summaries, not for received ones. Final capture
might not have published if slot was busy. The receiver's last observed
source frame may legitimately lag.

Return the output folder ZIP, or control-summary.json and control.log
for minimal reporting. border-links.csv records actual capture/receive
stamps, counts, skips, updates and work time; border-entities.csv records
last captured/consumed rows with source/destination and current cell.
Python validates directed adjacency, counters, bound and projection,
source stamps, identity/deduplication, and equal payload if destination
actually consumed the source final capture. all_received and
nonempty_received_links report actual observations independently of
validation; empty or truncated cell-list summaries are valid. A
completely contended reader can receive nothing and must not be counted
as a delivered edge. Smoke is not a speed benchmark.

## Next (11E.2)

Define reliable bounded ownership-transfer state machine separately from
the lossy snapshot channel: source exclusive ownership and unique epoch,
destination reserve/prepare, authoritative commit/ack, deduplication,
failure/timeout handling without dual owners. Start with pure mock
state-machine tests. Native transfer requires audited lifecycle, type/
house mapping, cargo/mission references, stable ID mapping and legal
seam entry; do not add native writes until those invariants are understood.
Particularly distinguish native playable LocalSize from projected geometry.

## Validation here

31 federation Python tests + 3 authority Python tests passed.
Rust tests added for topology, latest-only delivery and contended slots.
Rust compile/unit tests could not run (Cargo not installed). Real retail
120-player smoke/performance not run; no measured speedup claim.
