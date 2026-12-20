# 11F.6 — Live joint owner ingress (experimental)

Base: 11F.5 (8d1c13a). Optional standalone authority binary, not a
replacement for the ordinary multiplayer or offline Simulation. 11G is
the consolidated real-device validation; no interim retail test required.

## What changed

Each native region is a complete persistent skirmish with its own
Simulation, AuthorityHost, OS owner thread, periodic local economy and
bounded view publisher. One optional frame-boundary pump handles trusted
joint-control requests on that same owner. All regions are launched
through the ordinary host driver, not through disposable probe loops.
One startup gate, no recurring common frame barrier. Each owner runs
ordinary frames even when no command arrives or its receipt channel is
full. No global Simulation mutation, no new legacy network packets.

The coordinator has the actual home-seat roster (4 * 30 = 120 in the
fixture), one process-local session for player zero, and one tracked
fixture actor. Only one foreign House for player zero is created per
other region; proxies are not counted as extra home players. They use the
11F.5 opt-in foreign role rather than passive immunity. Native House owns
its own wallet; home-wallet observation does not authorize foreign
spending. Indexed viewport plumbing is present but not a player-visible
or authenticated renderer. Native proxy actors are not fully represented
in the home-only view mapping yet.

Semantic move (global actor ID + epoch + world cell) resolves to a local
owner. For a cardinal seam, source actually moves to an interior gate;
then the source is hidden and fenced, destination creates a hidden
candidate with narrow native payload, activates, source retires, and
destination finalizes before an incremented lease is installed. The
same global actor ID then routes movement to a destination-native
receiver. No nested frame advance in the pump. Both ingress and egress
have capacity one per owner; full receipts are retained, with at most
one action/check/send per regular host boundary. Owner execution checks
epoch, identity, binding, native ownership, occupancy, and payload.
Rejected stage/activation may roll back only with explicit negative
evidence, advancing the epoch even on rollback. Unknown outcome,
timeout, unsupported state or invariant violation fail closed and stop
the set; no speculative dual activation or restart. This is not fault
tolerant persisted server state. Startup and teardown still join the
native owners; shutdown cannot rescue a hung native frame.

Current scope deliberately small: one explicitly seeded, full-health,
rookie stock vehicle for home player zero. Its movement is through the
native HouseOrder receiver, not a coordinate teleport. Cross-region
routing is at most one cardinal seam per request. The coordinator handles
one command at a time; it can wait up to 120 seconds for each receipt,
but no region waits on another region or on a client. No global AI
migration, arbitrary existing actors, replicated per-player teams,
selection/groups, ongoing missions, cross-border shots, fog, global
defeat, stat/economy attribution, persistence, reconnect protocol or
graphical client. Source gate is not reserved against ordinary AI while
frozen: a contested restore fails closed. Foreign House/movement
semantics have not yet been verified on a running retail instance.
The same narrow prototype can fail if native pathing, combat or match
termination changes the fixture before commit. This is a correctness
diagnostic, not a full 120-player unified match.

## 11G build and evidence

Run the following only at the consolidated test stage (adjust the
retail path and logical CPU IDs). The service build remains separate.

```powershell
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
target/release/vera20k-federation.exe --migration-smoke-only
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11g-joint --cpus 0,1,2,3,4,5,6,7 --workers 3 --joint-live-smoke-only
```

This starts four owners, 29 native computer seats each plus four active
local home seats; only global seat zero attaches to joint console.
The runner records exact map/executable hashes and eight CPU affinity.
The fixture must cross, move to a different native cell inside the
destination, and cross back with unchanged global identity and health;
old epochs and detached session must be refused. All owners must
report Requested stop with nonzero committed frames. Outputs:
joint-live.log, joint/joint-roster.csv, joint/joint-route.csv,
joint/joint-regions.csv, inputs.json and joint-live-summary.json.
Keep failed outputs too. A failure is not unexpected in first real build;
send the full log and use 11G.1 for observed compilation/runtime fixes.

Interactive local launch (not a renderer; supply the four verified map
paths from layout.json in region order):

```powershell
target/release/vera20k-federation.exe --ra2-dir "E:/RA2" --out joint-console --grid 2x2 --tile-size 250 --workers 3 --computers 29 --map REGION0 --map REGION1 --map REGION2 --map REGION3 --joint-local
```

Use the actual tile-size from layout.json (250 for the bundled layout).
Console commands: seed PEER, move U V, status, quit. EOF stops service.
For four owners, three shared pool workers plus the coordinator fit the
eight-thread runnable budget more closely; the benchmark defaults
to four pool workers and pins CPU affinity (nine possible software
threads including coordinator, not nine hardware CPUs). The joint mode
ignores --ticks because it is unbounded and stops on explicit shutdown.
The CLI is local and trusted; do not expose it as a network service.
Do not compare its paced smoke time or aggregate committed frames with
the monolithic unpaced benchmark. Existing 11G independent-world
perf comparisons remain available but must be labeled non-equivalent.

## Verification and outstanding work

59 federation + 3 authority Python tests passed, including synthetic
receipt validation; git diff --check passed. Two new Rust host-boundary
tests added, but compiler/Cargo not installed in this workspace:
no Rust compile, native execution, measured speedup or equivalence claim.

Next: 11G/11G.1 compile and validate live fixture; then expand the
coordinator to bounded multi-actor concurrent transactions, real
actor admission with state/lifecycle coverage, global home-player
events/identity, and client view/commands. Region topology and
simulation owner model remain the same. Only a playable equivalent
workload with the legacy 120-seat route can establish improvement.
