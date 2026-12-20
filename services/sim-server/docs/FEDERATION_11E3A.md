# 11E.3a — Native interior gates and disposable lifecycle probe

Base: c7b8acf (11E.2). This is a diagnostic milestone, **not live gameplay
migration**. No core Simulation changes, ordinary skirmish changes, protocol
width changes, or new per-frame barrier. The regular performance mode and
11E.2 mock transaction smoke remain unchanged.

## Why this is necessary

11E.1's four-position logical border strip is useful for observation but is
not a physical entry point. For the supplied tile Size 250 and LocalSize
2,4,246,242, native playfield margins exclude seam positions. Modifying
LocalSize to bypass the native margin risks changing original game rules.

Each owner independently searches inward, at most 32 projected positions
per tangent. Reject lattice holes, native out-of-playfield cells, non-flat,
non-ground, ramps, bridges, tunnels, blocked or occupied cells. Keep nearest
accepted cell per tangent. Pair equal tangents with smallest total inset,
then nearest seam midpoint. These are diagnostic placement endpoints, not
a path or traversability guarantee. Reject if no pair. Only two adjacent
regions (0 and first cardinal neighbor) are loaded for this probe.

## Native lifecycle proof attempted by the new mode

1. Each owner loads a normal retail skirmish with a separate SimRuntime on
   its own OS thread using the existing owner initialization seam.
2. Resolve common interior gate and compare the local MTNK type strength.
3. Destination preflights its gate, then sends one bounded readiness receipt.
4. Source creates a fresh full-health stock MTNK using the public native
   placement API. Verify owner/type/cell/health, active/logic/occupancy.
5. Source calls native UnInit (including pointer expiry and native limbo),
   checks inactive/pending-delete/unmarked state, advances one ordinary
   committed frame, checks removal from store, logic, pending queue and
   original occupancy. Send a retirement receipt only after these checks.
6. Destination rechecks the gate, creates a fresh stock MTNK under its own
   local diagnostic house, and runs one ordinary committed native frame.
   Verify live/active/logic/positive health, type and local ownership.
7. Join both owner threads; report only when both succeeded. Timeout/failure
   discards the disposable instances; there is no gameplay rollback.

The test uses one-shot channels exclusively inside this disposable mode.
It does not install blocking coordination in an active regional loop.
The shared Rayon pool is still bounded. Only metadata crosses the channel,
never a GameEntity, Simulation, pointer, intern ID, or resource owner.
CSV after_health=0 for the retired source is an absence sentinel, not a
recorded zero-health combat death. Native stable IDs are local namespaces.

## Validation and how to run

Python parser tests and existing federation/authority tests pass (36+3).
Cargo is unavailable in this execution environment, so Rust compilation,
the new native probe, and 120-seat performance are not verified here.
The Python tests validate synthetic report receipts, not native results.

Apply only the incremental patch when already at c7b8acf; otherwise use the
cumulative patch on abbb7a1. Extract the included map layout alongside the
checkout. On an asset-equipped build machine:

```powershell
git am vera20k-federation-11e3a.git.patch
python -m tools.cargo_run -- test -p vera20k-authority --lib
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11e3a-native --cpus 0,1,2,3,4,5,6,7 --native-transfer-probe-only
```

This optional mode uses two 30-seat maps out of the 120-seat fixture and
one frame per owner after the respective lifecycle operation. It does not
run a full 120-seat benchmark, serial comparison or combined control smoke.
Keep native-probe.log and (if produced) native/native-probe.csv and
native-probe-summary.json. Python validates the two receipts before emitting
summary. A pass does not establish speedup nor original player continuity.

## Remaining work, kept out of native gameplay for now

- Audit native reversible freeze/restore or staged limbo/reveal APIs. UnInit
  on an arbitrary unit is destructive (relationship cleanup, triggers,
  passengers etc.); this probe deliberately never touches a live unit.
- Replace mock seam-only admission with paired native interior gates and
  explicit route semantics; keep read-only border observations separate.
- Introduce original global player to native house mapping and exact narrow
  transfer snapshot, including stable global identity, owner epoch, health,
  orientation, and supported orders. Do not copy local intern IDs or native
  actor structs. Restrict passengers, attachments, transport, combat,
  buildings and dependent objects until supported explicitly.
- Connect the 11E.2 transaction to bounded reliable peer mailboxes consumed
  at owner-local safe boundaries; no global tick waiting. Do not destroy
  an existing source actor until the admission/ownership contract is safe.
  Failure before commit must restore source; failure after commit must retry
  idempotently. Crash recovery/durable state are distinct future steps.
- Test one supported moving unit between two live owners, including rejected
  admission, duplicate delivery and identity continuity, before scaling to
  four-region 120-seat game. Same-source performance comparison only after
  equivalence limitations are explicitly documented.

