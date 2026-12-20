#!/usr/bin/env python3
"""Inspect joint strategic quotes and contingent capital. None of these
records proves a native allocation, damage, denied cash or victory."""
import argparse
from collections import Counter
import json
from pathlib import Path

MARKS = ("ap066_strategy_choice", "ap066_pressure_options", "ap066_income_contingency", "ap066_pressure_lease")
ESSENTIAL = {"RestoreIncome", "CaptureIncome", "ExpandIncome", "Protect"}


def analyze(lines, house=None):
    counts, choices, issues = Counter(), Counter(), []
    for line in lines:
        mark = next((m for m in MARKS if m + " {" in line), None)
        if mark is None:
            continue
        try:
            row = json.loads(line.split(mark + " ", 1)[1])
            if house is not None and row["house"] != house:
                continue
            counts[mark] += 1
            problem = None
            if mark == "ap066_strategy_choice":
                offers = {p["key"]: p for p in row["offers"]}
                selected = [offers[k] for k in row["selected"]]
                actors = list(row["protected"])
                lanes = set()
                paid = 0
                # Selection is published as a set of keys. Check fresh
                # targets against all incumbents independently of key order.
                target_counts = Counter(p["target"] for p in selected)
                for p in selected:
                    choices[p["lane"]] += 1
                    if p["lane"] in lanes:
                        problem = "multiple_plans_for_lane"
                    lanes.add(p["lane"])
                    if any(a in actors for a in p["actors"]):
                        problem = "duplicated_physical_actor"
                    actors.extend(p["actors"])
                    if not p["committed"] and (p["score"] <= 0 or not p["actors"] and not p["new_investment"]):
                        problem = "unqualified_fresh_plan"
                    if not p["committed"] and target_counts[p["target"]] > 1:
                        problem = "fresh_duplicate_target"
                    if p["new_investment"]:
                        paid += 1
                        if p["lane"] == "Intercept":
                            problem = "paid_intercept"
                        if p["lane"] == "Raid" and not row["working_income"]:
                            problem = "raid_purchase_without_working_income"
                if paid > 1:
                    problem = "multiple_fresh_pressure_investments"
            elif mark == "ap066_pressure_options":
                for p in row["options"]:
                    if p["stock"] and (p["actor"] is None or not p["qualified"]):
                        problem = "phantom_pressure_stock"
                    if row["intercept"] and p["cost"]:
                        problem = "paid_intercept"
            elif mark == "ap066_pressure_lease":
                if row["planned"] != row["actor"] and not (row["planned"] is None and row["arrival"]):
                    problem = "pressure_lease_without_exact_witness"
            else:
                hold = row["quote"]
                if hold is None:
                    counts["unquoted_contingency"] += 1
                else:
                    free = max(0, row["free"] - row["existing_tail"])
                    reserve = min(free, hold)
                    discretionary = any(p["intent"] not in ESSENTIAL for p in row["selected"])
                    if reserve > 0 and discretionary and free - row["chain_cost"] < reserve:
                        problem = "discretionary_batch_consumed_contingency"
                if not (row["worker_risk"] or row["bay_risk"]):
                    problem = "contingency_without_critical_subject"
            if problem:
                issues.append({"issue": problem, "row": row})
        except (ValueError, TypeError, KeyError, IndexError, AttributeError):
            counts["malformed"] += 1
    return {"counts": dict(counts), "selected_lanes": dict(choices), "issues": issues,
            "evidence_present": bool(sum(counts[m] for m in MARKS)),
            "conditional_value_is_not_actual_cash_or_effect": True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", required=True, type=Path)
    parser.add_argument("--house", type=int)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as stream:
        result = analyze(stream, args.house)
    rendered = json.dumps(result, ensure_ascii=False, indent=2)
    if args.output:
        args.output.write_text(rendered + "\n", encoding="utf-8")
    else:
        print(rendered)


if __name__ == "__main__":
    main()
