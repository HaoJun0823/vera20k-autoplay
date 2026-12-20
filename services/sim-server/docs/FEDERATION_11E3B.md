# 11E.3b — Native freeze/thaw, held construction and narrow state receipt

Parent 607c681. Extends the existing optional --native-transfer-probe,
not the normal federation frame loop or native game. All changes are in
services/sim-server and the Python harness; no core modifications.

## Native boundaries

- Techno Limbo removes logic and occupancy, stops movement, releases sight,
  broadcasts detach and removes some extension effects. It is NOT an
  arbitrary actor's lossless suspension. In this engine is_active() means
  alive and not dying, not execution eligibility. Held objects may be
  active in that narrow sense; test in_limbo, !is_live_on_map, no logic
  membership, no occupancy and no pending delete instead.
- reveal_constructed_object_at_height with EvaluateMark invokes class
  admission and normal Unlimbo, with the same native stable ID. This is
  also the existing native factory held-unit placement seam.
- construct_object_limbo_at_height creates a native object tracked by
  its local House but not admitted to the map. It consumes constructor
  RNG and ID. discard_constructed_limbo invokes the existing destructor
  and tracking removal; it applies to never-admitted constructors, not
  general active or previously revealed actors.
- Source UnInit remains destructive, never used as a rollback mechanism.
  Verify removal after the ordinary native deferred-delete drain.

## Disposable exercise

Two independent owner threads, each with its own complete SimRuntime;
same conservative interior gate search as 11E.3a.

1. Source creates a full-health rookie MTNK facing byte 64. Capture
   diagnostic local source ID, actual health, body facing byte, and
   veterancy rank. Require exact full strength and rookie, not general
   damaged/veteran actor support. Type is fixed by the diagnostic code.
2. Source calls native Limbo; verify no on-map/logic/occupancy membership;
   advance one native frame and recheck. Unlimbo the same native ID,
   verify pose, health, facing, rank and active map registration.
3. Source conceals again and sends the narrow snapshot to destination.
4. Destination constructs the same supported type in native limbo with
   the snapshot facing and its own diagnostic local House. Verify fields
   and held membership. Discard this constructor, confirm absence, then
   construct another with a new destination-local ID. Advance one frame
   and verify the second remains held. Send readiness.
5. Source checks that its held entity remains isolated, invokes UnInit,
   commits one native frame and confirms removal. Only then send a
   matching retirement receipt.
6. Destination reveals the same staged ID with EvaluateMark, commits a
   native frame and verifies live map state, type, owner binding, health,
   facing and rank.
7. Both workers join. Output native-probe.csv plus native-staging.csv.
   The second receipt cross-checks source thaw identity, discarded vs
   activated destination IDs, frame order and exact narrow payload.

Only test-local one-shot bounded channels use waits. No production
frame waits, no live mailbox transport, no shared mutable Simulation.
A failing stage discards these entire diagnostic worlds. There is no
rollback guarantee for arbitrary actors, process crashes or real gameplay.
A cell which becomes blocked causes failure rather than forced placement.

## Deliberate limitations

The source and destination belong to their respective local diagnostic
houses; original global player mapping is NOT implemented. Health/rank
are validated as constructor defaults, not hydrated; only body facing is
explicitly carried into construction and reveal. Orders, targets,
relationships, dependencies, timers, fog, loss statistics, house
accounting and arbitrary actor state are not preserved. A held unit still
participates in some native ownership accounting, and Limbo does not
reserve the cell against other gameplay. Do not advertise this as a
generic migration feature. Even successful Rust probe cannot prove
performance or cross-owner gameplay correctness.

## Validation

39 federation and 3 authority Python tests passed, including synthetic
receipt cross-checks. Cargo not installed; Rust build and runtime probe
unexecuted here. ZIP and git bundle verified. Apply incremental on
607c681 or cumulative on abbb7a1, not both.

```powershell
git am vera20k-federation-11e3b.git.patch
python -m tools.cargo_run -- test -p vera20k-authority --lib
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11e3b-native --cpus 0,1,2,3,4,5,6,7 --native-transfer-probe-only
```

The optional probe now advances two frames per loaded region, only two
30-seat maps rather than a full 120-seat benchmark. Keep native-probe.log,
native/native-probe.csv, native/native-staging.csv and
native-probe-summary.json if produced. No need to repeat 11E.3a separately.

## Next (11E.4)

Create distinct reliable bounded transfer mailboxes with nonblocking
per-neighbor receive/send at the owner safe boundary. Exercise the
existing mock transaction under independently ticking owner loops.
A live adapter must own reservation/fencing and explicit original
player/type bindings, handle abort without destructive retirement,
and decide how to admit supported actor state without changing global
native gameplay. Do not generalize Limbo to arbitrary live actors.
