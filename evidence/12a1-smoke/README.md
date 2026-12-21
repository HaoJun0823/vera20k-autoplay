# Federation 12A.1 smoke evidence (failed traffic gates, preserved)

Base: `d7ce680a38` (12A). Patch commit: `2a3cd19e62`.
Binary SHA-256: `239a0f8b8c6e3e02ef3c2cf8533246a2c89faf3e7c5d2402646f37a3ae134d8c`.

Run: `python -m tools.federation_12a1_suite --tier smoke --out evidence/12a1-smoke`,
CPU 24–31, 500x500 source, 2x2 owners, 120 seats, fixed FFA, Hard, seed 24301.

## Outcome

All 10 native runs (5 presets x serial/parallel) completed normally; serial/parallel
samples match in every case (`regional_samples_match=true`). All 5 presets FAILED
their preregistered fixture traffic minimums and were preserved as evidence
(`SMOKE_EXIT=1`). See `suite-summary.json` and each `*/summary.json`.

| preset | fixture | minimum | fixture_crossed |
|---|---|---|---:|
| handoff-x | handoff:x:80:80:1:1 | 2 | 0 |
| handoff-y | handoff:y:80:80:1:1 | 2 | 0 |
| march-x | march:x:80:80:1:1 | 2 | 0 |
| march-y | march:y:80:80:1:1 | 2 | 0 |
| pursuit | pursuit:x:80:80:1:2 | 4 + 1 latch | 0 |

## Root cause (measured, not inferred)

`strict-fixture.csv`: every source MTNK was created natively (`fixture_spawned ==
attempted`) but 100% returned source_status `ineligible_health_or_ammo`;
`fixture_eligible = fixture_queued = fixture_crossed = 0`. Destination status `ready`.
The first-rejection classifier (`native_probe/transfer.rs::checked_payload`) shows the
hit is `actor.ammo().is_some()` — a pre-existing strict contract also present in the
12A base. Native construction (`world_spawn/construction.rs:539`) installs
`TechnoAmmo` on every unit, so a freshly spawned MTNK always carries `ammo()`.

This is the same root cause as 12A's `pressure_candidates=0`. Per the 12A.1 document,
failed gates are preserved and conditions are not relaxed retroactively. No valid
controlled cross-region traffic was exercised; the S/P ratios here are native-step
scheduling ratios under zero fixture traffic, NOT active-traffic speedups.
