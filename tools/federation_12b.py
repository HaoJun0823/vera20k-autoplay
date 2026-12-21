#!/usr/bin/env python3
"""12B: long Hard/Original AI headless comparison across 8T and 16T.

Reuse the 12A native binary and its validated same-partition controls. No
client, new gameplay flags, injected battle, or Adaptive VERA AI. A monolith
ratio is descriptive only until shared-battlefield equivalence is established.
"""
import argparse
import hashlib
import json
import statistics
import sys
from pathlib import Path

from tools.authority_bench import read_samples, stats
from tools.federation_11r import number, read_sync
from tools.federation_11r_run import archive, run_logged
from tools.federation_12a import CASES
from tools.federation_bench import table
from tools.federation_playable import write_json
from tools.federation_playable_layout import validate


def cpu_ids(text, count):
    ids = sorted(map(int, text.split(",")))
    if len(ids) != count or len(set(ids)) != count or min(ids) < 0:
        raise ValueError(f"need exactly {count} distinct logical CPU IDs")
    return ids


def plans(a, info):
    if (info["grid"], info["seats"]) != ("2x2", 120):
        raise ValueError("12B requires a verified 120-seat, 2x2 layout")
    masks = {"8t": cpu_ids(a.cpu8, 8), "16t": cpu_ids(a.cpu16, 16)}
    if not set(masks["8t"]) <= set(masks["16t"]):
        raise ValueError("8T mask must be a subset of 16T; verify physical topology separately")
    if not 0 <= a.warmup < a.late_after < a.ticks <= 100000 or a.late_after <= max(1,a.warmup) or a.ticks <= 9000:
        raise ValueError("require warmup < late-after < ticks, and ticks > 9000")
    if not 1 <= a.repeat <= 20 or a.window <= 0 or a.timeout <= 0:
        raise ValueError("invalid repeat, window or timeout")
    seeds = a.seed or [24301]
    if len(set(seeds)) != len(seeds) or any(not 0 <= s <= 2**32-4 for s in seeds):
        raise ValueError("invalid or duplicate seed")
    names = ("16t", "8t") if a.reverse_budgets else ("8t", "16t")
    out = {}
    for name in names:
        ids = masks[name]
        # One CPU of nominal headroom for regional coordinator/launcher
        # (same policy as 12A.3); the monolith has one owner + shared pool.
        cmd = [sys.executable, "-m", "tools.federation_12a",
               "--exe", str(a.exe), "--ra2-dir", str(a.ra2_dir),
               "--source-map", str(a.source_map), "--layout", str(a.layout),
               "--out", str(a.out / name), "--cpus", ",".join(map(str, ids)),
               "--workers", str(len(ids)-5), "--mono-workers", str(len(ids)-1),
               "--difficulty", "hard", "--cases", *CASES,
               "--ticks", str(a.ticks), "--warmup", str(a.warmup),
               "--window", str(a.window), "--repeat", str(a.repeat),
               "--timeout", str(a.timeout), "--no-archive"]
        for seed in seeds:
            cmd += ["--seed", str(seed)]
        out[name] = cmd
    return out


def metric_window(samples, sync, start, end, window):
    """Zero-based half-open indices, all cases on the same global frame range."""
    n = len(samples)
    frames = range(start, end)
    times = [sync[0][f]["interval_ms"] if sync else samples[0][f]["host_ms"]
             for f in frames]
    if not times or sum(times) <= 0:
        raise ValueError("empty or zero timing window")
    objects = [sum(row[f]["objects"] for row in samples) for f in frames]
    result = dict(first_frame=start+1, last_frame=end, timing=stats(times),
                  sum_ms=sum(times), over_22ms=sum(t > 22 for t in times),
                  objects_mean=statistics.fmean(objects), objects_min=min(objects),
                  objects_max=max(objects), final_objects=objects[-1],
                  native_owner_wall_sum_ms=sum(row[f]["ms"] for row in samples for f in frames),
                  slowest_native_ms=stats([max(row[f]["ms"] for row in samples) for f in frames]))
    # Fixed consecutive windows, including the final short block. Don't
    # choose only favourable frames or pretend a sum of owner times is CPU time.
    blocks = []
    for lo in range(start, end, window):
        hi = min(lo+window, end)
        ts = times[lo-start:hi-start]
        blocks.append(dict(first_frame=lo+1, last_frame=hi,
                           timing=stats(ts), over_22ms=sum(t>22 for t in ts),
                           objects_mean=statistics.fmean(objects[lo-start:hi-start])))
    result["windows"] = blocks
    if sync:
        def maximum(key):
            return stats([max(row[f][key] for row in sync) for f in frames])
        result.update(max_owner_fence=maximum("wait_ms"), max_owner_pre=maximum("pre_ms"),
                      max_owner_post=maximum("post_ms"), max_owner_phase_wait=maximum("phase_ms"),
                      max_owner_serial_permit=maximum("serial_wait_ms"),
                      commit_callback=stats([sum(row[f]["commit_ms"] for row in sync) for f in frames]))
        # Phase wait is already contained within pre and fence; commit is
        # included in the fence. These overlapping diagnostics are NOT additive.
        nonfence = [[max(0, samples[r][f]["host_ms"]-sync[r][f]["wait_ms"])
                     for f in frames] for r in range(n)]
        critical = [max(range(n), key=lambda r: nonfence[r][j]) for j in range(len(times))]
        result["critical_nonfence_owner_frames"] = [critical.count(r) for r in range(n)]
        result["owner_nonfence"] = [stats(row) for row in nonfence]
    return result


