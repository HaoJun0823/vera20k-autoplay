#!/usr/bin/env python3
"""Manual 11G analysis when a match ends early (MatchEnded before tick limit).

The official federation_11g.analyze() rejects any region whose reason != "Limit",
so a match that resolves before the requested tick count yields an empty report.
This script reads the raw CSVs as-is and computes the same stats on the frames
that actually ran, so the native-vs-partition comparison is still usable.
"""
import csv
import math
import statistics
import sys
from pathlib import Path


def read_rows(path):
    rows = []
    with path.open(newline="", encoding="utf-8") as f:
        for r in csv.DictReader(f):
            rows.append({
                "tick": int(r["tick"]),
                "ms": float(r["ms"]),
                "host_ms": float(r["host_ms"]) if "host_ms" in r else float(r["ms"]),
                "objects": int(r["objects"]) if "objects" in r else None,
            })
    return rows


def pct(vals, p):
    vals = sorted(vals)
    if not vals:
        return float("nan")
    k = (len(vals) - 1) * p / 100.0
    lo, hi = math.floor(k), math.ceil(k)
    if lo == hi:
        return vals[lo]
    return vals[lo] * (hi - k) + vals[hi] * (k - lo)


def summarize(path, warmup=300):
    manifest = {}
    with (path / "run.csv").open(newline="", encoding="utf-8") as f:
        manifest = next(csv.DictReader(f))
    regions = []
    with (path / "regions.csv").open(newline="", encoding="utf-8") as f:
        regions = list(csv.DictReader(f))
    elapsed_ms = float(manifest["elapsed_ms"])
    per_region = []
    for row in regions:
        idx = int(row["region"])
        rows = read_rows(path / f"region-{idx}.csv")
        late = rows[warmup:]
        host = [r["host_ms"] for r in late]
        objs = [r["objects"] for r in late if r["objects"] is not None]
        per_region.append({
            "region": idx,
            "reason": row["reason"],
            "frames": int(row["frames"]),
            "own_elapsed_ms": float(row["elapsed_ms"]),
            "mean_ms": statistics.fmean(host),
            "p95_ms": pct(host, 95),
            "p99_ms": pct(host, 99),
            "max_ms": max(host),
            "over_budget_pct": 100.0 * sum(1 for h in host if h > 22.0) / len(host),
            "late_objects_mean": statistics.fmean(objs) if objs else None,
            "hash": row["hash"],
        })
    total_frames = sum(r["frames"] for r in per_region)
    return {
        "elapsed_ms": elapsed_ms,
        "total_frames": total_frames,
        "all_completed": manifest["all_completed"],
        "ticks_requested": int(manifest["ticks"]),
        "per_region": per_region,
        "worst_late_p95_ms": max(r["p95_ms"] for r in per_region),
        "worst_late_p99_ms": max(r["p99_ms"] for r in per_region),
        "agg_late_objects": sum(r["late_objects_mean"] or 0 for r in per_region),
    }


def main():
    root = Path(sys.argv[1])
    warmup = int(sys.argv[2]) if len(sys.argv) > 2 else 300
    cases = {}
    for name in ("monolithic", "partition_plain", "joint_idle"):
        cases[name] = summarize(root / name, warmup)

    for name, d in cases.items():
        print(f"\n=== {name} ===")
        print(f"  wall elapsed      : {d['elapsed_ms']/1000:.3f} s")
        print(f"  frames (total)    : {d['total_frames']}  (requested {d['ticks_requested']}/region)")
        print(f"  all_completed     : {d['all_completed']}")
        print(f"  worst late P95    : {d['worst_late_p95_ms']:.3f} ms")
        print(f"  worst late P99    : {d['worst_late_p99_ms']:.3f} ms")
        print(f"  aggregate objects : {d['agg_late_objects']:.0f}")
        for r in d["per_region"]:
            print(f"    r{r['region']} {r['reason']:<10} frames={r['frames']:<6} "
                  f"mean={r['mean_ms']:.3f} p95={r['p95_ms']:.3f} p99={r['p99_ms']:.3f} "
                  f"max={r['max_ms']:.3f} over22={r['over_budget_pct']:.1f}% "
                  f"objs={r['late_objects_mean']:.0f}" if r["late_objects_mean"] is not None else
                  f"    r{r['region']} {r['reason']}")

    mono = cases["monolithic"]
    joint = cases["joint_idle"]
    plain = cases["partition_plain"]
    # Each owner runs its OWN local frames in parallel. Wall time = group
    # completion time, NOT (sum of all owners' frames) / wall time.
    mono_local = mono["per_region"][0]["frames"]                    # 1 Simulation, 120 seats
    joint_local = max(r["frames"] for r in joint["per_region"])     # 4 Simulations, 30 seats each
    mono_ms_per_local_frame = mono["elapsed_ms"] / mono_local
    joint_ms_per_local_frame = joint["elapsed_ms"] / joint_local
    mono_projected_9000 = mono_ms_per_local_frame * 9000

    print("\n=== native (monolithic) vs our implementation (joint_idle) ===")
    print(f"  mono local frames  : {mono_local} (1 Simulation, 120 seats, 119 AI)")
    print(f"  joint local frames : {joint_local} per owner (4 Simulations, 30 seats, 29 AI each)")
    print(f"  mono wall/own-frame: {mono_ms_per_local_frame:.4f} ms  "
          f"({mono['elapsed_ms']/1000:.2f}s / {mono_local} frames)")
    print(f"  joint wall/own-frame: {joint_ms_per_local_frame:.4f} ms  "
          f"({joint['elapsed_ms']/1000:.2f}s / {joint_local} frames)")
    print(f"  mono projected 9000 frames: {mono_projected_9000/1000:.2f} s")
    print(f"  completion speedup (same local frames): {mono_projected_9000/joint['elapsed_ms']:.3f}x")
    print(f"  joint speedup per own-frame: {mono_ms_per_local_frame/joint_ms_per_local_frame:.3f}x")
    print(f"  mono / joint elapsed ratio (raw, different frames): {mono['elapsed_ms']/joint['elapsed_ms']:.3f}x")
    print(f"  worst late P95 mono/joint: {mono['worst_late_p95_ms']:.3f} / "
          f"{joint['worst_late_p95_ms']:.3f} ms "
          f"(joint {joint['worst_late_p95_ms']/mono['worst_late_p95_ms']:.3f}x)")
    print(f"  worst late P99 mono/joint: {mono['worst_late_p99_ms']:.3f} / "
          f"{joint['worst_late_p99_ms']:.3f} ms "
          f"(joint {joint['worst_late_p99_ms']/mono['worst_late_p99_ms']:.3f}x)")
    print(f"  aggregate objects mono/joint: {mono['agg_late_objects']:.0f} / "
          f"{joint['agg_late_objects']:.0f} "
          f"(ratio {joint['agg_late_objects']/mono['agg_late_objects']:.3f})")

    print("\n=== joint_idle vs partition_plain (coordinator overhead) ===")
    print(f"  joint/plain elapsed ratio: {joint['elapsed_ms']/plain['elapsed_ms']:.3f}x")
    print(f"  plain hashes : {[r['hash'] for r in plain['per_region']]}")
    print(f"  joint hashes : {[r['hash'] for r in joint['per_region']]}")


if __name__ == "__main__":
    main()
