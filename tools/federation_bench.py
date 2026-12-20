#!/usr/bin/env python3
"""11A: compare identical independent skirmishes, not a seamless world."""
import argparse
import csv
import json
import math
from pathlib import Path
import subprocess

from tools.authority_bench import pin, read_samples, sha256, stats


def table(path):
    with path.open(newline="", encoding="utf-8") as stream:
        return list(csv.DictReader(stream))


def collect(path, mode, n, computers, workers, ticks, warmup):
    manifest, = table(path / "run.csv")
    expected = {"mode": mode.capitalize(), "instances": str(n),
                "shared_workers": str(workers), "seats": str(n * (computers + 1)),
                "computers": str(n * computers), "ticks": str(ticks),
                "total_frames": str(n * ticks), "all_completed": "true"}
    if any(manifest.get(k) != v for k, v in expected.items()):
        raise ValueError(f"{path}: run manifest mismatch")
    elapsed = float(manifest["elapsed_ms"])
    if not math.isfinite(elapsed) or elapsed <= 0:
        raise ValueError(f"{path}: invalid elapsed time")
    regions = table(path / "regions.csv")
    if len(regions) != n:
        raise ValueError(f"{path}: missing regions")
    seats = table(path / "seats.csv")
    planned = [{"global_id": str(r*(computers+1)+s), "region": str(r),
                "local_slot": str(s), "kind": "Local" if s == 0 else "Computer"}
               for r in range(n) for s in range(computers+1)]
    if seats != planned:
        raise ValueError(f"{path}: incorrect seat directory")
    results = []
    signatures = []
    for region, row in enumerate(regions):
        if row["region"] != str(region) or row["reason"] != "Limit" or int(row["frames"]) != ticks:
            raise ValueError(f"{path}: incomplete region {region}")
        samples = read_samples(path / f"region-{region}.csv", ticks, "federation")
        last = samples[-1]
        if (int(row["world_tick"]), int(row["objects"])) != (last["world_tick"], last["objects"]):
            raise ValueError(f"{path}: final sample mismatch")
        if len(row["hash"]) != 16 or any(c not in "0123456789abcdef" for c in row["hash"]):
            raise ValueError(f"{path}: invalid final hash")
        signatures.append((row["hash"], [(s["world_tick"], s["objects"]) for s in samples]))
        own_elapsed = float(row["elapsed_ms"])
        if not math.isfinite(own_elapsed) or own_elapsed <= 0:
            raise ValueError(f"{path}: invalid region elapsed time")
        results.append(dict(region=region, final_hash=row["hash"], objects=last["objects"],
                            elapsed_ms=own_elapsed,
                            **stats([s["host_ms"] for s in samples[warmup:]])))
    return dict(elapsed_ms=elapsed, aggregate_frames_per_second=n*ticks*1000/elapsed,
                worst_region_p95_ms=max(r["p95_ms"] for r in results),
                regions=results), signatures


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("exe", "ra2-dir", "out"):
        p.add_argument("--" + name, type=Path, required=True)
    p.add_argument("--map", type=Path, action="append", required=True)
    p.add_argument("--cpus", required=True, help="eight logical CPU IDs, e.g. 0,1,2,3,4,5,6,7")
    p.add_argument("--instances", type=int, default=4)
    p.add_argument("--computers", type=int, default=29)
    p.add_argument("--workers", type=int, default=4)
    p.add_argument("--ticks", type=int, default=3000)
    p.add_argument("--warmup", type=int, default=300)
    p.add_argument("--seed", type=int, default=24301)
    p.add_argument("--difficulty", choices=("mixed", "easy", "normal", "hard", "vera"), default="hard")
    p.add_argument("--parallel-first", action="store_true", help="reverse order for a repeat")
    a = p.parse_args()
    try:
        cpus = [int(i) for i in a.cpus.split(",")]
        if len(cpus) != 8 or len(set(cpus)) != 8 or min(cpus) < 0:
            raise ValueError("exactly eight distinct nonnegative CPU IDs required")
        if not (1 <= a.instances <= 7 and 1 <= a.workers <= 8-a.instances
                and 1 <= a.computers <= 119 and 0 <= a.warmup < a.ticks <= 1_000_000
                and 0 <= a.seed <= 2**32-a.instances
                and len(a.map) in (1, a.instances)):
            raise ValueError("invalid frame, map, seat or eight-thread budget")
        actual = pin(cpus)
        exe, retail, out = a.exe.resolve(), a.ra2_dir.resolve(), a.out.resolve()
        maps = [m.resolve() for m in a.map]
        metadata = dict(cpus=actual, executable_sha256=sha256(exe),
                        maps=[dict(path=str(m), sha256=sha256(m)) for m in maps],
                        instances=a.instances, computers=a.computers, workers=a.workers,
                        ticks=a.ticks, warmup=a.warmup, seed=a.seed, difficulty=a.difficulty)
        out.mkdir()
        (out / "inputs.json").write_text(json.dumps(metadata, indent=2), encoding="utf-8")
        summaries, signatures = {}, {}
        order = ("parallel", "serial") if a.parallel_first else ("serial", "parallel")
        for mode in order:
            command = [str(exe), "--ra2-dir", str(retail), "--out", str(out / mode),
                       "--instances", str(a.instances), "--computers", str(a.computers),
                       "--workers", str(a.workers), "--ticks", str(a.ticks),
                       "--seed", str(a.seed), "--difficulty", a.difficulty, "--mode", mode]
            for m in maps:
                command.extend(("--map", str(m)))
            with (out / f"{mode}.log").open("w", encoding="utf-8") as log:
                subprocess.run(command, stdout=log, stderr=subprocess.STDOUT, check=True)
            summaries[mode], signatures[mode] = collect(out / mode, mode, a.instances,
                a.computers, a.workers, a.ticks, a.warmup)
        matched = signatures["serial"] == signatures["parallel"]
        summary = dict(**metadata, workload_equal=matched, order=order, **summaries,
                       speedup=summaries["serial"]["elapsed_ms"]/summaries["parallel"]["elapsed_ms"])
        (out / "comparison.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
        print(json.dumps(summary, indent=2))
        if not matched:
            raise ValueError("hash or per-frame world tick/object trajectory differs; speedup invalid")
    except (ValueError, OSError, KeyError, subprocess.CalledProcessError) as error:
        p.exit(1, f"federation benchmark: {error}\n")


if __name__ == "__main__":
    main()
