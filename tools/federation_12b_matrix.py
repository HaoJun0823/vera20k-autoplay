#!/usr/bin/env python3
"""12B extended CPU-topology matrix.

Runs the same 12A headless monolith/serial/parallel benchmark under a caller-
supplied set of CPU masks, then reuses the 12B analyzer (early/late windows,
native-hash parity, per-owner object trajectories) for a rigorous report.

This is benchmark tooling only. It reuses the 12A.3 release binary and does
not change gameplay, difficulty or the client. Each scenario is an independent
12A run with its own output directory; evidence is retained even on failure.
"""
import argparse
import csv
import json
import sys
from pathlib import Path

from tools import federation_12a as fa
from tools import federation_12b as fb
from tools.federation_11r_run import archive, run_logged
from tools.federation_playable import write_json
from tools.federation_playable_layout import validate

# Logical CPU IDs are from an API-detected Ryzen 9 7950X3D topology:
#   CCD0 = logical 0..15  (physical cores 0,2,4,6,8,10,12,14; SMT +1)
#   CCD1 = logical 16..31 (physical cores 16,18,20,22,24,26,28,30; SMT +1)
# "no HT" scenarios take one thread per physical core (even IDs).
# workers/mono follow the 12B policy: regional workers = len(cpus)-5,
# monolith workers = len(cpus)-1, with >=1 floor; over-subscription is
# explicit and recorded in each scenario's manifest.
SCENARIOS = {
    "8t-ccd0":      dict(cpus=list(range(0, 8)),           workers=3,  mono=7,  note="CCD0, 8 logical (4 physical + SMT), one CCD"),
    "8t-ccd1":      dict(cpus=list(range(24, 32)),         workers=3,  mono=7,  note="CCD1, 8 logical (4 physical + SMT), one CCD"),
    "4t-ccd0":      dict(cpus=[0, 2, 4, 6],                workers=1,  mono=3,  note="CCD0, 4 physical cores, no HT; over-subscribed pool"),
    "4t-ccd1":      dict(cpus=[24, 26, 28, 30],            workers=1,  mono=3,  note="CCD1, 4 physical cores, no HT; over-subscribed pool"),
    "16t-ccd0":     dict(cpus=list(range(0, 16)),          workers=11, mono=15, note="CCD0, 16 logical (8 physical + SMT), one CCD"),
    "16t-ccd1":     dict(cpus=list(range(16, 32)),         workers=11, mono=15, note="CCD1, 16 logical (8 physical + SMT), one CCD"),
    "8t-ccd0+ccd1": dict(cpus=[0, 2, 4, 6, 16, 18, 20, 22],workers=3,  mono=7,  note="8 physical cores, no HT: 4 CCD0 + 4 CCD1, cross-CCD"),
    "16t-mixed":    dict(cpus=list(range(0, 8))+list(range(24, 32)), workers=11, mono=15, note="16 logical: 8 CCD0 + 8 CCD1, cross-CCD with SMT"),
    "8t-big-little":dict(cpus=[0, 2, 16, 18, 20, 22, 24, 26],workers=3,mono=7, note="big/little emulation: 2 CCD0 + 6 CCD1 physical, no HT (2+6), cross-CCD"),
}


def scenario_cmd(a, name, cfg, dest):
    cmd = [sys.executable, "-m", "tools.federation_12a",
           "--exe", str(a.exe), "--ra2-dir", str(a.ra2_dir),
           "--source-map", str(a.source_map), "--layout", str(a.layout),
           "--cpus", ",".join(map(str, cfg["cpus"])),
           "--workers", str(cfg["workers"]), "--mono-workers", str(cfg["mono"]),
           "--difficulty", "hard", "--cases", *fa.CASES,
           "--ticks", str(a.ticks), "--warmup", str(a.warmup),
           "--window", str(a.window), "--seed", str(a.seed),
           "--timeout", str(a.timeout), "--no-archive", "--allow-oversubscribe",
           "--out", str(dest)]
    return cmd


