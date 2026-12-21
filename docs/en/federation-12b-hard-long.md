# 12B: long Hard/Original AI benchmark

Baseline: `058c4945` (12A.3 evidence branch). This is benchmark tooling only;
reuse the existing 12A.3 release federation binary. No Rust/client/network
changes, no Adaptive VERA AI tests, no extra build. Hard selects Original AI
in the baseline's `SkirmishLaunch::computer_profile`.

## Run one matrix

Reuse the **same** 120-seat source map and layout as 12A.3, to preserve content
identity. If unavailable, generate a new synthetic fixture:

```powershell
python -m tools.federation_split fixture --out federation-120-source.map --size 500 --axis 2 --seats-per-tile 30
python -m tools.federation_split split --source federation-120-source.map --out federation-120-regions --axis 2
```

Use PowerShell from the repo root. Set paths and verify the OS logical CPU
numbering against the intended physical cores/CCD. The numbers below are
examples for a nested 8T/16T mask, not a detection of CPU topology. For this
comparison, preferably use four physical cores plus SMT within the same
eight-core/16-thread CCD. Do not mix CCDs (especially V-Cache and non-V-Cache)
if a same-CCD mask is available. The script requires the eight logical IDs
to be a subset of the sixteen and preflights both masks.

```powershell
$EXE = "E:/path/to/vera20k-federation.exe"
$RA2 = "I:/SteamLibrary/steamapps/common/Command & Conquer Red Alert II"
$SOURCE = "C:/path/to/federation-120-source.map"
$LAYOUT = "C:/path/to/federation-120-regions/layout.json"
$CPU8 = "24,25,26,27,28,29,30,31"
$CPU16 = "16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31"
$COMMON = @(
  "--exe", $EXE, "--ra2-dir", $RA2,
  "--source-map", $SOURCE, "--layout", $LAYOUT,
  "--cpu8", $CPU8, "--cpu16", $CPU16,
  "--ticks", "18000", "--warmup", "300", "--late-after", "9000",
  "--out", "evidence/12b-hard-18k"
)
python -m tools.federation_12b $COMMON --dry-run
python -m tools.federation_12b $COMMON
```

Return only `evidence/12b-hard-18k.zip`. Do not launch other workloads or
concurrent benchmark processes while measuring. Default seed 24301, one
repeat; six native runs in total. Optional later repeat on a second seed
(`--seed 24301 --seed 24311` runs both), or use `--repeat 2`, and
`--reverse-budgets` to change the budget order. Use a new output path each
time. The same runner accepts `--ticks 27000` or `--ticks 36000` for extra
long-run evidence when the matches survive. Do not omit failed/short runs.

| Mask | Monolith | Regional serial/parallel |
|---|---|---|
| 8 logical CPUs | 1 owner + 7 shared workers | 4 owners + 3 shared workers |
| 16 logical CPUs | 1 owner + 15 shared workers | 4 owners + 11 shared workers |

The regional configurations retain one logical-CPU slot of nominal
headroom, in line with 12A.3. Affinity is not proof of physical core
placement or that the OS runs exactly only the named count of threads.

## Evidence and decisions

- Native frames 1..18,000; frame 1 has no prior global commit interval.
  Primary timed windows after warmup, 301..9,000, and 9,001..18,000.
  Every measured frame included; fixed 300-frame subwindows, final partial
  window included. 22 ms used as latency budget, not a simulated FPS claim.
- Retain all native CSVs and 12A summaries; `matrix-summary.json` adds
  per-period timing percentiles, objects, counts of >22 ms frames, summed
  native-owner wall spans, max pre/post/phase/fence/permit spans, commit
  callback and slowest non-fence owner distribution. These overlap,
  including native-owner spans; do not add them or call them CPU time.
- Validate same-partition serial/parallel **and** same-case 8T/16T results
  by native final state hashes, exact per-owner object-count trajectory,
  and regional ledger/activity samples. A ratio is not reported for
  mismatched same-work samples. This is sampled parity, not continuous
  state equivalence or cross-platform proof.
- Long-duration completion required for a fixed-work score. A local game
  ending early or a failed case is preserved in logs/raw files, not
  extrapolated. A 27k run is not intrinsically better if battle work ended.
- Four regions still cut AI opponent sets and terrain; current playable
  maps force fixed FFA (AlliesAllowed=no), change the source-region seeds,
  and cannot fully support seam combat. Monolith/partition scores remain
  descriptive comparisons, never equivalent-gameplay speedup.
- Final regional kills/losses/spending and late boundary counters are
  workload indicators, not proof of sustained fighting. Zero cross-region
  damage must remain visible. No artificially injected traffic in this
  matrix. Native battle fixtures and migration rejection attribution remain
  separate follow-up work.
- Do not change difficulty to Adaptive VERA AI for this suite. AI is an
  evolving feature; real-game A/B comparisons are a later step.

## Next engineering gate

Compare both CPU budgets and post-9k latency. Investigate workload reductions,
early termination, loss of scaling, scheduler/fence spikes and any parity
mismatch before optimizing. Continue 12C continuous seam / general migration
work only with meaningful boundary correctness acceptance scenarios; the
long-run matrix by itself cannot demonstrate a single unified battlefield.
