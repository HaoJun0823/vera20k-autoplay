# 11F.1 — Global identity, binding and route fence

Parent 14b17cf. New coordinator-side identity contract, with startup
validation of real home-seat mappings in LiveFederation. No native
simulation changes, no legacy protocol width change, no permanent
per-entity work in ordinary game frames.

## What changed

- Explicit immutable (region, global player) -> native House mapping.
  Validate known home seats and unique region-local House names/slots.
  Extra proxy bindings must be supplied by a future trusted provisioning
  path, never implicitly reuse an existing local/AI House. Current
  LiveFederation checks actual loaded home seats only, no proxies created.
- A global tracked unit identity consists of match ID, birth region,
  monotonic birth serial. Native local ID can match numerically across
  regions; reverse key (region, native ID) prevents aliasing. Removing
  an actor frees its reverse key, never reuses global birth identity.
- Directory retains only explicitly registered tracked actors with a
  capacity bound. Region migration is cardinal and requires a destination
  player binding. Begin fences commands; stage reserves destination
  native ID; matching activation receipt advances ownership transaction;
  finalize needs matching source retirement and destination identity.
- A rollback must explicitly prove target was rejected/discarded and
  original source restored. Activation is irreversible. No timeout
  auto-thaw. Ownership routing generation increments on both finalization
  and rollback; stale commands cannot route via this contract.
- Directory move routing validates exact world cell and only current
  owner's region. Cross-region motion must be explicitly planned and
  executed by subsequent worker logic. No arbitrary client native IDs.

All records/receipts are trusted in-process inputs, not an authentication
protocol. Owner runtime will have to validate the actual native House,
identity, and epoch of queued intents at execution, not merely directory
submission. This is not wired into normal Intent, native async handoff,
production migration or view refresh. The global directory is intended
to be coordinator-owned and update only on relevant actor lifecycle
events; never scan all Simulation entities every frame.

## Important gate: native House provisioning

Current fixture has 30 distinct home players per native region. A player
from region A cannot appear in B under a different existing player's
House. A dedicated foreign proxy House must represent that global player
in B, with no independent AI/economy authority. Native House capacity,
alliances, targeting, fog, triggers and ownership accounting need audit.
Do not simply instantiate 120 fully active AI Houses in every region;
that may erase the performance gain. No proxy is claimed to exist today.
If an engine change is necessary, isolate a narrow provisioning/ownership
seam behind opt-in authority mode; reassess upstream cost before expanding.

## Validation

46 federation + 3 authority Python tests pass (including receipt parser).
Cargo absent in this environment: Rust tests/build and 11E.6 native
async run still unverified. Added four Rust identity contract smoke cases:
missing proxy and diagonal refusal; commit/round-trip, local ID conflict
and fenced epochs; explicit rejection, stale transaction and birth ID reuse;
binding collision. Run without retail assets using existing
--migration-smoke-only. Combined --control-smoke writes identity-smoke.csv
and Python checks it; ordinary perf mode unchanged.

Apply incremental patch on 14b17cf, or cumulative on abbb7a1, not both.
If user is still on 1ae0c5b, apply 11E.6 first or use the included
11E.5-to-11F.1 incremental patch (contains compile fix + both advances).

Recommended one combined release build:
```powershell
git am vera20k-federation-11f1.git.patch
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
target/release/vera20k-federation.exe --migration-smoke-only
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11f1-native --cpus 0,1,2,3,4,5,6,7 --native-async-probe-only
```
Last command remains the disposable native async probe, not testing
global gameplay routing. Retain output/log if failure. Do not repeat
full 120-seat perf yet.

## Remaining milestones (estimate, not guarantee)

Offline 120-seat useful joint battlefield:
1. V0: compile + actual 11E.6 native async diagnostics. Fix observed issues.
2. 11F.2: verified dedicated native proxy House provisioning, global
   player/economy authority and alliance attribution. Highest uncertainty.
3. 11F.3: connect directory and bounded native transaction to owner-safe
   committed frame boundaries; actual epoch checks for queued intents,
   gate occupancy/rollback and entity death. No ordinary Simulation rewrite.
4. 11F.4: real existing unsupported/eligible actor classification and
   moving supported unit, local gate path/arrival, restore on rejection,
   reissue path after migration, field hydration (health, facing, etc.).
5. 11F.5: four-region playable command/projection integration, border
   visibility/combat policy, supported AI crossing; no independent battles
   disguised as one battlefield. Player accounting remains coherent.
6. 11F.6: optional local server launch and client attach/game input/render
   lifecycle. Keep normal precise skirmish untouched.
7. 11G: 8 logical CPU A/B benchmark with comparable map, AI and object
   counts; p50/p95/p99 native tick, frame stalls, resident memory and
   correctness; tune worker/region balance and verify benefits over baseline.

Approx 6–9 implementation rounds after V0 if native proxy House and
lifecycle seams suffice; extra correction rounds likely if not.
Performance benefit cannot be promised: concentrated battles in one
region, duplicated AI/global services, memory pressure and shared Rayon
pool can limit speedup. Define meaningful gain in sustained throughput
and worst frame latency relative to monolithic equivalent load before
claiming success.

Dedicated 24-hour multiplayer / sandbox beyond offline objective:
wire/session authentication and transport, authoritative global state
and reconnect/resync, durable journal/checkpoint and restart recovery,
interest management and world streaming/dynamic region scheduling,
cross-region combat/trigger semantics, anti-abuse and load testing.
Estimate additional 5–9 substantial rounds for initial dedicated
prototype after offline MVP, longer for production persistence and
hundreds of real players. Infinite map and 1024 concurrent players
are not supported or measured today.
