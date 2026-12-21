#!/usr/bin/env python3
"""12A paired native headless benchmark: monolith, serial-native, parallel-native.

The regional pair isolates concurrent native steps (not all coordinator work).
Artificial AI travel pressure is a separate, non-stock regional-only experiment.
"""
import argparse
import json
import platform
import statistics
import subprocess
from pathlib import Path

from tools.authority_bench import pin, read_samples, sha256, stats
from tools.federation_bench import table
from tools.federation_11r import analyze, number, read_sync
from tools.federation_11r_run import archive
from tools.federation_playable import Child, clean_environment, verify_child_mask, write_json
from tools.federation_playable_layout import validate

COUNTERS = ("crossed", "pursuit_started", "combat_dispatched", "impact_delivered",
            "impact_unsupported", "halo_partial", "strategic_raids", "income_applied",
            "eliminated", "pressure_candidates", "pressure_queued", "travel_rejected", "travel_retried", "impact_empty", "impact_records")
GAUGES = ("pursuit_active", "travel_active")
TRAFFIC = ("crossed", "pursuit_started", "combat_dispatched", "impact_delivered", "impact_records", "income_applied")
AUDIT_KEYS = {"crossed": "crossed", "pursuit_started": "combat_started",
              "combat_dispatched": "combat_dispatched", "impact_delivered": "impact_delivered",
              "impact_unsupported": "impact_unsupported", "halo_partial": "halo_partial",
              "strategic_raids": "strategic_raids", "travel_rejected": "travel_rejected", "travel_retried": "travel_retried", "impact_empty": "impact_empty", "impact_records": "impact_records"}
CASES = ("monolith", "serial", "parallel")


def activity_rows(path, ticks, audit, ledger):
    rows = table(path)
    if len(rows) != ticks:
        raise ValueError("wrong activity frame count")
    previous = dict.fromkeys(COUNTERS, 0)
    result = []
    for i, row in enumerate(rows, 1):
        if int(row["frame"]) != i:
            raise ValueError("activity watermark mismatch")
        values = {k: int(row[k]) for k in COUNTERS + GAUGES}
        delta = {k: values[k] - previous[k] for k in COUNTERS}
        if min(delta.values()) < 0 or min(values.values()) < 0:
            raise ValueError("activity counter regressed")
        previous = {k: values[k] for k in COUNTERS}
        result.append(dict(frame=i, **delta, **{k: values[k] for k in GAUGES}))
    for key, field in AUDIT_KEYS.items():
        if previous[key] != int(audit[field]):
            raise ValueError(f"activity/final audit mismatch: {key}")
    for key in ("income_applied", "eliminated"):
        if previous[key] != int(ledger[key]):
            raise ValueError(f"activity/final ledger mismatch: {key}")
    return result


def is_active(row):
    return any(row[k] for k in TRAFFIC + GAUGES)


def describe(frames, times, activity):
    """Frame indices are zero based; frame 1 has no inter-commit interval."""
    if not frames:
        return None
    selected = [times[f] for f in frames]
    result = dict(timing=stats(selected), sum_ms=sum(selected),
                  over_22ms=sum(t > 22 for t in selected))
    if activity is not None:
        rows = [activity[f] for f in frames]
        result.update(counters={k: sum(r[k] for r in rows) for k in COUNTERS},
                      peak={k: max(r[k] for r in rows) for k in GAUGES},
                      active_frames=sum(is_active(r) for r in rows),
                      combat_event_frames=sum(bool(r["combat_dispatched"] or r["impact_delivered"]) for r in rows))
    return result


