"""Controlled short native probes; never a GUI replay or a win-rate estimate.

Historical AP077/AP099 stamps are NOT rewritten. A clean pinned checkout and
the binary hash provide provenance; the supplied checkout is not proof that
the binary was built from it. Run only with a freshly built named executable.
"""
from __future__ import annotations

import argparse
from collections import Counter
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from autoplay_benchmark import command as benchmark_command, input_fingerprint
from skylyn_review import HEADER, END, sha, write_json

MANIFEST = Path(__file__).with_name("native_regression_cases.json")
LATENCY_US = (100, 250, 500, 1000, 2000, 4000, 8000, 16000, 32000, 64000)
STAMP = re.compile(r"auto play: skylyn_revision tick=\d+ candidate=(AP-\d+)\b")
HOST = re.compile(r"auto play: ap072_host_profile ([^\n]*)")


def load():
    return json.loads(MANIFEST.read_text(encoding="utf-8"))


def observed_identity(text, version):
    stamps = sorted(set(STAMP.findall(text)))
    hosts = []
    malformed = False
    for item in HOST.findall(text):
        try:
            e = json.loads(item)
            if not isinstance(e, dict) or not isinstance(e.get("baseline"), str):
                raise ValueError("missing baseline")
            hosts.append(e)
        except (ValueError, TypeError):
            malformed = True
    baselines = sorted({e["baseline"] for e in hosts})
    expected_host = version["host_baseline"]
    host_ok = baselines == ([expected_host] if expected_host is not None else [])
    return {"native_stamps": stamps, "host_baselines": baselines,
            "identity_ok": stamps == [version["native_stamp"]] and host_ok and not malformed,
            "host_profiles": len(hosts), "malformed_host_profile": malformed}


def source_identity(path, version):
    def git(*args):
        return subprocess.check_output(["git", "-c", "core.autocrlf=true", *args],
                                       cwd=path, text=True).strip()
    head = git("rev-parse", "HEAD")
    if version["source_heads"] and head not in version["source_heads"]:
        raise ValueError(f"unexpected source HEAD {head}; expected {version['source_heads']}")
    if not version["source_heads"]:
        source = (path / "src/sim/strategy/assist/mod.rs").read_text(encoding="utf-8")
        if f'const SKYLYN_REVISION: &str = "{version["native_stamp"]}";' not in source:
            raise ValueError("source checkout does not declare the current native stamp")
    if git("status", "--porcelain", "--untracked-files=normal"):
        raise ValueError("source checkout must be clean (including untracked files)")
    return {"source_head": head, "source_dir": str(path),
            "build_binding": "operator-supplied; binary hash recorded, compilation not independently proven"}


def make_command(binary, ra2, case):
    cfg = case["config"]
    return benchmark_command(binary, ra2, case, cfg, case["profile"]) + [
        "--economy-receipt", "--tech", str(cfg["tech"]), "--team", str(cfg["team"])]


