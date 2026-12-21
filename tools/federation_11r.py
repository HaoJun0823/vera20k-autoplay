#!/usr/bin/env python3
"""11R: one-command strict playable versus native monolith on eight CPUs.

Headless, no client or artificial work: one active unattended human +119 AI
in both, using the same explicit Battle-derived fixed FFA (AlliesAllowed=no).
Partition terrain/boundary rules, seeds and trajectories differ.
Compare complete wall time, not the sum of regional frames or simulated FPS.
"""
import argparse
import json
import math
import re
import time
from pathlib import Path
import platform

from tools.authority_bench import pin, read_samples, sha256, stats
from tools.federation_bench import table
from tools.federation_11g import analyze_natural_end
from tools.federation_playable import (Child, clean_environment, verify_child_mask,
                                      server_command, write_json)
from tools.federation_playable_layout import validate


def number(value):
    v = float(value)
    if not math.isfinite(v) or v < 0:
        raise ValueError("invalid timing")
    return v


def read_sync(path, count):
    rows = table(path)
    if len(rows) != count:
        raise ValueError("strict timing sample count mismatch")
    result = []
    for i, row in enumerate(rows, 1):
        if int(row["tick"]) != i:
            raise ValueError("strict timing frame mismatch")
        s = {k: number(row[k]) for k in ("wait_ms", "pre_ms", "phase_ms", "post_ms", "commit_ms", "interval_ms")}
        # Millisecond CSV rounded to 3 decimals. Phase wait is already in both
        # pre and aggregate fence wait; do not add it twice.
        if (i==1 and s["interval_ms"]!=0) or s["phase_ms"] > min(s["pre_ms"], s["wait_ms"]) + .002 or s["commit_ms"] > s["wait_ms"] - s["phase_ms"] + .002:
            raise ValueError("inconsistent strict timing")
        result.append(s)
    return result


