# SkyLyn AP046 — economic advantage into timed force commitments

Baseline: AP045 (9f7cab5b6b4e0b279b060317e18cd8df528a04d0).
This candidate retains AP043 regional exchange / L3 safety, AP044 asset and
income control, AP045 mining-service evidence, and the AP029–034 contracts.
No new match records were supplied for this increment.

## Hypothesis

The economy is a means, not an end. A useful existing cohort can exploit a
visible local opportunity without first achieving a conventional opening.
A prospective force is a different problem: it must justify the remaining
capital, production line, arrival time and conditional exchange. The
portfolio cannot count one unit as the cost of a complete attack.

| Layer | AP046 responsibility |
| --- | --- |
| L0 | Portable value, actual-stock ranking, funding/remaining-gap/time quotes, absolute window and assembly progress; host translates rule geometry and native evidence. |
| L1 | Choose an exact stock-only exploit, bounded acquisition, retained committed front, or positive readiness gap. One new tranche at most. |
| L2 | Revalidate legal producer and stock, exclusive leases, shared wallet, native line and receipts. No new purchase from a stock-only attack or standing idle force. |
| L3 | Gather actual delegated members; no remote release for an unfinished cohort, measure assembly progress; return a blocked task for L1 review. |
| L4 | Existing AP043/AP045 native click, route, risk, cooldown and receipt checks. No new native command, forced pathing or mine override. |

## Policy, assumptions and bounded work

- Real visible hostile economic/production/yard/power buildings and local
  enemy combatants are considered; protect an active capture prize instead
  of destroying it. Scope, emergency, independent protection/capture
  priorities and actual lease availability remain gates. A stock exploit
  does not require a standard economic opening; no new assault expenditure
  when recovering or encountering home pressure.
- Eight targets, up to 16 physical actors per target, with one smaller
  comparison for an uncommitted favorable group. Exclude human-owned,
  servicing, low-health, incompatible, exclusive and unreachable stock.
  Existing flexible muster/standby may be recalled through the existing
  priority contract. A lone remote actor is not a cohort; locally ready
  safe fire can remain useful. Candidate membership is exact actor evidence,
  not a reservation.
- If no actual favorable exchange exists, model at most four target
  buildings against up to 28 distinct currently buildable infantry/vehicle
  products (price, reach, strength per credit). A current legal producer and
  compatible route are mandatory. Do not infer missing technological
  prerequisites as already available; existing L1 foundation and breach
  infrastructure paths remain. The prospective regional model provides
  the homogeneous cohort size; physical stock and exact paid pipeline
  products are separately counted. Existing paid products may finish.
- Conditional benefit: partial replacement-cost proxy plus operating
  service relevance and bounded rules-based income denial. This is neither
  a predicted kill nor actual future cash. Cost is full remaining deficit,
  not the cost of the first order. Native line occupancy/base build ticks,
  geometric travel (24 ticks/cell) and time to useful effect contribute to
  estimated earliest/latest; the upper bound serializes saving and building
  conservatively. Only measured witnessed income is forecast, discounted by
  half. Portfolio's shared planning forecast remains capped at 3600 ticks;
  its stricter capital gate can reject an otherwise feasible L0 quote.
- Preparation horizon at most 5400 simulation ticks and original estimated
  latest plus 300 margin. Exact target/product re-quote cannot renew the
  window. An active commitment is reviewed by L3; when its time expires
  without fulfillment, return it to L1, with a 360-tick preparation retry
  delay for that target. A favorable exploit uses a 2700-tick window, with
  independent L3 no-effect/route/target-loss review. A stock-only retained
  assembly can wait for already committed service inside its original
  window but never buy the missing stock without a fresh feasible quote.
- AP042 phase financing is deliberately not used for exact Attack projects
  or explicit AP046 readiness purchases. Full remaining acquisition cost
  and time are passed to the shared portfolio. While an actual first product
  is in flight, the continuation can hold a discounted advisory tail;
  no new wallet or double spending. Portfolio still decides between all
  acquisition, income, information and protection projects.
- Readiness in both production-only and full assistance uses witnessed
  measured income, currently protected income sites and observed nearby
  hostile ground units, actual stock and feasible ordinary product price.
  At least two unit prices must remain available before proposing a bounded
  readiness quantity. This replaces the fixed 2/4 production-only reserve;
  idle L2 production cannot authorize itself. Readiness never grants a
  force order to production-only assistance.
- L3's assembly watch uses the same absolute L1 window and measured
  physical members, assembled members, stable-anchor distance. A stock
  cohort with no progress for 450 ticks returns NoProgress. A preparatory
  missing physical delivery can wait only within its original absolute
  window. Orders and queue positions alone are not assembly. All published
  counts remain bounded and no revision resets a live target window.
- Thresholds, multipliers and travel/saving assumptions are research
  parameters, not measured native ETAs. One exact front, bounded sample
  and homogeneous preparation are deliberate simplifications. This release
  does not implement multi-front mixed-army search, full tech-tree assault
  sequences, or improve dog/transport special micro beyond prior releases.
  No changes to the rules, game assets, upstream version, WASM or scope
  permissions. Engine-free quote and watch module is reusable for WASM.

## Review (first inspect early replay and timeline)

1. Low-cash/no ore or already established field-only force: stock exploit
   never commits money; real emergency outranks it. Check safe opportunity
   and whether the cohort gathers or refuses.
2. Good economy, enemy visible, insufficient existing force: check proposed
   product, complete deficit, latest tick, portfolio rejection/selection,
   real queue receipt, physical arrival and assembly. Verify no repeated
   purchase if an earlier delivery suffices.
3. Enemy repair/overexposure: check actual damage, AP043 useful exchange
   verdict and L3 review; no indefinite assembly or replay of ineffective
   long-range attacks. Review if the target gets reselected after cooldown.
4. Islands, alternate factory, sudden enemy threat, lost visibility, manual
   control takeover: exact producer route, no other island's unit counted
   as usable stock, existing paid commitment allowed to finish, no scope leak.
5. No concrete target: no fixed opening reserve. Compare actual cash and
   income, early oil, first unload, ordinary reserve demand, actual spends,
   and whether reserve units can be recalled into a worthwhile opportunity.
6. Compare AP045/AP046 with paired early-game samples before the 120-match
   benchmark. No promised win-rate increase. Record false negatives and
   unproductive waiting as well as successful attacks.

From repo root:

    python3 tools/skylyn_review/audit_ap046_initiative.py match.log --output ap046-review.json
    python3 tools/skylyn_review/audit_ap045_mining.py match.log
    python3 tools/skylyn_review/audit_ap044_economy.py match.log
    python3 tools/skylyn_review/audit_ap043_regions.py match.log
    python3 tools/skylyn_review/audit_ap042_portfolio.py match.log
    python3 -m unittest discover -s tools/skylyn_review -p 'test_*.py'
    cargo test --manifest-path crates/skylyn-core/Cargo.toml

The new audit checks full quote matching, stock-only and readiness authority,
absolute deadlines and real physical assembly. Sparse or absent evidence is
inconclusive. It does not infer game results from proposals. Python audit
unit tests run in the development workspace; native Rust compilation and
gameplay require the user's local environment.
