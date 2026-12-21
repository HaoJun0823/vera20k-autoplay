# 12B Hard AI long-run CPU-topology matrix

Nine CPU masks on an API-detected Ryzen 9 7950X3D
(16 physical cores / 32 logical threads; CCD0 = logical 0-15, CCD1 = 16-31;
SMT siblings are adjacent pairs).

- 18,000 frames per run; warmup 300; late window 9001-18000; seed 24301.
- Each scenario runs monolith / serial / parallel (3 native runs).
- Serial/parallel share the identical 120-seat 2x2 partition and are the
  same-work scheduling control; native final hashes, per-owner object-count
  trajectories, ledgers and activity samples match in all nine scenarios.
  S/P elapsed ranges 2.317x-3.514x.
- The monolith reached MatchEnded at 9,924 / 18,000 frames in every scenario
  (different AI opponent set/trajectory). It is retained as descriptive-only;
  no 18k monolith/parallel ratio is reported. Serial/parallel completed all
  18,000 frames (4 regions x 18,000 = 72,000 total frames).
- `matrix-summary.json` has per-scenario masks, completion, early/late timing
  percentiles, parity and ratios; `report.md` is the generated matrix report;
  each `<scenario>/` holds the raw 12A summary, report and per-frame CSVs.

Over-subscribed 4T scenarios run 4 region owners + 1 worker on 4 logical
cores; cross-CCD and big/little masks also change memory/cache topology.
No injected traffic; no gameplay-equivalence or cross-platform claim.

See `G:/Downloads/FEDERATION_12B_HARD_LONG_REPORT.md` for the Chinese report.