def describe_case(path, case, native, ticks, warmup, late_after, window):
    owners = 1 if case == "monolith" else 4
    samples = [read_samples(path/f"region-{r}.csv", ticks, "federation") for r in range(owners)]
    sync = [read_sync(path/f"strict-sync-{r}.csv", ticks) for r in range(owners)] if owners > 1 else []
    for r, rows in enumerate(sync):
        for s, raw in zip(rows,table(path/f"strict-sync-{r}.csv")):
            s["serial_wait_ms"] = number(raw["serial_wait_ms"])
            if case == "parallel" and s["serial_wait_ms"]:
                raise ValueError("parallel owner waited on serial permit")
    if sync and any(row[f]["interval_ms"] != sync[0][f]["interval_ms"]
                    for row in sync[1:] for f in range(ticks)):
        raise ValueError("regional global intervals disagree")
    # Compare per-owner, per-frame object counts, not merely their sum.
    digest = hashlib.sha256()
    for row in samples:
        for s in row:
            digest.update(f'{s["world_tick"]}:{s["objects"]}\n'.encode("ascii"))
    start = max(1, warmup)
    result = dict(timing_kind="global_commit_interval" if sync else "monolith_host_frame",
                  elapsed_ms=native["elapsed_ms"], final_hashes=native["final_hashes"],
                  final_objects=native["final_objects"], object_trace_sha256=digest.hexdigest(),
                  post_warmup=metric_window(samples,sync,start,ticks,window),
                  early=metric_window(samples,sync,start,late_after,window),
                  late=metric_window(samples,sync,late_after,ticks,window))
    if owners > 1:
        result["final_regional_player_totals"] = {key: sum(int(p[key]) for p in native["final_players"])
                                                  for key in ("kills","losses","spent")}
        result["late_traffic"] = {k: sum(row[k] for row in native["activity_trace"][late_after:])
                                  for k in native["activity_totals"]}
        result["post_warmup_traffic"] = native["post_warmup"]["counters"]
        if "travel_metrics" in native:
            result["travel_metrics"]=native["travel_metrics"]
            result["seam_atlas"]=native["seam_atlas"]
    return result


def signature(native, derived):
    # Exact sampled parity across pools. Hashes are native final hashes,
    # not a claim of continuous full state equivalence.
    fields = ("final_hashes","final_objects","playable_audit","ledger","final_players",
              "world_objects_by_frame","activity_trace","travel_metrics","seam_atlas","crossing_audit")
    encoded = json.dumps({k:native.get(k) for k in fields},sort_keys=True,separators=(",",":")).encode("utf-8")
    return (hashlib.sha256(encoded).hexdigest(), derived["object_trace_sha256"])


def ratios(a, b):
    return {k: a[k]["sum_ms"]/b[k]["sum_ms"] for k in ("post_warmup","early","late")}


def check_scaling(a, b):
    result = {}
    for case in CASES:
        left, right = a["cases"].get(case), b["cases"].get(case)
        if left is None or right is None:
            result[case] = dict(sampled_parity=False, reason="incomplete fixed-frame case")
        elif a["signatures"][case] != b["signatures"][case]:
            result[case] = dict(sampled_parity=False, reason="state/traffic/object-trajectory mismatch")
        else:
            result[case] = dict(sampled_parity=True,
                                elapsed_8t_over_16t=left["elapsed_ms"]/right["elapsed_ms"],
                                **ratios(left,right))
    return result


