#!/usr/bin/env python3
"""Audit AP049 specialist witnesses. A planned method is not a native receipt
or a win-rate measurement; missing observations remain inconclusive.
"""
import argparse
from collections import Counter
import json
from pathlib import Path

LABELS = ("ap049_siege_review", "ap049_siege_step", "ap049_specialist_support",
          "ap049_garrison", "ap049_transport_recovery")


def analyze(lines):
    counts = Counter()
    issues = []
    for line in lines:
        for label in LABELS:
            if label + " {" not in line:
                continue
            try:
                r = json.loads(line.split(label + " ", 1)[1])
                if not isinstance(r, dict):
                    raise ValueError("not an object")
                counts[label] += 1
                reason = None
                if label == "ap049_siege_review":
                    n, stock, buy = r["threshold"], r["stock"], r["max_new"]
                    if not 1 <= n <= 3 or buy not in (0, 1) or (stock > 0 and (buy or n > stock)):
                        reason = "unjustified_siege_quantity"
                elif label == "ap049_siege_step":
                    m = r["method"]
                    if m not in ("Fire", "Hold", "Stage", "Withdraw", "Review"):
                        reason = "unknown_siege_method"
                    elif m == "Fire" and (not r["safe_here"] or not r["ready"] or not r["compatible"] or r["no_effect"]):
                        reason = "unsafe_or_ineffective_siege_fire"
                    elif m == "Hold" and (not r["safe_here"] or r["ready"] or not r["compatible"]
                            or r["no_effect"] or not r.get("waiting_at_post") or r["post"] is not None):
                        reason = "unwitnessed_siege_reload_hold"
                    elif r.get("assessment") == "NoNetEffect" and (r.get("window_cycles", 0) < 2
                            or not r["no_effect"] or m not in ("Review", "Withdraw")):
                        reason = "unwitnessed_siege_stalemate"
                    elif r.get("assessment") == "Unconfirmed" and (r["no_effect"] or m not in ("Review", "Withdraw")):
                        reason = "unconfirmed_siege_misclassified"
                    elif m == "Stage" and (not r["safe_here"] or r["ready"] or not r["compatible"] or r["post"] is None or r["no_effect"]):
                        reason = "unwitnessed_siege_waypoint"
                    elif not r["safe_here"] and m != "Withdraw":
                        reason = "exposure_without_withdrawal"
                elif label == "ap049_specialist_support":
                    primary, protected, stock = map(set, (r["primary"], r["protected"], r["stock"]))
                    if (not protected or not protected <= primary or primary & stock or not 1 <= len(stock) <= 3
                            or r["purchase"] or not r["threats"] or r["tick"] >= r["until"]):
                        reason = "unsupported_specialist_escort"
                elif label == "ap049_garrison":
                    quiet = r.get("quiet_control") is True and (r.get("quiet_cells") or 0) >= 4
                    if "capacity" in r:
                        cap, room = r["capacity"], r["room"]
                        if (cap != r["installed"] + room or not 0 <= r["cohort"] <= r["required"] <= room
                            or r["mobile_after"] < 2 or not r["contacts"] and not r["quiet_control"]
                            or r["contacts"] and r["installed"] + r["required"] < min(3, cap)):
                            reason = "invalid_native_garrison_capacity"
                    elif (r["cohort"] > r["required"] or r["mobile_after"] < 2 or (not r["contacts"] and not quiet)
                            or r["required"] + r["installed"] < 3
                            or r["required"] + r["installed"] > 4
                            or (r["required"] + r["installed"] == 4 and (r["contacts"] < 2 or r["mobile_after"] < 3))):
                        reason = "invalid_garrison_cohort"
                elif label == "ap049_transport_recovery":
                    if r["offensive"] or r["cargo"] <= 0:
                        reason = "unapproved_transport"
                if reason:
                    issues.append({"issue": reason, "row": r})
            except (ValueError, KeyError, TypeError, IndexError):
                counts["malformed"] += 1
            break
    return {"counts": dict(counts), "issues": issues,
            "observed_categories": [k for k in LABELS if counts[k]],
            "evidence_complete": all(counts[k] for k in LABELS),
            "note": "Policy witnesses only; inspect native receipts, HP, actual landing, and replay."}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("log", type=Path)
    p.add_argument("--output", type=Path)
    a = p.parse_args()
    with a.log.open(encoding="utf-8", errors="replace") as f:
        result = json.dumps(analyze(f), ensure_ascii=False, indent=2) + "\n"
    if a.output:
        a.output.write_text(result, encoding="utf-8")
    else:
        print(result, end="")


if __name__ == "__main__":
    main()
