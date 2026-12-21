#!/usr/bin/env python3
"""11G: one-build, eight-CPU, non-equivalent 120-home-seat scaling evidence.

Never treat the partitioned workloads as equivalent gameplay, or sum region
frames and call that whole-world FPS. Failure in one stage retains evidence
and does not stop the independent stages.
"""
import argparse
import json
import math
import re
import platform
from pathlib import Path
import subprocess
import sys
import time

from tools.authority_bench import pin, read_samples, sha256, stats
from tools.federation_bench import collect, collect_joint_live, compiled_layout, table

CASES = ("monolithic", "partition_plain", "joint_idle")


def analyze(path, name, ticks, warmup, region_workers, mono_workers):
    n, computers, workers = (1, 119, mono_workers) if name == "monolithic" else (4, 29, region_workers)
    mode = "serial" if name == "partition_serial" else "parallel"
    manifest, = table(path/"run.csv")
    if (manifest.get("scope"), manifest.get("passive_local")) != (
            "joint_idle" if name == "joint_idle" else "ordinary", "false"):
        raise ValueError("wrong actual benchmark scope or local seat policy")
    data, signature = collect(path, mode, n, computers, workers, ticks, warmup)
    late_start=max(warmup,ticks//2)
    samples=[read_samples(path/f"region-{i}.csv",ticks,"federation") for i in range(n)]
    late=[stats([s["host_ms"] for s in row[late_start:]]) for row in samples]
    objects=[sum(row[f]["objects"] for row in samples) for f in range(late_start,ticks)]
    data.update(scope=manifest["scope"], seats=n*(computers+1), ai=n*computers,
                workers=workers, effective_fixed_work_ticks_per_sec=ticks*1000/data["elapsed_ms"],
                late_worst_mean_ms=max(r["mean_ms"] for r in late),
                late_worst_p95_ms=max(r["p95_ms"] for r in late),
                late_worst_p99_ms=max(r["p99_ms"] for r in late),
                late_worst_over_budget_pct=max(r["over_budget_pct"] for r in late),
                late_aggregate_objects_mean=sum(objects)/len(objects),
                initial_aggregate_objects=sum(row[0]["objects"] for row in samples),
                final_aggregate_objects=sum(row[-1]["objects"] for row in samples),
                late_regions=late)
    if name=="joint_idle":
        audit=table(path/"joint-benchmark-audit.csv")
        if len(audit)!=n:
            raise ValueError("missing joint owner telemetry audit")
        expected_captures=1+ticks//15+int(ticks%15!=0)
        for i,r in enumerate(audit):
            if (int(r["region"])!=i or int(r["economy_captures"])!=expected_captures
                    or int(r["economy_last_frame"])!=ticks or not 0<=int(r["economy_skips"])<=expected_captures
                    or int(r["economy_work_us"])<0
                    or any(int(r[k])!=0 for k in ("view_captures","queued","rejected"))):
                raise ValueError("joint owner telemetry/idle path mismatch")
        data["joint_owner_audit"]=audit
    return data, signature


def analyze_natural_end(path, name, ticks, warmup, region_workers, mono_workers, expected_diplomacy=None):
    """Validate legitimate early game completion, never invent missing frames."""
    n,computers,workers=(1,119,mono_workers) if name=="monolithic" else (4,29,region_workers)
    manifest,=table(path/"run.csv")
    expected=dict(mode="Serial" if name=="partition_serial" else "Parallel",
                  instances=str(n),shared_workers=str(workers),seats="120",computers=str(n*computers),
                  ticks=str(ticks),all_completed="false",scope="joint_idle" if name=="joint_idle" else "ordinary",
                  passive_local="false")
    if expected_diplomacy is not None:
        expected["diplomacy"]=expected_diplomacy
    if any(manifest.get(k)!=v for k,v in expected.items()):
        raise ValueError("natural-end manifest mismatch")
    elapsed=float(manifest["elapsed_ms"])
    if not math.isfinite(elapsed) or elapsed<=0:
        raise ValueError("invalid elapsed")
    planned=[dict(global_id=str(r*(computers+1)+i),region=str(r),local_slot=str(i),kind="Local" if i==0 else "Computer")
             for r in range(n) for i in range(computers+1)]
    if table(path/"seats.csv")!=planned:
        raise ValueError("natural-end roster mismatch")
    rows=table(path/"regions.csv")
    if len(rows)!=n:
        raise ValueError("missing natural-end regions")
    ends=[]
    for i,r in enumerate(rows):
        count=int(r["frames"])
        if int(r["region"])!=i or not ((r["reason"]=="Limit" and count==ticks) or
                (r["reason"]=="MatchEnded" and 0<count<ticks)):
            raise ValueError("not a valid natural completion")
        samples=read_samples(path/f"region-{i}.csv",count,"federation")
        if (int(r["world_tick"]),int(r["objects"]))!=(samples[-1]["world_tick"],samples[-1]["objects"]) or not re.fullmatch("[0-9a-f]{16}",r["hash"]):
            raise ValueError("natural-end final sample mismatch")
        if not math.isfinite(float(r["elapsed_ms"])) or float(r["elapsed_ms"])<=0:
            raise ValueError("invalid owner elapsed")
        ends.append(count)
    if not any(c<ticks for c in ends) or sum(ends)!=int(manifest["total_frames"]):
        raise ValueError("natural-end counts mismatch")
    if name=="joint_idle":
        audit=table(path/"joint-benchmark-audit.csv")
        if len(audit)!=n: raise ValueError("missing joint audit")
        for i,(r,count) in enumerate(zip(audit,ends)):
            expected_captures=1+count//15+int(count==ticks and count%15!=0)
            expected_frame=count if count==ticks else count//15*15
            if (int(r["region"])!=i or int(r["economy_captures"])!=expected_captures
                    or int(r["economy_last_frame"])!=expected_frame
                    or not 0<=int(r["economy_skips"])<=expected_captures
                    or int(r["economy_work_us"])<0 or any(int(r[k])!=0 for k in ("view_captures","queued","rejected"))):
                raise ValueError("natural-end audit mismatch")
    return dict(scope="natural_end_only",elapsed_ms=elapsed,owner_frames=ends,
                reasons=[r["reason"] for r in rows],final_aggregate_objects=sum(int(r["objects"]) for r in rows),
                fixed_work_comparison=False)


def common_prefix(out, results, natural, ticks, warmup):
    """Compare sample distributions on the actual common committed prefix.
    No prefix completion wall-clock estimate: the old CSV lacks frame stamps."""
    names=list(results)+list(natural)
    if len(names)<2 or not natural: return None
    end=min([ticks]+[min(data["owner_frames"]) for data in natural.values()])
    start=max(warmup,end//2)
    if start>=end: return dict(frames=end,insufficient_after_warmup=True)
    data={}
    for name in names:
        counts=natural[name]["owner_frames"] if name in natural else [ticks]*(1 if name=="monolithic" else 4)
        samples=[read_samples(out/name/f"region-{i}.csv",count,"federation") for i,count in enumerate(counts)]
        stats_by_region=[stats([s["host_ms"] for s in row[start:end]]) for row in samples]
        data[name]=dict(worst_p95_ms=max(r["p95_ms"] for r in stats_by_region),
                        worst_p99_ms=max(r["p99_ms"] for r in stats_by_region),
                        aggregate_objects_mean=sum(sum(row[f]["objects"] for row in samples) for f in range(start,end))/(end-start))
    return dict(frames=end,late_start_frame=start+1,late_end_frame=end,results=data,
                prefix_wall_completion_available=False,equivalent_gameplay=False)


def assess(results, signatures, ticks):
    out = dict(equivalent_gameplay=False, migration_under_load_measured=False,
               suggested_threshold=1.25, minimum_evaluation_ticks=9000)
    if "partition_serial" in results and "partition_plain" in results:
        matched=signatures["partition_serial"]==signatures["partition_plain"]
        out["serial_parallel_identical_trajectories"]=matched
        if matched:
            out["identical_partition_parallel_speedup"]=results["partition_serial"]["elapsed_ms"]/results["partition_plain"]["elapsed_ms"]
    if "partition_plain" in results and "joint_idle" in results:
        plain,joint=results["partition_plain"],results["joint_idle"]
        out["joint_vs_plain_elapsed_ratio"]=joint["elapsed_ms"]/plain["elapsed_ms"]
        out["joint_vs_plain_identical_trajectories"]=signatures["partition_plain"]==signatures["joint_idle"]
    if "monolithic" in results and "joint_idle" in results:
        mono,joint=results["monolithic"],results["joint_idle"]
        ratio=mono["elapsed_ms"]/joint["elapsed_ms"]
        object_ratio=(joint["late_aggregate_objects_mean"]/mono["late_aggregate_objects_mean"]
                      if mono["late_aggregate_objects_mean"] else None)
        out.update(monolithic_over_joint_elapsed_ratio=ratio,
                   joint_over_monolithic_late_objects_ratio=object_ratio,
                   worst_late_p95_ms_ratio=(joint["late_worst_p95_ms"]/mono["late_worst_p95_ms"]
                                           if mono["late_worst_p95_ms"] else None),
                   exploratory_scaling_candidate=bool(ticks>=9000 and ratio>=1.25
                        and joint["late_worst_p95_ms"]<=mono["late_worst_p95_ms"]
                        and joint["late_worst_p99_ms"]<=mono["late_worst_p99_ms"]
                        and object_ratio is not None and .8<=object_ratio<=1.25))
    return out


def render(summary):
    results=summary["results"]
    lines=["# 11G — regional authority scaling (WIP)", "",
           "**Non-equivalent gameplay.** All measurements are headless on one executable and",
           "eight logical CPUs. 120 home seats per case; the monolith has 119 AI, partitions",
           "116 AI. Each home seat is active but unattended. No actual client rendering/network.",
           "Partitions do not cross-fight; seed assignment, map geometry and entity trajectories differ.",
           "Joint timing includes actual owner pumps, foreign House proxies and economy publication,",
           "but has no migrating actor/viewport demand during the timed run.", "",
           f"Frames per owner: {summary['ticks']}; warmup: {summary['warmup']}; CPU IDs: {summary['cpus']}; profile (declared): {summary['profile']}",
           f"Executable SHA256: `{summary['executable_sha256']}`", "",
           "| Case | Completion (s) | Fixed-work progress (ticks/s)* | Worst late P95 (ms) | Worst late P99 (ms) | Late objects (mean)** |",
           "|---|---:|---:|---:|---:|---:|"]
    for case,data in results.items():
        lines.append(f"| {case} | {data['elapsed_ms']/1000:.3f} | {data['effective_fixed_work_ticks_per_sec']:.2f} | "
                     f"{data['late_worst_p95_ms']:.3f} | {data['late_worst_p99_ms']:.3f} | {data['late_aggregate_objects_mean']:.1f} |")
    lines.extend(["", "* Requested local frame count / total elapsed; completion of all owners, not summed region FPS, not client FPS.",
                  "** Sum across local frame indices, not a simultaneous global snapshot; counts are not equivalent causal workloads.",
                  "", "## Ratios and diagnostic gates", ""])
    for k,v in summary["assessment"].items():
        lines.append(f"- {k}: {v:.4f}" if isinstance(v,float) else f"- {k}: {v}")
    if summary.get("natural_ends"):
        lines.extend(["","## Natural match endings (not fixed-work results)","",
                      "| Case | Actual owner frame counts | Wall completion (s) |","|---|---|---:|"])
        for name,d in summary["natural_ends"].items():
            lines.append(f"| {name} | {d['owner_frames']} | {d['elapsed_ms']/1000:.3f} |")
        lines.extend(["","Natural completion is valid, but does not reach the specified fixed workload. No extrapolated wall speedup.",
                      "Common-prefix frame-work statistics, if available (not equal gameplay):",
                      "```json",json.dumps(summary.get("common_prefix"),indent=2),"```"])
    lines.extend(["", f"Joint migration roundtrip: {summary['stages'].get('joint_smoke',{}).get('status','not run')}",
                  "", "## Stage status", ""])
    for name, info in summary["stages"].items():
        lines.append(f"- {name}: {info['status']}" + (f" ({info.get('error')})" if info.get("error") else ""))
    lines.extend(["", "No claim of complete 120-player joined gameplay, multi-client scalability,",
                  "or equivalent-performance improvement is supported by this suite. A candidate",
                  "threshold is only an exploratory screen; require a second seed/reversed order",
                  "and equivalent gameplay before a production claim. See raw CSVs/logs."])
    return "\n".join(lines)+"\n"


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ("exe","ra2-dir","layout","source-map","out"):
        p.add_argument("--"+key,type=Path,required=True)
    p.add_argument("--cpus",required=True)
    p.add_argument("--ticks",type=int,default=9000)
    p.add_argument("--warmup",type=int,default=300)
    p.add_argument("--seed",type=int,default=24301)
    p.add_argument("--difficulty",choices=("mixed","easy","normal","hard","vera"),default="hard")
    p.add_argument("--region-workers",type=int,default=3)
    p.add_argument("--mono-workers",type=int,default=7)
    p.add_argument("--profile",choices=("release","fast"),default="release")
    p.add_argument("--serial-control",action="store_true",help="extra exact same-partition serial reference")
    p.add_argument("--reverse",action="store_true",help="reverse timing case order for repeat")
    p.add_argument("--skip-smoke",action="store_true",help="timing only; correctness not validated")
    p.add_argument("--dry-run",action="store_true",help="validate files and print commands without affinity or output")
    a=p.parse_args()
    try:
        cpu_ids=[int(s) for s in a.cpus.split(",")]
        if len(set(cpu_ids))!=8 or len(cpu_ids)!=8 or min(cpu_ids)<0:
            raise ValueError("exactly eight distinct nonnegative CPU IDs required")
        if not (0<=a.warmup<a.ticks<=1_000_000 and 1<=a.region_workers<=4
                and 1<=a.mono_workers<=7 and 0<=a.seed<=2**32-4):
            raise ValueError("invalid run length, worker budget or seed")
        exe,retail,layout_path,source,out=(v.resolve() for v in (a.exe,a.ra2_dir,a.layout,a.source_map,a.out))
        if not exe.is_file() or not retail.is_dir() or out.exists():
            raise ValueError("need existing executable, retail directory and new output directory")
        layout,maps,starts=compiled_layout(layout_path)
        if layout["grid"]!="2x2" or layout["source_starts"]!=120 or starts!=30 or sha256(source)!=layout["source_sha256"]:
            raise ValueError("requires verified 120-seat 2x2 same-source layout")
        timings=list(CASES)+(["partition_serial"] if a.serial_control else [])
        if a.reverse: timings.reverse()
        commands={}
        for name in timings+([] if a.skip_smoke else ["joint_smoke"]):
            mono=name=="monolithic"
            smoke=name=="joint_smoke"
            command=[str(exe),"--ra2-dir",str(retail),"--out",str(out/name),
                     "--instances","1" if mono else "4","--computers","119" if mono else "29",
                     "--workers",str(a.mono_workers if mono else a.region_workers),
                     "--seed",str(a.seed),"--difficulty",a.difficulty]
            if smoke:
                command+=["--joint-live-smoke"]
            else:
                command+=["--active-local","--ticks",str(a.ticks),"--mode",
                          "serial" if name=="partition_serial" else "parallel"]
                if name=="joint_idle": command+=["--joint-performance"]
            if name in ("joint_idle","joint_smoke"):
                command+=["--grid",layout["grid"],"--tile-size",str(layout["tile_size"])]
            for m in ([source] if mono else maps): command+=["--map",str(m)]
            commands[name]=command
        if a.dry_run:
            print(json.dumps(commands,indent=2));return 0
        actual=pin(cpu_ids)
        out.mkdir()
        summary=dict(cpus=actual,platform=platform.platform(),processor=platform.processor(),
                     profile=a.profile,executable_sha256=sha256(exe),layout_sha256=sha256(layout_path),
                     compiled_layout=layout,source_sha256=sha256(source),ticks=a.ticks,warmup=a.warmup,
                     seed=a.seed,difficulty=a.difficulty,commands=commands,results={},natural_ends={},stages={},assessment={})
        (out/"inputs.json").write_text(json.dumps(summary,indent=2),encoding="utf-8")
        signatures={}
        def checkpoint():
            summary["assessment"]=assess(summary["results"],signatures,a.ticks)
            summary["common_prefix"]=common_prefix(out,summary["results"],summary["natural_ends"],a.ticks,a.warmup)
            (out/"11g-summary.json").write_text(json.dumps(summary,indent=2),encoding="utf-8")
            (out/"11g-wip-report.md").write_text(render(summary),encoding="utf-8")
        for name,command in commands.items():
            print(f"11G: {name}",flush=True)
            start=time.monotonic()
            info=summary["stages"][name]={"status":"running"}
            checkpoint()
            try:
                with (out/f"{name}.log").open("w",encoding="utf-8") as log:
                    completed=subprocess.run(command,stdout=log,stderr=subprocess.STDOUT,check=False)
                if completed.returncode!=0:
                    log_text=(out/f"{name}.log").read_text(encoding="utf-8",errors="replace")
                    if (name!="joint_smoke" and completed.returncode==1
                            and re.search(r"federation_finished .*all_completed=false",log_text)
                            and "at least one region ended before the requested frame limit" in log_text):
                        summary["natural_ends"][name]=analyze_natural_end(out/name,name,a.ticks,a.warmup,a.region_workers,a.mono_workers)
                        info["status"]="natural_end"
                        continue
                    raise subprocess.CalledProcessError(completed.returncode,command)
                if name=="joint_smoke":
                    marker="joint_live_finished roundtrip=true stale_refused=true detached=true scope=live_fixture"
                    if marker not in (out/f"{name}.log").read_text(encoding="utf-8"):
                        raise ValueError("missing native roundtrip completion marker")
                    summary["joint_smoke"]=collect_joint_live(out/name,(2,2,layout["tile_size"]),29)
                else:
                    summary["results"][name],signatures[name]=analyze(out/name,name,a.ticks,a.warmup,a.region_workers,a.mono_workers)
                info["status"]="passed"
            except (ValueError,KeyError,OSError,subprocess.CalledProcessError) as e:
                info.update(status="failed",error=str(e))
            finally:
                info["process_wall_seconds"]=time.monotonic()-start
                checkpoint()
        print(out/"11g-wip-report.md")
        return 1 if any(s["status"] not in ("passed","natural_end") for s in summary["stages"].values()) else 0
    except (ValueError,KeyError,OSError) as e:
        p.error(str(e))


if __name__=="__main__":
    sys.exit(main())
