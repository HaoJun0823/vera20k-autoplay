#!/usr/bin/env python3
"""AP045 review: separate observed miner state, local proposals and receipts.

Run on one complete appliance log/match. A cargo decrease near a native dock
is a receipt candidate, not a proven cash transaction. Sparse transition
samples are not a measurement of time spent in each state.
"""
import argparse
import json
from collections import Counter
from pathlib import Path

RETRYABLE = {"Idle", "StalledTransit", "StalledOutbound", "StalledCollect", "StalledReturn"}
LABELS = ("ap045_miner_state", "ap045_mining_fleet", "ap045_miner_recovery",
          "ap045_miner_deferred", "ap045_miner_receipt", "ap035_opening_review")
ACCEPTED = {"Queued", "Standing"}


def analyze(lines):
    counts = Counter()
    states = Counter()
    receipts = Counter()
    proposals = {}
    settled = set()
    latest = {}
    issues = []

    def issue(name, row):
        issues.append({"issue": name, "row": row})

    for line in lines:
        row = None
        for label in LABELS:
            mark = label + " {"
            if mark in line:
                try:
                    row = json.loads(line.split(label + " ", 1)[1])
                except (ValueError, TypeError):
                    counts["malformed_rows"] += 1
                    break
                break
        else:
            continue
        if not isinstance(row, dict) or "tick" not in row:
            continue
        if label == "ap045_miner_state":
            counts["state_samples"] += 1
            states[row["state"]] += 1
            if row["cargo"] is None and row["state"] != "Unknown":
                issue("missing_cargo_reported_as_known", row)
            if row["unload_candidate"] < 0 or row["collected"] < 0 or row["unexplained"] < 0:
                issue("negative_cargo_totals", row)
        elif label == "ap045_mining_fleet":
            counts["fleet_samples"] += 1
            latest[row["house"]] = row
            if row["workers"] != row["observed"] + row["unknown"]:
                issue("inconsistent_observation_coverage", row)
            if not 0 <= row["healthy_receipts"] <= row["delivery_recent"] <= row["workers"]:
                issue("inconsistent_delivery_evidence", row)
            if row["more_workers"] and (row["workers"] != row["delivery_recent"]
                    or row["blocked"] or row["unknown"] or row["queued"]
                    or row["spare_route"] is None
                    or not 0 <= row["tick"] - row["spare_route"] <= 150):
                issue("worker_growth_without_spare_capacity_witness", row)
            if row["bay_pressure"] and (row["workers"] < 2 or not row["queued"]
                    or not row["delivery_recent"] or row["blocked"] or row["unknown"]):
                issue("bay_growth_without_healthy_queue", row)
        elif label == "ap045_miner_recovery":
            counts["recovery_proposals"] += 1
            key = row["tick"], row["actor"]
            if key in proposals:
                issue("duplicate_recovery_proposal", row)
            proposals[key] = row
            if row["state"] not in RETRYABLE or row["phase"] == 3:
                issue("interrupted_native_dock_or_active_work", row)
            if row["projected_bay"] is None:
                issue("recovery_without_compatible_bay_witness", row)
            if row["method"] == "Enter":
                counts["service_proposals"] += 1
                if not row["cargo"] or row["state"] not in {"Idle", "StalledTransit", "StalledReturn"}:
                    issue("unauthorized_miner_service_proposal", row)
            elif row["method"] != "Harvest":
                issue("unknown_recovery_method", row)
            if row["native_scan"] and (row["method"] != "Harvest" or row["native"] or row["state"] != "Idle"):
                issue("blind_scan_outside_idle_recovery", row)
            bad = row.get("failed_field")
            if bad is not None and max(abs(a-b) for a,b in zip(row["cell"], bad)) <= 2:
                issue("recovery_reuses_observed_failed_field", row)
        elif label == "ap045_miner_receipt":
            receipt = row["receipt"]
            receipts[receipt] += 1
            key = row["tick"], row["actor"]
            if key in settled:
                issue("duplicate_recovery_receipt", row)
            settled.add(key)
            proposal = proposals.get(key)
            if proposal is None:
                counts["receipt_without_visible_proposal"] += 1
            else:
                expected = (f"Enter {{ target: {proposal['projected_bay']} }}"
                            if proposal["method"] == "Enter"
                            else f"Harvest {{ cell: ({proposal['cell'][0]}, {proposal['cell'][1]}) }}")
                if row["goal"] != expected:
                    issue("receipt_goal_does_not_match_proposal", row)
                elif receipt in ACCEPTED:
                    counts["admitted_recovery_requests"] += 1
                    if receipt == "Standing":
                        counts["standing_not_new_command"] += 1
            if receipt not in ACCEPTED | {"Deferred", "Refused", "Suppressed"}:
                issue("unknown_receipt", row)
        elif label == "ap045_miner_deferred":
            counts["deferred_route_queries"] += 1
        elif label == "ap035_opening_review" and "miner_growth_ready" in row:
            counts["l1_samples"] += 1
            for need in row["foundations"]:
                if not need["max_new"]:
                    continue
                if need["goal"] == "Foundation(Harvester)" and row["miners"] > 0:
                    if not row["miner_growth_ready"] or row["refinery_pressure"] or row["stalled"]:
                        issue("optional_worker_allowance_without_witness", row)
                if need["goal"] == "Foundation(Refinery)" and row["refineries"] > 0:
                    if not row["refinery_pressure"] or row["stalled"]:
                        issue("optional_bay_allowance_without_witness", row)
    counts["proposal_without_visible_receipt"] = len(set(proposals) - settled)
    return {"counts": dict(counts), "state_sample_counts": dict(states),
            "receipt_counts": dict(receipts), "last_fleet": latest, "issues": issues,
            "evidence_complete": bool(counts["fleet_samples"] and counts["l1_samples"])
                and not counts["malformed_rows"] and not counts["receipt_without_visible_proposal"]
                and not counts["proposal_without_visible_receipt"],
            "note": "Sparse state samples are not durations. Cargo is bales, "
                    "not credits. Admission/standing is not a native completion."}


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
