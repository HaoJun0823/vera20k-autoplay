#!/usr/bin/env python3
"""Round 10B: matched 120-seat offline simulation benchmark (standard library)."""
import argparse
import csv
import ctypes
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import re
import statistics
import subprocess
import time

REGION = (
    "flights", "events", "receivers", "damage", "volley", "actors",
    "occupancy", "claims", "buildings", "planning", "post", "fused",
    "anims", "active", "joint-crossings", "joint-claims",
)
CASES = ("A-classic", "B-authority-off", "C-authority-on")
BUDGET = 22.0


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def pin(cpus):
    """Pin launcher before creating children (inherited by child processes)."""
    if platform.system() == "Linux":
        before = os.sched_getaffinity(0)
        if not set(cpus) <= before:
            raise ValueError(f"requested CPUs not available: {sorted(before)}")
        os.sched_setaffinity(0, cpus)
        actual = sorted(os.sched_getaffinity(0))
    elif platform.system() == "Windows":
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        size = ctypes.c_size_t
        kernel.GetCurrentProcess.restype = ctypes.c_void_p
        kernel.GetProcessAffinityMask.argtypes = [
            ctypes.c_void_p, ctypes.POINTER(size), ctypes.POINTER(size)]
        kernel.GetProcessAffinityMask.restype = ctypes.c_int
        kernel.SetProcessAffinityMask.argtypes = [ctypes.c_void_p, size]
        kernel.SetProcessAffinityMask.restype = ctypes.c_int
        handle = kernel.GetCurrentProcess()
        current, system = size(), size()
        if not kernel.GetProcessAffinityMask(handle, ctypes.byref(current), ctypes.byref(system)):
            raise ctypes.WinError(ctypes.get_last_error())
        if max(cpus) >= ctypes.sizeof(size) * 8:
            raise ValueError("CPU IDs span processor groups; use eight in one group")
        mask = sum(1 << cpu for cpu in cpus)
        if mask & current.value != mask:
            raise ValueError("requested CPU mask is outside launcher affinity")
        if not kernel.SetProcessAffinityMask(handle, mask):
            raise ctypes.WinError(ctypes.get_last_error())
        if not kernel.GetProcessAffinityMask(handle, ctypes.byref(current), ctypes.byref(system)):
            raise ctypes.WinError(ctypes.get_last_error())
        actual = [i for i in range(ctypes.sizeof(size)*8) if current.value & (1 << i)]
    else:
        raise ValueError("automatic verified affinity is supported on Windows/Linux only")
    if actual != sorted(cpus):
        raise ValueError(f"affinity verification failed: {actual}")
    return actual


def commands(args, case, output):
    common = ["--map", str(args.map), "--ra2-dir", str(args.ra2_dir),
              "--computers", "119", "--seed", str(args.seed),
              "--difficulty", args.difficulty, "--ticks", str(args.ticks),
              "--csv", str(output)]
    if case == CASES[0]:
        return [str(args.baseline_exe), "--scenario", "skirmish", *common,
                "--client-timing", "--threads", str(args.workers), "--frame-hash-every", "15"]
    flags = ["--region-" + flag for flag in REGION] if case == CASES[2] else []
    return [str(args.server_exe), *common, "--passive-local",
            "--tick-ms", "22", "--workers", str(args.workers), *flags]


def read_samples(path, count, case):
    rows = []
    with path.open(newline="", encoding="utf-8") as stream:
        reader = csv.DictReader(stream)
        required = {"tick", "ms"}
        if case != CASES[0]:
            required |= {"host_ms", "world_tick", "objects"}
        if not required <= set(reader.fieldnames or ()):
            raise ValueError(f"{path}: expected columns {sorted(required)}")
        for index, row in enumerate(reader, 1):
            if int(row["tick"]) != index:
                raise ValueError(f"{path}: noncontiguous frame {index}")
            ms = float(row["ms"])
            if not math.isfinite(ms) or ms < 0:
                raise ValueError(f"{path}: invalid frame time")
            item = {"ms": ms}
            if case != CASES[0]:
                host = float(row["host_ms"])
                world_tick, objects = int(row["world_tick"]), int(row["objects"])
                if not math.isfinite(host) or host < ms or objects < 0:
                    raise ValueError(f"{path}: invalid host sample")
                if rows and world_tick != rows[-1]["world_tick"] + 1:
                    raise ValueError(f"{path}: noncontiguous world tick")
                item.update(host_ms=host, world_tick=world_tick, objects=objects)
            rows.append(item)
    if len(rows) != count:
        raise ValueError(f"{path}: got {len(rows)} frames, expected {count}")
    return rows


def stats(times):
    ordered = sorted(times)
    mean = statistics.fmean(ordered)
    return dict(frames=len(times), mean_ms=mean,
                p50_ms=ordered[math.ceil(len(times)*.50)-1],
                p95_ms=ordered[math.ceil(len(times)*.95)-1],
                p99_ms=ordered[math.ceil(len(times)*.99)-1],
                max_ms=ordered[-1],
                over_budget_pct=100*sum(t > BUDGET for t in times)/len(times),
                sim_fps=1000/mean if mean else None)


