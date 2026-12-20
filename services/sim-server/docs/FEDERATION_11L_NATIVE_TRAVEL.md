# 11L — strict pre-step multi-actor seam travel

Base: 9cbddaf. First source implementation of native group crossing on the
coordinated playable path, not general seamless migration. No manual build
or gameplay test requested before 11R.

## Implemented path

- Retain the original map lattice and native ownership. Each owner provides
  native terrain/occupancy-checked boot candidates along cardinal seams.
  Pair same-tangent candidates, select up to 16 deterministic gates per
  directed link, and use breadth-first routing across adjacent regions.
  Native approach movement is required, not teleportation from an arbitrary
  position. Native placement is rechecked at the moment of transfer.
- A cross-region Move for a supported human-owned vehicle becomes a
  multi-hop journey (maximum 128 concurrent journeys). Reserve distinct
  source and destination gate cells in global-ID order. Each actor approaches
  independently; same-cell contenders wait, while disjoint gates can be
  used concurrently. Approaches have a bounded frame deadline. Stop cancels
  an unfenced journey. A blocked destination restores the source and rejects
  that journey; the player may submit another route. Reservation is
  coordinator-local, not a reservation of native terrain against AI.
- Region 0's actual human HomeProfile provisions one native foreign House
  binding in other regions, not another competitor. Native ownership follows
  the actor; no replicated spending wallet. Commands are partitioned once
  per frame across regions in canonical client sequence order. Home-owned
  remote actors can receive native HouseOrder move/stop/attack commands
  locally. The HouseOrder return is not a gameplay acceptance proof;
  movement is verified by actual arrival. Remote production and cross-region
  damage remain unsupported.
- When a source reaches its gate at a committed frame, fence its global
  route for the next frame. That frame has three conditional owner barriers
  before ordinary native step:
  1. Source freeze/limbo (or decline without mutation).
  2. Destination preflight, constructed-limbo creation and activation
     (or decline if blocked before mutation).
  3. Retire source, or restore old native ID on negative admission.
  No owner advances ordinary simulation between these phases. Shared
  coordinator exchanges metadata only; no mutable native world escapes an
  owner. Fail closed on unknown outcomes. Shared 11J cancellation wakes
  waiters on error/unwind, including phase waiters.
- After native step the old source must actually be deleted from the store
  and LogicVector. Finalize the existing identity transaction before
  consuming lifecycle changes, preserving its global ID and increasing
  routing epoch. A blocked handoff retains old native ID, advances epoch
  and terminates the journey. Destination birth reconciles as the existing
  actor, not a second global actor. Repeat hops until target region, then
  issue ordinary final movement. Final-leg completion in journey scheduling
  means native move issued, not proof of reaching the final target cell.
- One supported stock medium-tank type (existing probe profile MTNK),
  including damaged health and exact veterancy record, body facing. A narrow
  region-authority-only native setter initializes health, estimated health
  and veterancy of an isolated constructed unit before reveal. Reject
  known incompatible active statuses/graphs (ammo, passengers, cloak,
  shield, invulnerability, EMP, parasite, attack target, cooldown,
  attached effects, tether, bridge/warp/offline). This is not a universal
  serializer. Native reveal checks identity, health, facing, veterancy,
  map/occupancy and LogicVector membership.
- Ordinary frames do not pay three additional phase fences. Strict sync
  CSVs now include phase waits as well as final fence wait; playable audit
  adds successful crossings and journey rejections. Old serial/parallel
  and diagnostic modes retain prior interfaces and logic.

## Remaining limitations / closure for 11L

Physical regional LocalSize guards still exist. This is an explicit
gate/portal bridge across short native guard strips on supported flat maps,
not seamless arbitrary terrain or true continuous subcell traversal.
Real pathability and visual checks are required. The current static graph
does not dynamically find alternative gates after blockage. Crossings are
bounded, but there is no group formation placement algorithm, true ground
footprint reservation against native AI, or native highway path-cost
routing. The source approaches a gate using ordinary movement; remaining
world target is retained by the coordinator. The payload does not preserve
all turret/locomotor state, arbitrary ongoing missions, targets, teams,
effects or references. Unsupported types are refused, not silently
transformed. Deploy/undeploy identity continuity is separate work.

Only the actual human home player gets foreign House bindings and explicit
cross-region travel. Native AI teams cannot yet automatically plan
cross-region routes; do not count 119 AI as globally interacting factions
solely because the roster exists. Broader supported actor state, AI
ownership/migration, continuous terrain seams and native validation need
11L follow-up before calling this a complete playable world. 11M combat
must use the same phase/ownership contract rather than adding a second
mutation path. Global match outcomes, ledger and fog are later milestones.

## Evidence / validation

Existing federation Python tests 83/83 and authority Python tests 3/3
passed; Git diff check passed. Added Rust tests for conditional pre-step
phase fences (no early public frame), route graph, separate multi-actor
gate reservations, identity preservation for concurrent successful
handoffs, source rollback and stale epoch rejection. These new tests
are not compiled/run here: cargo/rustc absent. Native limbo reconstruction
of damaged/veteran MTNK, blocked-entry behavior, proxy roles and target
continuation unverified on retail assets. No performance improvement or
actual migrated game unit count claimed until a real run.

Keep 11R as the consolidated performance-first test gate, then native play
after review. No extra per-round user tests requested.
