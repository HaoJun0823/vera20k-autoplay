# SkyLyn AP049 — explicit standoff work, specialist protection and local service

Base: AP048 579092b8b0744d6f1b7f74c0ea6f8f6902d0688e.
This is a native source research candidate. No upstream merge, game-rule
changes, new assets, WASM build, or fresh match result.

## Research question

Does replacing a fixed siege/screen quota and generic assault movement with
actual standoff geometry, an independent local response, and bounded
recovery preserve capital while creating useful pressure? Can a valuable
capture or siege duty borrow already available protection without taking
money away from the core economy? Can service jobs use observed marginal
utility instead of filling arbitrary seats?

| Layer | AP049 contract |
| --- | --- |
| L0 | Portable siege annulus, deterministic method selection and continuous opportunity/HP watch. Actual native weapon, missile family, minimum/maximum range, current visibility, route and threat queries stay in the native adapter. A projectile spawner is not assigned hypothetical direct DPS. |
| L1 | One bounded first siege acquisition only if no useful stock; use up to three individually qualified existing guns, no fixed escort purchase or mandatory cohort. Impossible siege with no existing commitment returns to ordinary strategic selection. A live actual income/immediate-capability Capture or Breach can justify stock-only subordinate SupportFront. Ordinary AP048 support retains its separate conditional single purchase. |
| L2 | Qualify actual actor/target compatibility, ready or safe reachable firing annulus, or preserve already assigned recovery stock. Rank ready stock before walking stock; keep single exclusive lease and current/alternate producer qualification. An observed factory exit is not future delivery or a native path guarantee. |
| L3 | Breach bypasses ordinary assault batching; choose ready fire, a verified waypoint, withdrawal or review. Respect an existing moving waypoint, avoid stalled posts and use bounded recovery. Actual steady HP loss resets the opportunity watch. |
| L4 | Re-evaluate the exact Breach action and current native readiness, safety, human scope. Reject remote missile Attack/AttackMove from any autonomous pass, and cancel a previously issued unsafe missile attack. Legacy siege work cannot open a new strategic approach through the standoff_strike pass. |

## Specialists

- For Breach a rule-compatible observed ground target must be a hostile
  building. Moving controllers and fog memories are not a remote siege
  target; their other existing tactical/strategic tools remain. The
  authored missile-family warhead and damage must affect the actual
  armour, not the placeholder rangefinder. Product quotes use bounded
  eligible factory exits with visible/reachable safe firing geometry, not
  fabricated missile damage. The portfolio still controls capital.
- All current observed weapon/control envelopes are checked per actual
  actor. A firing post is a conservative geometric straight-leg and
  zone witness, not a verified native path. Native Ready is checked again
  against the actual target after staging. Unsafe current exposure takes
  precedence over shooting. A continuously witnessed attack opportunity
  without meaningful HP decline for 900 ticks becomes NoProgress;
  no invented shot count. This is a review timeout, not proof of repair
  mechanics or total absence of damage. Recovery from blocked movement
  is separately bounded by the existing Motion/Recovery controls.
- The existing SupportFront plan now has an explicit parent goal. For
  Capture the protected anchor is the actual leased engineer, including
  while it is executing native Capture. For Breach it is the actual
  leased operational siege pod. The support plan does not infer protection
  from an unproduced engineer or gun, and is retired when its parent
  disappears or its witnessed useful stock/threats vanish.
- AP049 uses one simultaneous support plan (ordinary live AP048 front
  support takes precedence; otherwise valuable capture before breach).
  Specialist escorts use current stock only. A nearby suitable scout
  may be recalled from ordinary Survey for an observed capture threat
  when not collecting a tracked crate or attacking. A native compatible
  animal anti-infantry response may be selected without inventing direct
  damage, and only stationary native Ready fire near the protected actor
  is authorized. No extra dog purchase, cross-map chase, or engineer
  permission to cross an unsafe route. Existing Scout harassment remains.
