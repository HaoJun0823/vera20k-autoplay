#!/usr/bin/env python3
"""AP077: compare revocation, exact ledger release, duty and observed native handoff."""
import argparse
from collections import Counter
import gzip
import json
from pathlib import Path

MARKS = ("ap077_member_revoked", "ap032_l2_ledger", "ap033_duty",
         "ap033_step", "ap077_attack_handoff")


def analyze(lines, house=0):
    counts, issues, unknown = Counter(), [], []
    revoked, released, retired = {}, set(), set()
    pending, revoked_tokens = {}, {}

    for line in lines:
        marker = next((m for m in MARKS if f"auto play: {m} " in line), None)
        if marker is None:
            continue
        try:
            r = json.loads(line.split(f"auto play: {marker} ", 1)[1])
            if r["house"] != house:
                continue
            tick = r["tick"]
            if marker == MARKS[0]:
                k = (r["actor"], r["lease"], tuple(r["decision"]))
                revoked[k] = tick
                revoked_tokens[k[:2]] = tick
                counts["roster_revocations"] += 1
            elif marker == MARKS[1]:
                e = r["event"]
                if e["kind"] == "stock_released":
                    released.add((e["actor"], e["lease"], tuple(e["demand"])))
            elif marker == MARKS[2]:
                if r["event"] == "retired":
                    retired.add((r["actor"], r["lease"], tuple(r["decision"])))
                elif r["event"] == "rebound":
                    retired.add((r["actor"], r["previous_lease"], tuple(r["previous_decision"])))
            elif marker == MARKS[3]:
                if r["event"] == "proposed" or (
                    r["event"] == "receipt" and r["result"] in ("Queued", "Standing")
                ):
                    at = revoked_tokens.get((r["actor"], r["lease"]))
                    if at is not None and tick >= at:
                        issues.append({"kind": "step_after_roster_revocation", "tick": tick,
                                       "actor": r["actor"], "lease": r["lease"]})
            else:
                actor, task, target = r["actor"], r["old_task"], r["target"]
                key = (actor, task, target)
                status = r["status"]
                if status == "Pending":
                    pending[key] = tick
                elif status in ("NativeChanged", "Reauthorized", "ScopeReleased"):
                    if key not in pending:
                        unknown.append({"kind": "missing_handoff_start", "tick": tick, "actor": actor})
                    pending.pop(key, None)
                else:
                    issues.append({"kind": "unknown_handoff_status", "tick": tick})
                counts[status] += 1
        except (KeyError, TypeError, ValueError, AttributeError):
            issues.append({"kind": "malformed_witness"})

    for k, tick in revoked.items():
        if k not in released:
            unknown.append({"kind": "missing_exact_release", "tick": tick, "actor": k[0], "lease": k[1]})
        else:
            counts["ledger_confirmed_revocations"] += 1
        # Some stock was never a mobile duty. Absence of retirement is not a
        # demonstrated fault; a corresponding duty may never have existed.
        if k in retired:
            counts["retired_duties"] += 1
    for (actor, task, target), at in pending.items():
        unknown.append({"kind": "handoff_unresolved_in_log", "tick": at,
                        "actor": actor, "task": task, "target": target})
    return {"counts": dict(counts), "issues": issues, "unknown": unknown,
            "note": "NativeChanged means the old attack no longer stands, not a kill or successful new objective."}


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
