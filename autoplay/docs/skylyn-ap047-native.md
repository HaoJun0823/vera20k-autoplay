# SkyLyn AP047 — mixed existing force, local cohesion and adaptive redistribution

Baseline: AP046 (baa6fc3887e8b2dee989fcef4e04ac0f0b75b530).
Native research candidate; no new match evidence supplied. No change to
engine rules, assets, upstream baseline, WASM, or assistance scope.
Retains AP029–046 contracts and mining, asset control and investment work.

## Research hypothesis

The same nominal army size can have very different useful effect against
different targets. Existing heterogeneous guns should reduce the marginal
acquisition gap where they have real compatible, survivable contributions.
After allocation, an army's separate parts must not be summed as one
physically coordinated force, and a currently threatened peer should be
able to receive local support without turning the whole front into a
different strategic expedition.

| Layer | Responsibility in this increment |
| --- | --- |
| L0 | Engine-free mixed reinforcement quote, bounded geometric pods, one-window local fire allocation. Native adapter translates observed weapon profiles, exposure, reachable producer exits and firing posts. |
| L1 | Own exact front and its time/cash window. Compare mixed existing actor stock plus one additional product type against other projects; positive scope/authority unchanged. Retire unconfirmed contact rather than declaring a kill. |
| L2 | Retain exclusive leases, prioritise quoted heterogeneous stock, exact observed arrival and current lease; shared capital and current producer checks remain. |
| L3 | Use actual local pods and connected members; detachable local defense, regroup, bounded review and short safe field availability. A single arrived replacement may join an already released group locally, never depart a factory as a lone remote attack. |
| L4 | Existing native order, range, route, safety and receipt arbitration. Fire allocator and pods propose, not override admission, predict kills or change weapons. |

## Semantics and constraints

- Existing stock: retain per-actor selected direct weapon, HP, replacement
  value, route, firing-post exposure, current exposure. Unknown special
  weapons are not credited as direct modeled contributors or remote peers.
  Query at most 16 candidate ground line actors per target. Reuse that
  observation sample: no new engine reads per synthetic actor.
- The portable quote evaluates additions of one currently legal product type
  up to the 16-member cohort bound. Existing actors may be different types.
  Private scratch identifiers distinguish conditional additions from actual
  actor IDs, including extreme actor IDs. Weak 16-member rosters can leave
  room for stronger replacements. Each admitted body must independently
  meet the regional risk policy; it cannot borrow another body's HP or
  assume a screen magically suppresses danger.
- L1 considers at most eight target buildings/local threats, four building
  acquisition targets, and the existing bounded diverse product shortlist.
  Prefer targets near existing available fighters, fall back to home when
  no fighters exist. For a currently legal actual producer, examine up to
  two visible reachable exits and up to two candidate firing posts per exit.
  Respect known minimum range. A verified ordinary mobile primary on
  deployable/occupying infantry can contribute without assuming deployment
  or passengers. Unmodeled launcher/spawn, special and control effects do
  not become fictional direct fire. Existing specialist pathways remain.
- The AP046 complete-gap cost, production time, shared portfolio, single
  authorization tranche and absolute window remain. Compare the actual
  retained physical roster plus required future products, with paid native
  pipeline separately deducted. A conditional modeled exposure penalty
  differentiates otherwise similar plans. The result is not actual cash or
  a guaranteed damage prediction. This is not a multi-product search over
  simultaneous future tech chains.
- In L2, a quoted physical actor is preferred over unrelated same-type
  bodies. Exact current leases and observed deliveries for the specific
  NeedKey may supply the remaining same-product gap. A live reserved
  low-health actor remains recovery supply, not a fictitious new deficit.
  Keep exact paid/native factory completion ownership as before.
- L3 assembles real members within the anchor distance and native
  connectivity. After release, compare up to six pods constructed from at
  most 24 observed positions and pair midpoints (radius five cells,
  diameter at most ten). Filter shared ground connectivity, re-evaluate
  individual direct fire and exposure against the same target. Only one
  favorable coherent pod can grant a remote batch; others hold or move
  toward safe staging. Do not sum a scattered chain or island-separated
  units as one peer group. Actual ready safe fire can remain useful.
