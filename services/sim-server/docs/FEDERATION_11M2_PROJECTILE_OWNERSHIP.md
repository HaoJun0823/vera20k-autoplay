# 11M.2 — Native projectile ownership and terminal boundary effects

Status: implemented safety/terminal-transport subset; **not direct remote
object fire or complete cross-owner flight**. Optional federation path only.
Ordinary local attacks and unmodified native sessions keep their previous
behavior. No client protocol widening, central simulation, or extra per-frame
synchronization phase.

## What changed

### Keep a live native projectile's object references intact during travel

A native Bullet retains its local source and/or target identity. Concealing
or retiring an actor solely for a regional handoff must not artificially
expire these references. Reuse the existing incremental pointer-expiry
index (`ExpiryListeners::projectiles_reached_by`), rather than maintaining
a second projectile cache or scanning every projectile every frame.

- Only check at a real arrived non-final gate, on the owning simulation.
  The pointer index also tracks awaited-anim names; stable native object
  IDs are unique, so a conservative nonempty result prevents migration.
- Return a `ProjectilePending` approach receipt. Keep the same global ID,
  native ID, route epoch, gate reservation and original journey deadline.
  Do not begin a transfer or take the three handoff barriers on account
  of this wait. All native worlds continue their ordinary frame work,
  including the actor, its attacker and the live bullet.
- After the last reference retires, recheck physical arrival; a dead,
  displaced or captured actor is subject to ordinary journey validation.
- Freeze also revalidates the reference index before limbo as a defensive
  check. An unexpected late reference declines the existing transfer
  before mutation. Existing destination refusal/rollback remains unchanged.
- A sustained stream of projectiles can keep a travelling actor at a gate
  until the original 1,024-frame per-hop deadline. This conservative
  limitation is intentional, not a permanent solution for mobile combat.
  No health, timer, or projectile is restored from a synthetic snapshot.

### Admit a narrowly proven terminal effect whose center belongs to a peer

11M.1 restricted the center of an exported AP/HE blast to the source tile.
11M.2 also permits an adjacent foreign center, subject to all existing
ground warhead restrictions and additional proof:

- Registered native Bullet in the emitting simulation's LogicVector.
- Straight, unguided, non-tracking projectile with an installed weapon,
  real Entity/Cell target, launch origin and captured aim in source tile.
- Actual native Fuse detonation with matching stored source, target and
  position. No collision against artificial padding, missing target,
  immediate synthetic shot or DummyCell may authorize a foreign center.
- Tight near-seam envelope; each crossed edge must have a neighbour.
  Outer world exits, distant centers and nonexistent diagonal neighbours
  are rejected. Coordinates stay signed and are never clamped.

The existing native source detonation remains authoritative for its own
receivers. The coordinator independently checks geometry and translates
the terminal note to each overlapping peer, including the center owner.
Only the destination's native clipped ground receiver runs there.
Stable-ID exclusions, bounded packet caps, deterministic ordering and
exact F+1 receipt conservation are unchanged. No second Bullet is
created and no flight is executed twice. A remote center does not imply
that any native round can actually reach it on current guard-padded maps;
real collision behavior needs testing. This is not cross-owner terrain
collision, remote target locking, or a general flight-handoff mechanism.

### Audit

Two trailing columns in playable-audit.csv:

- `travel_projectile_wait_frames`: sum of gate-arrived actor-frame waits,
  not wall-clock time, number of bullets or global frame stalls.
- `impact_foreign_centers`: admitted terminal notes centered outside the
  emitting tile, not remote hits or new projectile count. Existing
  impact_routed/delivered/pending and receiver counters govern delivery.

## Why not use a remote actor ID in FireAt?

The engine's `FireSubject` builds native fire legality from live local
objects. `FireVisit::Direct` assumes a mission already admitted the exact
target and weapon; `direct_shot` and `emit_admitted_fire` dereference real
native target/object/terrain state and many downstream actions. An
out-of-allocation CellClass can resolve to the shared DummyCell; a remote
native ID can alias an unrelated local object. Neither is an admissible
remote target. Calling Direct with an invented local target would bypass
normal GetFireError, cooldown/weapon and LOS rules.

Next: isolate the read-only target facts and native range/fire-admission
branch for a very narrow stock tank weapon, with stamped global target
identity/epoch, owner, real coordinate, ground/visibility facts, and
explicit rejection for special effects. Only if that can feed real native
weapon emission without pretending a local pointer exists should an
opt-in remote fire path be enabled. The terminal owner and the flight
owner must be unique, and any actual flight crossing must use the
destination's terrain collision and target authority. Reuse local FireAt
and its effects; do not replace them with coordinator damage. Until then,
11M pursuit remains the supported remote Attack path. 11N's shared
player/AI/fog/defeat rules remain separate.

## Validation

- Existing Python federation regressions: 83 passed; authority: 3 passed.
- Added Rust cases for incremental source/target reference index retirement,
  unfenced wait/resume and epoch preservation, missing/forbidden terminal
  evidence, adjacent/outer-map geometry and exact foreign packet receipt.
- CSV schema mechanically checked: 26 matching headers/format fields/values.
- Rust cargo/rustc unavailable in this environment. New Rust tests and
  existing native retail fixtures have not been compiled or run. The
  synthetic projectile/receipt tests are not evidence of actual gameplay,
  real cross-border hits or accelerated performance.
- Keep the consolidated 11R validation: build and compare 120-seat 8
  logical CPU runs, inspect audit counters, then exercise a native client
  session after results are reviewed. Add a gate test with a live incoming
  and outgoing round, a sustained-fire timeout, and a real foreign fuse
  if retail rules/terrain can produce it.