def load_budget(path, ticks, warmup, late_after, window, cpus=None, expected_trials=None):
    record = json.loads((path/"summary.json").read_text(encoding="utf-8"))
    parameters = record["parameters"]
    if (parameters["difficulty"] != "hard" or parameters["ticks"] != ticks
            or parameters["warmup"] != warmup or set(parameters["cases"]) != set(CASES)
            or parameters.get("pressure") or parameters.get("fixture")):
        raise ValueError("unexpected workload parameters")
    if cpus is not None and (record["cpu_ids"] != cpus
            or parameters["workers"] != len(cpus)-5
            or parameters["mono_workers"] != len(cpus)-1):
        raise ValueError("unexpected affinity/pool budget")
    result = {}
    for trial in record["trials"]:
        key = (trial["seed"], trial["repeat"])
        if key in result:
            raise ValueError("duplicate trial")
        entry = dict(status=trial["status"], cases={}, signatures={}, comparison={})
        result[key] = entry
        for case, native in trial["results"].items():
            cmd = trial["commands"][case]
            directory = Path(cmd[cmd.index("--out")+1])
            if not directory.resolve().is_relative_to(path.resolve()):
                raise ValueError("case directory escaped benchmark output")
            d = describe_case(directory,case,native,ticks,warmup,late_after,window)
            entry["cases"][case] = d
            entry["signatures"][case] = signature(native,d)
        cases = entry["cases"]
        if {"serial","parallel"} <= cases.keys():
            if entry["signatures"]["serial"] == entry["signatures"]["parallel"]:
                a,b = cases["serial"],cases["parallel"]
                entry["comparison"]["serial_over_parallel"] = dict(
                    elapsed=a["elapsed_ms"]/b["elapsed_ms"], **ratios(a,b))
            else:
                entry["comparison"]["regional_sampled_parity_failed"] = True
        if {"monolith","parallel"} <= cases.keys():
            a,b = cases["monolith"],cases["parallel"]
            entry["comparison"]["monolith_over_parallel_descriptive_only"] = dict(
                elapsed=a["elapsed_ms"]/b["elapsed_ms"], **ratios(a,b))
        # Distinguish genuinely incomplete matches from a speed score.
        for case, status in trial["status"].items():
            if case not in cases:
                cmd = trial["commands"][case]
                reports = Path(cmd[cmd.index("--out")+1])/"regions.csv"
                if not reports.resolve().is_relative_to(path.resolve()):
                    raise ValueError("incomplete case escaped benchmark output")
                if reports.is_file():
                    entry.setdefault("incomplete",{})[case] = [
                        {k:r[k] for k in ("region","reason","frames","world_tick")}
                        for r in table(reports)]
    if expected_trials is not None and set(result) != expected_trials:
        raise ValueError("missing or unexpected scheduled trials")
    # Avoid holding decoded per-frame traces for both CPU budgets in memory.
    metadata = {k:record[k] for k in ("exe_sha256","source_sha256","layout_sha256","map_hashes","git_head")}
    return metadata, result


