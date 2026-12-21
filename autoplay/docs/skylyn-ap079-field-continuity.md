# AP079: field continuity, local interception, and spendable cash

Cumulative candidate relative to AP077 (6dea6948f6db855a7e8dca6825697365d8de8849).
AP078's active field deployment, capture continuity, quiet garrisons, defense
contact filtering and actor admission remain included. AP022 is the functional
reference, not imported implementation code.

## AP079 changes
- General Survey scouts can maintain a bounded (360 tick after arrival) watch
  near a currently visible neutral site or on an existing safe Pressure or
  GuardSite mission. No automatic completion merely for arrival; an actual
  unsafe position, invalid ownership, disappearance, loss of progress or
  expiration ends a watch. The 600 tick site cooldown avoids an immediate loop.
  Exact SurveyAsset duties are still observation-only. A visible compatible
  infantry contact may trigger the single existing recon raid method.
- Enemy weapons/crush envelopes for a raid use all current visible enemies
  (candidate targets remain local). Against armed infantry able to hurt the
  dog, unready approaches are limited to native reach + 2. No native
  enemy-object order follows from historical or authored positions.
- An existing L0/L2 local fire assessment now feeds active Muster and
  MobileStandby field bodies too. At most 24 healthy eligible ready-contact
  bodies join the group quote. Nearby actual ready shooters can consider
  peer fire, observed target recovery and protective shots; individual local
  choices remain when no coordinated shot is selected. This is not a new
  strategic attack order or an independent unit owner. Short protective
  movement can also respond to nearby home threats or attacks on friendly
  nearby actors, subject to the existing safe staging tests.
- A working economy with missing income-rate samples may authorize a
  bounded readiness increment from actual free funds of at least six
  representative unit costs. Retain five costs, do not count an unmeasured
  future income stream. Existing economy/emergency and L2 allowance/native
  production gates remain. This is not unrestricted production or automatic
  tech tree growth.
- AP079 JSON witness events record arrival, release, residential duration,
  proposed versus native-matching interception and local coordinated fire.
  The AP078 audit now distinguishes these; unique actor/target pairs do not
  prove kills, suppression effects, or a full successful match.

## Verification
188 Python audit tests passed (five activity tests). Two AP079 Rust tests
cover watch expiry/exact-duty isolation and conservative cash-only readiness,
in addition to three AP078 Rust tests. This execution host has neither Cargo
nor rustc: native compilation and real match acceptance remain unverified.
The prior AP077 log is only a baseline, not AP079 evidence.

## Acceptance
Compare meaningful unit utilization, actual native occupation, ready-fire
response to engineers at home, observed watch residence/intercepts, captured
assets, actual unit product mix, spendable cash versus blocked quote reasons,
and tick overhead in a same-settings match. Investigate persistent native
pursuit or local retreat before relaxing safety further. Broader technology,
production line utilization and dedicated engineer escort behavior still
require native evidence and additional implementation.