def require(pattern, log):
    match = re.search(pattern, log, re.MULTILINE)
    if not match:
        raise ValueError(f"missing log evidence: {pattern}")
    return match


def fields(line):
    return dict(re.findall(r"(\w+)=([^\s]+)", line))


def inspect_log(log, case, ticks, workers, rows):
    if case == CASES[0]:
        loaded = require(r"^loaded .*?: (\d+) houses \((\d+) computer\), \d+ spawned, (\d+) live objects", log)
        if int(loaded[2]) != 119 or int(loaded[1]) < 120:
            raise ValueError("classic did not load 120 player seats")
        require(rf"^worker_threads={workers}\s*$", log)
        require(r"^simulation_tick_ms=22\s*$", log)
        live = require(r"^live_objects start=(\d+) end=(\d+)", log)
        if int(live[1]) != int(loaded[3]):
            raise ValueError("classic initial object count disagreement")
        return dict(houses=int(loaded[1]), initial_objects=int(live[1]),
                    final_objects=int(live[2]),
                    final_hash=require(r"^final_hash=([0-9a-fA-F]{16})\s*$", log)[1].lower(),
                    region={})
    ready = fields(require(r"^authority_ready .+$", log)[0])
    start = fields(require(r"^authority_start .+$", log)[0])
    end = fields(require(r"^authority_finished .+$", log)[0])
    if (ready.get("requested_computers"), ready.get("workers"),
        ready.get("tick_ms"), ready.get("paced")) != ("119", str(workers), "22", "false"):
        raise ValueError("authority launch settings disagree")
    enabled = "true" if case == CASES[2] else "false"
    if any(ready.get("region_" + flag.replace("-", "_")) != enabled for flag in REGION):
        raise ValueError("authority region flags disagree")
    if (end.get("reason"), end.get("committed_frames"), end.get("queued"),
        end.get("rejected"), end.get("projection_skips")) != ("Limit", str(ticks), "0", "0", "0"):
        raise ValueError("authority did not complete the silent fixed-frame run")
    if int(start["houses"]) < 120 or int(end["objects"]) != rows[-1]["objects"] or int(end["tick"]) != rows[-1]["world_tick"]:
        raise ValueError("authority seat/last sample disagreement")
    if not re.fullmatch(r"[0-9a-fA-F]{16}", end["hash"]):
        raise ValueError("invalid authority hash")
    region = {line.split()[0]: fields(line) for line in log.splitlines()
              if line.startswith("authority_region_")}
    return dict(houses=int(start["houses"]), initial_objects=int(start["objects"]),
                final_objects=int(end["objects"]), final_hash=end["hash"].lower(),
                region=region)


def matched(left, right):
    return all(left[key] == right[key] for key in
               ("houses", "initial_objects", "final_objects", "final_hash"))