def render(report):
    lines = ["# 12B — Hard AI long-run headless matrix", "",
             "119 native Hard AI + one unattended human. Fixed FFA changes AlliesAllowed; "
             "the split region AI opponent sets and geometry differ from monolith. "
             "No client and no gameplay-equivalence claim. An incomplete match is not extrapolated.",
             "", f'Frame limit: {report["ticks"]}; warmup: {report["warmup"]}; late starts after frame {report["late_after"]}.',
             "", "| Budget / seed / repeat | Case | Elapsed s | Late mean ms | Late P95 / P99 ms | Late >22 ms | Late mean objects | Status |",
             "|---|---|---:|---:|---:|---:|---:|---|"]
    comparisons = []
    for budget, trials in report["budgets"].items():
        for trial in trials:
            for case in CASES:
                status = trial["status"].get(case,"missing")
                d = trial["cases"].get(case)
                prefix = f'| {budget} / {trial["seed"]} / {trial["repeat"]} | {case} |'
                if d:
                    late = d["late"]; t = late["timing"]
                    lines.append(prefix+f' {d["elapsed_ms"]/1000:.3f} | {t["mean_ms"]:.3f} | {t["p95_ms"]:.3f} / {t["p99_ms"]:.3f} | {late["over_22ms"]} | {late["objects_mean"]:.0f} | {status} |')
                else:
                    lines.append(prefix+f" — | — | — | — | — | {status} |")
            comparisons.append(f'- {budget} / {trial["seed"]} / {trial["repeat"]}: {json.dumps(trial["comparison"])}')
    lines += ["","## Same-budget comparisons", "", *comparisons, ""]
    lines += ["## Matched 8T / 16T scaling", "",
              *[f'- {row["seed"]} / repeat {row["repeat"]}: {json.dumps(row["cases"])}'
                for row in report["scaling"]], "",
              "Owner-native wall spans can overlap; sums are not CPU work. Fence, phase and commit spans "
              "overlap. Non-fence time includes serial permit wait where applicable. Object counts and final regional kills/losses are workload proxies, not proof of "
              "equivalent battles or sustained seam fights. Raw 12A results and every fixed-window sample are retained."]
    return "\n".join(lines)+"\n"


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for key in ("exe","ra2-dir","source-map","layout","out"):
        p.add_argument("--"+key,type=Path,required=True)
    p.add_argument("--cpu8",required=True)
    p.add_argument("--cpu16",required=True)
    p.add_argument("--ticks",type=int,default=18000)
    p.add_argument("--warmup",type=int,default=300)
    p.add_argument("--late-after",type=int,default=9000)
    p.add_argument("--window",type=int,default=300)
    p.add_argument("--seed",type=int,action="append")
    p.add_argument("--repeat",type=int,default=1)
    p.add_argument("--timeout",type=int,default=7200)
    p.add_argument("--reverse-budgets",action="store_true")
    p.add_argument("--dry-run",action="store_true")
    a = p.parse_args()
    try:
        for key in ("exe","ra2_dir","source_map","layout","out"):
            setattr(a,key,getattr(a,key).resolve())
        info = validate(a.source_map,a.layout,allow_padded=True)
        commands = plans(a,info)
        if (not a.exe.is_file() or not a.ra2_dir.is_dir() or not a.out.parent.is_dir()
                or a.out.exists() or Path(str(a.out)+".zip").exists()):
            raise ValueError("need existing executable/assets and a fresh output with existing parent")
        if a.dry_run:
            print(json.dumps(commands,indent=2)); return 0
        a.out.mkdir()
        report = dict(ticks=a.ticks,warmup=a.warmup,late_after=a.late_after,commands=commands,
                      exits={},budgets={},scaling=[],errors=[],sampled_parity_only=True)
        loaded = {}
        expected_trials = {(seed,i) for seed in a.seed or [24301] for i in range(1,a.repeat+1)}
        masks = {"8t":cpu_ids(a.cpu8,8),"16t":cpu_ids(a.cpu16,16)}
        failed = False
        try:
            root = Path(__file__).resolve().parent.parent
            # Pin disposable processes, never the parent: both masks must work
            # before spending time running either long suite.
            for name, ids in masks.items():
                rc = run_logged([sys.executable,"-c",
                    "import sys; from tools.authority_bench import pin; print(pin(list(map(int,sys.argv[1:]))))",
                    *map(str,ids)],a.out/(name+"-affinity.log"),root)
                if rc:
                    report["errors"].append(f"{name} affinity preflight failed ({rc})")
                    return 1
            for name, cmd in commands.items():
                rc = run_logged(cmd,a.out/(name+".log"),Path(__file__).resolve().parent.parent)
                report["exits"][name] = rc
                failed |= bool(rc)
                try:
                    raw, trials = load_budget(a.out/name,a.ticks,a.warmup,a.late_after,a.window,masks[name],expected_trials)
                    loaded[name] = (raw,trials)
                    report["budgets"][name] = [dict(seed=k[0],repeat=k[1],
                        **{f:v for f,v in e.items() if f!="signatures"}) for k,e in trials.items()]
                    failed |= any(set(e["cases"])!=set(CASES) or
                                  "serial_over_parallel" not in e["comparison"] for e in trials.values())
                except (OSError,ValueError,KeyError,TypeError) as exc:
                    report["errors"].append(f"{name}: {exc}"); failed = True
                write_json(a.out/"matrix-summary.json",report)
                (a.out/"report.md").write_text(render(report),encoding="utf-8")
            if set(loaded) == {"8t","16t"}:
                r8,t8 = loaded["8t"]; r16,t16 = loaded["16t"]
                identity = ("exe_sha256","source_sha256","layout_sha256","map_hashes","git_head")
                if any(r8[k]!=r16[k] for k in identity) or set(t8)!=set(t16):
                    report["errors"].append("budget inputs or trials do not match"); failed=True
                else:
                    for k in sorted(t8):
                        cases = check_scaling(t8[k],t16[k])
                        report["scaling"].append(dict(seed=k[0],repeat=k[1],cases=cases))
                        failed |= any(not e["sampled_parity"] for e in cases.values())
            else:
                failed = True
        finally:
            write_json(a.out/"matrix-summary.json",report)
            (a.out/"report.md").write_text(render(report),encoding="utf-8")
            print("Return the complete matrix:",archive(a.out),flush=True)
        return int(failed)
    except (OSError,ValueError,KeyError,TypeError) as exc:
        p.exit(1,f"12B: {exc}\n")


if __name__ == "__main__":
    raise SystemExit(main())
