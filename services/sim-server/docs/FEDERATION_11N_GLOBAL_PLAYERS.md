# 11N — global player authority (source checkpoint)

Baseline: 11M Final, `0173587`. Scope: the opt-in playable local server,
one human + 119 AI on the supported flat stock FFA layout. Independent
native Simulation owners and strict lead-zero frame commits remain intact.
This is not an acceptance result or a claim of complete 11N/11M gameplay.

## Ownership and frame contract

- Each player has exactly one native home House with a spendable wallet.
  Native home gathering, factory queues, construction, AI and normal spending
  stay native. Foreign Houses never acquire a second spendable balance.
- In the playable profile only, positive native foreign credit deposits
  accumulate in a feature-gated nonspendable outbox. The foreign owner
  drains it in frame F's stage; commit validates the complete House roster
  and schedules immutable receipts for the home House before frame F+1's
  orders and simulation. Duplicate, missing, negative and overflowing
  outboxes fail closed. The home adds cash, not the already-recorded foreign
  score. No periodic wallet copies or new synchronization phases. Stock
  positive deposit conversion uses the native x87 arithmetic; unusual
  storage, signed/overflowing economic cases and remote debits are excluded.
- Every bound competitive House supplies native holdings and native
  statistics at the existing stage. Foreign home/role mismatches or
  missing rows fail closed. The coordinator checks the native short-game
  building/base-unit predicate or stock long-game active-count predicate
  across all owners (OR under ordinary nonnegative native counts).
  Losing one regional base is not global defeat. No entity scan is needed
  for the stock predicate; extension rules that need different semantics
  are excluded.
- On commit F, if no owner has qualifying holdings for a competitive
  player, mark eliminated; on F+1 each owner uses native Blowup_All and
  marks its House defeated, without local match-end UI or map reveal.
  The sole remaining player wins; simultaneous last defeat yields a draw.
  The first result and result frame are immutable. Elimination and outcome
  checks are not driven by client acknowledgements. The finite diagnostic
  continues to the requested sample limit, not an artificial instantaneous
  native exit. Further user orders and new strategic AI proposals are
  rejected after outcome. This is not yet the final client match-end
  interface, nor a full general-purpose distributed trigger implementation.
- Player state and income conservation are committed-only. Payment audit
  includes pending last-frame income: queued = applied + pending even
  if no subsequent frame is requested.

## FFA, cross-region AI and visibility

Only distinct competitive FFA Houses may fight under this profile. Validate
native alliances at boot and when graph writes/bindings change; unsupported
player alliances fail closed. Local native AI still runs at home; foreign
proxies do not get independent House AI. Existing pursuit/contact remains;
every 128 frames at most one eligible idle near-gate stock tank per region
may be sent toward a reachable hostile holding region when no hostile
qualifying holdings remain locally. Use the coarse region mask only, not a
global target/entity scan, then native travel and combat. This is a bounded
raid fallback, not full strategic AI, foreign economy or attack teams.

The one human's foreign Houses receive native fog viewer planes without
becoming human controllers or running AI. Human named-target attack checks
native live state/owner and current or revealed sight under local rules;
cloak and disguise are conservatively refused. Cross-owner Attack queries
the target owner at stage F, verifies the complete proof receipt list,
revalidates epochs/ownership and admits pursuit at F+1 if visible. New
orders supersede pending proofs. ForceAttackCell remains a deliberate
ground-target command. No enemy location/wealth API is added. This is
command admission, not a complete fog-filtered presentation stream; native
sensors, seam-spanning sight and visibility-safe presentation remain open.

## Inspection and cost

The additional hot-path data is bounded by the number of bound Houses
(120 players and up to 32 regions), not the actor population. FFA validation
runs only on graph/binding changes. The new visibility query is per named
cross-owner order, not per object; no added all-worker barrier or client
wait. Extra fog plane and House sampling have real costs, to measure at
11R. No speedup is claimed for 11N.

Playable diagnostics now emit:
- `global-player-audit.csv`: committed frame, alive/eliminated counts,
  outcome/winner/frame, queued/applied/pending income.
- `global-players.csv`: final trusted offline standings, one per player,
  home cash/available/spent, combined native score/kills/losses, native
  holdings region count/mask and pending income at final watermark.
- `playable-audit.csv`: adds strategic_raids.

Live Client.player_state returns only player 0; final standings are available
only after the finite sample limit, for trusted offline diagnostics, not
for direct exposure over future network transport.

## Compatibility and gates still open

- Federation-only hooks default off; no legacy protocol or ordinary
  skirmish save format change. Federation persistence is not supported.
- No teams/dynamic alliances, remote construction/production/repair debits,
  general distributed triggers, extension rule compatibility, or full
  native parity for transfer statistics, special units or area projectile
  flight. Stock home economy and supported tank travel remain the focus.
  Native script outcomes outside the supported map profile may abort.
- Full fog-filtered view/transport, camera, native renderer/control/sidebar,
  match-end presentation and seam visual behavior are 11O work. Full
  direct-fire/continuous-flight parity remains the 11M open gate.
- New Rust unit cases cover global survival with a remote holding,
  exact-once income and committed audit isolation, roster/defeat failure,
  simultaneous draw, and nonspendable escrow. Rust toolchain unavailable
  in this environment; these checks are written but not executed.
  Python regression suite: 83 federation and 3 authority tests passed.
  Compile and native 120-seat performance/gameplay gates remain unverified.
  No extra user-side test requested before consolidated 11R.