def compare(results):
    comparisons = []
    for repeat in sorted({r["repeat"] for r in results}):
        by_case = {r["case"]: r for r in results if r["repeat"] == repeat}
        for left, right in ((CASES[0], CASES[1]), (CASES[1], CASES[2]), (CASES[0], CASES[2])):
            a, b = by_case[left], by_case[right]
            same = matched(a, b)
            row = {"repeat": repeat, "from": left, "to": right, "matched": same}
            for window in ("steady", "late"):
                old = a["sim"][window]["mean_ms"]
                new = b["sim"][window]["mean_ms"]
                row[window + "_raw_speedup"] = old / new if new else None
            comparisons.append(row)
    repeat_consistent = all(
        all(matched(group[0], sample) for sample in group)
        for group in ([r for r in results if r["case"] == case] for case in CASES))
    return dict(comparisons=comparisons, repeat_consistent=repeat_consistent,
                all_matched=repeat_consistent and all(c["matched"] for c in comparisons))


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("baseline-exe", "server-exe", "map", "ra2-dir", "out"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--cpus", required=True, help="exactly 8 logical CPU IDs in one affinity group")
    parser.add_argument("--workers", type=int, default=6)
    parser.add_argument("--ticks", type=int, default=9000)
    parser.add_argument("--warmup", type=int, default=300)
    parser.add_argument("--seed", type=int, default=24301)
    parser.add_argument("--difficulty", choices=("easy", "normal", "hard"), default="hard")
    parser.add_argument("--repeats", type=int, default=1)
    parser.add_argument("--cwd", type=Path, default=Path.cwd())
    parser.add_argument("--baseline-ref", default="947de8e572663bf9b91fce90c2f013f04cd37c29")
    parser.add_argument("--server-ref", default="round10b")
    parser.add_argument("--profile", choices=("release", "fast"), default="release",
                        help="record the common build profile (not verified by script)")
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()
    try:
        cpus = [int(n) for n in args.cpus.split(",")]
        if len(cpus) != 8 or len(set(cpus)) != 8 or min(cpus) < 0:
            raise ValueError("specify exactly eight distinct nonnegative CPU IDs")
        if not (1 <= args.workers <= 8 and 1 <= args.ticks <= 1_000_000 and
                0 <= args.warmup < args.ticks and 1 <= args.repeats <= 30 and 0 <= args.seed <= 0xffffffff):
            raise ValueError("invalid workers/ticks/warmup/repeats/seed")
        for key in ("baseline_exe", "server_exe", "map", "ra2_dir", "cwd"):
            setattr(args, key, getattr(args, key).resolve(strict=True))
        if not all(p.is_file() for p in (args.baseline_exe, args.server_exe, args.map)):
            raise ValueError("executables and map must be files")
        if not args.ra2_dir.is_dir() or not args.cwd.is_dir():
            raise ValueError("retail and cwd must be directories")
        args.out = args.out.resolve()
        if args.dry_run:
            for case in CASES:
                print(json.dumps(commands(args, case, args.out / case / "frames.csv"), ensure_ascii=False))
            return 0
        actual = pin(cpus)
        args.out.mkdir(parents=True, exist_ok=False)
        manifest = dict(platform=platform.platform(), processor=platform.processor(),
                        logical_cpus=os.cpu_count(), verified_launcher_affinity=actual,
                        settings={key: str(value) if isinstance(value, Path) else value
                                  for key, value in vars(args).items()},
                        sha256={key: sha256(getattr(args, key)) for key in ("baseline_exe", "server_exe", "map")},
                        runs=[])
        write_json(args.out / "manifest.json", manifest)
        results = []
        for repeat in range(1, args.repeats + 1):
            shift = (repeat - 1) % len(CASES)
            order = CASES[shift:] + CASES[:shift]
            for case in order:
                folder = args.out / f"{repeat:02d}-{case}"
                folder.mkdir()
                cmd = commands(args, case, folder / "frames.csv")
                entry = dict(case=case, repeat=repeat, command=cmd)
                manifest["runs"].append(entry)
                write_json(args.out / "manifest.json", manifest)
                print(f"Running {repeat}/{args.repeats}: {case}", flush=True)
                started = time.perf_counter()
                with (folder / "stdout.log").open("wb") as log:
                    process = subprocess.run(cmd, cwd=args.cwd, stdout=log, stderr=subprocess.STDOUT)
                entry.update(exit_code=process.returncode, wall_s=time.perf_counter()-started)
                write_json(args.out / "manifest.json", manifest)
                if process.returncode:
                    raise ValueError(f"{case} exited {process.returncode}; see {folder / 'stdout.log'}")
                rows = read_samples(folder / "frames.csv", args.ticks, case)
                state = inspect_log((folder / "stdout.log").read_text(encoding="utf-8", errors="replace"),
                                    case, args.ticks, args.workers, rows)
                windows = {"all": rows, "steady": rows[args.warmup:],
                           "late": rows[max(args.warmup, args.ticks//2):]}
                result = dict(case=case, repeat=repeat, wall_s=entry["wall_s"], **state,
                              sim={name: stats([r["ms"] for r in data]) for name, data in windows.items()})
                if case != CASES[0]:
                    result["host"] = {name: stats([r["host_ms"] for r in data]) for name, data in windows.items()}
                    result["late_objects"] = dict(min=min(r["objects"] for r in windows["late"]),
                                                   max=max(r["objects"] for r in windows["late"]))
                results.append(result)
                write_json(folder / "result.json", result)
                print(f"  late mean={result['sim']['late']['mean_ms']:.3f} ms, hash={result['final_hash']}", flush=True)
        comparison = compare(results)
        write_json(args.out / "summary.json", dict(results=results, **comparison))
        with (args.out / "summary.csv").open("w", newline="", encoding="utf-8") as stream:
            keys = ["case", "repeat", "scope", "window", "final_hash", "final_objects",
                    "frames", "mean_ms", "p50_ms", "p95_ms", "p99_ms", "max_ms", "over_budget_pct", "sim_fps"]
            writer = csv.DictWriter(stream, fieldnames=keys)
            writer.writeheader()
            for r in results:
                for scope in ("sim", "host"):
                    for window, measurements in r.get(scope, {}).items():
                        writer.writerow(dict(case=r["case"], repeat=r["repeat"], scope=scope, window=window,
                                             final_hash=r["final_hash"], final_objects=r["final_objects"], **measurements))
        print("MATCHED" if comparison["all_matched"] else
              "MISMATCH: raw ratios are diagnostic only; inspect hashes and workloads.", flush=True)
        return 0 if comparison["all_matched"] else 2
    except (OSError, ValueError, KeyError, OverflowError) as exc:
        parser.exit(1, f"Benchmark failed: {exc}\n")


if __name__ == "__main__":
    raise SystemExit(main())
