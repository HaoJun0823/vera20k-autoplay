#!/usr/bin/env python3
"""12A paired native headless benchmark: monolith, serial-native, parallel-native.

The regional pair isolates concurrent native steps (not all coordinator work).
Artificial AI travel pressure is a separate, non-stock regional-only experiment.
"""
import argparse
from collections import Counter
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
FIXTURE_COUNTERS = ("fixture_attempted", "fixture_spawned", "fixture_eligible",
                    "fixture_target_spawned", "fixture_queued", "fixture_crossed",
                    "fixture_attack_accepted", "fixture_attack_latched")
PRESSURE_DIAGNOSTICS = ("pressure_profiles", "pressure_eligible", "pressure_targeted",
                        "pressure_rearming", "pressure_other_only")
LEGACY_COUNTERS = COUNTERS
COUNTERS += PRESSURE_DIAGNOSTICS + FIXTURE_COUNTERS
GAUGES = ("pursuit_active", "travel_active")
TRAFFIC = ("crossed", "pursuit_started", "combat_dispatched", "impact_delivered", "impact_records", "income_applied")
AUDIT_KEYS = {"crossed": "crossed", "pursuit_started": "combat_started",
              "combat_dispatched": "combat_dispatched", "impact_delivered": "impact_delivered",
              "impact_unsupported": "impact_unsupported", "halo_partial": "halo_partial",
              "strategic_raids": "strategic_raids", "travel_rejected": "travel_rejected", "travel_retried": "travel_retried", "impact_empty": "impact_empty", "impact_records": "impact_records"}
CASES = ("monolith", "serial", "parallel")


def activity_rows(path, ticks, audit, ledger, fixture=False, pressure_diagnostics=False):
    rows = table(path)
    if len(rows) != ticks:
        raise ValueError("wrong activity frame count")
    previous = dict.fromkeys(COUNTERS, 0)
    result = []
    for i, row in enumerate(rows, 1):
        if int(row["frame"]) != i:
            raise ValueError("activity watermark mismatch")
        required=LEGACY_COUNTERS + GAUGES
        if fixture:
            required+=FIXTURE_COUNTERS
        if pressure_diagnostics:
            required+=PRESSURE_DIAGNOSTICS
        if any(k not in row for k in required):
            raise ValueError("missing requested activity columns")
        values = {k: int(row.get(k,0)) for k in COUNTERS + GAUGES}
        delta = {k: values[k] - previous[k] for k in COUNTERS}
        if min(delta.values()) < 0 or min(values.values()) < 0:
            raise ValueError("activity counter regressed")
        if values["pressure_eligible"]>values["pressure_profiles"] or values["fixture_crossed"]>values["fixture_queued"] or values["fixture_queued"]>values["fixture_eligible"] or values["fixture_eligible"]>values["fixture_spawned"] or values["fixture_spawned"]>values["fixture_attempted"] or values["fixture_attack_latched"]>values["fixture_attack_accepted"] or values["fixture_crossed"]>values["crossed"] or values["fixture_attack_accepted"]>values["combat_dispatched"]:
            raise ValueError("inconsistent fixture/pressure counters")
        if pressure_diagnostics and (values["pressure_candidates"]>values["pressure_eligible"]
                or values["pressure_targeted"]+values["pressure_rearming"]+values["pressure_other_only"]!=values["pressure_profiles"]-values["pressure_eligible"]):
            raise ValueError("inconsistent pressure rejection counts")
        previous = {k: values[k] for k in COUNTERS}
        result.append(dict(frame=i, **delta, **{k: values[k] for k in GAUGES}))
    for key, field in AUDIT_KEYS.items():
        if previous[key] != int(audit[field]):
            raise ValueError(f"activity/final audit mismatch: {key}")
    for key in ("income_applied", "eliminated"):
        if previous[key] != int(ledger[key]):
            raise ValueError(f"activity/final ledger mismatch: {key}")
    if fixture and previous["fixture_attack_latched"]>int(audit["combat_latched"]):
        raise ValueError("fixture latches exceed native combat audit")
    return result


