# 12B — Hard/Original AI long-run CPU-topology matrix

Frames: 18000; warmup: 300; late window starts after frame 9000; fixed sub-window: 300. Seed 24301, one repeat per scenario.

119 AI + one unattended human, fixed FFA (AlliesAllowed=no), 120 seats, 2x2 split. Monolith has different geometry/AI trajectories; its ratio is descriptive only. Serial/parallel share the identical partition and are a same-work scheduling control. No injected traffic; no gameplay-equivalence claim. Over-subscribed pools are flagged per scenario.

| Scenario | CPU IDs | note | S/P elapsed | S/P late | mono/P (desc) | parity | mono frames |
|---|---|---|---:|---:|---:|---|---:|
| 8t-ccd0 | 0,1,2,3,4,5,6,7 | CCD0, 8 logical (4 physical + SMT), one CCD | 2.317x | 2.356x | — | OK | 9924/18000 |
| 8t-ccd1 | 24,25,26,27,28,29,30,31 | CCD1, 8 logical (4 physical + SMT), one CCD | 2.834x | 2.811x | — | OK | 9924/18000 |
| 4t-ccd0 | 0,2,4,6 | CCD0, 4 physical cores, no HT; over-subscribed pool | 3.055x | 3.039x | — | OK | 9924/18000 |
| 4t-ccd1 | 24,26,28,30 | CCD1, 4 physical cores, no HT; over-subscribed pool | 3.514x | 3.588x | — | OK | 9924/18000 |
| 16t-ccd0 | 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15 | CCD0, 16 logical (8 physical + SMT), one CCD | 2.753x | 2.761x | — | OK | 9924/18000 |
| 16t-ccd1 | 16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31 | CCD1, 16 logical (8 physical + SMT), one CCD | 2.890x | 2.933x | — | OK | 9924/18000 |
| 8t-ccd0+ccd1 | 0,2,4,6,16,18,20,22 | 8 physical cores, no HT: 4 CCD0 + 4 CCD1, cross-CCD | 2.919x | 3.009x | — | OK | 9924/18000 |
| 16t-mixed | 0,1,2,3,4,5,6,7,24,25,26,27,28,29,30,31 | 16 logical: 8 CCD0 + 8 CCD1, cross-CCD with SMT | 2.730x | 2.928x | — | OK | 9924/18000 |
| 8t-big-little | 0,2,16,18,20,22,24,26 | big/little emulation: 2 CCD0 + 6 CCD1 physical, no HT (2+6), cross-CCD | 3.140x | 3.304x | — | OK | 9924/18000 |

## Per-case timing detail

| Scenario | Case | Elapsed s | Late mean ms | Late P95 / P99 ms | Late >22ms | Late objects | Frames |
|---|---|---:|---:|---:|---:|---:|---|
| 8t-ccd0 | monolith | — | — | — | — | — | MatchEnded at 9924/18000 frames |
| 8t-ccd0 | serial | 102.653 | 7.847 | 15.155 / 18.274 | 22 | 5743 | 9001-18000 |
| 8t-ccd0 | parallel | 44.308 | 3.330 | 9.461 / 11.557 | 1 | 5743 | 9001-18000 |
| 8t-ccd1 | monolith | — | — | — | — | — | MatchEnded at 9924/18000 frames |
| 8t-ccd1 | serial | 132.616 | 10.117 | 17.596 / 21.057 | 54 | 5743 | 9001-18000 |
| 8t-ccd1 | parallel | 46.788 | 3.599 | 9.674 / 11.771 | 1 | 5743 | 9001-18000 |
| 4t-ccd0 | monolith | — | — | — | — | — | MatchEnded at 9924/18000 frames |
| 4t-ccd0 | serial | 139.678 | 10.549 | 32.991 / 39.655 | 707 | 5743 | 9001-18000 |
| 4t-ccd0 | parallel | 45.727 | 3.472 | 11.168 / 16.677 | 19 | 5743 | 9001-18000 |
| 4t-ccd1 | monolith | — | — | — | — | — | MatchEnded at 9924/18000 frames |
| 4t-ccd1 | serial | 173.348 | 13.563 | 37.046 / 44.436 | 803 | 5743 | 9001-18000 |
| 4t-ccd1 | parallel | 49.324 | 3.780 | 11.623 / 17.504 | 20 | 5743 | 9001-18000 |
| 16t-ccd0 | monolith | — | — | — | — | — | MatchEnded at 9924/18000 frames |
| 16t-ccd0 | serial | 100.554 | 7.599 | 13.724 / 16.268 | 9 | 5743 | 9001-18000 |
| 16t-ccd0 | parallel | 36.520 | 2.752 | 6.224 / 8.999 | 0 | 5743 | 9001-18000 |
| 16t-ccd1 | monolith | — | — | — | — | — | MatchEnded at 9924/18000 frames |
| 16t-ccd1 | serial | 125.760 | 9.754 | 16.539 / 19.456 | 33 | 5743 | 9001-18000 |
| 16t-ccd1 | parallel | 43.520 | 3.326 | 7.391 / 10.061 | 0 | 5743 | 9001-18000 |
| 8t-ccd0+ccd1 | monolith | — | — | — | — | — | MatchEnded at 9924/18000 frames |
| 8t-ccd0+ccd1 | serial | 123.276 | 9.638 | 16.832 / 20.142 | 41 | 5743 | 9001-18000 |
| 8t-ccd0+ccd1 | parallel | 42.229 | 3.203 | 8.527 / 11.020 | 0 | 5743 | 9001-18000 |
| 16t-mixed | monolith | — | — | — | — | — | MatchEnded at 9924/18000 frames |
| 16t-mixed | serial | 154.287 | 12.644 | 20.163 / 24.407 | 237 | 5743 | 9001-18000 |
| 16t-mixed | parallel | 56.517 | 4.318 | 8.501 / 13.200 | 0 | 5743 | 9001-18000 |
| 8t-big-little | monolith | — | — | — | — | — | MatchEnded at 9924/18000 frames |
| 8t-big-little | serial | 158.086 | 12.453 | 20.797 / 25.318 | 301 | 5743 | 9001-18000 |
| 8t-big-little | parallel | 50.343 | 3.769 | 9.893 / 12.784 | 2 | 5743 | 9001-18000 |

## Interpretation limits

- Native final hashes, per-owner object-count trajectories, ledgers and activity samples must match between serial and parallel before a ratio is reported. This is sampled parity, not continuous state equivalence.
- `native_owner_wall_sum_ms` overlaps across owners and is not CPU time; fence/phase/commit spans overlap. Do not add these diagnostics.
- Same-CCD masks isolate one chiplet; cross-CCD and big/little masks intentionally traverse the chiplet boundary and also change memory/cache topology, so differences are not pure core-count effects.
- Over-subscribed scenarios (4T) run more logical owners than physical cores; their latency reflects that contention and is not a like-for-like capacity comparison.
- A short or failed match is preserved, not extrapolated. See matrix-summary.json and raw CSVs.
- The monolith reached MatchEnded at 9,924 / 18,000 frames in every scenario (different AI opponent set/trajectory). It is retained as descriptive context only; no 18,000-frame monolith/parallel ratio is reported. Serial and parallel completed the full 18,000 frames (4 regions x 18,000 = 72,000 total frames) and gate each scenario.
