#!/usr/bin/env python3
"""AP060 behavioral recovery review. No win-rate claim or inference from hidden units.
Run against a log and its matching replay. Current ownership snapshots are
effects; accepted commands, selected projects and proposals are not effects.
"""
import argparse
import collections
import json
from pathlib import Path
from review_continuity import parse as continuity
from audit_ap064_transitions import analyze as duty_transitions
from audit_ap065_engagement import analyze as local_engagement
from audit_ap066_advantage import analyze as economic_advantage
from audit_ap067_cohorts import analyze as cohort_continuity
from audit_ap068_integrated import analyze as integrated_observations
from audit_ap069_liveness import analyze as production_liveness
from audit_ap071_deployment import analyze as individual_deployment

def ferry_review(events, gains):
    """Separate boarding, delivery and owned income; never infer causation."""
    trips = {}
    for row in sorted(events, key=lambda r:r["tick"]):
        key = (row.get("started"), row.get("target"), row.get("passenger"), row.get("carrier"))
        if row.get("event") == "approved":
            trips[key] = {"started": key[0], "target": key[1], "passenger": key[2],
                          "carrier": key[3], "pickup": row.get("pickup"), "landing": row.get("landing"),
                          "boarded_tick": None, "landed_tick": None, "result": None,
                          "income_gain_after_landing_tick": None, "transitions": []}
        t = trips.get(key)
        if t is None:
            continue
        if row.get("event") == "transition":
            t["transitions"].append(row)
            if row.get("stage") in ("Transit", "Unload") and row.get("aboard") and row.get("manifest_exact"):
                if t["boarded_tick"] is None:
                    t["boarded_tick"] = row["tick"]
            if row.get("stage") == "Landed" and t["boarded_tick"] is not None and not row.get("aboard") and row.get("landed_route"):
                t["landed_tick"] = row["tick"]
        if row.get("event") == "retired":
            t["result"] = row.get("result")
    for t in trips.values():
        gain = gains.get(str(t["target"]))
        if gain is not None and t["landed_tick"] is not None and gain >= t["landed_tick"]:
            t["income_gain_after_landing_tick"] = gain
    return list(trips.values())

def regional_review(rows, shapes):
    """Report conditional layout labels, not verified routes or actual enemies."""
    samples = {}
    focuses = []
    for r in sorted(rows, key=lambda x:x["tick"]):
        for site in r.get("sites", []):
            samples[str(site["id"])] = dict(site, tick=r["tick"])
        current = r.get("focus")
        if not focuses or focuses[-1]["focus"] != current:
            focuses.append({"tick": r["tick"], "focus": current})
    return {"last_authored_site_hypotheses": samples, "regional_focus_changes": focuses,
            "opening_layout": min(shapes,key=lambda x:x["tick"]) if shapes else None,
            "regional_advice_is_not_actual_access_or_enemy_ownership": True}

def review(log, replay, house=0):
    base = continuity(log, replay, house)
    income, assets, initiative, miners, patrols, steps, ferry, regions, shapes = [], [], [], [], [], [], [], [], []
    for line in log.splitlines():
        if "auto play: " not in line:
            continue
        name, _, data = line.split("auto play: ", 1)[1].partition(" ")
        if not data.startswith("{"):
            continue
        try:
            row = json.loads(data)
        except ValueError:
            continue
        if row.get("house") != house:
            continue
        dest = {"ap044_income_snapshot": income, "ap035_asset_review": assets,
                "ap046_initiative": initiative, "ap045_miner_recovery": miners,
                "ap053_patrol_end": patrols, "ap033_step": steps, "ap061_ferry": ferry,
                "ap062_regions": regions, "ap062_opening_shape": shapes}.get(name)
        if dest is not None:
            dest.append(row)
    first_gains = {}
    for row in sorted(income, key=lambda r:r["tick"]):
        for item in row.get("gained", []):
            key = str(item.get("id")) if isinstance(item, dict) else str(item)
            first_gains.setdefault(key, row["tick"])
    prior = collections.Counter()
    first_prior = {}
    for row in sorted(assets, key=lambda r:r["tick"]):
        for option in row.get("options", []):
            if not option.get("authored"):
                continue
            target = str(option["id"])
            prior[option.get("access","unknown")] += 1
            first_prior.setdefault(target, row["tick"])
    # Exact step receipts count only if the matching proposal was recorded.
    planned = {(s["actor"],s["task"],s["serial"]):s for s in steps if s.get("event")=="proposed"}
    accepted = collections.Counter()
    for s in steps:
        if s.get("event")!="receipt" or s.get("result") not in ("Queued","Standing"):
            continue
        p = planned.get((s["actor"],s["task"],s["serial"]))
        if p:
            accepted[f'{p["local"]}:{p["action"]}'] += 1
    base.update({
        "first_observed_income_gains": first_gains,
        "last_income_snapshot": max(income, key=lambda r:r["tick"]) if income else None,
        "authored_opportunity_samples": dict(prior),
        "first_authored_opportunity_ticks": first_prior,
        "authored_provenance_logged": any("authored" in x for r in assets for x in r.get("options",[])),
        "peak_mobile_demand": max((r.get("mobile_control",0) for r in initiative),default=0),
        "peak_scout_stock": max((r.get("existing_scouts",0) for r in initiative),default=0),
        "native_scan_requests": sum(bool(r.get("native_scan")) for r in miners),
        "miner_recovery_methods": dict(collections.Counter(r.get("method","unknown") for r in miners)),
        "accepted_actions_by_duty": dict(accepted),
        "patrol_arrival_sizes": [r["arrived"] for r in patrols if r.get("status")=="Arrived"],
        "ferry_trips": ferry_review(ferry, first_gains),
        "regional_knowledge": regional_review(regions, shapes),
        "duty_transitions": duty_transitions(log.splitlines(), house),
        "local_engagement": local_engagement(log.splitlines(), house),
        "economic_advantage": economic_advantage(log.splitlines(), house),
        "cohort_continuity": cohort_continuity(log.splitlines(), house),
        "integrated_observations": integrated_observations(log.splitlines(), house),
        "production_liveness": production_liveness(log.splitlines(), house),
        "individual_deployment": individual_deployment(log.splitlines(), house),
        "functional_review_only": True,
    })
    return base

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--log",type=Path,required=True)
    p.add_argument("--replay",type=Path,required=True)
    p.add_argument("--house",type=int,default=0)
    p.add_argument("--output",type=Path)
    a=p.parse_args()
    r=review(a.log.read_text(encoding="utf-8",errors="replace"),json.loads(a.replay.read_text(encoding="utf-8")),a.house)
    output=json.dumps(r,ensure_ascii=False,indent=2)+"\n"
    if a.output: a.output.write_text(output,encoding="utf-8")
    else: print(output,end="")
    return 0 if r["match_seed_verified"] else 2

if __name__=="__main__":
    raise SystemExit(main())
