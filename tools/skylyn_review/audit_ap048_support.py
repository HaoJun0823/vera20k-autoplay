#!/usr/bin/env python3
"""Audit AP048 support quotes, conditional authority and local steps.
A quote is not admitted combat, production or damage. Missing evidence is inconclusive.
"""
import argparse
from collections import Counter
import json
from pathlib import Path

LABELS = ("ap048_support_review", "ap048_support_authority", "ap048_support_queue",
          "ap048_support_step", "ap048_support_release")


def distance(a, b):
    return max(abs(a[0]-b[0]), abs(a[1]-b[1]))


def analyze(lines):
    counts = Counter()
    issues = []
    authority = {}
    queues = Counter()

    def issue(reason, row):
        issues.append({"issue": reason, "row": row})

    for line in lines:
        for label in LABELS:
            if label + " {" not in line:
                continue
            try:
                r = json.loads(line.split(label + " ", 1)[1])
                if not isinstance(r, dict):
                    raise ValueError("not an object")
                h, now, front = r["house"], r["tick"], r["front"]
                counts[label] += 1
                if label == "ap048_support_review":
                    primary, protected, stock, transit = map(set, (
                        r["primary"], r["protected"], r["stock"], r["transit"]))
                    choices = r["choices"]
                    assigned = [c["actor"] for c in choices]
                    threats = {t["target"]: t for t in r["threats"]}
                    if primary & stock or not protected or not protected <= primary:
                        issue("primary_support_overlap_or_invalid_anchor", r)
                    if set(assigned) & transit or set(assigned) | transit != stock or len(assigned) != len(set(assigned)):
                        issue("transit_or_double_counted_pressure", r)
                    if any(c["target"] == front or c["target"] not in threats or c["pressure"] <= 0 for c in choices):
                        issue("invalid_support_target_or_pressure", r)
                    pending = int(r["paid"])
                    proposed = int(r["purchase"])
                    if not 1 <= r["required"] <= 3 or r["required"] != len(stock) + pending + proposed:
                        issue("incorrect_support_gap", r)
                    by_threat = Counter()
                    for c in choices:
                        by_threat[c["target"]] += c["pressure"]
                    for tid, t in threats.items():
                        initial = max(0, t["hp"] - t["responding90"]*2)
                        if t["residual"] != initial - by_threat[tid] or t["residual"] < 0:
                            issue("duplicate_or_fake_coverage_credit", r)
                    if proposed:
                        t = threats.get(r["purchase_target"])
                        if (pending or r["product"] is None or r["price"] is None
                                or not 0 < r["price"] <= r["utility"] or t is None
                                or t["residual"]*3 < t["hp"]
                                or not 0 < r["arrival"] <= 900
                                or now + r["arrival"] + 180 > r["until"]):
                            issue("unsupported_purchase_quote", r)
                    if now >= r["until"]:
                        issue("expired_support_quote", r)
                elif label == "ap048_support_authority":
                    key = (h, front, r["started"])
                    if key in authority:
                        issue("repeated_support_authority_in_primary_window", r)
                    authority[key] = r
                    if r["quantity"] != 1 or r["arrival"] is None or now + r["arrival"] + 180 > r["until"]:
                        issue("invalid_support_authority_window", r)
                elif label == "ap048_support_queue":
                    key = (h, front, r["started"])
                    queues[key] += 1
                    a = authority.get(key)
                    if a and (r["product"] != a["product"] or r["cost"] > a["cost"] or now >= a["until"]):
                        issue("queue_not_matching_support_authority", r)
                    if a is None:
                        counts["queue_without_observed_authority"] += 1
                elif label == "ap048_support_step":
                    if not r["protected"] or r["actor"] in r["protected"]:
                        issue("support_step_without_distinct_protected_actor", r)
                    if r["method"] == "Fire":
                        if r["target"] is None or r["target"] == front or not r["ready"]:
                            issue("remote_or_primary_support_fire", r)
                    elif r["method"] == "Follow":
                        a, f, p = r["anchor"], r["from"], r["post"]
                        if f is None or p is None or f == p or distance(f,p)>12 or (
                            distance(p,a)>6 and not (distance(f,a)>6 and distance(p,a)<distance(f,a))):
                            issue("support_move_outside_tether", r)
                    elif r["method"] != "Hold":
                        issue("unknown_support_step", r)
                elif label == "ap048_support_release":
                    if r["reason"] not in ("NoCurrentSupportQuote", "PrimaryChanged"):
                        issue("unsupported_release_reason", r)
            except (ValueError, TypeError, KeyError, IndexError):
                counts["malformed"] += 1
            break
    return {"counts": dict(counts), "issues": issues,
            "repeated_queue_proposal_windows": sum(n > 1 for n in queues.values()),
            "evidence_complete": bool(counts["ap048_support_review"] and counts["ap048_support_step"]),
            "note": "Proposals and observed compatibility only; queued attempts are not actual paid purchases, shots or kills."}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("log", type=Path)
    p.add_argument("--output", type=Path)
    a = p.parse_args()
    with a.log.open(encoding="utf-8", errors="replace") as f:
        result = json.dumps(analyze(f), ensure_ascii=False, indent=2) + "\n"
    if a.output:
        a.output.write_text(result, encoding="utf-8")
    else:
        print(result, end="")


if __name__ == "__main__":
    main()