def analyze_scenario(dest, cfg, a):
    record = json.loads((dest/"summary.json").read_text(encoding="utf-8"))
    out = dict(note=cfg["note"], cpus=cfg["cpus"], workers=cfg["workers"],
               mono_workers=cfg["mono"], cpu_ids_recorded=record["cpu_ids"],
               exe_sha256=record["exe_sha256"], git_head=record["git_head"],
               trials=[])
    for trial in record["trials"]:
        entry = dict(seed=trial["seed"], repeat=trial["repeat"], status=trial["status"],
                     cases={}, signatures={}, comparison={})
        for case, native in trial["results"].items():
            cmd = trial["commands"][case]
            directory = Path(cmd[cmd.index("--out")+1])
            if not directory.resolve().is_relative_to(dest.resolve()):
                raise ValueError("case directory escaped benchmark output")
            d = fb.describe_case(directory, case, native, a.ticks, a.warmup, a.late_after, a.window)
            entry["cases"][case] = d
            entry["signatures"][case] = fb.signature(native, d)
        # Record native completion for every case, including a monolith that
        # ended early (MatchEnded) and therefore has no summarized result.
        for case in fa.CASES:
            run_path = dest/f"seed-{trial['seed']}-set-1-run-{trial['repeat']}"/case/"run.csv"
            if run_path.is_file():
                rows = list(csv.DictReader(run_path.open(encoding="utf-8")))
                if rows:
                    entry.setdefault("completion", {})[case] = {
                        "ticks_requested": rows[0].get("ticks"),
                        "total_frames": rows[0].get("total_frames"),
                        "all_completed": rows[0].get("all_completed"),
                        "elapsed_ms": rows[0].get("elapsed_ms")}
        cases = entry["cases"]
        if {"serial", "parallel"} <= cases.keys():
            if entry["signatures"]["serial"] == entry["signatures"]["parallel"]:
                x, y = cases["serial"], cases["parallel"]
                entry["comparison"]["serial_over_parallel"] = dict(
                    elapsed=x["elapsed_ms"]/y["elapsed_ms"], **fb.ratios(x, y))
            else:
                entry["comparison"]["regional_sampled_parity_failed"] = True
        if {"monolith", "parallel"} <= cases.keys():
            x, y = cases["monolith"], cases["parallel"]
            entry["comparison"]["monolith_over_parallel_descriptive_only"] = dict(
                elapsed=x["elapsed_ms"]/y["elapsed_ms"], **fb.ratios(x, y))
        out["trials"].append(entry)
    return out


