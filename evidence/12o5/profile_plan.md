# 12O.5 Profile capability and plan

## Capability probe (measured 2026-12-22, this session)

- `wpr -start CPU -start DiskIO` -> `Failed to enable the policy to profile system performance`,
  Error code `0xc5585011`. Reason: current process is **not administrator**
  (`is_admin=False` from WindowsPrincipal check). `wpr -stop` then reports
  `0xc5583000` (no trace running). No ETL produced.
- `xperf.exe` present at Windows Kits path but kernel trace also requires admin;
  not attempted after wpr failure.
- `typeperf.exe` available; counters present:
  `\Processor Information(*)\% Processor Time`,
  `\Processor Information(*)\% Processor Utility`,
  `\FileSystem Disk Activity(*)\FileSystem Bytes Written`.

Conclusion: **ETW call-stack sampling (wpr/xperf) unavailable in this session**
(no admin). This matches checkpoint clause "若无工具记录 unavailable".
Substitute: `typeperf` system-level CPU utilisation + disk IO during a native
timing run. This gives utilisation/throughput, **not** per-function stacks;
no hotspot attribution is claimed from it.

## Plan (execute after 8T/16T 18k complete, to avoid CPU contention)

1. One 600-frame 4-seat parallel-audit run on battle.map, CPUs 24-31, workers 3,
   while `typeperf` samples `\Processor Information(_Total)\% Processor Time`,
   per-CPU utilisation (24-31), and disk bytes at 1s interval to a CSV.
2. Keep profiling wall-time separate from matched durable-advance timings; do
   not count it as a performance result.
3. Report utilisation/IO and mark call-stack profiling as unavailable.

## 3x repeated timing (checkpoint requires >=3 identical-input repeats)

- Same input/build/affinity/disk: battle.map, 4 seats, mode 1, seed 24301,
  CPUs 24-31, workers 3, 600 frames, default (audit+timing) matrix.
- Run 3 times into distinct OUT dirs, preserve execution order and all samples.
- Report mean/p50/p95/p99/max of matched durable advance and wall time per run.
- Only if a hotspot is attributable would a 12O.5 patch be justified; none is
  claimed from typeperf utilisation alone.
