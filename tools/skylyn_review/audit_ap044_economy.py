#!/usr/bin/env python3
"""AP044 evidence audit: decisions, actual property sightings and bounded duty proposals.

Not a replay or native execution audit. Cash and spending are actual samples;
conditional protection/contest value is never added to the ledger.
"""
import argparse
import json
from collections import Counter
from pathlib import Path


def analyze(lines):
    counts = Counter()
    issues = []
    latest = {}
    sites = set()
    guards = set()

    def issue(name, row):
        issues.append({"issue": name, "row": row})

    labels = ("ap044_protection_review", "ap044_pressure_review", "ap044_guard_step",
              "ap044_income_snapshot", "ap031_l1_decision", "ap035_asset_review")
    for line in lines:
        if "ap044_guard_stall " in line:
            counts["guard_stall"] += 1
        for label in labels:
            marker = label + " {"
            if marker in line:
                row = json.loads(line.split(label + " ", 1)[1])
                break
        else:
            continue
        if label == "ap044_protection_review":
            counts["protection_reviews"] += 1
            selected = row["selected"]
            if selected is not None:
                counts["protection_selected"] += 1
                matched = [p for p in row["options"] if p["site"] == selected]
                if len(matched) != 1:
                    issue("unknown_protection_subject", row)
                elif not (0 < matched[0]["count"] <= min(3, matched[0]["qualified"], matched[0]["threats"])
                          and matched[0]["score"] is not None):
                    issue("protection_without_real_stock_or_threat", matched[0])
        elif label == "ap044_pressure_review":
            counts["intercept_reviews" if row["intercept"] else "raid_reviews"] += 1
            if row["selected"] is not None:
                counts["intercept_selected" if row["intercept"] else "raid_selected"] += 1
                matched = [p for p in row["options"] if p["target"] == row["selected"]]
                if len(matched) != 1:
                    issue("unknown_pressure_target", row)
                elif not (matched[0]["qualified"] or matched[0]["committed"]):
                    issue("unqualified_new_pressure_target", matched[0])
                if row["intercept"] and matched and matched[0]["cost"]:
                    issue("paid_interception", matched[0])
        elif label == "ap044_guard_step":
            counts["guard_steps"] += 1
            guards.add((row["house"], row["task"]))
            if not row["owned"] or not 0 <= row["distance"] <= 8:
                issue("guard_outside_owned_subject_region", row)
        elif label == "ap044_income_snapshot":
            counts["ownership_samples"] += 1
            owned = set(row["owned"])
            gained, lost, captures = map(set, (row["gained"], row["lost"], row["capture_goal_owned"]))
            if not gained <= owned or lost & owned or not captures <= owned or gained & lost:
                issue("inconsistent_ownership_evidence", row)
            if row["baseline"] and (gained or lost):
                issue("initial_ownership_reported_as_transition", row)
            counts["gained_observations"] += len(gained)
            counts["lost_observations"] += len(lost)
            counts["capture_goal_owned_observations"] += len(captures)
            sites.update((row["house"], i) for i in owned)
            latest[row["house"]] = {k: row[k] for k in ("tick", "owned", "miners", "refineries", "cash", "spent")}
        elif label == "ap031_l1_decision":
            if row["goal"].startswith(("ProtectIncome(", "Contest(", "Intercept(")):
                detail = row.get("detail")
                if row.get("current") is not None and detail is not None:
                    counts["stock_only_mandates"] += 1
                    if detail.get("allowance") is not None:
                        issue("unauthorized_economic_control_purchase", row)
        elif label == "ap035_asset_review":
            for option in row.get("options", []):
                if "control_stock" in option and option["remembered"] and option["control_stock"] > 0:
                    issue("remembered_asset_has_current_control_stock", option)
    return {"counts": dict(counts), "unique_owned_sites_seen": len(sites),
            "unique_guard_tasks": len(guards), "last_samples": latest, "issues": issues,
            "evidence_complete": bool(counts["ownership_samples"]) and bool(
                counts["protection_reviews"] + counts["intercept_reviews"] + counts["raid_reviews"]),
            "note": "Ownership sighting is not a proven capture cause or cash receipt. Steps are proposals, not native admissions."}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        result = json.dumps(analyze(f), ensure_ascii=False, indent=2) + "\n"
    if args.output:
        args.output.write_text(result, encoding="utf-8")
    else:
        print(result, end="")


if __name__ == "__main__":
    main()
