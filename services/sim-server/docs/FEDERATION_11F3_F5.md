# Federation 11F.3–11F.5 combined increment

Parent 79525b6. Three commits, one handoff. User schedules real-device tests
at 11G, with 11G.1 reserved for actual compile/runtime defects.

## 11F.3 — Real receipt binding (disposable native pair)

The source owner acts as the diagnostic transaction coordinator. Its
11F.1 Directory now registers the actual spawned actor. The offer carries
a full global Transaction; Ready and Cancelled carry the actual target
native ID. Source registers stage only after the owner's Ready, preserves
the original global ID, checks the reservation before rollback, and
advances epoch once on restoration and once on finalization. Activated
must match the reserved ID; finalization follows source retirement and
matching target proof. Duplicate/old messages are checked or ignored;
timeouts do not auto-thaw. Source checks the route remains fenced while
waiting. New native-route.csv cross-checks the actual source/destination IDs,
global identity and final epoch. This is still one actor and one pair;
not a match-wide directory in the LiveFederation inbox.

## 11F.4 — Actual local approach before handoff

Spawn a fresh supported vehicle one native cell (including diagonal)
away from the selected gate. Check actual owner, global route, epoch and
cell projection before issuing a normal local Move. Advance ordinary
frames until the unit reaches the gate, is resting, and registered in
occupancy. Reject a remaining queued Move for that unit. Transfer the
observed facing (not forced 64), still require full health and rookie rank.
New native-movement.csv records start/gate cell, movement frame count,
facing. The frame budget includes approach. Refuse blocked/failed paths;
there is no teleport fallback. Destination construction uses the actual
facing and verifies the narrow state after reveal and ordinary frames.

Not implemented: general pre-existing actors with damage, carried objects,
missions, relationships or arbitrary veterancy; multi-hop destination
path planning and path continuation after migration. The diagnostic is
intentionally conservative.

## 11F.5 — Non-passive foreign role and actual target damage diagnostic

Three narrow core files implement opt-in region-authority behavior:
- HouseState: a runtime-only, non-serialized foreign authority flag.
  Constructor default is false, and setter is only compiled with
  region-authority. Refuse passive, human, player-control, bot,
  defeated or nonzero-credit Houses.
- House rung: skip ordinary House body for the flagged foreign role
  (including strategy, production, teams and local house defeat update).
  Exclude foreign Houses from local defeat/alive victory scans.
- World hash: tag only true foreign role, leaving ordinary hashes unchanged.

Existing passive parking probe remains default. With --native-combat-proxy,
create the actual foreign House instead of setting MultiplayPassive.
The diagnostic assesses its role, home identity and zero wallet each loop.
After migration finalization, create a local hostile test unit beside the
admitted actor; require mutual non-alliance, submit ordinary Attack, and
observe a positive health reduction of the foreign actor within the local
budget. This proves target damage if the native diagnostic succeeds;
not attribution of the damage to a specific projectile, not combat across
the region seam. The Python collector requires native-combat.csv in this
mode, and rejects receipt identity/health mismatch. Combat is attempted
after the final receipt, with no source-side frame wait. It may fail if
the gate becomes contested or native AI changes the narrow payload; this
is an explicit diagnostic failure rather than a fabricated success.

Four-region control smoke's bounded view output now maps regional home
slots to actual global player IDs through the loaded roster. Unknown
system houses remain unassigned. Independent region stamps and local
entity keys remain intact; no per-frame global scan. Synthetic test covers
4 regions with colliding local actor IDs and 120 home-seat identities.

Not enabled in live gameplay. The foreign marker is a runtime-only
diagnostic policy, not a durable save schema. Skipping the House rung is
not proof that every independent AI or economy writer elsewhere is gated.
Global kills/credit attribution, proxy creation for general players,
authoritative alliances/fog, foreign input and cross-border combat need
real lifecycle integration and audit. Local victory is still local.
Country cost/speed are projected but exact combat/difficulty modifiers
are not replicated. No global home economy is mutated by diagnostic
foreign actions. Do not ship this prototype as a playable joint battle.

## Validation / remaining

52 federation + 3 authority Python tests pass (synthetic receipt and
tool behavior). Git diff --check passes. Rust compiler/Cargo unavailable;
no native results or performance measurement. Added Rust contract test
for the foreign role, unexecuted. No ordinary gameplay code path enabled
by default; no changes to legacy network record width.

Remaining before honest 11G playable A/B: integrate real owner-side
transaction/epoch fences and global directory into normal live ingress;
admit supported pre-existing actors and continuation, native foreign
role combat/AI/accounting audit, region-local termination/global defeat
coordination, rendering/client attach. These are not done simply because
the diagnostic stages have been numbered 11F.3–5. 11F.6 should cover
the live integration and launch path, possibly requiring more than one
increment. Reserve 11G.1 for real observed fixes, not speculative speedups.
If the global playable path isn't ready, 11G results must be labeled
independent-region throughput, not comparable equivalent gameplay.

At 11G, build once using repository's lock runner, then run:
```powershell
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
target/release/vera20k-federation.exe --migration-smoke-only
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11g-combat-native --cpus 0,1,2,3,4,5,6,7 --native-async-probe-only --native-combat-proxy --ticks 1024
```
If the combat role fails, repeat without --native-combat-proxy to isolate
the role from the authority/movement transaction. Don't treat either
as an A/B speedup. Full baseline instructions remain for 11G.

Apply 11F.3–5 combined incremental patch on 79525b6, or 11E.5-to-11F.5
on 1ae0c5b, or cumulative on abbb7a1. Never apply overlapping ranges.