def summarize(path, name, ticks, warmup, workers, seats, owners, window, period, pressure):
    regional = name != "monolith"
    report = analyze(path, regional, ticks, warmup, workers, seats, owners)
    run, = table(path/"run.csv")
    if run.get("native_schedule") != ("serial_native" if name == "serial" else "parallel_native") or run.get("activity_frames") != str(regional).lower() or run.get("pressure_window") != (pressure or "none"):
        raise ValueError("benchmark options not confirmed by native manifest")
    n = owners if regional else 1
    samples = [read_samples(path/f"region-{r}.csv", ticks, "federation") for r in range(n)]
    activity = None
    if regional:
        activity = activity_rows(path/"strict-activity.csv", ticks, report["playable_audit"], report["ledger"])
        sync = [read_sync(path/f"strict-sync-{r}.csv", ticks) for r in range(n)]
        waits = [[number(row["serial_wait_ms"]) for row in table(path/f"strict-sync-{r}.csv")] for r in range(n)]
        if name == "parallel" and any(any(row) for row in waits):
            raise ValueError("parallel case unexpectedly waited for serial permit")
        times = [s["interval_ms"] for s in sync[0]]
        report["serial_wait_sum_ms"] = sum(map(sum, waits))
        report["final_players"] = table(path/"global-players.csv")
        report["activity_totals"] = {k: sum(row[k] for row in activity) for k in COUNTERS}
        report["world_objects_by_frame"] = [sum(r[f]["objects"] for r in samples) for f in range(ticks)]
        report["activity_trace"] = activity  # precise state/traffic parity, raw CSV retained
    else:
        times = [s["host_ms"] for s in samples[0]]
    # Both sides exclude frame 1 to align the only true global intervals.
    start = max(warmup, 1)
    indices = list(range(start, ticks))
    report["timing_kind"] = "global_commit_interval" if regional else "monolith_host_frame"
    report["post_warmup"] = describe(indices, times, activity)
    report["phases"] = {str(p): describe([f for f in indices if (f+1)%period==p], times, activity) for p in range(period)}
    report["without_phase_5"] = describe([f for f in indices if (f+1)%period!=5],times,activity) if period==8 else None
    report["windows"] = [{"start": lo+1, "end": min(lo+window,ticks),
                          **describe(list(range(lo,min(lo+window,ticks))),times,activity)}
                         for lo in range(start,ticks,window)]
    if regional:
        longest=streak=0
        for f in indices:
            streak=streak+1 if is_active(activity[f]) else 0
            longest=max(longest,streak)
        report["longest_contiguous_active_frames"]=longest
        report["active"] = describe([f for f in indices if is_active(activity[f])],times,activity)
        report["inactive"] = describe([f for f in indices if not is_active(activity[f])],times,activity)
        report["combat_events"] = describe([f for f in indices if activity[f]["combat_dispatched"] or activity[f]["impact_delivered"]],times,activity)
    report["post_warmup_sum_native_ms"] = sum(s["ms"] for row in samples for s in row[start:])
    return report


def compare(results, minimum):
    result = dict(gameplay_equivalent=False, throughput_verified_for_shared_battlefield=False)
    a,b = results.get("serial"),results.get("parallel")
    if a and b:
        keys = ("final_hashes","final_objects","playable_audit","ledger","final_players",
                "world_objects_by_frame","activity_trace")
        mismatches = [k for k in keys if a[k]!=b[k]]
        result["regional_parity_mismatches"] = mismatches
        result["regional_samples_match"] = not mismatches
        if not mismatches:
            result["serial_over_parallel_elapsed"] = a["elapsed_ms"]/b["elapsed_ms"]
            result["serial_over_parallel_post_warmup"] = a["post_warmup"]["sum_ms"]/b["post_warmup"]["sum_ms"] if b["post_warmup"]["sum_ms"] else None
            for key in ("active","inactive","combat_events","without_phase_5"):
                if a.get(key) and b.get(key) and b[key]["sum_ms"]:
                    result[f"serial_over_parallel_{key}"] = a[key]["sum_ms"]/b[key]["sum_ms"]
            totals = b["post_warmup"]["counters"]
            result["measured_traffic"] = totals
            result["longest_contiguous_active_frames"] = b.get("longest_contiguous_active_frames")
            result["active_fraction"] = b["post_warmup"]["active_frames"]/b["post_warmup"]["timing"]["frames"]
            result["minimum_traffic_met"] = all(totals[k]>=v for k,v in minimum.items())
            result["traffic_label"] = ("combat_receiver_records" if totals["impact_records"] else "combat_receipts" if totals["combat_dispatched"] or totals["impact_delivered"]
                                       else "crossings" if totals["crossed"] else "attempted_or_pending" if b["post_warmup"]["active_frames"] else "idle")
            result["unsupported_impacts"] = totals["impact_unsupported"]
            result["partial_halos"] = totals["halo_partial"]
    m = results.get("monolith")
    if m and b:
        result["monolith_over_partition_parallel_descriptive_only"] = m["elapsed_ms"]/b["elapsed_ms"]
        if a:
            result["monolith_over_partition_serial_descriptive_only"] = m["elapsed_ms"]/a["elapsed_ms"]
        if m.get("without_phase_5") and b.get("without_phase_5") and b["without_phase_5"]["sum_ms"]:
            result["monolith_over_partition_without_phase_5_descriptive_only"]=m["without_phase_5"]["sum_ms"]/b["without_phase_5"]["sum_ms"]
        result["monolith_over_sum_partition_native_work"] = m["post_warmup_sum_native_ms"]/b["post_warmup_sum_native_ms"] if b["post_warmup_sum_native_ms"] else None
    return result


