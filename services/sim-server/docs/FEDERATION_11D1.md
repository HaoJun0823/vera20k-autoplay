# 11D.1 — Bounded live entity viewport

Parent: f90da9a (11C.2.1).

## Contract

Each independent native SimRuntime remains the sole authority for its region.
The coordinator is a trusted local observer, not an additional simulation.
The existing benchmark and normal host paths do not invoke the observer.
No core source, network encoding, native commands, renderer or economy writes
were changed.

- Single opt-in viewport rectangle in the global projected lattice.
  subscribe_viewport validates the non-empty rectangle within the grid; a
  successful change gets a monotonically increasing generation. clear_viewport
  disables capture. Busy request is retryable and leaves the old query intact.
- Every six committed frames (~132 ms at 22 ms/tick if real time), plus the
  configured final committed frame, each affected owner takes one private
  diagnostic sample. Owners outside the view do not walk entities.
  No sample at an uncommitted native end/error. Early stop may leave an
  older sample; its frame and tick are explicit.
- Caps: 16,384 **physical slots** (including empty slots), 2,048 matching
  rows per owner/capture. This uses existing slot_count/live_slot APIs and
  does not allocate a full entity list. Only projectable cells inside the
  current rectangle qualify. Each row is local stable ID, native cell,
  projected world cell, optional native seat slot and region-local type index.
  (region, local_id) is the identity for this match; type indices are not
  interoperable between runtimes.
- Both caps are explicit. partial = scanned < total_slots OR
  matched > rows. Not finding an entity is NOT proof of death, especially
  with partial, changed generation, old stamp, stored/limbo objects or
  out-of-view objects. The cap walks a stable prefix; dense later slots
  may starve. Do not use this diagnostic as a reliable full-world replica.
- Request is a shared try_read/try_write slot (readers can coexist).
  Owner never waits for the coordinator or another owner. Output is one
  try_lock latest-value Arc slot per owner. Contention drops the update;
  no queue history, backpressure, or global frame barrier. Coordinator
  cache filters generation and regressing frame/tick. It reports expected
  intersecting regions without a current sample as pending. On join it
  ingests the last actual capture even if final publication was skipped.
  External callers must not retain every Snapshot indefinitely.
- No subscription: no entity scan; one inexpensive request check at the
  cadence in the live host. The 11A/11B performance path has no observer.
  Capture duration is measured including traversal/row allocation/publish,
  excluding coordinator serialization and request check.
- This is an operator-only in-process API (NOT a player API). It contains
  potentially hidden/enemy and stored actor records; no authorization, fog,
  height, animation, interpolation, health or renderer-ready type dictionary.
  No client/network connection or cross-region gameplay implemented.

## One combined test (same invocation as 11C.2.1)

Apply the incremental patch on f90da9a, or the cumulative series on abbb7a1.
Do not apply both. Use the actual binary and retail directory.

```powershell
git am vera20k-federation-11d1.git.patch
python -m tools.cargo_run -- test -p vera20k-authority --lib
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11d1-smoke --cpus 0,1,2,3,4,5,6,7 --control-smoke-only
```

The smoke replaces tile 0 subscription with the whole grid before release,
takes one observation from the running mailbox and verifies final snapshots
at limit. No owner waits for the reader. Offline controller, session
refusal, wallets and all 120 seats are tested in the same 60-frame run.
If OS scheduling delays the observer, the live observation may be at the
limit. Rust mock tests exercise stale generations, nonintersecting regions,
physical slot/row caps, clear and busy-mailbox handling. Live camera motion
under real load remains to be tested; a changed generation may legitimately
have pending regions if they have already stopped. Python validates
coordinates, IDs, seat range, caps, generation and region-local stamps.

Return only the output directory as ZIP, or control-summary.json with
control.log if it errors. view-stats.csv and live_view.timing in JSON
measure sample overhead; 60 frames is a functional smoke, not proof of
performance improvement. A longer --ticks 300 run is optional, not required
for this increment. Existing matched serial/parallel/source benchmark flags
and baseline remain unchanged.

## Next

Leverage native spatial/occupancy querying for a bounded, complete smaller
window under large object counts (audit which native actor types it covers).
Then expose a client-safe projected view and camera subscription, keeping
native render and player commands separate from each worker. Cross-border
migration, combat and shared movement still need a designed ownership
handoff; this patch intentionally does not pretend independent maps have
become seamless gameplay.

## Local validation

Python federation and authority validators passed in this workspace.
Rust unit/build and retail 120-player runtime not run: cargo absent here.
No claim of measured speedup or Rust build success.
