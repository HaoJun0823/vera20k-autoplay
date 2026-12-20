#!/usr/bin/env python3
"""AP068 integrated observation report, separated by house and exact actor/task/
product identity. Sampled inactivity and ready products are investigation
candidates, never automatic evidence of failure or a causal claim."""
import argparse
from collections import Counter
import json
from pathlib import Path

MARK = "auto play: ap068_snapshot "
GAP = 240
REVIEW_SPAN = 360


def analyze(lines, house=None):
    snapshots, issues, counts = {}, [], Counter()
    for line in lines:
        if MARK not in line:
            continue
        try:
            row = json.loads(line.split(MARK, 1)[1])
            if house is not None and row["house"] != house:
                continue
            key = (row["house"], row["tick"])
            if key in snapshots and snapshots[key] != row:
                issues.append({"issue": "conflicting_snapshot", "house": key[0], "tick": key[1]})
            # Validate enough shape for subsequent observation analysis.
            for field in ("actors", "ready", "income", "lines"):
                if not isinstance(row[field], list):
                    raise ValueError(field)
            snapshots[key] = row
        except (ValueError, TypeError, KeyError):
            counts["malformed"] += 1

    actor_open, paid_open, actor_done, paid_done = {}, {}, [], []
    last_income, last_lines = {}, {}
    previous = {}
    def close(opened, done, owner, alive):
        for key in list(opened):
            if key[0] == owner and key not in alive:
                done.append(opened.pop(key))

    def sample(opened, done, key, row, tick):
        old = opened.get(key)
        if old is not None and 0 < tick-old["last"] <= GAP:
            old["last"] = tick
            old["samples"] += 1
        else:
            if old is not None:
                done.append(old)
            opened[key] = {**row, "first": tick, "last": tick, "samples": 1}

    for (owner, tick), row in sorted(snapshots.items()):
        counts["snapshots"] += 1
        if previous.get(owner) is not None and tick - previous[owner] > GAP:
            counts["sample_gaps"] += 1
            close(actor_open, actor_done, owner, set())
            close(paid_open, paid_done, owner, set())
        previous[owner] = tick
        if row.get("unit_count", len(row["actors"])) > len(row["actors"]):
            counts["truncated_actor_samples"] += 1
        if row.get("income_count", len(row["income"])) > len(row["income"]):
            counts["truncated_income_samples"] += 1
        actor_keys, ready_keys, seen_actors = set(), set(), set()
        for a in row["actors"]:
            try:
                actor = a["actor"]
                task, lease, task_lease = a.get("task"), a.get("lease"), a.get("task_lease")
                if actor in seen_actors:
                    issues.append({"issue": "duplicate_actor", "house": owner, "tick": tick, "actor": actor})
                seen_actors.add(actor)
                if task is not None and (lease is None or task_lease != lease):
                    issues.append({"issue": "task_lease_mismatch", "house": owner, "tick": tick, "actor": actor})
                proposal = a.get("final_proposal") or ""
                if a.get("rotating") and proposal.startswith("Attack"):
                    issues.append({"issue": "rotating_attack_proposal", "house": owner, "tick": tick, "actor": actor})
                if a.get("manual") and proposal:
                    issues.append({"issue": "manual_actor_proposal", "house": owner, "tick": tick, "actor": actor})
                role = a["role"]
                if a.get("idle_sample") and row.get("forces") and role in ("Engineer", "Scout", "Harvester", "Combat"):
                    counts["idle_" + role] += 1
                    key = (owner, actor, task, lease, a.get("goal"))
                    actor_keys.add(key)
                    sample(actor_open, actor_done, key, {
                        "house": owner, "actor": actor, "task": task, "lease": lease,
                        "role": role, "goal": a.get("goal"), "phase_first": a.get("phase"),
                        "cell_first": a.get("cell"), "proposal_first": a.get("final_proposal")
                    }, tick)
            except (TypeError, KeyError, AttributeError):
                counts["malformed_actor"] += 1
        close(actor_open, actor_done, owner, actor_keys)
        lines_by_kind = {x.get("line"): x for x in row["lines"] if isinstance(x, dict)}
        if row.get("production"):
            for r in row["ready"]:
                if not isinstance(r, dict) or r.get("entity") is None:
                    counts["ready_without_exact_identity"] += 1
                    continue
                line = r.get("line")
                if lines_by_kind.get(line, {}).get("suspended"):
                    continue
                key = (owner, line, r["entity"], r.get("type"))
                ready_keys.add(key)
                sample(paid_open, paid_done, key, {
                    "house": owner, "line": line, "entity": r["entity"], "type": r.get("type"),
                    "placement_method_first": r.get("placement_method")
                }, tick)
        close(paid_open, paid_done, owner, ready_keys)
        last_income[owner] = {"tick": tick, "sites": row["income"],
                              "complete": row.get("income_count", len(row["income"])) == len(row["income"])}
        last_lines[owner] = {"tick": tick, "lines": row["lines"]}

    def suspects(done, opened):
        rows = [dict(r, span=r["last"]-r["first"], still_sampled=False) for r in done]
        rows += [dict(r, span=r["last"]-r["first"], still_sampled=True) for r in opened.values()]
        return sorted((r for r in rows if r["span"] >= REVIEW_SPAN),
                      key=lambda r: (-r["span"], r["house"], r["first"]))

    return {
        "evidence_present": bool(snapshots), "counts": dict(counts), "issues": issues,
        "long_sampled_idle_candidates": suspects(actor_done, actor_open),
        "long_sampled_paid_ready_candidates": suspects(paid_done, paid_open),
        "last_income_site_observations_by_house": last_income, "last_factory_lines_by_house": last_lines,
        "diagnostic_span_ticks": REVIEW_SPAN,
        "sampled_intervals_are_not_continuous_positions_or_proof_of_failure": True,
        "authored_income_rules_are_not_received_cash": True,
        "proposal_is_not_native_admission_or_effect": True,
    }


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--log", type=Path, required=True)
    p.add_argument("--house", type=int)
    p.add_argument("--output", type=Path)
    a = p.parse_args()
    with a.log.open(encoding="utf-8", errors="replace") as stream:
        report = analyze(stream, a.house)
    output = json.dumps(report, ensure_ascii=False, indent=2)+"\n"
    if a.output:
        a.output.write_text(output, encoding="utf-8")
    else:
        print(output, end="")


if __name__ == "__main__":
    main()