def analyze(path, playable, ticks, warmup, workers, seats_count=120, owners=4):
    n = owners if playable else 1
    per = seats_count // n
    run, = table(path / "run.csv")
    expected = dict(mode="Playable" if playable else "Parallel",
                    scope="strict_roster_identity" if playable else "ordinary",
                    instances=str(n), shared_workers=str(workers), seats=str(seats_count),
                    computers=str(seats_count-1), ticks=str(ticks), total_frames=str(ticks*n),
                    all_completed="true", passive_local="false", diplomacy="fixed_ffa")
    if any(run.get(k) != v for k, v in expected.items()):
        raise ValueError("incomplete or wrong benchmark manifest")
    elapsed = number(run["elapsed_ms"])
    if elapsed <= 0:
        raise ValueError("zero elapsed")
    seats = table(path/"seats.csv")
    expected_seats = [(i, i//per if playable else 0,
                       (i%per + int(i>=per)) if playable else i,
                       "Local" if i==0 else "Computer") for i in range(seats_count)]
    if [(int(s["global_id"]),int(s["region"]),int(s["local_slot"]),s["kind"]) for s in seats] != expected_seats:
        raise ValueError("wrong competitive roster or regional layout")
    reports = table(path/"regions.csv")
    if len(reports) != n:
        raise ValueError("missing region")
    samples, sync, hashes = [], [], []
    for i, row in enumerate(reports):
        if (int(row["region"]),row["reason"],int(row["frames"]),int(row["world_tick"])) != (i,"Limit",ticks,ticks):
            raise ValueError("nonmatching or incomplete frame count")
        rs = read_samples(path/f"region-{i}.csv",ticks,"federation")
        if any(s["world_tick"] != j for j,s in enumerate(rs,1)) or int(row["objects"]) != rs[-1]["objects"] or not re.fullmatch("[0-9a-f]{16}",row["hash"]):
            raise ValueError("native sample/hash mismatch")
        hashes.append(row["hash"])
        samples.append(rs)
        if playable:
            sync.append(read_sync(path/f"strict-sync-{i}.csv",ticks))
    if playable:
        commit, = table(path/"strict-commit.csv")
        audit, = table(path/"playable-audit.csv")
        ledger, = table(path/"global-player-audit.csv")
        players = table(path/"global-players.csv")
        if int(commit["global_committed"])!=ticks or int(commit["owners"])!=n or int(audit["global_committed"])!=ticks or int(ledger["frame"])!=ticks:
            raise ValueError("global watermark mismatch")
        if int(ledger["income_queued"]) != int(ledger["income_applied"])+int(ledger["income_pending"]):
            raise ValueError("income conservation failure")
        if [(int(p["player"]),int(p["home"]),int(p["frame"])) for p in players] != [(i,i//per,ticks) for i in range(seats_count)]:
            raise ValueError("global ledger roster mismatch")
        if int(ledger["alive"])+int(ledger["eliminated"])!=seats_count or sum(p["eliminated"]=="true" for p in players)!=int(ledger["eliminated"]):
            raise ValueError("global elimination mismatch")
    # One synchronized frame corresponds to one sample per owner, not N frames.
    late=max(warmup,ticks//2)
    window=range(late,ticks)
    hosts=[max(row[f]["host_ms"] for row in samples) for f in window]
    native=[max(row[f]["ms"] for row in samples) for f in window]
    result=dict(elapsed_ms=elapsed, global_ticks_per_sec=ticks*1000/elapsed,
                late_max_owner_host=stats(hosts),late_max_owner_native=stats(native),
                late_objects_mean=sum(sum(row[f]["objects"] for row in samples) for f in window)/len(window),
                final_objects=sum(row[-1]["objects"] for row in samples),final_hashes=hashes,
                late_regions=[stats([s["ms"] for s in row[late:]]) for row in samples])
    if playable:
        # Approximate non-fence owner work; last owner's commit cost counted
        # independently. These durations overlap, no summation across owners.
        if any(any(row[f]["interval_ms"]!=sync[0][f]["interval_ms"] for row in sync[1:]) for f in range(ticks)):
            raise ValueError("global commit interval differs across owners")
        intervals=[sync[0][f]["interval_ms"] for f in window if f>0]
        work=[[max(0,samples[r][f]["host_ms"]-sync[r][f]["wait_ms"]) for f in window] for r in range(n)]
        bottleneck=[max(range(n),key=lambda r:work[r][j]) for j in range(len(window))]
        result.update(late_global_commit_interval=stats(intervals) if intervals else None,
                      owner_nonfence=[stats(x) for x in work],
                      critical_owner_frames=[bottleneck.count(i) for i in range(n)],
                      late_max_nonfence=stats([max(x[j] for x in work) for j in range(len(window))]),
                      late_max_phase=stats([max(row[f]["phase_ms"] for row in sync) for f in window]),
                      late_max_pre=stats([max(row[f]["pre_ms"] for row in sync) for f in window]),
                      late_max_post=stats([max(row[f]["post_ms"] for row in sync) for f in window]),
                      late_max_wait=stats([max(row[f]["wait_ms"] for row in sync) for f in window]),
                      late_commit=stats([sum(row[f]["commit_ms"] for row in sync) for f in window]),
                      playable_audit=audit,ledger=ledger)
    return result


def assessment(results, ticks):
    out=dict(equivalent_gameplay=False, full_client_performance_measured=False,
             fixed_work_frames=ticks, exploratory_target=2.0)
    if "monolithic" in results and "playable" in results:
        a,b=results["monolithic"],results["playable"]
        ratio=a["elapsed_ms"]/b["elapsed_ms"]
        object_ratio=b["late_objects_mean"]/a["late_objects_mean"] if a["late_objects_mean"] else None
        out.update(monolithic_over_playable_elapsed=ratio,
                   late_objects_ratio=object_ratio,
                   exploratory_target_met=ticks>=9000 and ratio>=2,
                   exploratory_candidate=bool(ticks>=9000 and ratio>=2 and object_ratio is not None
                     and .8<=object_ratio<=1.25 and all(b["late_max_owner_host"][k]<=a["late_max_owner_host"][k] for k in ("p95_ms","p99_ms"))))
    if "playable_alt" in results and "playable" in results:
        a,b=results["playable"],results["playable_alt"]
        matched=all(a[k]==b[k] for k in ("final_hashes","final_objects","playable_audit","ledger"))
        out.update(pool_control_final_state_matches=matched,
                   pool_control_elapsed_ratio=a["elapsed_ms"]/b["elapsed_ms"] if matched else None)
    return out


def render(summary):
    lines=["# 11R strict playable headless performance", "",
           "**Not equivalent gameplay.** One active unattended human +119 AI in both cases; same source terrain and eight logical CPUs. "
           "Both use the Battle-derived fixed FFA policy (AlliesAllowed=no); ordinary unmodified Battle/11G results are not the same rules profile. "
           "Split geometry, regional seed assignment and cross-region gameplay differ. No GUI or client view traffic. "
           "The monolith uses ordinary native Simulation with this explicit diplomacy override, not a ROM/original executable.", "",
           "| Case | Elapsed (s) | Global ticks/s | Late slowest-owner P95 (ms) | P99 (ms) | Late objects |",
           "|---|---:|---:|---:|---:|---:|"]
    for name,r in summary["results"].items():
        h=r["late_max_owner_host"]
        lines.append(f"| {name} | {r['elapsed_ms']/1000:.3f} | {r['global_ticks_per_sec']:.2f} | {h['p95_ms']:.3f} | {h['p99_ms']:.3f} | {r['late_objects_mean']:.0f} |")
    lines += ["", "## Strict coordinator diagnostics", "",
              "| Case | Global commit P95 (ms) | P99 (ms) | Commit callback P95 (ms) | Max owner fence P95 (ms) | Slowest non-fence owner frame counts |",
              "|---|---:|---:|---:|---:|---|"]
    for name,r in summary["results"].items():
        if r.get("late_global_commit_interval"):
            i=r["late_global_commit_interval"]
            lines.append(f"| {name} | {i['p95_ms']:.3f} | {i['p99_ms']:.3f} | {r['late_commit']['p95_ms']:.3f} | {r['late_max_wait']['p95_ms']:.3f} | {r['critical_owner_frames']} |")
    if summary.get("natural_ends"):
        lines += ["","## Natural completion (not fixed-frame results)",""]
        for name,r in summary["natural_ends"].items():
            lines.append(f"- {name}: actual frames {r['owner_frames']}, reason {r['reasons']}; no extrapolated throughput.")
    lines += ["","Host durations include fence waits. Per-frame max owner duration is not a wall-clock commit interval. "
              "Actual inter-commit intervals, non-fence work, phase, commit and owner distributions are in summary JSON. "
              "Tied non-fence owner durations are attributed to the lowest owner ID. No missing frames are extrapolated and no regional tick counts are summed for throughput.",
              "", "## Assessment", "", *[f"- {k}: {v}" for k,v in summary["assessment"].items()],
              "", "## Stage status", "", *[f"- {k}: {v}" for k,v in summary["stages"].items()]]
    return "\n".join(lines)+"\n"


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for k in ("exe","ra2-dir","source-map","layout","out"):
        p.add_argument("--"+k,required=True,type=Path)
    p.add_argument("--cpus",required=True)
    p.add_argument("--ticks",type=int,default=9000)
    p.add_argument("--warmup",type=int,default=300)
    p.add_argument("--seed",type=int,default=24301)
    p.add_argument("--workers",type=int,default=3)
    p.add_argument("--mono-workers",type=int,default=7)
    p.add_argument("--compare-workers",type=int)
    p.add_argument("--profile",choices=("release","fast"),default="release")
    p.add_argument("--timeout",type=int,default=7200)
    p.add_argument("--reverse",action="store_true")
    p.add_argument("--dry-run",action="store_true")
    a=p.parse_args()
    try:
        cpus=sorted(map(int,a.cpus.split(",")))
        if len(set(cpus))!=8 or len(cpus)!=8 or min(cpus)<0 or not 0<=a.warmup<a.ticks<=100_000 or not 0<=a.seed<=2**32-4:
            raise ValueError("invalid CPU IDs, frames or seed")
        if not 1<=a.workers<=4 or not 1<=a.mono_workers<=7 or (a.compare_workers is not None and (not 1<=a.compare_workers<=4 or a.compare_workers==a.workers)) or a.timeout<=0:
            raise ValueError("invalid shared pool budget/timeout")
        exe,retail,source,layout,out=(x.resolve() for x in (a.exe,a.ra2_dir,a.source_map,a.layout,a.out))
        if not exe.is_file() or not retail.is_dir() or out.exists():
            raise ValueError("need existing executable/content and new output path")
        info=validate(source,layout)
        if info["grid"]!="2x2" or info["seats"]!=120:
            raise ValueError("requires exact 120-seat 2x2 fixture")
        commands={"monolithic":[str(exe),"--ra2-dir",str(retail),"--out",str(out/"monolithic"),"--mode","parallel",
              "--instances","1","--computers","119","--workers",str(a.mono_workers),"--ticks",str(a.ticks),
              "--seed",str(a.seed),"--difficulty","hard","--active-local","--fixed-ffa","--map",str(source)]}
        for name,workers in [("playable",a.workers),("playable_alt",a.compare_workers)]:
            if workers is not None:
                commands[name]=server_command(exe,retail,out/name,info["region_maps"],info["size"],a.ticks,a.seed,workers)
        if a.dry_run:
            print(json.dumps(commands,indent=2));return 0
        actual=pin(cpus)
        out.mkdir()
        summary=dict(cpus=actual,platform=platform.platform(),processor=platform.processor(),profile_declared=a.profile,
                     exe_sha256=sha256(exe),source_sha256=sha256(source),layout_sha256=sha256(layout),
                     map_hashes=[sha256(Path(m)) for m in info["region_maps"]],ticks=a.ticks,warmup=a.warmup,
                     seed=a.seed,diplomacy="fixed_ffa",commands=commands,results={},natural_ends={},stages={},assessment={})
        def checkpoint():
            summary["assessment"]=assessment(summary["results"],a.ticks)
            write_json(out/"summary.json",summary)
            (out/"report.md").write_text(render(summary),encoding="utf-8")
        for name in (list(reversed(commands)) if a.reverse else commands):
            summary["stages"][name]="running";checkpoint()
            print("11R:",name,flush=True)
            child=None;started=time.monotonic()
            try:
                child=Child(commands[name],out/f"{name}.log",clean_environment())
                verify_child_mask(child.proc,actual)
                rc=child.proc.wait(timeout=a.timeout)
                child.stop()
                if rc==1 and name=="monolithic" and not child.log_error and not child.forced:
                    # Legitimate natural end is evidence, never a 9000-frame result.
                    try:
                        early=analyze_natural_end(out/name,name,a.ticks,a.warmup,a.workers,a.mono_workers,expected_diplomacy="fixed_ffa")
                    except (ValueError,OSError,KeyError):
                        pass
                    else:
                        summary["natural_ends"][name]=early
                        summary["stages"][name]="natural_end (no fixed-frame comparison)"
                        continue
                if rc or child.log_error or child.forced:
                    raise ValueError(f"native failure: exit={rc}, log={child.log_error}, forced={child.forced}")
                workers=a.mono_workers if name=="monolithic" else a.workers if name=="playable" else a.compare_workers
                report=analyze(out/name,name!="monolithic",a.ticks,a.warmup,workers)
                report["process_elapsed_s"]=time.monotonic()-started
                report["log_truncated"]=child.truncated
                summary["results"][name]=report
                summary["stages"][name]="passed"
            except Exception as exc:
                summary["stages"][name]=f"failed: {exc}"
            finally:
                try:
                    if child is not None:
                        child.stop(grace=0)
                except (OSError,ValueError) as exc:
                    summary["results"].pop(name,None)
                    summary["stages"][name]=f"failed during cleanup: {exc}"
                finally:
                    checkpoint()
        print(out/"report.md")
        return int(len(summary["results"])!=len(commands))
    except (ValueError,OSError,KeyError,TypeError) as exc:
        p.exit(1,f"11R: {exc}\n")


if __name__=="__main__":
    raise SystemExit(main())
