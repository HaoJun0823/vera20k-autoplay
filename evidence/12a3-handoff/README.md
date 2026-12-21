# Federation 12A.3 handoff-x — PASSED

Base: 12A.2 `86ebab29e4`. Patch commit: `5d5ef3aaec`.
Binary SHA-256: `2957812f1e2db2962b137faaeae5af972fcf4a6e14c1f350ac4489d215e3204d`.

Preflight (asset-free): `exe --native-adapter-smoke-only` -> PREFLIGHT_EXIT=0,
both `native_adapter_fresh_source_passed` and `native_adapter_raw_restore_passed`
(raw restore used anchor -2, proving exact raw-state preservation).

Run: `python -m tools.federation_12a1_suite --scenario handoff-x --fail-fast \
  --out evidence/12a3-handoff`, CPU 24-31, 500x500 / 2x2, 120 seats, fixed FFA,
Hard, seed 24301, 600 ticks, serial + parallel.

## Result: PASSED (first passing gate in the 12A.x series)

HANDOFF_EXIT=0. Both slots: source_status=ready, handoff_status=committed,
reject= (empty), real global identity and destination ID, actual crossed_frame.

| slot | global | crossed_frame | dest_id |
|---|---|---|---|
| 0->1 | 0/463 | 83 | 6648 |
| 2->3 | 2/469 | 82 | 6799 |

fixture_eligible=2, queued=2, crossed=2, conversion=1.0.
serial/parallel samples match, fixture_qualified=true, S/P elapsed=2.578x.
New diagnostics confirm disguise_pristine=true, disguised=false, idle timers.
This is a controlled fixture with 2 real migrations, NOT a natural battlefield
or an active-traffic performance claim.
