"""Audit AP070 authored-map / control / capital witnesses; not gameplay proof."""
import argparse
import json
from collections import Counter
from pathlib import Path

LABELS = ("ap070_map_value", "ap070_garrison_choice", "ap070_capital_review")


def analyze(lines):
    counts = Counter()
    issues = []
    for line in lines:
        for label in LABELS:
            if label + " " not in line:
                continue
            counts[label] += 1
            try:
                r = json.loads(line.split(label + " ", 1)[1])
                if label == LABELS[0]:
                    if not r["authored"] or r["actual_enemy_positions_inferred"]:
                        issues.append("invalid_authored_boundary")
                    ids = set()
                    for s in r["sites"]:
                        if s["id"] in ids or s["live_admission"]:
                            issues.append("invalid_map_site")
                        ids.add(s["id"])
                        method = s["ground"]
                        steps, walls, post = s["route_steps"], s["wall_cells"], s["post"]
                        if method == "Direct":
                            ok = steps is not None and steps >= 0 and walls == 0 and post is not None
                        elif method == "WallClearCandidate":
                            ok = steps is not None and steps >= 0 and walls is not None and 0 < walls <= 8 and post is not None
                        else:
                            ok = method in ("Unknown", "NoGroundCandidate") and steps is None and walls is None and post is None
                        if not ok:
                            issues.append("invalid_route_quote")
                        if not 0 <= s["unpriced_ore"] <= s["ore_cells"]:
                            issues.append("invalid_ore_quote")
                elif label == LABELS[1]:
                    if not 0 <= r["shortage"] <= r["required"] <= 4 or r["free_mobile"] < 2:
                        issues.append("invalid_garrison_need")
                    if not r["contacts"] and (not r["quiet_control"] or (r["quiet_cells"] or 0) < 4):
                        issues.append("unjustified_quiet_garrison")
                    if r["shortage"] and not r["purchase_considered"]:
                        issues.append("unqualified_shortage")
                else:
                    free, protected, deployable = (r[k] for k in ("free", "protected_advisory", "deployable_advisory"))
                    if min(free, protected, deployable) < 0 or protected + deployable != free:
                        issues.append("invalid_capital_quote")
                    if not r["working_income"] and deployable:
                        issues.append("unprotected_recovery")
                    if r["unassigned_after_first"] != max(0, deployable - r["selected_first_cost"]):
                        issues.append("invalid_remaining_advisory")
                    if not 0 <= r["selected"] <= r["options"]:
                        issues.append("invalid_selection_count")
            except (ValueError, KeyError, TypeError):
                issues.append("malformed_" + label)
            break
    return {"counts": dict(counts), "issues": issues,
            "evidence_complete": all(counts[l] for l in LABELS),
            "note": "Quotes only. Check actual command receipts, occupancy, cash and match outcomes."}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("log", type=Path)
    args = p.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        print(json.dumps(analyze(f), ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
