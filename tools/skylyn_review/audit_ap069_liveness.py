#!/usr/bin/env python3
"""AP069 evidence: distinguish unmet policy, deferred authorization and native
execution. A sampled unresolved gap is a review candidate, not proof of a bug.
No inference that a missing sidebar product implies usable factory capacity.
"""
import argparse
from collections import Counter
import json
from pathlib import Path

MARK = "auto play: "
MAX_SAMPLE_GAP = 720
REVIEW_SPAN = 1200


def analyze(lines, house=None):
    counts, causes = Counter(), Counter()
    issues, rows, gates, needs, reviews, routes, blocks = [], [], [], [], [], [], []
    buckets = {"ap069_supply": rows, "ap069_procurement_gate": gates,
               "ap069_l1_need": needs, "ap069_review": reviews,
               "ap069_foundation_route": routes, "ap069_offer_blocked": blocks}
    for line in lines:
        if MARK not in line:
            continue
        name, _, payload = line.split(MARK, 1)[1].partition(" ")
        if name not in buckets:
            continue
        try:
            r = json.loads(payload)
            if house is not None and r["house"] != house:
                continue
            if not isinstance(r["tick"], int) or not isinstance(r["house"], int):
                raise ValueError("invalid identity")
            if name == "ap069_supply":
                keys = ("threshold", "usable", "pending", "external",
                        "unallocated", "uncovered", "policy_max_new")
                if any(not isinstance(r[k], int) or r[k] < 0 for k in keys):
                    raise ValueError("invalid coverage")
                if not isinstance(r["decision"], list) or len(r["decision"]) != 3:
                    raise ValueError("invalid revision")
                if not isinstance(r["status"], str) or not isinstance(r["goal"], str):
                    raise ValueError("invalid outcome")
            buckets[name].append(r)
        except (ValueError, TypeError, KeyError):
            counts["malformed"] += 1

    # Track unresolved episodes per logical goal, with exact revision list.
    # A sample gap or a Covered/stock-only sample ends the episode. Revisions
    # themselves are not effects and do not demonstrate fulfillment.
    episodes, opened = [], {}
    for r in sorted(rows, key=lambda s: (s["house"], s["tick"], s["goal"])):
        counts["supply_samples"] += 1
        causes[r["status"]] += 1
        key = (r["house"], r["goal"])
        expected = max(0, r["threshold"] -
                       sum(r[k] for k in ("usable", "pending", "external", "unallocated")))
        if expected != r["uncovered"]:
            issues.append({"issue": "coverage_mismatch", "tick": r["tick"], "goal": r["goal"],
                           "house": r["house"], "expected": expected, "reported": r["uncovered"]})
        if r["status"] == "Proposed":
            if r["policy_max_new"] == 0 or not r.get("allowance") or expected == 0 or r["unallocated"]:
                issues.append({"issue": "proposal_without_reported_gap_or_permission",
                               "tick": r["tick"], "goal": r["goal"], "house": r["house"]})
        old = opened.get(key)
        blocked = bool(r["policy_max_new"] and expected and r["status"] not in
                       ("Proposed", "PrimarySwitch", "Covered", "AllocateBeforePurchase"))
        if old and (not blocked or not 0 < r["tick"] - old["last"] <= MAX_SAMPLE_GAP):
            episodes.append(opened.pop(key))
            old = None
        if not blocked:
            continue
        if old is None:
            old = {"house": r["house"], "goal": r["goal"], "first": r["tick"],
                   "last": r["tick"], "samples": 0, "statuses": [], "revisions": [],
                   "min_gap": expected, "max_gap": expected, "peak_free": r.get("free", 0)}
            opened[key] = old
        old["last"] = r["tick"]
        old["samples"] += 1
        old["min_gap"] = min(old["min_gap"], expected)
        old["max_gap"] = max(old["max_gap"], expected)
        old["peak_free"] = max(old["peak_free"], r.get("free", 0))
        if r["status"] not in old["statuses"]:
            old["statuses"].append(r["status"])
        if r["decision"] not in old["revisions"]:
            old["revisions"].append(r["decision"])
    episodes.extend(opened.values())
    prolonged = [r for r in episodes if r["samples"] >= 2 and r["last"] - r["first"] >= REVIEW_SPAN]
    prolonged.sort(key=lambda r: (-(r["last"] - r["first"]), r["house"], r["goal"]))
    return {"instrumented": bool(rows or gates or needs), "counts": dict(counts),
            "status_counts": dict(causes), "issues": issues,
            "prolonged_gap_candidates": prolonged,
            "gate_samples": len(gates),
            "global_inhibit_samples": [r for r in gates if not r.get("production") or
                                       not r.get("complete") or r.get("per_factory") or
                                       r.get("pending_native") or r.get("pending_primary")],
            "l1_need_samples": len(needs), "reconsideration_counts": dict(Counter(
                r.get("outcome", "Unknown") for r in reviews)),
            "foundation_route_samples": len(routes),
            "offer_block_reasons": dict(Counter(r.get("reason", "Unknown") for r in blocks)),
            "prolonged_gap_is_sampled_candidate_not_continuous_native_state": True}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--log", type=Path, required=True)
    p.add_argument("--house", type=int, default=0)
    p.add_argument("--output", type=Path)
    a = p.parse_args()
    result = analyze(a.log.read_text(encoding="utf-8", errors="replace").splitlines(), a.house)
    output = json.dumps(result, ensure_ascii=False, indent=2) + "\n"
    if a.output:
        a.output.write_text(output, encoding="utf-8")
    else:
        print(output, end="")
    return 0 if not result["issues"] else 2


if __name__ == "__main__":
    raise SystemExit(main())
