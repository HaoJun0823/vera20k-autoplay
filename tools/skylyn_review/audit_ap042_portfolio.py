#!/usr/bin/env python3
"""AP042 observed portfolio invariants, not a replay or performance verdict."""
import argparse
import json
from collections import Counter
from pathlib import Path


def analyze(lines):
    reviews = {}
    issues = []
    missing = []
    choices = Counter()
    rejects = Counter()
    actions = Counter()
    review_count = quotes = matching = 0

    def issue(kind, row, **extra):
        issues.append(dict(issue=kind, house=row.get("house"), tick=row.get("tick"), **extra))

    for line in lines:
        for mark in ("ap042_local_choice", "ap042_mining_choice", "ap033_ineffective_group",
                     "ap041_route_stall", "ap041_method_suspend", "ap028_miner_resume"):
            if mark + " " in line:
                actions[mark] += 1
        if "ap042_portfolio {" in line:
            row = json.loads(line.split("ap042_portfolio ", 1)[1])
            review_count += 1
            opts = row["options"]
            indices = row["selected_indices"]
            selected = []
            for op in opts:
                rejects[op.get("reject") or "eligible"] += 1
            if (any(type(i) is not int or not 0 <= i < len(opts) for i in indices)
                    or len(set(indices)) != len(indices)):
                issue("invalid_selected_indices", row)
            else:
                selected = [opts[i] for i in indices]
                for key in ("line", "root", "goal", "product"):
                    if len({op[key] for op in selected}) != len(selected):
                        issue("duplicate_" + key, row)
                for op in selected:
                    choices[op["intent"]] += 1
                    if op.get("reject") is not None or not 0 <= op["first_cost"] <= op["chain_cost"]:
                        issue("invalid_selected_option", row, option=op)
                    if op["chain_cost"] > op.get("full_chain_cost", op["chain_cost"]):
                        issue("invalid_phased_cost", row, option=op)
                first = sum(op["first_cost"] for op in selected)
                chain = sum(op["chain_cost"] for op in selected)
                if first != row["aggregate_first_cost"] or chain != row["aggregate_chain_cost"]:
                    issue("aggregate_mismatch", row)
                hold, free, forecast = row["tail_hold"], row["free"], row["forecast"]
                if not 0 <= hold <= free or first > free - hold:
                    issue("overspent_current_cash", row)
                if forecast < 0 or chain > free - hold + forecast:
                    issue("overspent_chain_cash", row)
                if not row["working_income"] and forecast:
                    issue("phantom_income", row)
            reviews[row["house"]] = (row, selected)
        elif "ap032_native_quote {" in line:
            row = json.loads(line.split("ap032_native_quote ", 1)[1])
            quotes += 1
            previous = reviews.get(row["house"])
            if previous is None:
                missing.append(row)
                continue
            review, selected = previous
            matched = [op for op in selected if
                       (op["goal"], op["product"], op["line"]) ==
                       (row.get("goal"), row.get("type_id"), row.get("line"))]
            if not matched:
                issue("quote_not_selected", row, quote=row, review_tick=review["tick"])
            elif not 0 <= row["cost"] <= matched[0]["first_cost"]:
                issue("quote_exceeds_selection", row, quote=row)
            else:
                matching += 1

    return dict(observed_houses=len(reviews), review_count=review_count, quote_count=quotes,
                matching_quotes=matching, missing_review_quotes=len(missing), issues=issues,
                choices=dict(choices), rejections=dict(rejects), action_events=dict(actions),
                evidence_complete=bool(review_count) and not missing,
                observed_purchases=bool(quotes),
                note="Quotes are proposals, target choices are estimates; only receipts/replays establish effects.")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("log", type=Path)
    p.add_argument("--output", type=Path)
    args = p.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        result = json.dumps(analyze(f), ensure_ascii=False, indent=2) + "\n"
    if args.output:
        args.output.write_text(result, encoding="utf-8")
    else:
        print(result, end="")


if __name__ == "__main__":
    main()
