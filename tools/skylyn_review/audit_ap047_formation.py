#!/usr/bin/env python3
"""Audit AP047 heterogeneous stock, local fire allocation and pod authorization.
Run on one native match log. Proposals/quotes are not observed damage, kills,
or native admission. Missing pod/composition evidence is inconclusive.
"""
import argparse
import json
from collections import Counter
from pathlib import Path

LABELS = ("ap047_composition", "ap047_pod", "ap047_local_fire",
          "ap043_advance_step", "ap047_front_release", "ap047_field_hold")


def analyze(lines):
    counts = Counter()
    issues = []
    mixed = 0
    def issue(name, r):
        issues.append({"issue": name, "row": r})
    for line in lines:
        for label in LABELS:
            if label + " {" not in line:
                continue
            try:
                r = json.loads(line.split(label + " ", 1)[1])
            except (ValueError, TypeError):
                counts["malformed"] += 1
                break
            if not isinstance(r, dict) or "tick" not in r or "house" not in r:
                counts["malformed"] += 1
                break
            counts[label] += 1
            if label == "ap047_composition":
                observed = sum(r["types"].values())
                if observed > r["physical"]:
                    issue("duplicate_physical_type_count", r)
                if observed < r["physical"]:
                    counts["partial_roster_type_coverage"] += 1
                if len(r["types"]) > 1:
                    mixed += 1
                if r["purchase"]:
                    gap = max(0, r["required"] - r["physical"] - r["paid"])
                    if gap == 0 or gap != r["missing"] or r["provider"] is None:
                        issue("mixed_gap_not_exact", r)
                    if r["until"] <= r["tick"]:
                        issue("expired_purchase", r)
                elif r["missing"] is not None:
                    issue("purchase_quote_without_authority", r)
            elif label == "ap047_pod":
                members = set(r["members"])
                diverted = set(r["diverted"])
                if members & diverted:
                    issue("diverted_actor_counted_in_primary", r)
                if len(members) != len(r["members"]) or len(members) > r["released"]:
                    issue("invalid_pod_membership", r)
                if not 0 <= r["eligible"] <= len(members):
                    issue("nonphysical_pod_eligibility", r)
            elif label == "ap047_local_fire":
                actors = [x["actor"] for x in r["choices"]]
                if len(actors) != len(set(actors)) or len(actors) > r["options"]:
                    issue("duplicate_local_fire_assignment", r)
                if any(x["effect"] is not None and x["effect"] <= 0 for x in r["choices"]):
                    issue("invalid_modeled_effect", r)
            elif label == "ap043_advance_step" and "pod" in r:
                counts["ap047_advance_proposals"] += 1
                if (r["actor"] not in r["pod"] or r["actor"] in r["diverted"]
                        or not r["eligible"] or r["verdict"] != "Favorable"
                        or r["threshold"] > 1 and (len(r["pod"]) < 2 or not r["peer"])):
                    issue("remote_advance_without_local_cohesion", r)
            elif label == "ap047_front_release":
                if r["reason"] not in ("ContactUnconfirmed", "OwnershipChanged"):
                    issue("unsupported_release_reason", r)
                elif r["reason"] == "ContactUnconfirmed" and r["tick"] - r["last_seen"] < 120:
                    issue("early_contact_timeout", r)
            break
    return {"counts": dict(counts), "mixed_composition_samples": mixed, "issues": issues,
            "evidence_complete": bool(counts["ap047_composition"] and counts["ap047_pod"]),
            "note": "Physical/quote/proposal evidence only; no game result or actual damage inferred."}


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
