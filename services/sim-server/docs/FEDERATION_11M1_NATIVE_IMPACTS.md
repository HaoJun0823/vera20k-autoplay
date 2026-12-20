# 11M.1 — native ordinary impact relay and clipped ground receivers

Base: 2b49df2. This slice implements real native projectile **splash**
transport on the experimental playable path. It is not a general projectile
flight handoff, direct cross-seam object-target fire, or a native validation
result. Existing 11M attack pursuit remains the object-target path.

## Source and recipient authority

- Install a feature-gated, runtime-opt-in impact journal only on playable
  regional simulations. It is not a save/checksum/presentation field.
  The actual ordinary Bullet detonation branch in
  `sim/combat/world_receiver.rs` emits after native receiver collection.
  It records the real native impact coordinate, the already resolved damage
  word, warhead identity/spread, native source actor/House and the deduplicated
  source-side candidate receiver IDs. No periodic hit based on range, no
  duplicate living target, no separate armor or distance formula.
- The first explicit profile is stock AP/HE, positive damage, nonzero
  CellSpread at most four, ordinary ReachedTarget/Collision/Fuse/TargetExpired
  impacts with z in 0..512 from a center inside the issuing logical tile.
  Ares/Phobos/Kratos and special warhead mechanisms are not certified.
  Only impacts whose conservative range touches an existing seam enter the
  journal. Non-Bullet area calls and special branches can record unsupported
  near-seam visits; this counter is not a complete special-effect audit.
  Source native ordinary damage and all legacy disabled-mode behavior stay
  on their existing path.
- Coordinator transforms the same signed lepton coordinate without rounding
  or clamping, projects the conservative native sweep to intersecting
  adjacent tiles, including diagonal corner tiles, and queues one fragment
  per destination. Source tile is never sent its own fragment. The receiving
  native owner's actual playfield is authoritative; false-positive routes
  through guard gaps produce empty receipts.
- Destination executes a **ground Techno receiver-only** fragment. Reuse
  native CellSpread sweep, native CellClass identity and AoECollector distance
  and isolation metadata, then native ordered area receiver dispatch and
  DamageConsequences. Only real flat playable cells and their ground
  occupants are collected. The translated impact center can be outside
  the destination; it is never replaced with a convenient local edge cell.
  Do not run the Dummy cell, airborne query, local center's wall/ore/debris,
  terrain objects or the Bullet detonation tail a second time.
- Destination resolves the originating global player into its local House
  (reuse existing binding or provision foreign House lazily only when
  there are ground occupants). The source actor is passed as a native
  attacker only when the **same GlobalId and player** currently resolve to
  a live actor in that receiving world. Otherwise use native no-attacker
  sentinel with the resolved source House. No reuse of another world's
  numerical native ID, and no fabricated remote attacker.
- Explicit local force-fire command supports native
  `Command::ForceAttackCell` against a cell in the actor's own region.
  This can produce a genuine near-seam shell for 11R tests; it does not
  pretend that a remote object is a local cell target.

## Strict frame/ownership contract

For a native detonation observed during frame F, collect all sources and
delivery receipts at the existing global commit of F. A packet identity
is (F, origin region, source-journal ordinal), destination-scoped.
Coordinator retains immutable packets and their exact expected receipt
sequences.

At frame F+1:
1. Complete any existing 11L migration freeze/admit/retire phase plan.
2. Resolve fragment source and exclusions through the now-active native
   endpoint of a fenced handoff, or the committed identity directory.
   A rollback resolves to the original native ID, not the staged one.
3. Apply the destination's packets in canonical (F, origin, ordinal) order,
   **before** ordinary player/AI orders and the native step. No shared
   Simulation access or per-shot owner barrier. A projectile triggered as a
   new native Bullet by receipt consequences has a new source event; the
   fragment itself does not invoke the Bullet entry.
4. Stage exact ordered receipts plus the next source journal and existing
   lifecycle delta. Global commit refuses missing, duplicate, stale,
   overflowing or incomplete receipt sets; it also checks cumulative
   routed = delivered + pending. No partially delivered frame is published.

