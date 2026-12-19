# SkyLyn AP048 — threat-relative support and independent guard obligations

Baseline AP047 a71e2d15c2f2de85fbac946a02a7271337644923. Native research
candidate; no fresh game evidence, rules/asset changes, upstream merge, or
WASM development in this increment.

## Research hypothesis

A unit's value is not equivalent to its damage to the current primary
target. A ground AA weapon, anti-infantry gun or other compatible counter
can protect a real local group without being a line attacker. A protected
actor cannot borrow another actor's HP, and theoretical support is not
evidence that the enemy has been suppressed. Separate the support task,
use real available stock first, and treat new capital as a separate
conditional project.

| Layer | Contract |
| --- | --- |
| L0 | Portable support coverage, residual target pressure, exact actor uniqueness, bounded independent exposure, timing and tether checks. Native adapter supplies actual armor/weapon and current threat evidence, actual reachable nearby firing/escort posts. |
| L1 | SupportFront(front) is a separate Goal and CombatSupport capability; subordinate to a live AP047 Attack(front) and limited to three guards. Exact stock only, one conditional product authorization per primary window. No new support project while paying for a complete primary preparation gap. |
| L2 | Same mandate, exclusive stock and cash owner as before. Prioritize selected actor identities and exact observed arrivals. Recheck current parent lease, relevant threat, legal producer, product, route and funds. Never count the guard in the primary cohort. |
| L3 | Protect an actual connected pod of current primary lease holders, not the hostile building or a global rally tile. Select local fire and near-ally waypoints, stop obsolete attacks, use measured motion and bounded recovery. Re-evaluate actual threats when the group moves. |
| L4 | Native admission and safety still own commands; independent last support fire/leg qualification rejects remote attack even if a proposal entered from another pass. Scope and manual override remain unchanged. |

## Details

- The portable module `knowledge/support.rs` expects real known threat HP,
  exposure-weighted capital proxies, currently responding primary fire,
  and independently modeled candidate rows. It allocates an actor once,
  discounts already addressed pressure and caps the residual. A guard's
  theoretical 180-tick useful pressure is a ranking signal, not predicted
  damage or a reduction of regional enemy pressure. No name-specific unit
  paths or hard-coded vanilla armor matchup.
- L1 reads up to eight visible known threats within a bounded local radius
  of a genuine primary pod. An enemy's largest individual modeled capital
  exposure is used instead of adding fictitious simultaneous volleys
  against all friendly bodies. Unknown hostile effects still count in
  existing native safety, not as quantified acquisition utility.
- Exact physical guard candidates are bounded (32 stock actors, at most
  eight contacts and four geometrically legal posts per pair). Known
  direct fire and independently bounded current/entry exposure are needed;
  local route to the ally, not a long path to the enemy. Existing pure AA
  can qualify without a positive primary-ground weapon. Known undeployed
  mobile infantry primary may qualify without assuming deployment.
- Support purchase is deliberately conservative: an established
  non-preparing front, current actual parent leases, stable economy,
  remaining uncovered threat, compatible legal currently idle producer,
  independently quoted reachable exit and near-ally post, positive
  conditional exposure utility, price within free funds, arrival <=900
  ticks and time for 180 useful ticks before the parent expires. L1 offers
  at most one product in a window; the common portfolio may decline it.
  If declined there is no imaginary gap. A selected authorization is not
  an actual receipt. No support prerequisite chain or automatic repeated
  replenishment. Already paid native work keeps its existing ownership.
- Physical, paid, and transit stock are distinct. Exact observed arrivals
  from the same demand/product can be retained while traveling or waiting
  for native handoff; they do not cover damage until they have a genuine
  usable local quote. Arrival/receipt grace for this category is bounded.
  A prior guard is not monopolized after threats disappear, parent changes
  or a new safe quote no longer supports it. Higher-priority home defense
  can recall eligible interruptible guards; capture, economy and specialist
  leases remain exclusive.
- L3 uses the actual current parent's lease holders and dynamically
  recalculates anchor/threats. Guard moves are visible, reachable safety
  approved waypoints <=12 cells. Within six cells of the anchor, stay
  tethered; farther away, strictly reduce distance. Local ready fire only,
  and direct target compatibility and independent current exposure are
  rechecked at final admission. A guard does not issue a remote Attack on
  the secondary target, even if that enemy was dangerous a few ticks ago.
  Native recovery still wins over a dangerous proposed step. A standstill
  or absent anchor gets bounded review instead of perpetual re-clicking.
- Primary local fire selection can discount a secondary contact already
  addressed by actual ready, currently firing nearby support. It never
  excludes an otherwise useful legal sole target or counts guard damage
  toward primary building damage. Primary AP047 regional/pod qualification
  stays independent. The support quote does not make an unsafe charge
  viable just by adding a guard count.
- The existing no-purchase MobileStandby duty now covers ordinary ground
  combat support as well as line stock; pure ground AA can become available
  for the next L1 assignment even if no direct line actor remains. Retired
  support can use the existing safe field hold; unsafe actors recover.
- This version implements ordinary Attack-front support. Legacy dedicated
  Breach/ScreenBreach, proactive engineer/dog escort, garrison/transport,
  repair/healing, flying/mobile carrier and spawned weapon roles remain
  separate and are not redesigned. The support model is not a universal
  multi-front planner or fog-of-war prediction. Radius, time, exposure and
  value parameters are uncalibrated hypotheses. A rejection, lack of a
  support quote, or absent logs is not proof of successful defense.

## Manual review before 120 matches

1. Primary tank/infantry force fighting a building while adjacent rival
   infantry or aircraft threatens it: check exact IDs of primary and
   supports, actual observed weapon compatibility, whether they keep
   useful local positions, and whether ordinary fighters continue useful
   primary fire instead of chasing irrelevant targets.
2. Only AA stock exists: verify no-capital standby, scope release and
   assignment to actual support/defense, not a building attack.
3. Compare an existing guard versus a new support product: inspect quote
   residual, exposed capital, arrival estimate, portfolio selection and
   native receipt. Verify no second authorization in the parent window,
   paid door handoff and traveling actor retained without fake fire.
4. Enemy retreats, parent enemy vanishes, or parent leases scatter: check
   stop/tether, bounded recovery/retirement, no unconfirmed kill and no
   independent new attacks. Check home defense priority and hand ownership.
5. Enemy infantry blob, protected pod separated by island, weak/unknown
   modded gun: verify no quote based on another actor's HP or impossible
   route. A conservative failure is meaningful evidence; record exact
   time, contact, actors, and whether manual play found a better approach.
6. Replay early economy/first oil/harvester loops and AP046/047 front
   preparation; look for support costs competing inappropriately with
   production continuity. No promised win-rate increase.

From repository root:

    python3 tools/skylyn_review/audit_ap048_support.py match.log --output ap048-review.json
    python3 tools/skylyn_review/audit_ap047_formation.py match.log
    python3 tools/skylyn_review/audit_ap046_initiative.py match.log
    python3 -m unittest discover -s tools/skylyn_review -p 'test_*.py'
    python -m tools.cargo_run -- test --manifest-path crates/skylyn-core/Cargo.toml

AP048 adds five portable support tests, one duty contract test, one
standby/recall test, and six Python audit tests. Python synthetic logs test
reporting invariants only; native Rust compilation, actual match outcomes,
performance and all new Rust tests remain to be verified on the user's
native machine. Logs report quotes, selections, proposals and observations,
not actual hits or economic profit.
