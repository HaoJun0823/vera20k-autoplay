# 11M — committed boundary contacts and native combat pursuit

Base: 33b13db. First combat integration slice, not the complete cross-seam
projectile milestone. This implements attack across region ownership via
native movement and native combat after joining the target's owner. It
does not fire a weapon across two simulations while both actors stay on
opposite sides. No native Rust build or real gameplay verification yet.

## What executes

- The opt-in trusted client Attack can reference a competitive enemy in a
  different connected region, for one of the five supported tank profiles.
  At the admitted global frame, store attacker and target GlobalIds and
  expected player ownership, not another simulation's native pointer/ID.
  The original 11L travel system moves the attacker into the target's
  region using real gate approaches and transactional native migration.
  The endpoint is a **region**, not the occupied enemy cell; ordinary native
  Attack does the remaining approach, range check, firing and damage.
- Follow the target's committed directory route when it moves. A busy
  identity cannot be routed while its handoff is fenced. If a target
  changes region, replan the journey (bounded global deadline). Capture or
  loss of target, loss of attacker ownership, failed journey or timeout
  cancels the engagement; stop the old attacker when it is still owned.
  Explicit player Stop cancels the same pursuit. An engagement dispatches
  a single native Attack once both actors have the same region; verify
  native target owner, live state and local alliance before dispatch.
  No global IDs are passed as engine object IDs. An ordinary native Attack
  is not reissued every frame; if the target later migrates, the native
  target expires as usual. Persistent post-dispatch tracking is future work.
- Bounded owner-local boundary halos every 16 strict frames: use native
  cell-list occupancy within three native cells of the actual selected
  crossing gates, deduplicate objects, cap at 4,096 member visits and 256
  rows per owner. Global commit verifies all native halos are present for
  the same frame. Partial halos cannot initiate contacts. No world-wide
  actor scan, no extra inter-worker phase fences, no map copies. Halos are
  internal server inputs, not an authorized fog/client visibility API.
- A small explicit FFA contact policy consumes those halos: at most one
  free native AI tank per region per sample, a hostile competitive target
  in the cardinal neighbour within min(native sight, six cells) geometric
  distance. Require resting Guard, no live Team or unsafe transfer state;
  no proxy-owned source units and no forced expedition from arbitrary
  distant AI bases. Choose deterministically by distance/global IDs and
  queue in global-ID order. Both directions can propose at the same
  commit. Actual native alliance/target check at dispatch. The playable
  loader currently uses no teams; remote fog, global alliances and general
  strategic planning belong to 11N. A proximity observation is not a
  full native range/LOS calculation. Depending on the physical guard gaps,
  this narrow policy may generate few or zero encounters.
- Extend the existing HouseOrder adapter for trusted owner-local Stop,
  Move and Attack only. Client still cannot command a different faction.
  Native weapon, armor, projectile, area damage, death and local scores
  are unchanged: no second damage formula or attack proxy.
- Added exact signed lepton translation between native region origins,
  retaining subcell offsets and z; this is coordinate algebra only, not
  native placement or permission to apply an out-of-map detonation.

## Evidence in playable-audit.csv

Counters are visible at the committed frame:
- combat_started, combat_ai_started: admitted pursuit starts (including AI).
- combat_cancelled: pursuits terminated before attack dispatch.
- combat_dispatched, combat_refused: owner adapter dispatch/refusal.
- combat_latched: after a native step the attacker holds the actual
  destination native entity as AttackTarget. This is stronger than an
  ingress receipt, but is still not proof of a shot or damage. An attack
  that killed/lost its target within that step can also lack a latch.
- halo_partial: samples that reached the capture cap.

## Required 11M.1 continuation: actual fire across the seam

Do not mark 11M's original projectile gate complete. In particular a unit
on either side cannot shoot directly at the other one, and nearby native
projectiles and explosions do not cross the cut. Source-side projectiles
whose target migrates can lose their native reference; no shot continuity,
cross-border splash, kill credit, air/special weapon or team transfer
equivalence has been established.

The canonical native receiver seam is
`src/sim/combat/world_receiver.rs::apply_area_damage_in_run` (shared entry,
including nested area calls; an external-only detonate wrapper misses
native paths). Native projectile flight/impact must also be examined:
`fire_weapon_now` expects a real local target and `GetFireError` admission,
not a global target or unauthenticated raw hit. Do not construct a second
living target actor or let the coordinator decide weapon damage.

Next incremental design:
1. Define stable shot/impact identities (origin owner + frame + ordinal),
   source type/rules identity, global attacker/target/player IDs, epoch,
   lepton coordinate and native projectile state. Distinguish authoritative
   impact position from snapshots. Capture native emission only after real
   fire admission; one projectile has one owner. Do not manufacture periodic
   damage packets from border distance.
2. Translate the projectile/impact geometry with the signed lepton transform.
   Test clipping to the actual region playfield and native collector when
   an impact center lies outside the receiving diamond; never clamp a
   remote explosion to an arbitrary edge cell. Define source/target
   lifetime ordering versus actor handoff and owner-authoritative credit.
3. Apply only reviewed native receiver operations in a deterministic
   boundary phase with explicit receipts and deduplication. Split covered
   region ownership, not damage calculation; each local receiver is visited
   once, including an impact straddling two or four regions. Recursive
   splash/crit/radiation/terrain reactions must not re-export the same
   logical impact. Source House identity must not be another wallet.
4. Keep ordinary local fire and default skirmish unmodified. Start with a
   narrow supported stock direct ground weapon + tested area impact,
   reject unsupported graphs rather than silently dropping their effects.
   Native equal-input, blocked fire, mutual hit, near-seam death/transfer
   and deterministic scheduling tests are mandatory before enabling direct
   seam fire. Bound the number of additional phases to actual required
   dependencies; no per-entity remote mutex or chatty synchronous RPC.

The later global 11N ledger/fog and 11O native client must not assume these
missing projectile semantics already exist. Retain 11R consolidated
performance-first and native client testing. If implementing the direct-fire
hook requires copying core combat machinery, pause and narrow the adapter
instead of carrying a permanent parallel combat fork.

## Validation

83 federation and 3 authority Python regressions passed. Git diff check
passed. Added synthetic Rust tests for cross-owner Attack routing, fencing
and dispatch once, target capture/ownership cancellation, target migration
and native-ID rebinding, mutual AI contact, incomplete halo rejection,
committed counters and signed geometry translation. Rust toolchain absent:
these tests are not compiled/run. No performance gains, combat damage,
AI interoperability or playable equivalence claimed from source inspection.