The source's candidate receiver IDs are resolved to GlobalIds at F commit,
after lifecycle reconciliation, before next handoffs are fenced. At F+1
their active native IDs are excluded in the receiver collection. Thus a
source-side candidate that crossed into the destination during handoff
cannot be struck again by that same logical impact. Native multiple
foundation records within one owner are retained; no global duplicate actor.
Exclusion is conservative (even a source-side candidate ultimately
blocked by native defense is excluded). Other actors sample destination
positions after the handoff, before F+1 ordinary movement; this is explicit
one-frame boundary-effect latency, not exact same-intra-tick equivalence.

All journals/packets/receivers bounded: 2,048 source notes per owner/frame,
1,024 distinct local candidate IDs per impact, 8,192 fragments per receiving
owner/frame, 4,096 destination receiver records per fragment. Shared
immutable exclusion lists avoid copies for corner fanout. Capacity failure
ends the experimental session at its last committed watermark rather than
dropping combat state. No additional barrier on ordinary frames; the
existing commit and rare migration phases suffice. Performance still
requires real profiling.

## Audit (playable-audit.csv)

- impact_emitted / impact_unsupported: supported journal notes and observed
  near-seam omissions. The latter is not an inventory of every missing
  special mechanic.
- impact_routed / impact_delivered / impact_pending: destination packet
  count, exact receipts, and packets scheduled for next frame. The final
  finite headless frame may leave a pending suffix; it is explicit, not
  counted as applied. A continuing server would consume it next frame.
- impact_empty: no collected destination receiver records, often a
  conservative projection hitting only guards or padding.
- impact_records: native receiver records submitted, not HP damage or
  number of unique hits. impact_excluded: already-collected source-victim
  records removed. impact_retired: victim records' unique actors no longer
  live on map or pending deletion after dispatch, not a kill-score counter.
- impact_unattributed: emissions without a resolved competitive player.

## Remaining mandatory work (11M.2 or later)

This slice relays real nearby ordinary splash; it does **not** let one
native unit acquire an entity target residing in another worker and fire
at that remote entity. Existing native TargetKind is Entity(local id) or
Cell(native CellClass); virtual/off-map cells can alias the shared fallback.
The native GetFireError admission requires live target data and weapon
selection. Do not bypass it by injecting raw damage or using a fake cell
pointer. Next narrow profile must preserve real native fire admission,
cooldown/ammo, range/LOS, projectile creation and flight, target expiry,
and single projectile ownership or an explicit safe flight transfer.
Test straight ordinary ground weapon first. No client or coordinator
damage calculator.

Air, bridge/deck, terrain/walls/ore, area rocking, radiation, special
weapons, non-Bullet areas and arbitrary mod rules are not yet relayed.
Global player source identity is preserved where mapped, but remote actor
veterancy and global scoring/economic consequences are not automatically
reconciled across worlds. The native no-attacker path can differ in
retaliation and attribution; implement real owner-authoritative credit,
not cosmetically awarded kills. A source dying before commit may no
longer have a directory identity. Actual guard gaps on the cut fixture
can make any particular supported blast have zero receiving records.
No global simultaneous damage/weapon equivalence claimed.

11N still owns global player ledger, alliance/fog, strategic AI and defeat.
Keep optional server interfaces and original core combat passes rather than
forking the simulation. If a direct-fire target/flight adapter needs a
pervasive native TargetKind change, narrow the supported first profile
and review the cost before proceeding.

## Validation

- Existing federation Python regressions 83/83 and authority regressions
  3/3 passed; Git diff --check passed.
- Added Rust tests for edge/corner fanout and translated coordinates,
  packet conservation, missing/duplicate receipt and overflow, exclusion
  through global-ID migration, local force-fire admission. Added native
  retail-fixture tests comparing receiver HP against ordinary native
  area damage, exclusion and a clipped outside-center case, plus journal
  boundary geometry. Retail integration fixtures require local assets.
- Rust cargo/rustc are absent here. New tests not compiled or run, nor
  evidence of actual cross-seam damage or performance from this turn.
  11R remains consolidated 8-logical-CPU performance first, then playable
  native session after review. No user build/test requested now.
