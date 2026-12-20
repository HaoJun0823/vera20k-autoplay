# 11L.1 — bounded tank profiles, gate retries and owner-aware journeys

Base: 75264ed. Source implementation, not a native gameplay certification.
The original strict 11J frame contract and 11L three-phase handoff remain
unchanged: no ordinary simulation step between freeze, admission and
retirement/restore. No new barriers on ordinary frames.

## Changes

- Travel now carries the authoritative global player through each handoff
  instead of assuming player zero. Source and destination resolve their own
  native House ID. The global directory still fences mutations and increments
  the route epoch on success or rollback.
- Boot records a small immutable country/side/tech profile for each
  competitive House. Existing human proxies retain the 11L path. Other
  players get a native foreign House only when an approach reserves a gate
  into a region lacking that player's binding. The native owner provisions
  and verifies it; sorted receipts register the binding before the global
  commit fences any actor. No replicated credits, AI engine or competitive
  seat for a proxy; no all-player/all-region proxy matrix at boot. Proxies
  persist for the match (reuse on later journeys).
- Trusted server-side `Book::propose_ai_journey` accepts per-owner native ID
  and world target for an existing computer seat, with owner/epoch checks,
  per-region proposal limit and deterministic global-ID queue ordering.
  A successful proposal is not a successful move; the global journey cap
  still applies. Native movement uses the same HouseOrder adapter. Native
  free-unit eligibility is checked before an AI approach and at freeze; local
  teams, tags, mind control, capture controllers, links and incompatible
  statuses cannot be silently discarded.
- The bounded stock tank adapter now recognizes MTNK, HTNK, LTNK, TNKD and
  APOC, checking vehicle category and matching strength at destination.
  Payload carries explicit type, health, body facing, veterancy and native
  object/control group values. Reconstruction remains feature-gated on a
  constructed isolated vehicle. Special vehicles, transport, infantry, air,
  harvesters and deployables remain outside this adapter. Type names refer
  to existing engine rules; no content or balance changes.
- Gate selection distributes up to 16 gates across tangent bands, rather
  than clustering them around the seam midpoint. A frozen source refused
  at an occupied destination is restored, retains its global ID and advances
  its route epoch; the same journey can retry another gate on that link up
  to three times without extending the hop deadline. Unsupported freeze
  states terminate instead of retrying. No source/destination duplication.
- Last-leg completion now requires native observed arrival, resting
  locomotor and occupancy, not merely issuing a movement order. Stop can
  cancel an unfenced journey. A timed-out journey releases the reservation;
  a previously issued native movement may continue, so timeout is not
  equivalent to a native Stop.
- `playable-audit.csv` adds `travel_retried` (additional attempts scheduled
  after rollback), distinguishing these from terminal `travel_rejected`.

## Boundaries and next work

The AI proposal ingress is ready for a world-target planner; no production
native AI planner calls it yet. Existing regional AI has not acquired
cross-region strategic awareness, and native Team graphs cannot cross in
this round. Do not report autonomous 119-AI migration as implemented.
11M should provide target discovery and combat ownership interfaces, then
11N integrate AI target selection, global player state, economy, alliances
and defeat. Avoid independently scripted forced expeditions just to
increase benchmark traffic.

The type list is conservative, not certification on retail/mod rules:
turret facing phase, full mission/locomotor state, special ammo,
docking and linked state, exact control-group backing slot and cross-region
native team structure are not serialized. The same rules manifest is
assumed, strength matching alone is not a complete rules checksum. Native
arrival and re-construction of all five types must be validated in 11R.
Geometry still uses explicit flat map gates across native LocalSize guards;
no same-cell native reservation against AI, no automatic alternate region
path, and no continuous arbitrary terrain. If a source approach itself
cannot reach a gate it times out. Future work should handle arrivals for
formations, not introduce speculative region state or a new simulation.

Maintenance: changes remain in the isolated server modules except the
existing region-authority-only limbo restore hook (adds group values).
No client wire changes; no legacy game mode changes intended. Bounded
journey metadata and occasional demand provisioning, not a global actor
scan or per-actor cross-thread synchronization. Proxy accumulation and the
native per-House costs must be measured in the actual populated match.

## Validation

- Federation Python regression: 83 passed.
- Authority Python regression: 3 passed.
- Git diff --check: passed.
- Added Rust tests for type profile boundaries, tangent-band spread,
  computer-seat proposal isolation, lazy binding contract, alternate-gate
  rollback, identity epoch/player continuity and final-leg waiting.
  Existing concurrent migration/rollback tests updated for expanded payload.
- Rust cargo/rustc not installed in this environment; Rust compilation,
  native construction, AI HouseOrder behavior and integrated gameplay
  are not verified. Synthetic tests do not replace native evidence.
  No performance number claimed.

11R remains the consolidated 8-logical-CPU performance test, followed by
native-client gameplay only after review. No user-run builds/tests in 11L.1.
