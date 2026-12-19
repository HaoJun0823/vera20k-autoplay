#!/usr/bin/env python3
"""AP050 joint allocation audit: policy witnesses, NOT native outcomes."""
import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path

LABELS = ("ap050_income_joint", "ap050_support_joint")


def income(r):
    plans = {int(k): set(v) for k, v in r["plans"].items()}
    seen, contacts = set(), set()
    actual = defaultdict(set)
    errors = []
    for c in r["choices"]:
        site, actor, target = c["site"], c["actor"], c["target"]
        if actor in seen or target in contacts:
            errors.append("duplicate_income_assignment")
        seen.add(actor)
        contacts.add(target)
        actual[site].add(actor)
        if not 0 <= c["travel"] < c["horizon"] or c["score"] <= 0:
            errors.append("late_or_valueless_income_offer")
    if dict(actual) != plans or len(seen) > 8 or any(len(s) > 3 for s in plans.values()):
        errors.append("incorrect_income_roster")
    return errors, seen


def support(r):
    errors = []
    reserved, used = set(r["reserved"]), set()
    plans = {}
    for p in r["plans"]:
        site, primary, protected, stock = p["site"], set(p["primary"]), set(p["protected"]), set(p["stock"])
        paid, buy = int(p["paid"]), int(p["purchase"])
        if site in plans or not protected or not protected <= primary or not primary <= reserved:
            errors.append("missing_or_duplicate_parent")
        if stock & (reserved | used) or len(stock) != len(p["stock"]):
            errors.append("shared_or_reserved_support_actor")
        if p["required"] != len(stock) + paid + buy or not 1 <= p["required"] <= 3 or not p["started"] <= r["tick"] < p["until"]:
            errors.append("invalid_support_roster")
        if (buy or paid) and not p["parent"].startswith("Attack("):
            errors.append("unauthorized_specialist_purchase")
        if paid and buy:
            errors.append("duplicate_purchase_credit")
        plans[site] = stock
        used |= stock
    if len(used) != r["used"] or not 0 <= r["used"] <= r["cap"] <= 12:
        errors.append("bad_joint_cap")
    if sum(p["required"] for p in r["plans"]) > 12 or sum(int(p["purchase"]) for p in r["plans"]) > 1:
        errors.append("excess_total_commitment")
    residual, claimed, quoted, seen = {}, defaultdict(int), {}, set()
    for t in r["contacts"]:
        if t["horizon"] <= 0:
            continue
        key = (t["site"], t["target"])
        quoted[key] = t
        if t["hp"] <= 0 or t["exposed"] <= 0 or t["responding90"] < 0 or t["horizon"] > 180:
            errors.append("invalid_contact_quote")
        left = max(0, t["hp"] - t["responding90"] * t["horizon"] // 90)
        target = t["target"]
        residual[target] = min(residual.get(target, left), left)
    for c in r["choices"]:
        actor, target, site = c["actor"], c["target"], c["site"]
        if actor in seen or actor not in plans.get(site, ()):
            errors.append("unowned_joint_choice")
        seen.add(actor)
        t = quoted.get((site, target))
        if t is None or c["horizon"] != t["horizon"] or not 0 <= c["travel"] < c["horizon"] or c["pressure"] <= 0 or c["score"] <= 0:
            errors.append("late_or_unwitnessed_support_choice")
        claimed[target] += c["pressure"]
    for target, initial in residual.items():
        if claimed[target] > initial:
            errors.append("double_counted_contact_damage")
        expected = initial - claimed[target]
        if any(t["residual"] != expected for t in quoted.values() if t["target"] == target):
            errors.append("inconsistent_global_residual")
    return errors, used


def analyze(lines):
    counts, issues = Counter(), []
    # Same simulation tick and house; don't combine distinct houses.
    known = {}
    for line in lines:
        for label in LABELS:
            if label + " {" not in line:
                continue
            try:
                r = json.loads(line.split(label + " ", 1)[1])
                key = (r["tick"], r["house"])
                errors, chosen = income(r) if label == LABELS[0] else support(r)
                counts[label] += 1
                epoch = known.setdefault(key, {})
                epoch[label] = chosen
                if all(k in epoch for k in LABELS) and epoch[LABELS[0]] & epoch[LABELS[1]]:
                    errors.append("income_support_overlap")
                for error in sorted(set(errors)):
                    issues.append({"issue": error, "tick": key[0], "house": key[1], "category": label})
            except (ValueError, KeyError, TypeError, IndexError, OverflowError):
                counts["malformed"] += 1
            break
    return {"counts": dict(counts), "issues": issues,
            "observed_categories": [k for k in LABELS if counts[k]],
            "shared_epochs": sum(all(k in e for k in LABELS) for e in known.values()),
            "evidence_complete": all(counts[k] for k in LABELS),
            "note": "Conditional policy estimates only. Check native receipts, routes, loss, income, and replay."}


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