def commands(a, info, seed, out):
    n, seats = len(info["region_maps"]), info["seats"]
    common = [str(a.exe), "--ra2-dir", str(a.ra2_dir), "--ticks", str(a.ticks),
              "--seed", str(seed), "--difficulty", a.difficulty]
    result = {}
    for name in a.cases:
        cmd = common + ["--out",str(out/name)]
        if name=="monolith":
            cmd += ["--mode","parallel","--instances","1","--computers",str(seats-1),
                    "--workers",str(a.mono_workers),"--active-local","--fixed-ffa","--map",str(a.source_map)]
        else:
            cmd += ["--mode","playable","--instances",str(n),"--computers",str(seats//n-1),
                    "--workers",str(a.workers),"--grid",info["grid"],"--tile-size",str(info["size"]//int(info["grid"].split("x")[0])),
                    "--activity-frames"]
            if name=="serial":
                cmd += ["--serial-native-steps"]
            if a.pressure:
                cmd += ["--pressure-window",a.pressure]
            for path in info["region_maps"]:
                cmd += ["--map",path]
        result[name]=cmd
    return result


def render(record):
    lines=["# 12A headless evidence", "",
           "Regional serial and parallel use identical split worlds and native rules; no client. "
           "The monolith is a different geometry, AI opponent set and seed trajectory. "
           "Its ratio is descriptive, not same-game speedup. The serialized control orders native steps, not all coordinator work.",
           "", "| Seed / repeat | Case | Seconds | Post-warmup P95 / P99 ms | Traffic | Status |",
           "|---|---|---:|---:|---|---|"]
    for trial in record["trials"]:
        for name,status in trial["status"].items():
            r=trial["results"].get(name)
            if r:
                w=r["post_warmup"]
                traffic=w.get("counters",{})
                lines.append(f"| {trial['seed']} / {trial['repeat']} | {name} | {r['elapsed_ms']/1000:.3f} | {w['timing']['p95_ms']:.3f} / {w['timing']['p99_ms']:.3f} | {traffic.get('crossed','n/a')} crossings, {traffic.get('impact_delivered','n/a')} impacts | {status} |")
            else:
                lines.append(f"| {trial['seed']} / {trial['repeat']} | {name} | — | — | — | {status} |")
        lines+=["","Paired assessment: "+json.dumps(trial["comparison"],ensure_ascii=False),""]
    ratios=[t["comparison"]["serial_over_parallel_elapsed"] for t in record["trials"] if "serial_over_parallel_elapsed" in t["comparison"]]
    if ratios:
        lines+=["",f"Native schedule ratios (matched trials only): median {statistics.median(ratios):.3f}×; range {min(ratios):.3f}–{max(ratios):.3f}×, n={len(ratios)}."]
    lines+=["","Raw per-owner tick CSVs, per-frame traffic, phase buckets, fixed windows, active/inactive and combat-event intervals are retained. "
             "Windows represent actual measured activity, not assumed sustained combat. Travel pressure is not stock AI. "
             "Unsupported impacts and partial halos are reported; even a matching regional pair is not proof of full battlefield equivalence."]
    return "\n".join(lines)+"\n"


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for k in ("exe","ra2-dir","source-map","layout","out"):
        p.add_argument("--"+k,required=True,type=Path)
    p.add_argument("--cpus",required=True)
    p.add_argument("--ticks",type=int,default=9000)
    p.add_argument("--warmup",type=int,default=300)
    p.add_argument("--seed",action="append",type=int)
    p.add_argument("--repeat",type=int,default=1)
    p.add_argument("--workers",type=int,default=3)
    p.add_argument("--mono-workers",type=int,default=7)
    p.add_argument("--cases",nargs="+",choices=CASES,default=list(CASES))
    p.add_argument("--difficulty",choices=("mixed","easy","normal","hard","vera"),default="hard")
    p.add_argument("--window",type=int,default=300)
    p.add_argument("--phase-period",type=int,default=8)
    p.add_argument("--pressure",help="START:END:INTERVAL:MAX_UNITS_PER_OWNER; regional pair only")
    p.add_argument("--require",action="append",default=[],help="Post-warmup counter minimum (e.g. crossed=10)")
    p.add_argument("--timeout",type=int,default=7200)
    p.add_argument("--dry-run",action="store_true")
    a=p.parse_args()
    try:
        for k in ("exe","ra2_dir","source_map","layout","out"):
            setattr(a,k,getattr(a,k).resolve())
        info=validate(a.source_map,a.layout)
        n=len(info["region_maps"])
        seeds=a.seed or [24301]
        cpus=sorted(map(int,a.cpus.split(",")))
        if not (len(cpus)==len(set(cpus)) and cpus and min(cpus)>=0 and 0<=a.warmup<a.ticks-1 and 2<=a.ticks<=100000
                and 1<=a.repeat<=20 and 1<=a.phase_period<=128 and a.window>0 and a.timeout>0
                and len(set(seeds))==len(seeds) and len(set(a.cases))==len(a.cases) and all(0<=s<=2**32-n for s in seeds)):
            raise ValueError("invalid benchmark parameters")
        if not 2<=info["seats"]//n<=30:
            raise ValueError("playable requires 2..30 seats per owner")
        if ("monolith" in a.cases and not 1<=a.mono_workers<len(cpus)) or (any(x!="monolith" for x in a.cases) and not 1<=a.workers<=len(cpus)-n):
            raise ValueError("CPU budget exceeded: regional owners + shared pool; monolith owner + pool")
        if a.pressure:
            lo,hi,interval,units=map(int,a.pressure.split(":"))
            if "monolith" in a.cases or not 1<=lo<=hi<a.ticks or interval<1 or not 1<=units<=32:
                raise ValueError("pressure requires regional-only cases and valid START:END:INTERVAL:UNITS")
            a.pressure=f"{lo}:{hi}:{interval}:{units}"
        minimum={}
        for entry in a.require:
            k,v=entry.split("=",1)
            if k not in TRAFFIC or int(v)<0:
                raise ValueError("requirements must be nonnegative actual traffic counters")
            minimum[k]=int(v)
        if minimum and not {"serial","parallel"}<=set(a.cases):
            raise ValueError("traffic gate requires both regional schedules")
        if not a.exe.is_file() or not a.ra2_dir.is_dir() or a.out.exists() or Path(str(a.out)+".zip").exists():
            raise ValueError("need existing executable/retail and fresh output path")
        if a.dry_run:
            print(json.dumps([commands(a,info,s,a.out/f"seed-{s}-run-{i}") for s in seeds for i in range(1,a.repeat+1)],indent=2))
            return 0
        actual=pin(cpus)
        a.out.mkdir()
        record=dict(profile="caller-supplied executable", cpu_ids=actual, platform=platform.platform(),
                    processor=platform.processor(), git_head=subprocess.run(["git","rev-parse","HEAD"],capture_output=True,text=True).stdout.strip(),
                    source_sha256=sha256(a.source_map), exe_sha256=sha256(a.exe),layout_sha256=sha256(a.layout),
                    map_hashes=[sha256(Path(x)) for x in info["region_maps"]], layout=info,
                    parameters={k:str(v) if isinstance(v,Path) else v for k,v in vars(a).items()},trials=[])
        failed=False
        def checkpoint():
            write_json(a.out/"summary.json",record)
            (a.out/"report.md").write_text(render(record),encoding="utf-8")
        try:
            for j,seed in enumerate(seeds):
                for i in range(1,a.repeat+1):
                    dest=a.out/f"seed-{seed}-set-{j+1}-run-{i}"
                    dest.mkdir()
                    cmds=commands(a,info,seed,dest)
                    order=list(cmds)
                    if (j+i)%2==0:
                        order.reverse()
                    trial=dict(seed=seed,repeat=i,commands=cmds,order=order,status={},results={},comparison={})
                    record["trials"].append(trial)
                    for name in order:
                        print(f"12A {seed}/{i}: {name}",flush=True)
                        trial["status"][name]="running"
                        checkpoint()
                        child=None
                        try:
                            child=Child(cmds[name],dest/f"{name}.log",clean_environment())
                            verify_child_mask(child.proc,actual)
                            rc=child.proc.wait(timeout=a.timeout)
                            child.stop()
                            if rc or child.log_error or child.forced:
                                raise ValueError(f"native exit={rc}; inspect raw CSV and logs")
                            trial["results"][name]=summarize(dest/name,name,a.ticks,a.warmup,
                                a.mono_workers if name=="monolith" else a.workers,info["seats"],n,a.window,a.phase_period,a.pressure)
                            trial["status"][name]="passed"
                            if child.truncated:
                                trial["status"][name]="passed (log capped)"
                        except Exception as exc:
                            trial["status"][name]=f"failed: {exc}"
                            failed=True
                        finally:
                            if child is not None:
                                try:
                                    child.stop(grace=0)
                                except Exception as exc:
                                    trial["status"][name]=f"cleanup failed: {exc}"
                                    trial["results"].pop(name,None)
                                    failed=True
                            trial["comparison"]=compare(trial["results"],minimum)
                            checkpoint()
                    c=trial["comparison"]
                    if {"serial","parallel"}<=set(a.cases) and (not c.get("regional_samples_match") or not c.get("minimum_traffic_met")):
                        failed=True
        finally:
            checkpoint()
            print("Return evidence:",archive(a.out),flush=True)
        return int(failed)
    except (OSError,ValueError,KeyError,TypeError) as exc:
        p.exit(1,f"12A: {exc}\n")


if __name__=="__main__":
    raise SystemExit(main())
