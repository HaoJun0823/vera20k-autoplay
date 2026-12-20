# 11E.6 — Compile fixes and admission-before-retirement

Base 1ae0c5b. User-supplied Windows build log and compile report identify
two E0433/E0599 failures in federation library. The uploaded shallow
checkout has exactly the same HEAD/tree as this workspace; the three
affected/related native source files match after CRLF normalization.

## First commit — compile fix (9731a71)

- engine.rs: use vera20k_core::sim::game_entity::GameEntity. The public
  runtime sim module exports game_entity, which re-exports GameEntity
  from sim-world. game_entity_state is not a public core sim module.
- native_probe.rs: use RawCellOccupationGrid::occupants_both_at_xy,
  a public, ungated production query reading both planes in one lookup.
  Preserve the original requirement that BOTH raw occupation bytes are
  zero. deck_bits is a test-only convenience accessor.
- No test-support feature, new dependency, or core edits. This addresses
  the two reported diagnostics; the executable was not compiled in the
  available environment (Cargo missing), so more diagnostics are possible.

## Second commit — safer narrow native handoff

11E.5 had a real design exposure: Ready confirmed a held constructor,
not successful native admission. Source deletion occurred before target
Unlimbo. If the target cell became occupied in between, the source
could already have been destroyed.

The new disposable async test keeps the same two independent native
owners, bounded queues and first cancel/thaw rehearsal. The second
transaction now uses explicit phases:

1. Source prepares while held; destination constructs in limbo and
   confirms Ready, with its local staged ID and native frame checks.
2. Source chooses Activate, **without deleting the original unit**.
   It remains in Limbo without map occupancy or LogicVector membership.
3. Target rechecks admission. If the gate is unavailable before any
   activation, discard its never-admitted constructor. Send Rejected,
   including matching offer/sequence. Source can attempt same-ID restore.
   If source gate is unavailable, fail closed; no claim of full rollback.
4. Otherwise destination executes native Unlimbo of the same staged ID,
   commits a frame, verifies live fields, and returns Activated with
   local ID, stage and activation tick. Duplicate requests return the
   same activation receipt, never another constructor/reveal.
5. Only after source accepts that exact receipt and verifies its own
   actor remains held does it UnInit and commit the native deletion
   frame. Then it sends Finalize carrying the receipt and own retired tick.
6. Target validates exact receipt, verifies its own active unit, records
   finalization receive tick, and sends Finalized. Source verifies matching
   terminal reply. Both owner threads continue local frames while pending;
   no per-frame global wait.

Do not resurrect source after an ambiguous activation failure, a missing
message, disconnect or a finalization decision. If reveal partly mutates
state or the post-reveal frame fails, this diagnostic exits without
a negative acknowledgement. The entire diagnostic is disposable, not
durable gameplay recovery. In the interval between admission and
retirement both native records can exist, but only destination is
admitted to map/logic. Held native objects may still count in some
native House tracking; do not treat this as full global player accounting.

Separate held-isolated (source ID stays in Limbo, no map/logic) from
held-and-gate-clear (actual placement). Never-admitted constructors can
be discarded even when other game objects occupy their intended cell.

## Receipt validation changes

Same command --native-async-probe[-only]. New receipt fields:
source_activation_ack_tick and destination_finalized_tick.
The source local retirement tick must be exactly one committed frame
after activation acknowledgement; destination local finalization cannot
precede activation. Do NOT compare local tick numbers across instances.
Proof of phase order also relies on matching typed receipts in the Rust
code; CSV alone cannot prove remote execution. The independent native
frames and explicit queue saturation check remain.

The rejection path is implemented but not forced as an additional
native test; first cancellation still exercises the explicit same-ID
restore. No real runtime confirmation, new performance data, or full
actor state/identity/house binding support.

## Validation and delivery

44 federation + 3 authority Python tests passed. Cargo not installed
in this workspace; Rust build, tests, and native async behavior remain
unverified. Both known report diagnostics addressed using production
public APIs; no new core interface changes.

The included compile-fix-only patch is for isolating the two reported
diagnostics on 1ae0c5b. The combined incremental patch applies both new
commits on 1ae0c5b, replacing the compile-fix-only patch; alternatively
use the cumulative patch on abbb7a1. Do NOT apply both patch routes.

Recommended for fewer builds, apply combined and run a single release
build (Rust focused tests optional):

```powershell
git am vera20k-federation-11e6.git.patch
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11e6-native --cpus 0,1,2,3,4,5,6,7 --native-async-probe-only
```

If build fails, retain log. If it passes, keep native-async.log,
native/native-probe.csv, native/native-async.csv, native-async-summary.json
(if generated). This is just two 30-seat independent worlds, no
120-seat benchmark. No need to rerun earlier probes separately.

## Next gate

The actual compiled native diagnostic is now the critical step before
adding a general entity directory, explicit player-to-House bindings,
route/reservation admission, durable epoch and migration handling.
Do not confuse this activation-before-retirement ordering with general
lossless transfer of an existing fighting or moving unit.