def event_summary(text):
    counts = Counter()
    veto = Counter()
    dispositions = Counter()
    engineers = set()
    same = 0
    same_by_goal = Counter()
    same_thresholds = Counter()
    air_timing = {}
    screen_rejections = Counter()
    screen_access = Counter()
    screen_rows = 0
    screen_invalid = 0
    front_execution = Counter()
    front_idle_max = 0
    front_invalid = 0
    cohort_admission = Counter()
    cohort_blockers = Counter()
    cohort_filter_stages = Counter()
    cohort_invalid = Counter()
    organization = {"DutySync": Counter(), "LedgerSuffix": Counter()}
    organization_invalid = 0
    organization_seen = set()
    for line in text.splitlines():
        m = re.search(r"auto play: (\w+) (.*)", line)
        if not m:
            continue
        kind, payload = m.groups()
        if kind == "rc12_r11_capture_queued" and re.search(r"\brole=engineer\b", payload):
            counts["capture_queued_engineer"] += 1
        elif kind in ("ap020_capture_end", "ap052_capture_backoff", "ap026_asset_owned",
                      "ap072_duty_replace", "ap092_watch_transfer", "ap101_capture_access_wait",
                      "ap102_quota_hold", "ap102_veto_transfer", "ap103_opponent_forecast", "ap103_forecast_plan", "ap104_incremental_quote", "ap105_target_review", "ap106_field_cache", "ap110_capture_native_continue", "ap111_ready_stock_access", "ap112_cohort_launch", "ap113_front_execution", "ap114_cohort_admission", "ap114_cohort_filter", "ap115_organization_work", "ap118_time_investment", "ap118_expansion_time", "ap118_expansion_bay", "ap118_expansion_hold", "ap118_garrison_capacity", "ap118_garrison_entry", "ap118_pressure_window"):
            counts[kind] += 1
        if kind not in ("ap072_capture_veto", "ap072_duty_replace", "ap068_snapshot", "ap103_opponent_forecast", "ap103_forecast_plan", "ap043_offensive_review", "ap113_front_execution", "ap114_cohort_admission", "ap114_cohort_filter", "ap115_organization_work"):
            continue
        try:
            obj = json.loads(payload)
            if not isinstance(obj, dict):
                raise ValueError()
        except ValueError:
            counts["malformed_json"] += 1
            continue
        if kind == "ap043_offensive_review":
            screen = obj.get("ap111_screen")
            if screen is None:  # AP110 and earlier, not a zero-rejection report
                continue
            reasons = screen.get("rejections") if isinstance(screen, dict) else None
            names = {"NativeIneligible", "Deployed", "TargetRoute", "ApproachDanger",
                     "RegionalRisk", "UnsupportedTrade", "StockRoute"}
            options = obj.get("options")
            valid = (isinstance(reasons, dict) and all(
                k in names and type(v) is int and v >= 0 for k, v in reasons.items())
                and all(type(screen.get(k)) is int and screen[k] >= 0
                        for k in ("ready_stock", "approach_stock"))
                and isinstance(options, list) and all(isinstance(row, dict)
                    and type(row.get("fighters_checked")) is int and row["fighters_checked"] >= 0
                    and type(row.get("route_qualified")) is int and 0 <= row["route_qualified"] <= row["fighters_checked"]
                    for row in options))
            if not valid:
                screen_invalid += 1
                continue
            accepted = screen["ready_stock"] + screen["approach_stock"]
            if (accepted != sum(row["route_qualified"] for row in options)
                    or accepted + sum(reasons.values()) != sum(row["fighters_checked"] for row in options)):
                screen_invalid += 1
                continue
            screen_rows += 1
            screen_rejections.update(reasons)
            screen_access.update({k: screen[k] for k in ("ready_stock", "approach_stock")})
        elif kind == "ap113_front_execution":
            integers = ("native_approaching", "native_ready", "closing", "idle_ticks", "idle_limit")
            flags = ("target_progress", "warning", "execution_review")
            valid = (all(type(obj.get(k)) is int and obj[k] >= 0 for k in integers)
                     and all(type(obj.get(k)) is bool for k in flags)
                     and obj["closing"] <= obj["native_approaching"]
                     and obj["idle_limit"] > 0
                     and obj["warning"] == (obj["idle_ticks"] >= 300)
                     and obj.get("base_method") in ("Advance", "Hold", "Stage", "Review")
                     and obj["execution_review"] == (obj["base_method"] == "Advance"
                                                     and obj["idle_ticks"] >= obj["idle_limit"]))
            if not valid:
                front_invalid += 1
                continue
            front_execution["samples"] += 1
            if obj["base_method"] == "Advance":
                front_execution["advance_samples"] += 1
                if obj["closing"] or obj["target_progress"]:
                    front_execution["progress_samples"] += 1
                elif not obj["native_approaching"] and not obj["native_ready"]:
                    front_execution["without_native_attack"] += 1
                else:
                    front_execution["native_without_progress"] += 1
            if obj["warning"]: front_execution["warning_samples"] += 1
            if obj["execution_review"]: front_execution["execution_reviews"] += 1
            front_idle_max = max(front_idle_max, obj["idle_ticks"])
        elif kind == "ap114_cohort_admission":
            members, explicit = obj.get("members"), obj.get("explicit")
            blockers = {"ConflictingCohort","InvalidGoal","GarrisonCapacity","FinalGoalChanged",
                        "ManagedActor","AlreadyIssued","ActorScope","CommandGate","ManualPriority",
                        "NativeIneligible","MissingFinalRequest","RecentDuplicate","FunnelNotReady",
                        "FunnelRefused","BatchExceedsBudget","BoardBudget","NativeCapacity","NativeBatchRejected"}
            status, blocker = obj.get("status"), obj.get("blocker")
            integers = ("new_queued","standing_members","budget_max","component","target","tick","house")
            valid = (isinstance(members,list) and len(members)>=2
                     and all(type(n) is int and n>=0 for n in members) and len(set(members))==len(members)
                     and isinstance(explicit,list) and bool(explicit)
                     and all(type(n) is int and n in members for n in explicit) and len(set(explicit))==len(explicit)
                     and all(type(obj.get(k)) is int and obj[k]>=0 for k in integers)
                     and obj["component"]==min(members)
                     and (obj.get("blocking_actor") is None or
                          type(obj["blocking_actor"]) is int and obj["blocking_actor"] in members)
                     and (obj.get("new_required") is None or
                          type(obj["new_required"]) is int and 0<=obj["new_required"]<=len(explicit)))
            if valid and status=="Admitted":
                valid=(blocker is None and obj.get("blocking_actor") is None and obj.get("receipt") is None
                       and obj.get("new_required")==obj["new_queued"]
                       and obj["new_queued"]+obj["standing_members"]==len(members)
                       and obj["new_queued"]<=len(explicit) and obj["new_queued"]<=obj["budget_max"])
            elif valid and status=="Blocked":
                valid=(isinstance(blocker,str) and blocker in blockers and isinstance(obj.get("receipt"),str)
                       and obj["new_queued"]==0 and obj["standing_members"]==0)
            else:valid=False
            if not valid:
                cohort_invalid["admission"]+=1
                continue
            cohort_admission["attempts"]+=1
            cohort_admission["explicit_requests"]+=len(explicit)
            if status=="Admitted":
                cohort_admission["admitted"]+=1
                cohort_admission["new_queued"]+=obj["new_queued"]
                cohort_admission["standing_members"]+=obj["standing_members"]
            else:
                cohort_admission["blocked"]+=1
                cohort_blockers[blocker]+=1
        elif kind == "ap115_organization_work":
            family = obj.get("kind")
            fields = {
                "DutySync": ("frames","unchanged_frames","rebuild_frames","unchanged_specs","rebuild_specs"),
                "LedgerSuffix": ("flushes","previous_scan_rows","suffix_rows","gap_flushes"),
            }
            seat, tick = obj.get("house"), obj.get("tick")
            valid = (isinstance(family,str) and family in fields
                     and type(seat) is int and seat>=0 and type(tick) is int and tick>=0
                     and (family,seat,tick) not in organization_seen
                     and all(type(obj.get(k)) is int and obj[k]>=0 for k in fields[family]))
            if valid and family == "DutySync":
                valid = (obj["frames"]>0 and obj["frames"]==obj["unchanged_frames"]+obj["rebuild_frames"]
                         and (obj["unchanged_frames"]>0 or obj["unchanged_specs"]==0)
                         and (obj["rebuild_frames"]>0 or obj["rebuild_specs"]==0))
            if valid and family == "LedgerSuffix":
                valid = (obj["suffix_rows"]<=obj["previous_scan_rows"] and obj["gap_flushes"]<=obj["flushes"]
                         and (obj["flushes"]>0 or obj["previous_scan_rows"]==0))
            if not valid:
                organization_invalid += 1
                continue
            organization_seen.add((family,seat,tick))
            row=organization[family]
            row["windows"]+=1
            for k in fields[family]:
                row[k]+=obj[k]
        elif kind == "ap114_cohort_filter":
            stages={"RankResolution","ContinuityAutonomy","Safety","LateReview","FallbackStrike","CounterintelCrush","DutyGate","BoardManualScope","BoardGroupScope"}
            stage,lost=obj.get("stage"),obj.get("lost")
            if not (isinstance(stage,str) and stage in stages and isinstance(lost,list) and lost
                    and all(isinstance(r,dict) and type(r.get("actor")) is int and r["actor"]>=0
                        and type(r.get("target")) is int and r["target"]>=0
                        and (r.get("replacement") is None or isinstance(r["replacement"],str)) for r in lost)
                    and len({(r["target"],r["actor"]) for r in lost})==len(lost)):
                cohort_invalid["filter"]+=1
                continue
            cohort_filter_stages[stage]+=len(lost)
        elif kind in ("ap103_opponent_forecast", "ap103_forecast_plan"):
            seat, tick = obj.get("house"), obj.get("tick")
            if type(seat) is not int or type(tick) is not int or tick < 0:
                continue
            row = air_timing.setdefault(str(seat), {})
            def first(key):
                row[key] = min(row.get(key, tick), tick)
            if kind == "ap103_opponent_forecast":
                if type(obj.get("visible_air_target")) is int and obj.get("observed_air_quota", 0):
                    first("first_visible_armed_air_tick")
            else:
                if type(obj.get("actual_air")) is int and obj["actual_air"] > 0:
                    first("first_home_air_tick")
                if obj.get("actual_air") == 0 and obj.get("observed_air", 0) and obj.get("forecast_air", 0):
                    first("first_observed_air_preparation_tick")
                    if any(isinstance(p, dict) and p.get("goal") == "AirDefense" and p.get("selected", 0)
                           for p in obj.get("defensive", [])):
                        first("first_early_aa_portfolio_selection_tick")
        elif kind == "ap072_capture_veto":
            counts[kind] += 1
            veto[str(obj.get("native_check", "Unknown"))] += 1
            dispositions[str(obj.get("disposition", "Unknown"))] += 1
        elif kind == "ap072_duty_replace":
            a, b = obj.get("previous_decision"), obj.get("next_decision")
            compatible = bool(a and b and a[0] == b[0] and obj.get("previous_goal") == obj.get("next_goal"))
            same += compatible
            if compatible:
                same_by_goal[str(obj.get("previous_goal"))] += 1
                old, new = obj.get("previous_threshold"), obj.get("next_threshold")
                if type(old) is int and type(new) is int:
                    same_thresholds["increased" if new>old else "decreased" if new<old else "unchanged"] += 1
                else:
                    same_thresholds["unobserved"] += 1
        else:
            counts["snapshots"] += 1
            for actor in obj.get("actors", []):
                if actor.get("role") == "Engineer":
                    engineers.add(actor["actor"])
    # Older versions do not emit many of these event families. Absence is not
    # evidence of zero events; preserve null, not an invented improvement.
    keys = ("capture_queued_engineer", "ap020_capture_end", "ap052_capture_backoff",
            "ap026_asset_owned", "ap072_duty_replace", "ap092_watch_transfer", "ap072_capture_veto", "snapshots", "ap101_capture_access_wait", "ap102_quota_hold", "ap102_veto_transfer", "ap103_opponent_forecast", "ap103_forecast_plan", "ap104_incremental_quote", "ap105_target_review", "ap106_field_cache", "ap110_capture_native_continue", "ap111_ready_stock_access", "ap112_cohort_launch", "ap113_front_execution", "ap114_cohort_admission", "ap114_cohort_filter", "ap115_organization_work", "ap118_time_investment", "ap118_expansion_time", "ap118_expansion_bay", "ap118_expansion_hold", "ap118_garrison_capacity", "ap118_garrison_entry", "ap118_pressure_window")
    result = {key: counts.get(key) for key in keys}
    timing_keys = ("first_visible_armed_air_tick", "first_home_air_tick",
                   "first_observed_air_preparation_tick", "first_early_aa_portfolio_selection_tick")
    for row in air_timing.values():
        for k in timing_keys:
            row.setdefault(k, None)
        home, prep, select = (row[k] for k in timing_keys[1:])
        row["seat_preparation_lead_ticks"] = home-prep if home is not None and prep is not None and home >= prep else None
        row["seat_selection_lead_ticks"] = home-select if home is not None and select is not None and home >= select else None
    result.update(ap103_air_timing_by_seat=air_timing or None,
                  same_goal_decision_replacements=same if counts["ap072_duty_replace"] else None,
                  same_goal_replacements_by_goal=dict(same_by_goal) if counts["ap072_duty_replace"] else None,
                  same_goal_threshold_changes=dict(same_thresholds) if counts["ap072_duty_replace"] else None,
                  observed_engineer_ids=sorted(engineers) if counts["snapshots"] else None,
                  veto_native_checks=dict(veto) if counts["ap072_capture_veto"] else None,
                  capture_veto_dispositions=dict(dispositions) if counts["ap072_capture_veto"] else None,
                  ap111_attack_screen={"reviews":screen_rows,"rejections":dict(screen_rejections),
                      "stock_access":dict(screen_access),"invalid_reviews":screen_invalid}
                      if screen_rows or screen_invalid else None,
                  ap113_execution={**{k:front_execution[k] for k in (
                      "samples","advance_samples","progress_samples","without_native_attack",
                      "native_without_progress","warning_samples","execution_reviews")},
                      "max_idle_ticks":front_idle_max,"invalid_samples":front_invalid}
                      if front_execution or front_invalid else None,
                  ap114_admission={**{k:cohort_admission[k] for k in (
                      "attempts","explicit_requests","admitted","blocked","new_queued","standing_members")},
                      "blockers":dict(cohort_blockers),"invalid_samples":cohort_invalid["admission"]}
                      if cohort_admission or cohort_invalid["admission"] else None,
                  ap114_filter={ "lost_requests_by_stage":dict(cohort_filter_stages),
                      "invalid_samples":cohort_invalid["filter"]}
                      if cohort_filter_stages or cohort_invalid["filter"] else None,
                  ap115_work={"duty_sync":dict(organization["DutySync"]) or None,
                      "ledger_suffix":(dict(organization["LedgerSuffix"]) | {
                          "prefix_rows_avoided":organization["LedgerSuffix"]["previous_scan_rows"]-
                          organization["LedgerSuffix"]["suffix_rows"]}) if organization["LedgerSuffix"] else None,
                      "invalid_samples":organization_invalid}
                      if any(organization.values()) or organization_invalid else None,
                  malformed_json=counts["malformed_json"],
                  note="diagnostic events, not proven effects; absent families are null; AP103 timing is seat-level, not matched aircraft or native purchase receipt")
    return result


