# Federation 12A.3 remaining smoke cases — ALL PASSED

Same binary as 12a3-handoff (`2957812f1e2d...`). Run after handoff-x passed:

```
python -m tools.federation_12a1_suite --scenario handoff-y --scenario march-x \
  --scenario march-y --scenario pursuit --fail-fast --out evidence/12a3-smoke-rest
```

CPU 24-31, 500x500 / 2x2, 120 seats, fixed FFA, Hard, seed 24301.

## Result: REST_EXIT=0, no skipped cases

| preset | ticks | attempted | eligible | crossed | latched | S/P | status |
|---|---:|---:|---:|---:|---:|---:|---|
| handoff-y | 600 | 2 | 2 | 2 | 0 | 2.236x | PASSED |
| march-x | 800 | 2 | 2 | 2 | 0 | 2.293x | PASSED |
| march-y | 800 | 2 | 2 | 2 | 0 | 2.446x | PASSED |
| pursuit | 1000 | 4 | 4 | 4 | 4 | 2.387x | PASSED |

Every case: serial/parallel samples match, minimum_traffic_met=true,
fixture_qualified=true, source_status=ready, handoff_status=committed.
Pursuit real receipts include attack_accepted=1, attack_latched=1 with
first_accepted_frame=first_latched_frame=84 (a real native target latch).

These are controlled test-only fixtures with 2-4 migrations each. S/P ratios
are NOT active-traffic speedups and do not prove 100v100 cross-seam combat or
full native state equivalence. Pressure matrix and natural games not run here.
