# AP-027 — Combat value and coordinated effect (native candidate)

Parent: AP-026, ultimately AP-025 (`e4632de929e8deda98e62bf764504e76bc34b6d0`).
The goal is persistent **advantage**, not aggressive attack counts or carrier
utilization. This candidate builds directly on the native branch. No WASM
engine, rule files, assets, upstream game behavior, or command wire format
are changed.

## Ownership and portability

- L0/native: current observed health, selected live weapon/slot, native
  per-slot FireError, actual armor interaction, active gunner and deploy
  selection, containment receipts. Selection uses the isolated cell query.
- L1/L2: `crates/skylyn-core/src/combat_value.rs` contains deterministic
  milli-HP contracts for direct contribution, exposure, bounded effect,
  recovery evidence and quality-weighted stock. No engine types or I/O.
- Native policy adapter: `assist/combat_value.rs` translates visible contacts,
  processed rules, own health and actual containment into portable values.
  Alternative slots are not simultaneous independent fire. Unmodeled hostile
  effects are not zero threat. No new issuer or private enemy wallet query.
- L3/L4 execution: original garrison, specialist shuttle, ordinary director,
  production survey and final native admission remain the only owners.

## Behavior changes

1. Exposed garrison entry and recruitment use real building HP, occupant
   weapon type/rank, single rotating port output (not sum of all occupants),
   authored occupied range/damage/ROF, target armor/HP and observed opposing
   exposure. Quiet existing cover keeps earlier regional/mobile reserve,
   route and seat gates. One potent healthy emplacement can be valid; one weak
   or unsafe infantry rush need not be. Only previously admitted automatic
   entrants confirmed in own occupancy can be released in quiet conditions:
   after a 900-tick installed interval, no exposed contact, visible candidate
   exits, all seats owned and not held by hand, worn or no ongoing economic
   cover. The native building Unload chooses exits. Reentry cooldown 900.
   Native damage eviction remains authoritative in contested areas.
2. Combat ferry planning ranks compatible personnel by direct output per
   seat, preserves native size/route/ETA and pickup gates, evaluates the
   complete proposed cohort and the **actual** boarded manifest at departure,
   partial timeout and during transit before unload. The target must be
   currently observed. Only independent support already firing on that
   target contributes. A failed moving cargo retains the existing safe return
   owner, not discarded reservations; an executing native Unload is not
   interrupted by a partial-cargo reassessment. Engineer capture is a
   separate unchanged one-person mission. Existing air/land/sea transport
   owners share the same forecast.
3. Ordinary local attacks (including native/local Engage without a Job) have
   their own continuous target + observed rearm/ammo/HP effect window. AP026
   strategic-job activity no longer substitutes for this AP027 observation.
   Per-target pressure samples every 15 ticks, records positive HP changes
   without assuming why the enemy recovered, and aggregates only ordinary
   actors currently engaging with selected ready direct guns. If stalled
   and compatible *additional* idle ready guns can plausibly overcome the
   recovery plus useful progress margin, a single 180-tick concentration
   trial is offered through the ordinary owner. Otherwise release and
   450-tick effect retry; fresh sustained damage can reopen an opportunity.
   Home/self danger still overrides offensive release. Target changes/gaps
   reset evidence, actual weapon cycles are not effect.
4. Screened local attack ranking adds overallocated-volley penalty and
   actual selected weapon finish-time; existing emergency, finish and
   safe-route gates precede those preferences. A strong ready local counter
   may now displace an exposed slow deployed or multi-slot ordinary shooter
   using the selected native slot, rather than guessing the best slot.
5. Counter-production survey folds each available unit's armor-specific
   weapon quality into equivalent stock versus median currently buildable
   compatible types for that contact. Scale by current HP; cap each body at
   two equivalents; queued stock only half weight, not current fire. If no
   compatible reference can be built, retain legacy count. Each contact row
   remains independent, not an assertion that one unit covers every front.
6. AP026 opening capture priority safe inversion and asset scoring overflow
   hardening. AP026 economic priorities/actual ownership and income facts are
   otherwise retained.

## Deliberate scope boundaries

The selected direct-fire estimate is not real hit probability, received
damage, splash, full special-effect modeling, enemy repair expenditure, or
pathfinding. The 65% outgoing discount, 45% exposed HP risk buffer, quarter
target HP useful contribution, 90–540 tick evaluation bounds, and 15/180/450
tick reviews are research hypotheses, not empirically calibrated parameters.
Projected drop risk is pessimistic per passenger rather than a simulation
of enemy target allocation. Existing safe-path/authority checks remain.
Combat carrier **new procurement** remains disabled as in AP026: no exact
persistent cohort linked to a purchased carrier yet, so spending is not
authorized by a single passenger or by a speculative aggregate. Reuse real
idle transports and keep safe capture provisioning. Multi-carrier joint
landing, long-range air escort task ownership, contested garrison emergency
evacuation, and full special-effect simulation are not completed here. No
claim is made that all legacy autoplay paths are removed or that the new
contract alone fixes win rate.

## Validation

No Rust build, scenario run or 120-game benchmark in this workspace. User
compiles/tests natively. Do not treat a checked source package as a verified
candidate executable. Python review/benchmark tests are separate from Rust.

New pinned tests:
- `ap027_damage_not_headcount`
- `ap027_recovery_trial_is_bounded_and_gap_resets`
- `ap027_coverage_is_quality_and_health_weighted`
- `ap027_native_local_effect_without_job`

Start a short manual review using `tools/skylyn_review/skylyn_review.py --list`
and the same historical seed, rules/profile, factions, map, tick cap and
barracks-first setting for each policy. Default candidate stamp is
`AP-027 parent=AP-026 contract=3`. Use `--ap027 0 --ap026 1` for same-binary
AP026 policy and `--ap027 0 --ap026 0` for AP025 policy. AP027 requires
AP026 contract; if parent disabled its effective receipt is false.
Compare to a frozen AP025/AP026 binary too when possible.

Look for `ap027_garrison_rejected`, `ap027_garrison_release`,
`ap027_manifest_rejected`, `ap027_manifest_return`,
`ap027_pressure_trial`, `ap027_pressure_release`, debug
`ap027_counter_coverage`, and AP026 economy/asset/effect records.
Rejection log sampling is bounded; event counts are not a count of all
rejected proposals. In replays inspect target/route/actual occupants and
health trajectory, actual resource outcomes, whether troops found productive
alternatives, and whether any home defense or manual command regressed.
