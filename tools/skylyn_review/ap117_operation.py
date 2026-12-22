"""AP117 evidence: one complete native match log per input, no inferred work.
Run python -m tools.skylyn_review.ap117_operation match.log
"""
import argparse
import json
from collections import Counter, defaultdict
from pathlib import Path

MARKERS = ("ap032_native_quote", "ap082_delivery", "ap117_production_purpose",
           "ap033_duty", "ap072_duty_replace", "ap117_optional_trip")


def assess(lines):
    seats = defaultdict(lambda: {"counts": Counter(), "quotes": {}, "delivery": {},
                                 "origins": {}, "actors": {}, "issues": []})
    for line in lines:
        marker = next((m for m in MARKERS if m + " {" in line), None)
        if not marker:
            continue
        r = json.loads(line.split(marker + " ", 1)[1])
        s = seats[str(r["house"])]
        c = s["counts"]
        if marker == "ap032_native_quote":
            s["quotes"][r["purchase"]] = r
        elif marker == "ap082_delivery" and r["present"]:
            s["delivery"][r["purchase"]] = r
        elif marker == "ap117_production_purpose":
            purchase, actor = r["purchase"], r["actor"]
            if purchase in s["origins"] or actor in s["actors"]:
                s["issues"].append({"kind": "duplicate_origin", "purchase": purchase, "actor": actor})
            s["origins"][purchase] = r
            s["actors"][actor] = purchase
            c["original_purpose_bound"] += 1
        elif marker == "ap033_duty":
            c["duty_" + r["event"]] += 1
            if r["event"] == "rebound":
                c["delta_members"] += 1
                c["full_retire_assign_avoided"] += 1
                if r["previous_threshold"] == r["threshold"] or r["previous_lease"] == r["lease"]:
                    s["issues"].append({"kind": "invalid_delta", "actor": r["actor"]})
        elif marker == "ap072_duty_replace":
            c["full_replacements"] += 1
            if r["previous_goal"] == r["next_goal"]:
                c["same_goal_full_replacements"] += 1
                if r["previous_threshold"] != r["next_threshold"]:
                    c["same_goal_threshold_full_replacements"] += 1
        elif marker == "ap117_optional_trip":
            c["optional_trip_selected"] += 1
            c["optional_trip_relative_work"] += r["work"]
    out = {}
    for house, s in seats.items():
        c = s["counts"]
        c["present_delivery"] = len(s["delivery"])
        for purchase, r in s["origins"].items():
            q, d = s["quotes"].get(purchase), s["delivery"].get(purchase)
            if q is None or d is None:
                s["issues"].append({"kind": "origin_missing_exact_witness", "purchase": purchase})
            elif (d["actor"] != r["actor"] or d["type_id"] != r["type_id"]
                  or q["goal"] != r["goal"] or q["type_id"] != r["type_id"]
                  or q["tick"] != r["proposed_at"] or q["cost"] != r["quoted_cost"]
                  or [*q["decision"], q["slot"]] != r["origin"]):
                s["issues"].append({"kind": "origin_mismatch", "purchase": purchase})
        c["present_without_origin"] = len(s["delivery"].keys() - s["origins"].keys())
        total = c["delta_members"] + c["same_goal_threshold_full_replacements"]
        out[house] = {"counts": dict(c), "delta_fraction": c["delta_members"] / total if total else None,
                      "issues": s["issues"]}
    return {"houses": out, "verdict": "INCOMPLETE" if not out else
            "REVIEW" if any(s["issues"] or s["counts"]["present_without_origin"] for s in out.values()) else
            "OBSERVED", "note": "Work counts/relative travel estimates; not CPU, credits or victory."}


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("log", type=Path)
    args = p.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        print(json.dumps(assess(f), ensure_ascii=False, indent=2))
