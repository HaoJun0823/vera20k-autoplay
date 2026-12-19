#!/usr/bin/env python3
"""Audit AP029 optional lifecycle records (organization facts, not gameplay).

Missing sequences/house start or bounded-ring gaps make the corresponding
house segment incomplete. Never infer actor success or death from task release.
"""
import argparse
import json
from collections import Counter
from pathlib import Path

PREFIX = "auto play: ap029_commitment "


def audit(lines):
    houses = {}
    for line in lines:
        if PREFIX not in line:
            continue
        row = json.loads(line.split(PREFIX, 1)[1])
        if row.get("schema") != 1:
            raise ValueError("unsupported commitment schema")
        house = str(row["house_id"])
        state = houses.setdefault(house, {"last": 0, "counts": Counter(), "live": {},
                                          "gaps": 0, "violations": []})
        if row["event"] == "history_gap":
            state["gaps"] += 1
            state["live"].clear()  # surviving records are not a full baseline
            state["last"] = max(state["last"], row["discarded_through"])
            continue
        seq = row["sequence"]
        if seq != state["last"] + 1:
            state["gaps"] += 1
            state["live"].clear()
        state["last"] = seq
        kind, before, after = row["event"], row.get("previous"), row.get("next")
        state["counts"][kind] += 1
        if kind == "proposal_rejected":
            continue  # provisional, does not own/retire the live assignment
        if kind not in ("assigned", "replaced", "adjusted", "retired"):
            raise ValueError(f"unknown event {kind}")
        if before is not None:
            actor = before["actor"]
            current = state["live"].get(actor)
            if current is not None and current != before["id"]:
                state["violations"].append([seq, "wrong_predecessor", actor, current, before["id"]])
            elif current is None and state["gaps"] == 0:
                state["violations"].append([seq, "missing_predecessor", actor, before["id"]])
            state["live"].pop(actor, None)
        if after is not None:
            actor = after["actor"]
            if actor in state["live"]:
                state["violations"].append([seq, "duplicate_active_actor", actor])
            state["live"][actor] = after["id"]
        if kind == "retired":
            state["counts"]["end:" + str(row.get("reason"))] += 1
    return {house: {"events": dict(s["counts"]), "last_sequence": s["last"], "gaps": s["gaps"],
                    "violations": s["violations"], "known_live_assignments": len(s["live"]),
                    "complete_prefix": s["gaps"] == 0} for house, s in houses.items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        result = audit(f)
    output = json.dumps(result, ensure_ascii=False, indent=2) + "\n"
    if args.out:
        args.out.write_text(output, encoding="utf-8")
    else:
        print(output, end="")


if __name__ == "__main__":
    main()