def profile_windows(text):
    profiles = {}
    buckets = {}
    errors = []
    for line in text.splitlines():
        p = re.search(r"stable_u13_profile tick=(\d+) samples=(\d+) own=(\d+) known=(\d+) mean_us=(\d+) peak_us=(\d+)", line)
        h = re.search(r"stable_u19_latency tick=(\d+) samples=(\d+) p95_upper_us=\w+ buckets=(\[[^\]]*\])", line)
        if "auto play: stable_u13_profile " in line and not p:
            errors.append("malformed profile window")
        if "auto play: stable_u19_latency " in line and not h:
            errors.append("malformed latency window")
        if p:
            tick, n, own, known, mean, peak = map(int, p.groups())
            if tick in profiles or n <= 0 or peak < mean:
                errors.append(f"invalid/duplicate profile window {tick}")
            profiles[tick] = dict(tick=tick, samples=n, own=own, known=known, mean_us=mean, peak_us=peak)
        if h:
            tick, n = int(h[1]), int(h[2])
            try:
                values = json.loads(h[3])
                if (len(values) != 11 or any(type(v) is not int or v < 0 for v in values)
                        or sum(values) != n or tick in buckets):
                    raise ValueError()
                buckets[tick] = (n, values)
            except (ValueError, TypeError):
                errors.append(f"invalid/duplicate latency window {tick}")
    for tick, window in profiles.items():
        if tick in buckets and buckets[tick][0] == window["samples"]:
            window["buckets"] = buckets[tick][1]
        else:
            window["buckets"] = None
    if set(buckets) - set(profiles) or any(t in buckets and buckets[t][0] != p["samples"] for t,p in profiles.items()):
        errors.append("profile/latency sample windows do not match")
    return {"status": "invalid" if errors else "observed" if profiles else "not_recorded",
            "errors": errors, "windows": [profiles[t] for t in sorted(profiles)]}


