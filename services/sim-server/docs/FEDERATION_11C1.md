# 11C.1 — Live local federation control plane

Parent: 7d2d63da41bad16b6ac3d23a5f2c33dce5a0961d (11B.2).

## Implemented

The benchmark path remains available and uses passive local seats, no
control plane, as before. The new live path is opt-in and uses active
native local Houses, one per region. All actual complete SimRuntime
instances remain owned by named persistent OS threads. Loading and binding
occurs on those owners, with a one-time startup handshake. The coordinator
receives bounded LocalClient endpoints and actual native House names in
launch order, then releases every owner. It can instead prepare first,
queue commands, then call start; this is not a per-frame synchronization.

- Coordinator holds global seat IDs and region-scoped native House names.
  AI seats are listed but cannot attach. Separate local seats in four
  regions are **four different players**, not one player spanning the world.
  House interned IDs remain local to their own runtime. Source start/waypoint
  identity from the map compiler is **not** the actual randomized spawn
  assignment; do not conflate the two.
- Presence Offline / Attached / Computer / RegionStopped. A trusted
  in-process client receives an opaque per-attachment session capability.
  Detach invalidates old capabilities, including clones; reconnect creates
  a new one. A token from another coordinator is rejected. This is not
  login/password authentication, a public network interface, or persistent
  account identity.
- Only three semantic intents are exposed: stop, deploy, move to a global
  isometric cell. Both actor region and destination region must match the
  bound seat. Native IDs are scoped by (region, stable ID), not transferable
  entity identities. Global destination transforms back to an exact native
  cell; edge holes, foreign regions, invalid targets are refused. The owner
  also rejects native playfield guards for Move.
- Coordinator uses existing bounded nonblocking ingress (1024 entries
  per owner, 128 drained per committed frame). Queue full or stopped owner
  is explicit, does not stall other regions. The owner pins the initial
  local House and rechecks current House, actual live entity ownership
  and native admission before creating the ordinary command envelope.
  No arbitrary command record, caller-controlled House ID or tick crosses
  the coordinator. Old non-federated authority path remains unchanged.
- Ok from try_submit means queued, not guaranteed accepted or applied.
  Already queued commands are not revoked by detach. Native dispatch
  remains authoritative and may subsequently reject or delay an intent.
  No per-command completion acknowledgement yet.
- Owners can run bounded or paced unbounded until native match end,
  error or explicit stop. The main coordinator can read existing compact
  region projections, poll presence and submit without joining a frame.
  Explicit request_stop followed by wait joins all workers. Dropping a
  started coordinator requests stop without blocking on an in-flight frame;
  prepared but unstarted owners are cancelled and joined. No crash restart,
  save/restore, persistent match rotation or 24-hour reliability claim.

No core Simulation, rules, protocol, renderer or upstream dependencies were
modified. The strict owner check is opt-in in the existing experimental
host. No extra tick scan or per-entity synchronization was introduced.

## Offline real-runtime smoke entry

On top of 11B.2 apply the incremental patch; on 10B fix use the cumulative
patch instead. Only one new build of the experimental executable required:

```powershell
git am vera20k-federation-11c1.git.patch
python -m tools.cargo_run -- test -p vera20k-authority --lib
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11c1-smoke --cpus 0,1,2,3,4,5,6,7 --control-smoke-only
```

Use actual binary path from cargo_run, actual eight logical CPU IDs; Linux
omit .exe. The archive includes the existing compiled 11B.2 maps/layout.
The wrapper verifies layout hashes and CPU affinity, runs only this test,
default 60 paced committed frames per owner, no long serial/parallel run.

Before releasing the owner gates:
1. Verify offline presence and AI seat cannot attach.
2. Attach active local seats in region 0 and 1; queue a cross-region actor
   command, must refuse it at coordinator.
3. Detach/reconnect region 0; old handle must refuse.
4. Queue exactly one Stop on a real local starter in region 0. Queue a
   deliberate forged region-local entity identity in region 1 pointing at
   a foreign initial entity; must reach the owner but be refused there.
5. Detach all local seats. Release owners; every owner must independently
   commit the full 60 frames with no client messages or acknowledgements.
   Region 0 must report exactly 1 native owner admission / 0 rejections;
   region 1 exactly 0 admissions / 1 rejection; other regions 0/0.
6. Python checks actual native House roster, all counters and completion.
   Return control-summary.json, control.log and control/*.csv.

The smoke proves owner ingress admission and detached progression if it
passes on a real installation; Stop admission is not proof of an actor's
subsequent movement/combat outcome. Move/Deploy are routed through ordinary
admission, but actual gameplay effects are not tested in this smoke.
The diagnostic foreign initial ID is exposed only in this trusted in-process
prototype; it must never be included in a remote client view.

## Validation and next step

18 Python unit tests passed (3 new control report checks and 15 prior tests).
Rust focused test command was attempted through tools.cargo_run; Cargo
executable absent. Added Rust tests for capability revocation, foreign
region ID aliasing, exact movement coordinate conversion and startup
metadata/gate cancellation, not executed here. No Rust compilation or
retail-runtime smoke results claimed. No upstream push/PR.

11C.2 should start from coordinator-owned presence metadata and explicit
player identity bindings; evaluate actual local House credit reads/writes
before deciding how to share economy. Don't duplicate mutable House state
or perform synchronous cross-thread calls on entity updates. Region ownership
transfer, shared economy, global alliances/triggers, remote networking and
live viewport remain later increments.
