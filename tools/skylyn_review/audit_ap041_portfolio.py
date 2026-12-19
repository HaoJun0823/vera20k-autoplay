#!/usr/bin/env python3
"""Review observed AP041 choice/quote lineage and bounded method feedback.
Selection validates a modeled first action, not a successful game effect.
Missing reviews are explicitly inconclusive (not a passing simulation).
"""
import argparse
import json
from collections import Counter
from pathlib import Path


def analyze(lines):
    reviews = {}
    problems = []
    missing = []
    quotes = 0
    matched = 0
    events = Counter()
    candidates = Counter()
    choices = []
    for line in lines:
        if "ap041_portfolio {" in line:
            row = json.loads(line.split("ap041_portfolio ",1)[1])
            key = row["house"]
            reviews[key] = row
            selected = row.get("selected")
            idx = row.get("selected_index")
            opts = row.get("options", [])
            for op in opts:
                candidates[op.get("reject") or "eligible"] += 1
            if selected is not None:
                if not isinstance(idx,int) or not 0 <= idx < len(opts):
                    problems.append({"issue":"missing_selected_option","tick":row["tick"],"house":key})
                else:
                    op=opts[idx]
                    if op.get("reject") is not None or op.get("first_cost",0)>row["free"] or (
                        op.get("goal"),op.get("product"))!=(selected.get("goal"),selected.get("product")):
                        problems.append({"issue":"invalid_selection","tick":row["tick"],"house":key})
                    choices.append(dict(tick=row["tick"],house=key,option=op,free=row["free"],
                                        reserve=row.get("reserve"),working_income=row.get("working_income")))
        elif "ap032_native_quote {" in line:
            row=json.loads(line.split("ap032_native_quote ",1)[1])
            quotes+=1
            review=reviews.get(row["house"])
            if review is None:
                missing.append(row)
            elif review.get("selected") is None or review["selected"].get("product")!=row.get("type_id"):
                problems.append({"issue":"quote_not_selected","quote":row,"review_tick":review["tick"]})
            else:
                matched+=1
        for event in ("ap041_method_suspend","ap041_method_wait","ap041_route_step","ap041_route_stall"):
            if event+" " in line:
                events[event]+=1
    return dict(observed_houses=len(reviews),quote_count=quotes,matching_quotes=matched,
                missing_review_quotes=len(missing),problems=problems,candidates=dict(candidates),
                choices=choices,method_events=dict(events),
                evidence_complete=bool(reviews) and not missing,
                note="Native quotes are proposals; check replay and observed asset/economy snapshots for effects.")


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("log",type=Path)
    p.add_argument("--output",type=Path)
    args=p.parse_args()
    with args.log.open(encoding="utf-8",errors="replace") as f:
        payload=json.dumps(analyze(f),ensure_ascii=False,indent=2)+"\n"
    if args.output:
        args.output.write_text(payload,encoding="utf-8")
    else:
        print(payload,end="")


if __name__=="__main__":
    main()