def aggregate(windows):
    n = sum(w["samples"] for w in windows)
    if not n:
        return None
    hist = [0] * 11
    p95 = None
    if all(w["buckets"] is not None for w in windows):
        for w in windows:
            for i,v in enumerate(w["buckets"]):
                hist[i] += v
        rank = (95*n+99)//100
        cumulative = 0
        for i, v in enumerate(hist):
            cumulative += v
            if cumulative >= rank:
                p95 = LATENCY_US[i] if i < len(LATENCY_US) else "over64000"
                break
    return dict(samples=n, mean_us=round(sum(w["mean_us"]*w["samples"] for w in windows)/n, 2),
                peak_us=max(w["peak_us"] for w in windows), p95_bucket_upper_us=p95,
                window_count=len(windows),
                own_min=min(w["own"] for w in windows), own_max=max(w["own"] for w in windows),
                known_min=min(w["known"] for w in windows), known_max=max(w["known"] for w in windows))


def assess(text, case, version, exit_code, wall_limit=False, launch_error=None):
    cfg = case["config"]
    identity = observed_identity(text, version)
    headers = HEADER.findall(text)
    header_ok = len(headers) == 1 and (headers[0][0].lower(), int(headers[0][1], 0), int(headers[0][2]),
                                       int(headers[0][3])) == (case["map"].lower(), case["seed"], cfg["ticks"], cfg["per_frame"])
    profiles = re.findall(r"^autoplay-match: ai_profile house=\S+ human=false profile=(Original|Vera) difficulty=(\w+)\b", text, re.M)
    rules = re.findall(r"^autoplay-match: profile_rules rules_hash=([0-9a-fA-F]{16})\b", text, re.M)
    profile_ok = profiles == [(case["profile"].capitalize(), cfg["difficulty"].capitalize())] and len(rules) == 1
    ends = END.findall(text)
    terminal = (ends[0][0],int(ends[0][1])) if len(ends)==1 else (None,None)
    valid_terminal = terminal[1] is not None and 0 <= terminal[1] <= cfg["ticks"] and (
        terminal[0] != "timeout" or terminal[1] == cfg["ticks"])
    status = ("launch_error" if launch_error else "wall_limit" if wall_limit else
              "process_error" if exit_code != 0 else "protocol_error" if not (
                  identity["identity_ok"] and header_ok and profile_ok and valid_terminal) else
              "probe_limit" if terminal[0] == "timeout" else terminal[0])
    perf = profile_windows(text)
    return dict(status=status, eligible=status in ("probe_limit","won","lost"), **identity,
                header_ok=header_ok, profile_ok=profile_ok, observed_profile=[list(x) for x in profiles],
                rules_hash=rules[0].lower() if len(rules)==1 else None,
                terminal_tick=terminal[1], native_terminal=terminal[0], performance=perf,
                diagnostics=event_summary(text), exit_code=exit_code, launch_error=launch_error)


