#!/usr/bin/env python3
"""AP075 coordination witness audit; advisory plan != allocation != gameplay effect."""
import argparse
from collections import Counter
import gzip
import json
from pathlib import Path

MARKS = ("ap075_stock_plan", "ap075_support_dependency", "ap075_support_continue",
         "ap032_l2_ledger")


def analyze(lines, house=0):
    counts, issues, unknown = Counter(), [], []
    reservations, claims = set(), set()

    def fail(kind, row):
        issues.append({"kind": kind, "tick": row.get("tick")})

    for line in lines:
        mark = next((m for m in MARKS if f"auto play: {m} " in line), None)
        if not mark:
            continue
        try:
            r = json.loads(line.split(f"auto play: {mark} ", 1)[1])
            if r["house"] != house:
                continue
            tick = r["tick"]
            if mark == MARKS[0]:
                counts["plans"] += 1
                plan = [(actor, tuple(d)) for actor, d in r["planned"]]
                matched = [(actor, lease, tuple(d)) for actor, lease, d in r["matched"]]
                if not (0 <= r["matched_leases"] == len(matched) <= r["predicted_free"]
                        == len(plan) <= 128 and 0 <= r["rows"] <= 64
                        and 0 <= r["relocated"] <= r["edge_checks"] <= 8192
                        and 0 <= r["candidate_edges"] <= 8192):
                    fail("invalid_plan_counts_or_budget", r)
                if len({actor for actor, _ in plan}) != len(plan):
                    fail("duplicate_planned_actor", r)
                if len({actor for actor, _, _ in matched}) != len(matched):
                    fail("duplicate_matched_actor", r)
                for actor, lease, d in matched:
                    if (actor, d) not in plan:
                        fail("matched_outside_plan", r)
                    claims.add((tick, actor, lease, d))
                counts["planned_free"] += len(plan)
                counts["claimed_matches"] += len(matched)
                counts["relocations"] += r["relocated"]
                counts["incomplete_plans"] += int(bool(r["incomplete"]))
            elif mark == MARKS[1]:
                counts[r["status"]] += 1
                if r["status"] == "CompatibleCurrent":
                    a, b = r["previous"], r["next"]
                    if a[0] != b[0] or a[2] != b[2] or a[1] + 1 != b[1]:
                        fail("invalid_parent_lineage", r)
            elif mark == MARKS[2]:
                counts["continuing_waypoints"] += 1
                if (r["post"] != r["native_destination"] or r["target"] is None
                        or not r["protected"] or r["actor"] in r["protected"]):
                    fail("invalid_continuing_waypoint", r)
            else:
                event = r["event"]
                if event["kind"] == "stock_reserved":
                    reservations.add((tick, event["actor"], event["lease"], tuple(event["demand"])))
        except (ValueError, TypeError, KeyError, IndexError, AttributeError):
            fail("malformed_witness", {})
    counts["ledger_confirmed_matches"] = len(claims & reservations)
    for tick, actor, lease, d in sorted(claims - reservations):
        unknown.append({"kind": "missing_exact_ledger_event", "tick": tick,
                        "actor": actor, "lease": lease, "demand": d})
    return {"counts": dict(counts), "issues": issues, "unknown": unknown,
            "note": "A matched lease is not a successful combat, capture or movement result."}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", type=Path, required=True)
    parser.add_argument("--house", type=int, default=0)
    args = parser.parse_args()
    opener = gzip.open if args.log.suffix == ".gz" else open
    with opener(args.log, "rt", encoding="utf-8", errors="replace") as f:
        print(json.dumps(analyze(f, args.house), ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
