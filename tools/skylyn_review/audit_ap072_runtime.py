#!/usr/bin/env python3
"""AP072 runtime evidence. One simulation session per input; no success inferred
from admission, execution, idle samples or a repeated strategic goal."""
import argparse
from collections import Counter
import json
from pathlib import Path

MARKERS = ("ap033_duty", "ap072_duty_replace", "ap072_capture_veto",
           "ap072_capture_preflight", "ap072_native", "ap068_snapshot")


def transition(old, new):
    if old["goal"] != new["goal"]:
        return "goal_changed"
    a, b = old["decision"], new["decision"]
    if a[0] != b[0]:
        return "same_goal_new_decision"
    if a[1] != b[1]:
        return "same_goal_decision_revision"
    return "same_goal_same_revision"


def analyze(lines, house=0):
    counts, adjacent, replacements, checks, idle, native = (
        Counter() for _ in range(6))
    last, live, retired, paired, declared, admissions, executions = (
        {} for _ in range(7))
    vetoes = Counter()
    issues, unknown = [], []
    for line in lines:
        marker = next((m for m in MARKERS if "auto play: " + m + " " in line), None)
        if marker is None:
            continue
        try:
            r = json.loads(line.split("auto play: " + marker + " ", 1)[1])
            if r["house"] != house:
                continue
            now = r["tick"]
            if marker == "ap033_duty":
                actor, event = r["actor"], r["event"]
                counts[event] += 1
                if event == "assigned":
                    if actor in last:
                        adjacent[transition(last[actor], r)] += 1
                    if actor in live:
                        issues.append({"kind": "overlapping_duty", "actor": actor, "tick": now})
                    previous = retired.pop(actor, None)
                    if previous and previous["tick"] == now:
                        key = (actor, previous["task"], r["task"], now)
                        paired[key] = (previous, r)
                    last[actor] = live[actor] = r
                elif event == "rebound":
                    prior = live.get(actor)
                    if prior is None:
                        unknown.append({"kind": "rebound_without_observed_assignment", "actor": actor, "tick": now})
                    elif (prior["task"] != r["task"] or prior.get("lease") != r["previous_lease"]
                          or prior["decision"] != r["previous_decision"] or prior["goal"] != r["goal"]):
                        issues.append({"kind": "rebound_identity_mismatch", "actor": actor, "tick": now})
                    last[actor] = live[actor] = r
                elif event == "retired":
                    prior = live.pop(actor, None)
                    if prior is None:
                        unknown.append({"kind": "retire_without_observed_assignment", "actor": actor, "tick": now})
                    elif prior["task"] != r["task"]:
                        issues.append({"kind": "retire_identity_mismatch", "actor": actor, "tick": now})
                    retired[actor] = r
            elif marker == "ap072_duty_replace":
                key = (r["actor"], r["previous_task"], r["next_task"], now)
                if key in declared:
                    issues.append({"kind": "duplicate_replacement", "key": key})
                declared[key] = r
                old = {"goal": r["previous_goal"], "decision": r["previous_decision"]}
                new = {"goal": r["next_goal"], "decision": r["next_decision"]}
                replacements[transition(old, new)] += 1
                if r["previous_threshold"] != r["next_threshold"]:
                    counts["replacement_threshold_changed"] += 1
                if r["previous_deadline"] != r["next_deadline"]:
                    counts["replacement_deadline_changed"] += 1
                if r["continuation_candidate"]:
                    counts["continuation_candidate"] += 1
                    if old["goal"] != new["goal"]:
                        issues.append({"kind": "continuation_goal_mismatch", "key": key})
            elif marker == "ap072_capture_veto":
                counts["capture_veto"] += 1
                checks["native:" + r["native_check"]] += 1
                checks["proposed:" + r["proposed_check"]] += 1
                if r["task"] is not None:
                    vetoes[(r["actor"], r["task"])] += 1
                if r.get("replacement_candidate") == "Stop":
                    counts["capture_stop_candidate"] += 1
            elif marker == "ap072_capture_preflight":
                counts["capture_preflight_blocked"] += 1
                for predicate in ("native_legal", "site_safe", "approach_safe", "leg_safe"):
                    value = r[predicate]
                    checks["preflight:" + predicate + ":" + str(value)] += 1
                # No later predicate should be evaluated after a failed one.
                prior_failed = False
                for predicate in ("native_legal", "site_safe", "approach_safe", "leg_safe"):
                    value = r[predicate]
                    if prior_failed and value is not None:
                        issues.append({"kind": "unexpected_preflight_evaluation", "tick": now, "actor": r["actor"]})
                    prior_failed |= value is not True
            elif marker == "ap072_native":
                event, attempt = r["event"], r["attempt"]
                if event == "admitted":
                    native["admitted"] += 1
                    if attempt in admissions:
                        issues.append({"kind": "duplicate_admission", "attempt": attempt})
                    admissions[attempt] = r
                elif event == "executed":
                    native["executed_" + r["status"]] += 1
                    if attempt in executions:
                        issues.append({"kind": "duplicate_execution", "attempt": attempt})
                    executions[attempt] = r
                    if r["stale"]:
                        native["stale_execution"] += 1
                    if r["stale"] != (r["authority"] != r["current_authority"]):
                        issues.append({"kind": "invalid_authority_label", "attempt": attempt})
            elif marker == "ap068_snapshot":
                for actor in r["actors"]:
                    if actor.get("idle_sample"):
                        idle[actor.get("idle_context") or "UnclassifiedLegacy"] += 1
        except (KeyError, TypeError, ValueError, IndexError):
            issues.append({"kind": "malformed_row", "marker": marker})
    for key, row in declared.items():
        if key not in paired:
            unknown.append({"kind": "replacement_without_observed_pair", "key": key})
            continue
        old, new = paired[key]
        if any(row[prefix + field] != record[field] for prefix, record in
               (("previous_", old), ("next_", new)) for field in ("goal", "decision", "lease")):
            issues.append({"kind": "replacement_identity_mismatch", "key": key})
    for attempt, execution in executions.items():
        admission = admissions.get(attempt)
        if admission is None:
            unknown.append({"kind": "execution_without_observed_admission", "attempt": attempt})
        elif any(admission[k] != execution[k] for k in ("authority", "issued_at", "actor", "command")):
            issues.append({"kind": "execution_identity_mismatch", "attempt": attempt})
        else:
            native["matched_execution"] += 1
    native["admitted_without_observed_execution"] = len(admissions.keys() - executions.keys())
    return {
        "house": house, "counts": dict(counts), "adjacent_assignments": dict(adjacent),
        "same_tick_replacements": len(paired), "instrumented_replacements": dict(replacements),
        "unwitnessed_same_tick_replacements": len(paired.keys() - declared.keys()),
        "capture_checks": dict(checks),
        "capture_vetoes_by_actor_task": [
            {"actor": a, "task": t, "vetoes": n} for (a, t), n in vetoes.most_common(20)],
        "idle_context_samples": dict(idle), "native_attempts": dict(native),
        "native_trace_observed": bool(admissions or executions),
        "issues": issues, "unknown": unknown,
        "note": "Legacy adjacent pairs can span gaps. Same goal does not prove equivalent task or authority. Native Applied is not observed task success; idle context is not a causal diagnosis.",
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