def environment():
    # Do not force legacy strategy flags: compare the actual default policy of
    # each version. Reject inherited behavior overrides rather than hide them.
    bad = [k for k in os.environ if k.startswith(("AUTOPLAY_", "VERA20K_")) and k != "AUTOPLAY_U13_PROFILE"]
    if bad:
        raise ValueError("remove inherited overrides: " + ", ".join(sorted(bad)))
    return {**os.environ, "AUTOPLAY_U13_PROFILE": "1", "RUST_LOG": "info"}


def compare(a, b):
    reasons = []
    for key in ("case", "manifest_sha256", "retail_inputs", "environment", "machine"):
        if a["plan"][key] != b["plan"][key]:
            reasons.append(f"mismatched {key}")
    for row in (a,b):
        if not row["result"]["eligible"]:
            reasons.append(f"ineligible {row['plan']['candidate']}: {row['result']['status']}")
    if a["result"]["rules_hash"] != b["result"]["rules_hash"] or not a["result"]["rules_hash"]:
        reasons.append("effective rules hashes missing or different")
    def by_tick(row):
        p=row["result"]["performance"]
        return {w["tick"]:w for w in p["windows"]} if p["status"]=="observed" else {}
    aw,bw=by_tick(a),by_tick(b)
    if not aw or not bw:
        reasons.append("performance missing or invalid")
    ticks=sorted(t for t in aw.keys()&bw.keys() if aw[t]["samples"]==bw[t]["samples"])
    if not ticks:
        reasons.append("no aligned performance windows")
    if reasons:
        return {"status":"NOT_COMPARABLE","reasons":reasons,"performance":None}
    return {"status":"COMPARABLE_PREFIX", "window_ticks":ticks,
            "performance": {"baseline": {"candidate":a["plan"]["candidate"], **aggregate([aw[t] for t in ticks])},
                            "candidate": {"candidate":b["plan"]["candidate"], **aggregate([bw[t] for t in ticks])}},
            "diagnostics": {"baseline":a["result"]["diagnostics"],"candidate":b["result"]["diagnostics"]},
            "note":"Same configured headless probe; entity loads and trajectories may differ. "
                   "P95 is a histogram bound; no GUI replay equivalence or win-rate inference."}