- The legacy engineer-escort allocator no longer issues voluntary capture
  jobs; its yard recovery service remains. ScreenBreach's historic enum
  is retained as a compatibility-only goal, not published by L1 and
  not executed as an independent attack. Previously assigned obsolete
  screen duties shelter rather than create another front.

## Building occupancy and transport

- The three-person initial garrison safety floor and two mobile fighters
  reserve are preserved. A fourth occupant is a conditional marginal
  choice only when at least two current compatible contacts exist,
  capacity and individually worthwhile infantry are observed, and three
  mobile fighters remain. Native L3 recomputes that quote under the
  exact L1 seat authorization. It cannot start a one-person raid into a
  vacant building. Existing billet survivability and cohort arbiter
  remain mandatory.
- No new offensive ferry authorization was added. Loaded autonomous
  carriers without an authorized specialist job can recover toward
  observed dry posts; each actual passenger type, the carrier's escape
  leg and the actual destination are checked. A currently visible
  safe post near friendly base infrastructure is preferred; unload only
  on the selected post, not just an adjacent potentially unsafe cell.
  If no safe landing exists, no speculative disembark or offensive move.
  Human-owned cargo/transport and native specialist ownership remain
  protected.

## Validation and replay protocol

Local executable Rust toolchain unavailable in the development environment.
Rust unit cases are supplied (annulus, method safety, ineffective opportunity
timeout, adaptive garrison), but not executed here. Existing and new
Python synthetic audit tests run; these test telemetry interpretation, not
the simulation. There is no AP049 replay or win rate yet.

Manual replay checks before a 120-match sweep:

1. Same map/start/faction as AP048, factory produces V3 or equivalent
   rules-driven ground standoff; inspect first target, exact minimum
   distance, safe waypoint, no remote AttackMove and withdrawal when
   infantry or armour threatens the launcher. Check the first 3-6 minutes.
2. Repairing or otherwise non-progressing building: inspect continuous
   HP samples, time at ready range, NoProgress, L1 release or alternative
   objective. Do not count a planned Fire as a launched/hit rocket.
3. Oil/cash-startup or immediate-capability capture: inspect active
   engineer/dog/guard IDs, threat, position, no duplicate stock/purchase,
   released scout after the capture and continuing scouting. Compare
   first oil capture time and lost engineer/escort investment.
4. Multiple reachable and disconnected factories: only valid exit
   geometry can justify siege, L2 must not select a disconnected primary.
5. Garrison one vs multiple useful target contacts, low and high reserve,
   already occupied building and partial native acceptance. Look at true
   installed occupants and mobile reserve, not just proposals.
6. Existing half-loaded helicopter/hovercraft by a dangerous front:
   inspect current passengers, native landing position, actual unloaded
   units and no new offensive boarding. No new transport should be built
   just because an infantry unit exists.

Use the new and prior audit scripts:

    python3 tools/skylyn_review/audit_ap049_specialists.py match.log --output ap049-review.json
    python3 tools/skylyn_review/audit_ap048_support.py match.log --output ap048-review.json
    python3 -m unittest discover -s tools/skylyn_review -p 'test_*.py'

Relevant signals: ap049_siege_review, ap049_siege_step,
ap049_specialist_support, ap049_garrison, ap049_transport_recovery,
ap048_support_step, ap033_step and native order/production receipts.
Missing categories are inconclusive, not passes. One match is useful for
diagnosing a counterexample, not for estimating victory probability.

## Known limits / next research

- The support plan is intentionally still a single slot; multiple
  independent capture/siege/attack obligations require an explicit
  multi-parent resource allocator, not parallel legacy owners.
- Native standoff uses authored compatible range and observed safe leg;
  it does not forecast missile interception, exact projectile travel,
  splash or pathing. A mobile adversary can enter the annulus between
  reviews; L4 avoidance and the subsequent observation are required.
- The 900-tick opportunity window and three-actor work cap are conservative
  research parameters, not game phase scripts; telemetry should guide
  whether to use a different evidence-based window/cap.
- No offensive airlift redesign yet; only safe recovery is in scope.
- No fresh Rust build/gameplay evidence or claim that AP049 wins more.
