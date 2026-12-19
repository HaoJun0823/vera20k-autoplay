#!/usr/bin/env python3
"""Observed AP043 front choices and exact remote proposal invariants.

This does not predict damage, reconstruct hidden map state or claim native
execution. A log without AP043 front evidence is inconclusive.
"""
import argparse
import json
from collections import Counter
from pathlib import Path


def analyze(lines):
    fronts = {}
    evidence = Counter()
    methods = Counter()
    events = Counter()
    problems = []
    proposals = 0

    def issue(kind, row):
        problems.append({"issue": kind, "row": row})

    for line in lines:
        for label in ("ap043_stage_step", "ap043_stage_stall", "ap043_approach_stall", "ap043_task_review",
                      "ap033_ineffective_group", "ap043_offensive_review"):
            if label + " " in line:
                events[label] += 1
        if "ap043_front {" in line:
            row = json.loads(line.split("ap043_front ", 1)[1])
            key = (row["house"], row["decision"], row["revision"], row["target"])
            fronts[key] = row
            evidence[row["evidence"]] += 1
            methods[row["method"]] += 1
            if row["method"] == "Advance" and row["evidence"] != "Viable":
                issue("advance_without_viable_region", row)
            if row["method"] == "Stage" and (row["evidence"] != "Uncertain" or row.get("stage") is None):
                issue("stage_without_bounded_method", row)
            eligible = row.get("eligible")
            if eligible is not None and not 0 <= eligible <= row["released"]:
                issue("unreleased_or_duplicate_participant", row)
            if row["evidence"] == "TargetLost" and row["method"] in ("Advance", "Stage"):
                issue("uncorroborated_target", row)
        elif "ap043_advance_step {" in line:
            row = json.loads(line.split("ap043_advance_step ", 1)[1])
            proposals += 1
            if row["method"] != "Advance" or row["verdict"] != "Favorable" or not row["eligible"]:
                issue("unqualified_remote_proposal", row)
            if row["threshold"] > 1 and not row["peer"]:
                issue("unsupported_remote_proposal", row)
        elif "ap043_task_review " in line and "current=false" in line and "forwarded=true" in line:
            issue("stale_task_forwarded", {"line": line.strip()})
    return {"observed_fronts": len(fronts), "evidence": dict(evidence), "methods": dict(methods),
            "remote_proposals": proposals, "events": dict(events), "issues": problems,
            "evidence_complete": bool(fronts),
            "note": "Only reviews/proposals, not native acceptance, damage, income, or wins."}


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
