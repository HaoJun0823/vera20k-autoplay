#!/usr/bin/env python3
"""AP071 individual field deployment: physical observations, never order counts."""
import argparse
import collections
import json
from pathlib import Path

MARK = "auto play: ap071_field "
SNAP = "auto play: ap068_snapshot "
READY = "auto play: ap071_stock_ready "


def analyze(lines, house=0):
    counts = collections.Counter()
    legs = {}
    issues = []
    stock_ready = {}
    first_usable = {}
    first_progress = {}
    sample_counts = collections.Counter()
    for line in lines:
        marker = next((m for m in (MARK, SNAP, READY) if m in line), None)
        if marker is None:
            continue
        try:
            r = json.loads(line.split(marker, 1)[1])
            if r["house"] != house:
                continue
            now = r["tick"]
            if marker == READY:
                for actor in r["actors"]:
                    stock_ready.setdefault(actor, now)
                continue
            if marker == SNAP:
                if not r.get("forces"):
                    continue
                for a in r["actors"]:
                    if (a["role"] != "Combat" or not a.get("controllable")
                            or any(a.get(k) for k in ("manual", "service", "handoff", "rotating"))):
                        continue
                    first_usable.setdefault(a["actor"], now)
                    sample_counts["usable_combat"] += 1
                    if a.get("idle_sample"):
                        sample_counts["raw_idle"] += 1
                        if a.get("field_post") is not None and a.get("field_distance") in (0, 1):
                            sample_counts["assigned_field_post_idle"] += 1
                continue
            actor, status = r["actor"], r["status"]
            counts[status] += 1
            if status == "LocalFire":
                if r.get("observed"):
                    counts["local_target_observed"] += 1
                continue
            if status in ("NoQualifiedPost", "ProposalDeferred"):
                continue
            if status not in ("Proposed", "Travel", "Hold", "Complete", "Blocked"):
                issues.append("unknown_field_status")
                continue
            initial, distance, started = r["initial_distance"], r["distance"], r["started"]
            key = (actor, started, tuple(r["post"]))
            if not 3 <= initial <= 16 or started > now or distance < 0:
                issues.append("invalid_field_leg")
                continue
            leg = legs.setdefault(key, {"first_proposed": None, "first_progress": None,
                                       "arrived": None, "completed": None, "blocked": None})
            if status == "Proposed":
                if r.get("observed") or distance != initial or now != started:
                    issues.append("proposal_as_effect")
                leg["first_proposed"] = now
                continue
            if not r.get("observed"):
                issues.append("unobserved_field_result")
                continue
            if status in ("Hold", "Complete") and distance > 1:
                issues.append("false_arrival")
                continue
            if status != "Blocked" and distance < initial:
                if leg["first_progress"] is None:
                    leg["first_progress"] = now
                first_progress.setdefault(actor, now)
            if status in ("Hold", "Complete") and leg["arrived"] is None:
                leg["arrived"] = now
            if status == "Complete":
                leg["completed"] = now
            if status == "Blocked":
                leg["blocked"] = now
        except (KeyError, TypeError, ValueError):
            issues.append("malformed_row")
    delays = [at - first_usable[a] for a, at in first_progress.items()
              if a in first_usable and at >= first_usable[a]]
    ready_delays = [at - stock_ready[a] for a, at in first_progress.items()
                    if a in stock_ready and at >= stock_ready[a]]
    return {
        "house": house, "observed_ready_actors": len(stock_ready), "counts": dict(counts), "issues": issues,
        "instrumented": bool(counts), "observed_individual_progress_actors": len(first_progress),
        "legs_proposed": sum(v["first_proposed"] is not None for v in legs.values()),
        "legs_with_physical_progress": sum(v["first_progress"] is not None for v in legs.values()),
        "legs_arrived": sum(v["arrived"] is not None for v in legs.values()),
        "legs_completed": sum(v["completed"] is not None for v in legs.values()),
        "legs_blocked": sum(v["blocked"] is not None for v in legs.values()),
        "combat_samples": dict(sample_counts),
        "first_sample_to_field_progress_ticks": sorted(delays),
        "first_ready_witness_to_field_progress_ticks": sorted(ready_delays),
        "note": "First usable census sample, not exact manufacture; movement/arrival and local target observations are not damage, denial, or victory."
    }


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--log", type=Path, required=True)
    p.add_argument("--house", type=int, default=0)
    p.add_argument("--output", type=Path)
    a = p.parse_args()
    with a.log.open(encoding="utf-8", errors="replace") as f:
        result = json.dumps(analyze(f, a.house), ensure_ascii=False, indent=2) + "\n"
    if a.output:
        a.output.write_text(result, encoding="utf-8")
    else:
        print(result, end="")


if __name__ == "__main__":
    main()
