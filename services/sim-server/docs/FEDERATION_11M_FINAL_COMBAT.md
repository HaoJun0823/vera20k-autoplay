# 11M Final — native combat continuity and owner-authoritative credit

Status: source milestone for the first playable, pursuit-based federation
profile. 11M.1/.2 area/terminal transport is retained. The larger direct-fire
and continuous cross-owner flight gate in the original roadmap remains
open; it is not certified or replaced by simulated damage. Progress into
11N is recommended for the first 120-seat prototype, with these limitations
explicit in the eventual experimental acceptance report.

## Continuous combat and rendezvous

A cross-owner Attack retains its global target identity after the initial
native attack order, rather than forgetting it as soon as both units share a
simulation. A same-owner pair receives one native Attack per native identity
pair, not one each frame. If the target moves to another owner, queue a new
native journey and attack at its current identity; reject death/capture,
stale native orders and failed native command admission. An engaged watch is
bounded (4,096 frames), releases without interrupting ordinary native combat
on expiry, and can be superseded by a new player order. This is not a global
native mission mirror: ordinary same-region Attack commands remain unchanged.

When two seam pursuits target each other, the lower GlobalId is the
rendezvous anchor. Cancel its outstanding journey before allocating gate
approaches; the peer travels to the anchor and both owners issue native
Attack after co-location. This removes a deterministic pursuit ping-pong
case; no claim of all group-pathing or strategic AI behavior. AI's ordinary
travel proposals cannot preempt protected pursuits. Native retreat/death,
blocked gates, active projectiles and the original per-hop deadline still
apply. No extra synchronization phase.

## Native kill credit for remote splash

The 11M.1 receiver already routes real AP/HE area records at F+1. Native
RecordKill books the receiver's local House/loss stats; a remote source uses
the native House-source branch and has no local actor to promote. 11M Final
uses that actual callback, not disappearance/HP estimates, to export the
same native kill points and correct stock victim-House Cost_Of divisor for
a known trainable tank source. The receiver scope is armed only for an
original clipped area entity record, matching source house/warhead and
absent local attacker; only an exact-zero settled terminal callback can
produce an award. Consume the victim once and close the scope before
deferred tail effects. Do not fabricate a source entity. Do not pay remote
XP if the originating unit is already truly present locally (native XP
applies).

The source profile is restricted to MTNK/HTNK/LTNK/TNKD/APOC; no Ares,
Phobos, Kratos or NPatch-specific redirection. This follows existing
native veterancy arithmetic and current source unit rank promotion. No
support for passengers, arbitrary special weapons, source type changes,
or source-actor resurrection. Source missing at original impact commit
does not acquire fabricated identity or XP. Capture/death before credit
delivery skips the award. House score aggregation is an 11N ledger
obligation; the remote House's native statistics are not paid a second time.

The coordinator binds each award to the exact original impact key, receiver
region and ordinal. A native F+1 kill receipt queues F+2 XP. After the existing
handoff phases of F+2, resolve the global source's current native key and
player, then apply on its own worker before ordinary simulation. No second
simulation call, cross-worker entity reference, or new barrier. Bounded
8,192 awards, ordered receipts, reject missing/duplicate/invalid attribution.
At commit:
  credit_queued = credit_applied + credit_skipped + credit_pending
Final finite runs may retain the pending suffix. Applied is an admitted
native award (possibly capped), not a measured rank transition.

## Audit additions

playable-audit.csv appends:
- credit_queued, credit_applied, credit_skipped, credit_pending
- combat_rendezvous, combat_resumed

Existing impact and travel metrics retain their meaning. No performance
claim from these counters alone.

## Deferred direct fire work (original 11M gate NOT met)

Native FireSubject resolves real local TargetKind and GetFireError's queries,
and FireAt/ShotHead/FirePlan/flight each share that target's real local
identity. A translated adjacent tile coordinate does not identify a valid
native CellClass in the source allocation. Turning it into DummyCell or
injecting Direct bypasses fire legality, can alias an unrelated actor or
cell, and loses terrain/target semantics. Likewise copying the source Bullet
to another runtime would require native unique IDs, owner/target expiry
listeners, all payload interned handles, display/logic membership, timers,
trails and collision authority to be translated. A real flight adapter and
read-only target admission remain a separately gated extension. A shared
read-only terrain halo (with a single ownership geometry distinct from
native allocation) is a plausible design to evaluate, not an implemented
feature.

For initial playable validation, use the native-pursuit/real local combat
profile with 11M.1/.2 splash/terminal transport, no silent remote damage
substitute. Adjacent direct entity fire, cross-owner terrain collision and
flight transfer, full special warheads and unrestricted migration under
continuous fire remain unsupported. Do not claim strict monolithic combat
parity; real playable evaluation still needs 11R. The original 11M gate
remains open even when 11N development starts.

## Validation

Python federation regressions 83/83, authority regressions 3/3; diff check
and 32-column audit schema checked. Added Rust cases for mutually pursuing
AI combatants, re-pursuit after target transfer, native remote award and
exact global-ID routed credit (including missing/duplicate acknowledgments).
Rust toolchain not installed here, tests not compiled or executed. Existing
retail fixture tests skip when assets absent. No demonstrated gameplay or
performance result this turn. Consolidate native build/tests and 120-seat
8-logical-CPU validation at 11R as agreed; no extra manual tests requested.

Next development: 11N one-writer home player ledger, foreign proxy economics,
global alliances/fog, global defeat, and strategic AI. Do not let a foreign
House's local defeat or local economy masquerade as global truth.
