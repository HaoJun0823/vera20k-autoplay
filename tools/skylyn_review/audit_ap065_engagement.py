#!/usr/bin/env python3
"""Audit AP065 conditional local choices. Selected model rows are not
native commands, realized damage, recovered resources or wins."""
import argparse
from collections import Counter
import json
from pathlib import Path

LABELS = ("ap065_local_choice", "ap065_fire_allocation",
          "ap065_local_veto", "ap065_defense_stage", "ap065_defense_entry")


def analyze(lines, house=None):
    counts, methods, issues = Counter(), Counter(), []
    for line in lines:
        label = next((m for m in LABELS if m + " {" in line), None)
        if label is None:
            continue
        try:
            row = json.loads(line.split(label + " ", 1)[1])
            if house is not None and row["house"] != house:
                continue
            counts[label] += 1
            problem = None
            if label == "ap065_local_choice":
                methods[row["method"]] += 1
                if row["selected"] and row["method"] not in ("Engage", "Probe"):
                    problem = "rejected_method_selected"
                elif row["selected"] and (row["unknown"] or row["outgoing_unknown"]) and row["effect"] is not None:
                    problem = "unknown_fire_credited"
                elif row["selected"] and row["volley"] is not None and row["volley"] >= row["hp"]:
                    problem = "lethal_modeled_volley_selected"
                elif row["selected"] and row["method"] == "Engage" and row["effect"] is None:
                    problem = "ordinary_engage_without_rate"
            elif label == "ap065_fire_allocation":
                choices = row["choices"]
                if len({a["actor"] for a in choices}) != len(choices):
                    problem = "multiple_local_targets_for_actor"
                for a in choices:
                    if a["protective"] or not a["recovery90"]:
                        continue
                    rate = sum((b["effect"] or 0) for b in choices
                               if a["target"] == b["target"]
                               and max(abs(a["cell"][i] - b["cell"][i]) for i in (0, 1)) <= 10)
                    if rate <= a["recovery90"]:
                        problem = "selected_local_pressure_not_above_recovery"
                        break
            elif label == "ap065_local_veto":
                if row["task"] is None:
                    problem = "veto_without_task_identity"
                elif row["method"] in ("Engage", "Probe") and not row["collective_unselected"]:
                    problem = "admitted_method_veto_without_allocation_reason"
            elif label in ("ap065_defense_stage", "ap065_defense_entry"):
                if row["verdict"] != "Favorable" or row["eligible"] is not True:
                    problem = "defense_stage_without_current_favorable_quote"
                elif label == "ap065_defense_entry" and (row["reach"] <= 0 or row["distance"] > row["reach"] + 3):
                    problem = "defense_entry_outside_short_range"
            if problem:
                issues.append({"issue": problem, "row": row})
        except (ValueError, TypeError, KeyError, IndexError, AttributeError):
            counts["malformed"] += 1
    return {"counts": dict(counts), "methods": dict(methods), "issues": issues,
            "evidence_present": bool(sum(counts[m] for m in LABELS)),
            "selected_is_not_native_admission_or_damage": True}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", required=True, type=Path)
    parser.add_argument("--house", type=int)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as stream:
        result = analyze(stream, args.house)
    rendered = json.dumps(result, indent=2, ensure_ascii=False)
    if args.output:
        args.output.write_text(rendered + "\n", encoding="utf-8")
    else:
        print(rendered)


if __name__ == "__main__":
    main()
