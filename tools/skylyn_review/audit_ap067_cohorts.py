#!/usr/bin/env python3
"""AP067 rotation, regroup and batch invariants. Logs are observed snapshots
and proposed work, not native admission, healing, damage or victory."""
import argparse
from collections import Counter
import json
from pathlib import Path

MARKS = ("ap067_rotation", "ap067_cohort", "ap067_regroup", "ap067_entry", "ap067_cover")


def distance(a, b):
    return max(abs(a[0] - b[0]), abs(a[1] - b[1]))


def analyze(lines, house=None):
    counts, events, issues = Counter(), Counter(), []
    rotation = {}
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
            if mark == "ap067_rotation":
                key = (row["house"], row["actor"], row["task"])
                event = row["event"]
                events[event] += 1
                if event == "Begin":
                    rotation[key] = (row["tick"], row["cause"])
                elif event in ("Ready", "Review"):
                    prior = rotation.pop(key, None)
                    if prior and event == "Ready":
                        if (not row["safe"] or row["service"] or row["hp"] < 550
                                or row.get("cause", prior[1]) == "Wounded" and row["hp"] < 700
                                or row["tick"] - prior[0] < 60):
                            problem = "unqualified_rotation_return"
                    if prior and event == "Review" and row["tick"] - prior[0] < 360:
                        problem = "early_rotation_review"
            elif mark == "ap067_cohort":
                released, pod, eligible, rotating = map(set, (
                    row["released"], row["pod"], row["eligible"] or [], row["rotating"]))
                if rotating & (released | pod | eligible):
                    problem = "rotation_counted_in_front"
                elif not eligible <= pod <= released:
                    problem = "unqualified_pod_membership"
            elif mark == "ap067_regroup":
                f, p, a = row["from"], row["post"], row["anchor"]
                if not row["members"] or row["actor"] in row["members"]:
                    problem = "regroup_without_distinct_live_group"
                elif distance(f, p) == 0 or distance(f, p) > 12 or distance(p, a) >= distance(f, a) and distance(p, a) > 6:
                    problem = "unbounded_regroup_leg"
            elif mark == "ap067_cover":
                if not row["ready"] or row["actor"] == row["peer"] or not 0 <= row["distance"] <= 10:
                    problem = "unqualified_local_cover"
            else:
                batch, standing, required = map(set, (row["batch"], row["standing"], row["required"]))
                if required != batch | standing or row["authorized"] != (len(required) >= 2) or not batch:
                    problem = "invalid_batch_proof"
            if problem:
                issues.append({"issue": problem, "row": row})
        except (ValueError, TypeError, KeyError, IndexError, AttributeError):
            counts["malformed"] += 1
    return {"counts": dict(counts), "rotation_events": dict(events), "issues": issues,
            "evidence_present": bool(sum(counts[m] for m in MARKS)),
            "incomplete_rotations": len(rotation),
            "proposals_are_not_native_admission_or_effect": True}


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