def parse_fixture(text, ticks, warmup, owners):
    kind,axis,lo,hi,interval,units=text.split(":")
    lo,hi,interval,units=map(int,(lo,hi,interval,units))
    side=int(owners**.5)
    links=side*(side//2)
    if (kind not in ("handoff","march","pursuit") or axis not in ("x","y")
            or side*side!=owners or not links or not max(warmup,1)<lo<=hi<ticks or interval<1
            or not 1<=units<=16 or ((hi-lo)//interval+1)*links*units>4096):
        raise ValueError("invalid fixture: KIND:x|y:START:END:INTERVAL:UNITS (after warmup, <=4096 slots)")
    return kind,axis,lo,hi,interval,units,side


def fixture_attempts(path, text, ticks, warmup, owners, activity):
    """Independent receipt check: exact planned slots, actor identity and
    native completion frames must agree with committed activity CSV."""
    kind,axis,lo,hi,interval,units,side=parse_fixture(text,ticks,warmup,owners)
    links=[]
    for src in range(owners):
        x,y=src%side,src//side
        if axis=="x" and x%2==0 and x+1<side:
            links.append((src,src+1))
        elif axis=="y" and y%2==0 and y+1<side:
            links.append((src,src+side))
    expected={(f,src,dst,i*units+j) for f in range(lo,hi+1,interval)
              for i,(src,dst) in enumerate(links) for j in range(units)}
    rows=table(path)
    seen=set()
    identities=set()
    by_frame=[dict.fromkeys(FIXTURE_COUNTERS,0) for _ in range(ticks)]
    for row in rows:
        f,src,dst,gate=(int(row[k]) for k in ("frame","source","destination","gate"))
        key=(f,src,dst,gate)
        if key not in expected or key in seen:
            raise ValueError("duplicate or unexpected fixture slot")
        seen.add(key)
        if row["queued"] not in ("true","false") or row["source_arrived"] not in ("true","false"):
            raise ValueError("invalid fixture booleans")
        spawned=bool(row["source_id"])
        defender=bool(row["target_id"])
        eligible=row["source_status"]=="ready"
        queued=row["queued"]=="true"
        if row["source_arrived"]=="true" and (not eligible or kind=="march"):
            raise ValueError("invalid direct native gate arrival")
        if eligible and not spawned or queued and (not eligible or row["dest_status"]!="ready" or (kind=="pursuit")!=defender):
            raise ValueError("queued fixture lacks verified native placement")
        for present,origin,serial,native,owner in (
            (spawned,"global_origin","global_serial","source_id",src),
            (defender,"target_origin","target_serial","target_id",dst)):
            if present:
                identity=(int(row[origin]),int(row[serial]))
                if identity[0]!=owner or identity[1]<=0 or int(row[native])<=0 or identity in identities:
                    raise ValueError("invalid or reused fixture actor identity")
                identities.add(identity)
            elif row[origin] or row[serial]:
                raise ValueError("fixture identity without native birth")
        counts=by_frame[f-1]
        counts["fixture_attempted"]+=1
        counts["fixture_spawned"]+=spawned
        counts["fixture_eligible"]+=eligible
        counts["fixture_target_spawned"]+=defender
        counts["fixture_queued"]+=queued
        cf=int(row["crossed_frame"]) if row["crossed_frame"] else None
        if cf is not None:
            if not queued or not f<cf<=ticks or not row["dest_id"] or int(row["dest_id"])<=0:
                raise ValueError("invalid native fixture crossing receipt")
            by_frame[cf-1]["fixture_crossed"]+=1
        elif row["dest_id"]:
            raise ValueError("destination identity without completed crossing")
        # 12A.2 adds optional adapter diagnostics. Old evidence remains
        # readable, but a claimed commit in the new schema must agree with
        # the independently checked crossing receipt.
        if "handoff_status" in row:
            stage=row["handoff_status"]
            if (stage=="committed")!=(cf is not None) or (stage=="not_queued")==queued:
                raise ValueError("fixture handoff stage/receipt mismatch")
            if not stage:
                raise ValueError("empty fixture handoff stage")
        if "source_diagnostics" in row:
            detail=row["source_diagnostics"]
            if spawned and not detail.startswith("reject="):
                raise ValueError("missing fixture eligibility diagnostics")
            if eligible and detail.split(";",1)[0]!="reject=":
                raise ValueError("ready fixture has eligibility rejection")
        accepted,latched=int(row["attack_accepted"]),int(row["attack_latched"])
        if not 0<=latched<=accepted or accepted and (kind!="pursuit" or cf is None):
            raise ValueError("invalid fixture attack receipt")
        for count,field,counter in ((accepted,"first_accepted_frame","fixture_attack_accepted"),
                                    (latched,"first_latched_frame","fixture_attack_latched")):
            # A pursuit normally dispatches once; if it moves again, only
            # the first frame is stored here, but total count is still checked.
            if count:
                time=int(row[field])
                if not cf<time<=ticks or activity[time-1][counter]<1:
                    raise ValueError("invalid fixture attack watermark")
            elif row[field]:
                raise ValueError("attack watermark without native receipt")
    if seen!=expected:
        raise ValueError("missing fixture slots")
    for frame,count in enumerate(by_frame):
        for k in FIXTURE_COUNTERS[:-2]:
            if count[k]!=activity[frame][k]:
                raise ValueError(f"fixture receipt/frame mismatch: {k}")
    for field,k in (("attack_accepted","fixture_attack_accepted"),("attack_latched","fixture_attack_latched")):
        if sum(int(r[field]) for r in rows)!=sum(r[k] for r in activity):
            raise ValueError(f"fixture attack total mismatch: {k}")
    return rows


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


TRAVEL_TERMINAL_REASONS = ("timeout_gate","timeout_move","timeout_final","invalid_target","no_route",
    "order_refused","source_lost","eligibility_refused","stale_route","freeze_rejected","destination_rejected")
TRAVEL_METRICS = ("queued","active","finished","cancelled","pruned","rejected","crossed","retried",
    "queue_full","queue_duplicate","queue_invalid","assigned","gate_wait_frames","resting_away_frames",
    "engaged_away_frames","projectile_wait_frames","destination_blocked_attempts") + TRAVEL_TERMINAL_REASONS


def read_travel_metrics(path, audit, active, owners, padding=0):
    """12C optional diagnostics, validated independently of native accounting."""
    travel_path,seam_path=path/"travel-audit.csv",path/"seam-atlas.csv"
    if not travel_path.exists() and not seam_path.exists():
        if padding:
            raise ValueError("padded owner missing native seam evidence")
        return {}
    if not travel_path.is_file() or not seam_path.is_file():
        raise ValueError("incomplete travel/seam evidence")
    rows=table(travel_path)
    metrics={r["metric"]:int(r["value"]) for r in rows}
    if len(metrics)!=len(rows) or not set(TRAVEL_METRICS)<=metrics.keys() or any(v<0 for v in metrics.values()):
        raise ValueError("invalid travel metric schema")
    if metrics["queued"]!=sum(metrics[k] for k in ("active","finished","cancelled","pruned","rejected")):
        raise ValueError("journey conservation mismatch")
    if metrics["rejected"]!=sum(metrics[k] for k in TRAVEL_TERMINAL_REASONS):
        raise ValueError("journey rejection accounting mismatch")
    for key,field in (("crossed","crossed"),("rejected","travel_rejected"),("retried","travel_retried"),
                      ("projectile_wait_frames","travel_projectile_wait_frames")):
        if metrics[key]!=int(audit[field]):
            raise ValueError("travel final audit mismatch: "+key)
    if active!=metrics["active"]:
        raise ValueError("travel active gauge mismatch")
    if metrics["destination_blocked_attempts"]!=metrics["retried"]+metrics["destination_rejected"]:
        raise ValueError("destination refusal accounting mismatch")
    if metrics["freeze_rejected"]!=sum(v for k,v in metrics.items() if k.startswith("freeze_reason_")):
        raise ValueError("freeze refusal accounting mismatch")
    if "adjacent_crossed" in metrics and not 0<=metrics["adjacent_crossed"]<=metrics["crossed"]:
        raise ValueError("invalid adjacent crossing count")
    if padding and metrics.get("adjacent_crossed")!=metrics["crossed"]:
        raise ValueError("padded handoff was not proven adjacent")
    atlas=[]
    side=int(owners**.5)
    expected={(r,p) for r in range(owners) for p in range(owners)
              if abs(r%side-p%side)+abs(r//side-p//side)==1}
    for raw in table(seam_path):
        r={k:int(raw[k]) for k in ("source","destination","paired_tangents","sampled_tangents",
                                  "min_gap_lattice","max_gap_lattice","adjacent_pairs")}
        pair=(r["source"],r["destination"])
        if pair not in expected:
            raise ValueError("invalid or duplicate seam link")
        expected.remove(pair)
        if (min(r.values())<0 or not 0<=r["sampled_tangents"]<=min(16,r["paired_tangents"])
                or r["adjacent_pairs"]>r["paired_tangents"] or r["min_gap_lattice"]>r["max_gap_lattice"]
                or (r["paired_tangents"]==0)!=(r["max_gap_lattice"]==0)
                or (r["paired_tangents"]>0 and (r["min_gap_lattice"]<2 or r["min_gap_lattice"]%2 or r["max_gap_lattice"]%2))
                or (r["adjacent_pairs"]>0)!=(r["min_gap_lattice"]==2)):
            raise ValueError("invalid seam geometry audit")
        if padding and (not r["paired_tangents"] or r["adjacent_pairs"]!=r["paired_tangents"] or r["max_gap_lattice"]!=2):
            raise ValueError("padded seam has missing or nonadjacent native gates")
        atlas.append(r)
    if expected:
        raise ValueError("missing directed seam links")
    return dict(travel_metrics=metrics,seam_atlas=atlas)


def read_crossing_audit(path, activity, owners, native_size, padding):
    from tools.federation_split import local, project
    side=int(owners**.5)
    pitch=2*(native_size-2*padding)
    by_frame=[0]*len(activity)
    seen=set()
    last={}
    rows=table(path/"crossing-audit.csv")
    for raw in rows:
        r={k:int(raw[k]) for k in ("frame","global_origin","global_serial","source","destination",
          "source_id","destination_id","source_x","source_y","destination_x","destination_y",
          "source_u","source_v","destination_u","destination_v")}
        frame=r["frame"]
        origin=r["global_origin"]
        serial=r["global_serial"]
        src,dst=r["source"],r["destination"]
        if not (1<=frame<=len(activity) and 0<=origin<owners and serial>0 and
                0<=src<owners and 0<=dst<owners and r["source_id"]>0 and r["destination_id"]>0 and
                abs(src%side-dst%side)+abs(src//side-dst//side)==1):
            raise ValueError("invalid committed native crossing identity")
        key=(origin,serial)
        if (frame,key) in seen or (key in last and frame<=last[key][0]):
            raise ValueError("duplicate or unordered crossing")
        if key in last and last[key][1:]!=(src,r["source_id"]):
            raise ValueError("crossing identity continuity mismatch")
        seen.add((frame,key))
        last[key]=(frame,dst,r["destination_id"])
        for label,region in (("source",src),("destination",dst)):
            xy=r[label+"_x"],r[label+"_y"]
            u,v=project(native_size,*xy)
            if local(native_size,u,v)!=xy:
                raise ValueError("crossing native lattice mismatch")
            u-=2*padding
            v-=2*padding
            if not(0<=u<pitch and 0<=v<pitch) or (u+region%side*pitch,v+region//side*pitch)!=(r[label+"_u"],r[label+"_v"]):
                raise ValueError("crossing projection/owner mismatch")
        du=abs(r["source_u"]-r["destination_u"])
        dv=abs(r["source_v"]-r["destination_v"])
        if du+dv!=2:
            raise ValueError("nonadjacent committed crossing")
        by_frame[frame-1]+=1
    if by_frame!=[row["crossed"] for row in activity]:
        raise ValueError("crossing audit/frame count mismatch")
    return rows


def summarize(path, name, ticks, warmup, workers, seats, owners, window, period, pressure, fixture=None, padding=0, native_size=None):
    regional = name != "monolith"
    report = analyze(path, regional, ticks, warmup, workers, seats, owners)
    run, = table(path/"run.csv")
    if run.get("native_schedule") != ("serial_native" if name == "serial" else "parallel_native") or run.get("activity_frames") != str(regional).lower() or run.get("pressure_window") != (pressure or "none") or run.get("fixture_window","none") != (fixture or "none"):
        raise ValueError("benchmark options not confirmed by native manifest")
    if regional and padding:
        if int(run.get("tile_padding",0))!=padding or int(run.get("native_tile_size",0))!=native_size:
            raise ValueError("native manifest did not confirm exact padded geometry")
    elif int(run.get("tile_padding",0))!=0:
        raise ValueError("unexpected native padded geometry")
    n = owners if regional else 1
    samples = [read_samples(path/f"region-{r}.csv", ticks, "federation") for r in range(n)]
    activity = None
    if regional:
        activity = activity_rows(path/"strict-activity.csv", ticks, report["playable_audit"], report["ledger"], fixture=bool(fixture), pressure_diagnostics=bool(pressure and "fixture_window" in run))
        sync = [read_sync(path/f"strict-sync-{r}.csv", ticks) for r in range(n)]
        waits = [[number(row["serial_wait_ms"]) for row in table(path/f"strict-sync-{r}.csv")] for r in range(n)]
        if name == "parallel" and any(any(row) for row in waits):
            raise ValueError("parallel case unexpectedly waited for serial permit")
        times = [s["interval_ms"] for s in sync[0]]
        report["serial_wait_sum_ms"] = sum(map(sum, waits))
        report["final_players"] = table(path/"global-players.csv")
        report["activity_totals"] = {k: sum(row[k] for row in activity) for k in COUNTERS}
        report["world_objects_by_frame"] = [sum(r[f]["objects"] for r in samples) for f in range(ticks)]
        if fixture:
            report["fixture_attempts"] = fixture_attempts(path/"strict-fixture.csv",fixture,ticks,warmup,owners,activity)
        report["activity_trace"] = activity  # precise state/traffic parity, raw CSV retained
        report.update(read_travel_metrics(path,report["playable_audit"],activity[-1]["travel_active"],owners,padding))
        if padding:
            report["crossing_audit"]=read_crossing_audit(path,activity,owners,native_size,padding)
        if "travel_metrics" in report:
            reason_count=sum(v for k,v in report["travel_metrics"].items() if k.startswith("pressure_reason_"))
            totals=report["activity_totals"]
            if reason_count!=totals["pressure_profiles"]-totals["pressure_eligible"]:
                raise ValueError("pressure profile rejection accounting mismatch")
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
        if fixture:
            for name,k in (("fixture_injection_frames","fixture_attempted"),
                           ("fixture_cross_frames","fixture_crossed"),
                           ("fixture_attack_frames","fixture_attack_latched")):
                report[name]=describe([f for f in indices if activity[f][k]],times,activity)
    report["post_warmup_sum_native_ms"] = sum(s["ms"] for row in samples for s in row[start:])
    return report


def compare(results, minimum):
    result = dict(gameplay_equivalent=False, throughput_verified_for_shared_battlefield=False)
    a,b = results.get("serial"),results.get("parallel")
    if a and b:
        keys = ("final_hashes","final_objects","playable_audit","ledger","final_players",
                "world_objects_by_frame","activity_trace")
        mismatches = [k for k in keys if a[k]!=b[k]]
        for key in ("fixture_attempts","travel_metrics","seam_atlas","crossing_audit"):
            if a.get(key)!=b.get(key):
                mismatches.append(key)
        result["regional_parity_mismatches"] = mismatches
        result["regional_samples_match"] = not mismatches
        if not mismatches:
            result["serial_over_parallel_elapsed"] = a["elapsed_ms"]/b["elapsed_ms"]
            result["serial_over_parallel_post_warmup"] = a["post_warmup"]["sum_ms"]/b["post_warmup"]["sum_ms"] if b["post_warmup"]["sum_ms"] else None
            for key in ("active","inactive","combat_events","without_phase_5","fixture_injection_frames","fixture_cross_frames","fixture_attack_frames"):
                if a.get(key) and b.get(key) and b[key]["sum_ms"]:
                    result[f"serial_over_parallel_{key}"] = a[key]["sum_ms"]/b[key]["sum_ms"]
            totals = b["post_warmup"]["counters"]
            result["measured_traffic"] = totals
            result["longest_contiguous_active_frames"] = b.get("longest_contiguous_active_frames")
            result["active_fraction"] = b["post_warmup"]["active_frames"]/b["post_warmup"]["timing"]["frames"]
            result["minimum_traffic_met"] = all(totals.get(k,0)>=v for k,v in minimum.items())
            if "fixture_attempts" in b:
                result["fixture_receipts"] = {k: totals[k] for k in FIXTURE_COUNTERS}
                result["fixture_source_statuses"] = dict(Counter(r["source_status"] for r in b["fixture_attempts"]))
                result["fixture_destination_statuses"] = dict(Counter(r["dest_status"] for r in b["fixture_attempts"]))
                if all("handoff_status" in r for r in b["fixture_attempts"]):
                    result["fixture_handoff_statuses"] = dict(Counter(r["handoff_status"] for r in b["fixture_attempts"]))
                result["fixture_conversion"] = totals["fixture_crossed"]/totals["fixture_attempted"] if totals["fixture_attempted"] else 0
                result["fixture_is_controlled_non_stock"] = True
                result["fixture_qualified"] = result["minimum_traffic_met"]
                result["fixture_qualified_elapsed_ratio"] = result["serial_over_parallel_elapsed"] if result["fixture_qualified"] else None
            result["traffic_label"] = ("combat_receiver_records" if totals["impact_records"] else "combat_receipts" if totals["combat_dispatched"] or totals["impact_delivered"]
                                       else "crossings" if totals["crossed"] else "attempted_or_pending" if b["post_warmup"]["active_frames"] else "idle")
            result["unsupported_impacts"] = totals["impact_unsupported"]
            result["partial_halos"] = totals["halo_partial"]
            if "travel_metrics" in b:
                result["travel_metrics"] = b["travel_metrics"]
                result["seam_atlas"] = b["seam_atlas"]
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
            if info.get("padding",0):
                cmd += ["--tile-padding",str(info["padding"])]
            if name=="serial":
                cmd += ["--serial-native-steps"]
            if a.pressure:
                cmd += ["--pressure-window",a.pressure]
            if getattr(a,"fixture",None):
                cmd += ["--fixture-window",a.fixture]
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
             "Windows represent actual measured activity, not assumed sustained combat. Fixture and travel pressure are not stock AI. Fixture receipts prove only the tested native path, not seamless combat. "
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
    p.add_argument("--fixture",help="handoff|march|pursuit:x|y:START:END:INTERVAL:UNITS; controlled native entities")
    p.add_argument("--pressure",help="START:END:INTERVAL:MAX_UNITS_PER_OWNER; regional pair only")
    p.add_argument("--require",action="append",default=[],help="Post-warmup counter minimum (e.g. crossed=10)")
    p.add_argument("--timeout",type=int,default=7200)
    p.add_argument("--dry-run",action="store_true")
    p.add_argument("--no-archive",action="store_true",help="parent suite owns the evidence archive")
    a=p.parse_args()
    try:
        for k in ("exe","ra2_dir","source_map","layout","out"):
            setattr(a,k,getattr(a,k).resolve())
        info=validate(a.source_map,a.layout,allow_padded=True)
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
        if a.fixture:
            if a.pressure or set(a.cases)!={"serial","parallel"}:
                raise ValueError("fixture requires regional pair only and excludes live pressure")
            kind,axis,lo,hi,interval,units,side=parse_fixture(a.fixture,a.ticks,a.warmup,n)
            if info["size"]//side<32:
                raise ValueError("fixture requires tile size >=32")
            a.fixture=f"{kind}:{axis}:{lo}:{hi}:{interval}:{units}"
            minimum={"fixture_crossed":1}
            if kind=="pursuit":
                minimum["fixture_attack_latched"]=1
        for entry in a.require:
            k,v=entry.split("=",1)
            if k not in TRAFFIC+FIXTURE_COUNTERS or int(v)<0 or (k in FIXTURE_COUNTERS and not a.fixture):
                raise ValueError("requirements must be nonnegative actual traffic counters")
            minimum[k]=max(minimum.get(k,0),int(v))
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
                                a.mono_workers if name=="monolith" else a.workers,info["seats"],n,a.window,a.phase_period,a.pressure,a.fixture,
                                info["padding"] if name!="monolith" else 0,
                                info["size"]//int(info["grid"].split("x")[0])+2*info["padding"])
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
            print("Return evidence:",a.out if a.no_archive else archive(a.out),flush=True)
        return int(failed)
    except (OSError,ValueError,KeyError,TypeError) as exc:
        p.exit(1,f"12A: {exc}\n")


if __name__=="__main__":
    raise SystemExit(main())