- A reinforcement can join a released group alone only when observable
  beside an actual released healthy peer on reachable ground; prior group
  still requires at least two real released members. Initial full cohort
  threshold and all remote admission gates are unchanged.
- Local short-window fire allocation for Attack and home Defense/AirDefense
  considers up to 12 current in-range legal targets per actor (24 actors).
  Compare exact weapon effect, time, threat to nearby peers/home, cost and
  exposure. Allocate constrained weapons before more flexible ones; discount
  a target with already sufficient modeled pressure, never guarantee a kill
  or idle a weapon whose only useful option remains. Unknown effect takes no
  fictional damage credit. An actor assigned to defend against an immediate
  secondary threat is removed from the primary pod quote. L3 has no
  authority for a new remote target. Other exact tasks retain legacy
  specialist owners. L4 final safety may override the allocation.
- A visible changed owner invalidates an old attack immediately. If the
  target hasn't been witnessed for 120 simulation ticks, release the L1
  objective as unconfirmed even if no troops have arrived; absence is not
  death. Healthy former assault stock may briefly hold a currently safe
  observed position (300-tick local availability after retirement) while
  waiting for a new L1 objective. Cancel obsolete remote orders, preserve
  only immediate legal retaliatory fire; unsafe, low-health or service
  units use existing return/safety methods. New exact duty or scope change
  removes the hold; it never authorizes independent tasks or money.
- Numerical time, radius, shortlist and ranking choices are deliberately
  bounded hypotheses, not calibrated universal performance parameters.
  AP047 does not yet provide concurrent multi-front optimization, pending
  purchases of multiple product types for one front, specialist screens
  incapable of attacking the primary target, or exact projectile forecasting.
  Dog/transport/garrison specialist behavior is not redesigned here.

## Early manual review before bulk benchmark

1. Mixed stock (e.g. already present anti-structure infantry plus tanks):
   inspect exact actor IDs/types and the new product/remaining cost. Compare
   with AP046's homogeneous deficit. Observe actual delivered units and
   who participates; record cases where a wrong product still wins.
2. Separated troops or islands: confirm pod members are local, reachable,
   and not joined merely because all have attack leases. No unsupported
   remote singleton; one reinforcement that arrives next to a healthy
   released group can finally participate.
3. Enemy repair and dense defending infantry: compare damage and actual
   losses; ensure no unknown or distracted gun counts toward primary DPS.
   When local secondary fire occurs, it is a short-range defensive subtask,
   not a new strategic attack or a chase.
4. Lost/captured target, interrupted queue, or failed front: log release
   reason without assuming a kill. Observe safe hold/new L1 goal, paid
   delivery continuity and manual overrides. Record unnecessary retreat
   as well as dangerous linger.
5. Early cash, first oil/control, AP045 unload cycles and AP046 time/capital
   still matter. Short paired replay inspection remains the research method
   before 120-game evaluation; no promised win-rate increase.

Run from repo root:

    python3 tools/skylyn_review/audit_ap047_formation.py match.log --output ap047-review.json
    python3 tools/skylyn_review/audit_ap046_initiative.py match.log
    python3 tools/skylyn_review/audit_ap045_mining.py match.log
    python3 tools/skylyn_review/audit_ap044_economy.py match.log
    python3 tools/skylyn_review/audit_ap043_regions.py match.log
    python3 -m unittest discover -s tools/skylyn_review -p 'test_*.py'
    python -m tools.cargo_run -- test --manifest-path crates/skylyn-core/Cargo.toml

The audit checks quoted mixed deficit, local pod membership, unique local
fire assignment and unconfirmed target timeout. Sparse or absent match
evidence is inconclusive. Synthetic audit tests do not establish native
build correctness, runtime performance or gameplay effectiveness.
