#!/usr/bin/env python3
"""Audit task conclusions and L1-to-L2 release receipts. A partial log is not
proof of successful transfer, available stock, combat effect or victory."""
import argparse
from collections import Counter
import json
from pathlib import Path

LABELS = ("ap064_duty_review", "ap064_stock_release",
          "ap064_handoff_purchase_hold", "ap064_replacement_hold")
EXACT = ("Capture(", "Contest(", "SurveyAsset(", "Attack(", "Breach(",
         "Raid(", "Intercept(", "BridgeRepair(", "Garrison(",
         "ProtectIncome(", "SupportFront(")
DISPOSITIONS = ("ReleaseActor", "ReconsiderObjective", "Retain")
SETTLED = ("EffectObserved", "TargetChanged")


def analyze(lines, house=None):
    counts, dispositions, reasons = Counter(), Counter(), Counter()
    notices, acknowledgements, releases = {}, {}, set()
    ack_by_lease = {}
    issues = []
    for line in lines:
        for label in LABELS:
            if label + " {" not in line:
                continue
            try:
                row = json.loads(line.split(label + " ", 1)[1])
                if not isinstance(row, dict):
                    raise ValueError("not an object")
                if house is not None and row.get("house") != house:
                    continue
                counts[label] += 1
                reason = None
                if label == "ap064_duty_review":
                    key = (row["house"], row["actor"], row["task"], row["lease"])
                    identity = (tuple(row["decision"]), row["goal"], row["reason"],
                                row["scope"], row["observed_at"])
                    prior = notices.setdefault(key, identity)
                    ack, disp = row["acknowledged"], row["disposition"]
                    if (prior != identity or row["observed_at"] > row["tick"]
                            or row["scope"] not in ("Actor", "Objective")):
                        reason = "rewritten_or_invalid_notice"
                    elif ack != (disp in DISPOSITIONS) or (not ack and disp is not None):
                        reason = "invalid_acknowledgement"
                    elif key in acknowledgements:
                        reason = "review_replayed_after_ack"
                    elif (ack and row["scope"] == "Actor" and row["other_live"]
                          and row["reason"] not in SETTLED
                          and row["goal"].startswith(EXACT) and disp != "ReleaseActor"):
                        reason = "single_actor_failure_vetoed_live_cohort"
                    if ack and reason is None:
                        acknowledgements[key] = disp
                        ack_by_lease.setdefault((key[0],key[1],key[3]),set()).add(disp)
                        dispositions[disp] += 1
                        reasons[row["reason"]] += 1
                elif label == "ap064_stock_release":
                    key = (row["house"], row["actor"], row["lease"])
                    if key in releases:
                        reason = "duplicate_explicit_stock_release"
                    releases.add(key)
                    matches = ack_by_lease.get(key, set())
                    if not matches:
                        counts["release_without_visible_ack"] += 1
                    elif "ReleaseActor" not in matches:
                        reason = "stock_release_without_actor_disposition"
                elif label == "ap064_handoff_purchase_hold":
                    if row["actual_stock"] is not False:
                        reason = "settling_actor_counted_as_ready_stock"
                elif label == "ap064_replacement_hold":
                    if len(row["decision"]) != 3:
                        reason = "replacement_hold_without_exact_demand"
                if reason:
                    issues.append({"issue": reason, "row": row})
            except (ValueError, TypeError, KeyError, IndexError, AttributeError):
                counts["malformed"] += 1
            break
    return {
        "counts": dict(counts),
        "acknowledged_dispositions": dict(dispositions),
        "acknowledged_reasons": dict(reasons),
        "notices_without_visible_ack": len(set(notices) - set(acknowledgements)),
        "issues": issues,
        "evidence_present": bool(notices),
        "observed_release_is_not_ready_stock_or_native_effect": True,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", required=True, type=Path)
    parser.add_argument("--house", type=int)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        result = analyze(f, args.house)
    rendered = json.dumps(result, indent=2, ensure_ascii=False)
    if args.output:
        args.output.write_text(rendered + "\n", encoding="utf-8")
    else:
        print(rendered)


if __name__ == "__main__":
    main()
