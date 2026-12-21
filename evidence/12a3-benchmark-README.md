# 12A.3 benchmark evidence

Three official benchmark suites re-run on the 12A.3 binary (SHA-256
`2957812f1e2db2962b137faaeae5af972fcf4a6e14c1f350ac4489d215e3204d`,
git `15b6b0f873`, CPU 24–31, 8T). Exact original 12A parameters; no gate relaxed.

| Directory | Test | Gate | Result |
|---|---|---|---|
| `12a3-burst/` | short cross-region pressure `2400:3200:128:8` | `crossed>=1` | PASS: crossed=6, candidates=896, RC=0 |
| `12a3-sustained/` | sustained pressure `1200:7200:128:32` | `crossed>=10` | PASS: crossed=16, candidates=21079, RC=0 |
| `12a3-natural/` | natural games, 2 seeds x 2 repeats x 3 cases | none (idle) | 12 runs passed, S/P median 2.61x |

`measured_traffic.crossed` is the post-warmup window (window=200) counter used
for gating; `strict-activity.csv` is the full 8000-frame cumulative trace
(burst 30383, sustained 75638). Both are recorded as-is.

This is the first non-zero cross-region traffic on the pressure-injector path
in the 12A.x series: 12A.3 accepts the native constructor's reload clock and
pointer-free disguise state in `transfer::eligible`, the same gate used by
`playable.rs:670`. `impact_delivered=0` — the evidence is unit migration, not
cross-seam damage. See `G:/Downloads/FEDERATION_12A3_BENCHMARK_REPORT.md`.