def read_run(path):
    plan=json.loads((path/"run.json").read_text(encoding="utf-8"))
    result=json.loads((path/"result.json").read_text(encoding="utf-8"))
    if sha(path/"match.log") != result["log_sha256"] or sha(path/"run.json") != result["plan_sha256"]:
        raise ValueError(f"changed raw evidence at {path}")
    data=load()
    if plan["manifest_sha256"]!=sha(MANIFEST) or plan["case"] not in data["cases"].values():
        raise ValueError(f"foreign manifest or case at {path}")
    version=data["versions"][plan["candidate"]]
    if version["source_heads"] and plan["source_head"] not in version["source_heads"]:
        raise ValueError(f"foreign legacy source at {path}")
    # Reassess the raw log; a hand-edited result cannot certify an invalid run.
    evidence=assess((path/"match.log").read_text(encoding="utf-8",errors="replace"),
                    plan["case"],version,result["exit_code"],result["status"]=="wall_limit",result["launch_error"])
    for key,value in evidence.items():
        if result.get(key)!=value:
            raise ValueError(f"inconsistent result field {key} at {path}")
    if result.get("binary_stable") is not True:
        raise ValueError(f"binary stability not verified at {path}")
    return {"plan":plan,"result":result}


def main(argv=None):
    p=argparse.ArgumentParser(description=__doc__)
    sp=p.add_subparsers(dest="action",required=True)
    run=sp.add_parser("run",help="omit --run-dir to print a dry-run command")
    run.add_argument("--case",default="hillbtwn-engineer")
    run.add_argument("--candidate",required=True)
    run.add_argument("--binary",type=Path,required=True)
    run.add_argument("--source-dir",type=Path,required=True)
    run.add_argument("--ra2-dir",type=Path,required=True)
    run.add_argument("--run-dir",type=Path)
    cmp=sp.add_parser("compare")
    cmp.add_argument("baseline",type=Path)
    cmp.add_argument("candidate",type=Path)
    audit=sp.add_parser("audit-gui",help="verify exact supplied GUI evidence and summarize diagnostics (does not replay)")
    audit.add_argument("--log",required=True,type=Path)
    audit.add_argument("--replay",required=True,type=Path)
    a=p.parse_args(argv)
    data=load()
    try:
        if a.action=="compare":
            result=compare(read_run(a.baseline),read_run(a.candidate))
            print(json.dumps(result,indent=2));return 0 if result["status"]=="COMPARABLE_PREFIX" else 2
        if a.action=="audit-gui":
            case=data["cases"]["hillbtwn-engineer"]; evidence=case["gui_evidence"]
            if sha(a.log)!=evidence["log_sha256"] or sha(a.replay)!=evidence["replay_sha256"]:
                raise ValueError("input does not match registered GUI artifacts")
            text=a.log.read_text(encoding="utf-8",errors="replace")
            replay=json.loads(a.replay.read_text(encoding="utf-8"))
            result={"scope":"registered GUI evidence; no native replay execution",
                    "identity":observed_identity(text,data["versions"]["AP-099"]),
                    "replay_tick_count":len(replay["ticks"]), "terminal_score_snapshot":replay["ending"]["terminal_score_snapshot"],
                    "diagnostics":event_summary(text),"performance":profile_windows(text)}
            print(json.dumps(result,indent=2));return 0 if result["identity"]["identity_ok"] else 2
        case=data["cases"][a.case]; version=data["versions"][a.candidate]
        binary,ra2,source=a.binary.resolve(),a.ra2_dir.resolve(),a.source_dir.resolve()
        cmd=make_command(binary,ra2,case)
        if not a.run_dir:
            print(json.dumps({"status":"NOT_RUN","candidate":a.candidate,"case":case,"command":cmd,
                              "required_source_heads":version["source_heads"],"expected_native_stamp":version["native_stamp"],
                              "expected_host_baseline":version["host_baseline"],"environment":{"AUTOPLAY_U13_PROFILE":"1","RUST_LOG":"info"}},indent=2));return 0
        env=environment()
        if not binary.is_file() or not ra2.is_dir():
            raise ValueError("binary and retail directory must exist")
        plan=dict(candidate=a.candidate,case=case,command=cmd,manifest_sha256=sha(MANIFEST),
                  binary_sha256=sha(binary),retail_inputs=input_fingerprint(ra2),
                  environment={k:env[k] for k in ("AUTOPLAY_U13_PROFILE","RUST_LOG")},
                  machine=dict(node=platform.node(),system=platform.platform(),cpu=platform.processor(),cpus=os.cpu_count()),
                  **source_identity(source,version))
        folder=a.run_dir.resolve()
        folder.mkdir(parents=True,exist_ok=False)
        write_json(folder/"run.json",plan)
        start=time.monotonic();code=None;capped=False;error=None
        log=folder/"match.log"
        with log.open("xb") as f:
            try:
                code=subprocess.run(cmd,env=env,stdout=f,stderr=subprocess.STDOUT,timeout=case["config"]["wall_seconds"]).returncode
            except subprocess.TimeoutExpired:
                capped=True
            except OSError as exc:
                error=str(exc)
        result=assess(log.read_text(encoding="utf-8",errors="replace"),case,version,code,capped,error)
        result.update(seconds=round(time.monotonic()-start,3),log_sha256=sha(log),plan_sha256=sha(folder/"run.json"),
                      binary_stable=binary.is_file() and sha(binary)==plan["binary_sha256"])
        write_json(folder/"result.json",result)
        print(json.dumps(result,indent=2));return 0 if result["eligible"] and result["binary_stable"] else 2
    except (ValueError,KeyError,OSError,subprocess.CalledProcessError) as exc:
        p.error(str(exc))


if __name__=="__main__":
    raise SystemExit(main())
