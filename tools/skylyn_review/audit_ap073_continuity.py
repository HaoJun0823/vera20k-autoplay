#!/usr/bin/env python3
"""AP073/AP074 open combat stock lineage witness. One house/session per file; never interpret a
new lease or stable mission identity as an actual game effect."""
import argparse
from collections import Counter
import gzip
import json
from pathlib import Path

MARKS = ("ap073_stock_continuity", "ap073_mission_continuity", "ap072_duty_replace")


def analyze(lines, house=0):
    stock, missions, replacements = {}, {}, {}
    counts = Counter()
    issues, unknown = [], []
    for line in lines:
        marker = next((m for m in MARKS if f"auto play: {m} " in line), None)
        if marker is None:
            continue
        try:
            r = json.loads(line.split(f"auto play: {marker} ", 1)[1])
            if r["house"] != house:
                continue
            actor, tick = r["actor"], r["tick"]
            if marker == MARKS[0]:
                key = (actor, tick, r["lease"])
                rows = stock
            else:
                key = (actor, tick, r["previous_task"], r["next_task"])
                rows = missions if marker == MARKS[1] else replacements
            if key in rows:
                issues.append({"kind": "duplicate_witness", "marker": marker, "key": key})
            rows[key] = r
        except (ValueError, TypeError, KeyError):
            issues.append({"kind": "malformed_witness", "marker": marker})
    for key, m in missions.items():
        try:
            if (m["previous_task"] == m["next_task"] or m["previous_lease"] == m["next_lease"]
                    or m["next_phase"] not in ("Assigned", "Recovering")
                    or m["previous_phase"] == "AwaitReview"
                    or (m["previous_phase"] == "Recovering") != (m["next_phase"] == "Recovering")
                    or m["next_retry_at"] < max(m["previous_retry_at"], m["tick"])):
                issues.append({"kind": "invalid_mission_rebind", "key": key})
                continue
            r = replacements.get(key)
            if not r:
                unknown.append({"kind": "missing_exact_duty_replacement", "key": key})
                continue
            a, b = r["previous_decision"], r["next_decision"]
            if (r["previous_goal"] != r["next_goal"]
                    or r["next_goal"] not in ("Muster", "Defense", "AirDefense", "Rebuild", "MobileStandby")
                    or m.get("goal", r["next_goal"]) != r["next_goal"]
                    or a[0] != b[0] or a[2] != b[2] or a[1] + 1 != b[1]
                    or r["previous_deadline"] != r["next_deadline"]
                    or m["previous_lease"] != r["previous_lease"]
                    or m["next_lease"] != r["next_lease"]
                    or not r["continuation_candidate"]):
                issues.append({"kind": "incompatible_duty_rebind", "key": key})
                continue
            grant = stock.get((m["actor"], m["tick"], m["next_lease"]))
            if grant is None:
                unknown.append({"kind": "missing_stock_witness", "key": key})
                continue
            if ((grant["decision"], grant["revision"]) != (b[0], b[1])
                    or grant.get("goal", r["next_goal"]) != r["next_goal"]):
                issues.append({"kind": "stock_revision_mismatch", "key": key})
                continue
            counts["matched_lineage"] += 1
            if m["previous_phase"] == "Recovering":
                counts["recovery_preserved"] += 1
        except (ValueError, TypeError, KeyError, IndexError):
            issues.append({"kind": "malformed_linked_witness", "key": key})
    return {
        "house": house, "instrumented": bool(stock or missions),
        "stock_requalification_witnesses": len(stock), "mission_rebinds": len(missions),
        "counts": dict(counts), "issues": issues, "unknown": unknown,
        "note": "Only explicit AP073 witnesses count. Legacy AP071/AP072 logs cannot validate this slice. Rebinds are not damage, territory control, income, or victory.",
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", type=Path, required=True)
    parser.add_argument("--house", type=int, default=0)
    args = parser.parse_args()
    opener = gzip.open if args.log.suffix == ".gz" else open
    with opener(args.log, "rt", encoding="utf-8", errors="replace") as stream:
        print(json.dumps(analyze(stream, args.house), ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