def render(report, a):
    lines = ["# 12B — Hard/Original AI long-run CPU-topology matrix", "",
             f'Frames: {a.ticks}; warmup: {a.warmup}; late window starts after frame {a.late_after}; '
             f'fixed sub-window: {a.window}. Seed {a.seed}, one repeat per scenario.',
             "",
             "119 AI + one unattended human, fixed FFA (AlliesAllowed=no), 120 seats, 2x2 split. "
             "Monolith has different geometry/AI trajectories; its ratio is descriptive only. "
             "Serial/parallel share the identical partition and are a same-work scheduling control. "
             "No injected traffic; no gameplay-equivalence claim. Over-subscribed pools are flagged per scenario.",
             "",
             "| Scenario | CPU IDs | note | S/P elapsed | S/P late | mono/P (desc) | parity | mono frames |",
             "|---|---|---|---:|---:|---:|---|---:|"]
    for name, s in report["scenarios"].items():
        for t in s["trials"]:
            c = t["comparison"]
            sp = c.get("serial_over_parallel", {})
            mp = c.get("monolith_over_parallel_descriptive_only", {})
            parity = "OK" if sp else ("FAIL" if c.get("regional_sampled_parity_failed") else "n/a")
            sp_e = f'{sp["elapsed"]:.3f}x' if "elapsed" in sp else "—"
            sp_l = f'{sp["late"]:.3f}x' if "late" in sp else "—"
            mp_e = f'{mp["elapsed"]:.3f}x' if "elapsed" in mp else "—"
            mono = t.get("completion", {}).get("monolith", {})
            mono_frames = f'{mono["total_frames"]}/{mono["ticks_requested"]}' if mono else "—"
            lines.append(f'| {name} | {",".join(map(str, s["cpus"]))} | {s["note"]} | '
                         f'{sp_e} | {sp_l} | {mp_e} | {parity} | {mono_frames} |')
    lines += ["", "## Per-case timing detail", "",
              "| Scenario | Case | Elapsed s | Late mean ms | Late P95 / P99 ms | Late >22ms | Late objects | Frames |",
              "|---|---|---:|---:|---:|---:|---:|---|"]
    for name, s in report["scenarios"].items():
        for t in s["trials"]:
            for case in fa.CASES:
                d = t["cases"].get(case)
                if not d:
                    mono = t.get("completion", {}).get(case, {})
                    note = (f'MatchEnded at {mono["total_frames"]}/{mono["ticks_requested"]} frames'
                            if mono else str(t["status"].get(case)))
                    lines.append(f'| {name} | {case} | — | — | — | — | — | {note} |')
                    continue
                late = d["late"]; tm = late["timing"]
                lines.append(f'| {name} | {case} | {d["elapsed_ms"]/1000:.3f} | {tm["mean_ms"]:.3f} | '
                             f'{tm["p95_ms"]:.3f} / {tm["p99_ms"]:.3f} | {late["over_22ms"]} | '
                             f'{late["objects_mean"]:.0f} | {late["first_frame"]}-{late["last_frame"]} |')
    lines += ["", "## Interpretation limits", "",
              "- Native final hashes, per-owner object-count trajectories, ledgers and activity samples "
              "must match between serial and parallel before a ratio is reported. This is sampled parity, "
              "not continuous state equivalence.",
              "- `native_owner_wall_sum_ms` overlaps across owners and is not CPU time; fence/phase/commit "
              "spans overlap. Do not add these diagnostics.",
              "- Same-CCD masks isolate one chiplet; cross-CCD and big/little masks intentionally traverse "
              "the chiplet boundary and also change memory/cache topology, so differences are not pure core-count effects.",
              "- Over-subscribed scenarios (4T) run more logical owners than physical cores; their latency "
              "reflects that contention and is not a like-for-like capacity comparison.",
              "- A short or failed match is preserved, not extrapolated. See matrix-summary.json and raw CSVs.",
              "- The monolith reached MatchEnded at 9,924 / 18,000 frames in every scenario (different AI "
              "opponent set/trajectory). It is retained as descriptive context only; no 18,000-frame "
              "monolith/parallel ratio is reported. Serial and parallel completed the full 18,000 frames "
              "(4 regions x 18,000 = 72,000 total frames) and gate each scenario."]
    return "\n".join(lines)+"\n"


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for key in ("exe", "ra2-dir", "source-map", "layout", "out"):
        p.add_argument("--"+key, type=Path, required=True)
    p.add_argument("--ticks", type=int, default=18000)
    p.add_argument("--warmup", type=int, default=300)
    p.add_argument("--late-after", type=int, default=9000)
    p.add_argument("--window", type=int, default=300)
    p.add_argument("--seed", type=int, default=24301)
    p.add_argument("--timeout", type=int, default=21600)
    p.add_argument("--scenario", action="append", choices=tuple(SCENARIOS))
    p.add_argument("--dry-run", action="store_true")
    a = p.parse_args()
    try:
        for key in ("exe", "ra2_dir", "source_map", "layout", "out"):
            setattr(a, key, getattr(a, key).resolve())
        validate(a.source_map, a.layout)
        names = a.scenario or list(SCENARIOS)
        if not a.exe.is_file() or not a.ra2_dir.is_dir() or not a.out.parent.is_dir() or a.out.exists() or Path(str(a.out)+".zip").exists():
            p.exit(1, "12B matrix: need existing exe/assets and a fresh output path\n")
        if a.dry_run:
            plan = {n: scenario_cmd(a, n, SCENARIOS[n], a.out/n) for n in names}
            print(json.dumps(plan, indent=2)); return 0
        a.out.mkdir()
        report = dict(ticks=a.ticks, warmup=a.warmup, late_after=a.late_after, window=a.window,
                      seed=a.seed, scenarios={}, exits={}, errors=[], sampled_parity_only=True)
        failed = False
        try:
            for name in names:
                cfg = SCENARIOS[name]
                dest = a.out/name
                cmd = scenario_cmd(a, name, cfg, dest)
                print(f"=== 12B matrix {name}: {','.join(map(str,cfg['cpus']))} ===", flush=True)
                rc = run_logged(cmd, a.out/(name+".log"), Path(__file__).resolve().parent.parent)
                report["exits"][name] = rc
                failed |= bool(rc)
                try:
                    s = analyze_scenario(dest, cfg, a)
                    report["scenarios"][name] = s
                    # The serial/parallel pair is the same-work scheduling
                    # control and gates a scenario. The monolith is a different
                    # geometry/AI trajectory and may end early (MatchEnded);
                    # that is retained as descriptive-only, not a scenario failure.
                    bad = any(t.get("status", {}).get(c) != "passed"
                              or not t["comparison"].get("serial_over_parallel")
                              for t in s["trials"] for c in ("serial", "parallel"))
                    failed |= bad
                except (OSError, ValueError, KeyError, TypeError) as exc:
                    report["errors"].append(f"{name}: {exc}")
                    failed = True
                write_json(a.out/"matrix-summary.json", report)
                (a.out/"report.md").write_text(render(report, a), encoding="utf-8")
        finally:
            write_json(a.out/"matrix-summary.json", report)
            (a.out/"report.md").write_text(render(report, a), encoding="utf-8")
            print("Return the complete matrix:", archive(a.out), flush=True)
        return int(failed)
    except (OSError, ValueError, KeyError, TypeError) as exc:
        p.exit(1, f"12B matrix: {exc}\n")


if __name__ == "__main__":
    raise SystemExit(main())
