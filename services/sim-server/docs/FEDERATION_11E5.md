# 11E.5 — Independent native frame loops with a narrow asynchronous handoff

Parent d79df2b. New opt-in diagnostic --native-async-probe, separate from
normal federation, prior synchronous lifecycle probe and mock transport
smoke. No core Simulation, standard skirmish, client protocol or regular
performance mode changes.

## Integrated milestone

Two complete native SimRuntime instances are loaded using the existing
OS-thread owner startup boundary. Pair legal interior gates using the
11E.3 native checks. Each owner then owns an independent frame loop.
The transfer uses the 11E.4 typed nonblocking send primitive with two
bounded FIFOs (request, reply; capacity 2). There is only one actor and
two consecutive transactions. A dedicated native protocol is used,
not the mock Node's logical-seam test: mock occupancy/reservations would
not safely admit native actors.

The test uses native source local ID plus fixed source region as
diagnostic identity, and uses the same source ID for transactions #1
and #2. The destination has its own local House and native ID. This is
not original global player mapping, general actor identity or
persistence.

1. Source creates a fresh MTNK, checks full-strength rookie and facing
   byte 64, enters native Limbo. Destination deliberately postpones
   polling until source has actually committed at least three native
   frames. Destination itself advances ordinary frames during this
   period. A capacity-two FIFO must become full; source records full
   send attempts and continues.
2. Prepare #1: native destination constructs held unit, advances a
   normal frame and verifies hidden membership. Reply Ready.
3. Source sends Abort #1. Destination discards the never-admitted
   constructor, remembers terminal cancellation, replies Cancelled.
   Only then may source restore the original native ID via Unlimbo.
   Check same fields and live registration, then freeze again.
4. Prepare #2 uses same source snapshot, stages a new local native
   identity, advances a committed frame, replies Ready.
5. Source uses native UnInit and one committed frame to drain physical
   deletion, verifies source removal, then sends Commit with retirement
   tick. It can never restore after that decision.
6. Destination checks the exact staged offer, rechecks native placement,
   reveals same staged ID and advances a frame, verifies live type,
   health, rank and facing. Emits Committed with both local tick facts.
   If queue full, retry the terminal receipt rather than activate again.
7. Source checks matching terminal receipt and source absence. Both
   owners join; only then write success output.

Normal owner loop polling is bounded and never blocks on peer data.
It advances real native frames while a transaction is pending, not
mock pump iterations. The only shared AtomicU64 is the disposable
test's delay injection indicator; it is not a frame barrier. No native
objects or local intern IDs cross the queues. Deadline/frame limits
fail this diagnostic rather than pretending recovery. Both loops end
on matching terminal result, cap (default 256 frames per owner), or
120-second deadline; these are not normal server scheduling limits.
A successfully queued terminal reply survives sender closure; source
checks replies even if its final request send encounters disconnect.

## Limitations

- New, default-health rookie vehicle only; no existing moving units.
  Health/rank are checked as constructor defaults, not hydrated.
- Limbo clears relationships and movement. Not lossless arbitrary
  suspension, and hidden constructors have native house accounting.
- Target cell is not an exclusive native reservation. The probe checks
  availability at each held boundary and again before reveal. If
  occupation changes, abort the diagnostic worlds; after irreversible
  source retirement this is NOT gameplay rollback or crash recovery.
- Source and destination are separate diagnostic Houses, no correct
  global house mapping, completed global entity directory, path routing,
  orders, combat across gates or persistence yet.
- No production integration in LiveFederation, no client integration,
  no general state machine sharing beyond the bounded send primitive.
  Actual native loop correctness and performance remain unverified.

## Verification

44 federation and 3 authority Python tests pass. They validate
synthetic receipts and existing harnesses, not Rust simulation behavior.
Cargo not installed here; Rust compile and both native worlds are
unexecuted. A Rust typed-lane test covers queue saturation, independent
reply lane and draining a terminal receipt after sender drop.

Apply incremental on d79df2b or cumulative on abbb7a1, not both.
Optional one new run replaces the need to rerun the older native probe
separately for this milestone:

```powershell
git am vera20k-federation-11e5.git.patch
python -m tools.cargo_run -- test -p vera20k-authority --lib
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11e5-native --cpus 0,1,2,3,4,5,6,7 --native-async-probe-only
```

Only two 30-seat maps loaded, with bounded local native frames, no
serial/parallel comparison. Save native-async.log, native/native-probe.csv,
native/native-async.csv, native-async-summary.json when produced.
Frame limit may be raised with --ticks 16..1024 if needed, not to hide
a lifecycle failure. Parser confirms identities, cancellation/commit,
local frame ordering/bounds, congestion and exact narrow snapshot.
It intentionally does not imply global frame ordering or speedup.

## Next

Before production integration, compile and exercise native diagnostics once
on the user's asset-equipped environment. Then integrate general owner
safe-boundary transport, authenticated original-player/local-house
bindings, stable global identity and native gate reservation/route
semantics. Keep unsupported actors local. A production commit must handle
post-prepare occupation and failure without duplicate/lost actor. Then
test moving actor crossing and 4-region 120-seat workload. No ordinary
skirmish modifications without evidence that a small reusable native
interface is insufficient.
