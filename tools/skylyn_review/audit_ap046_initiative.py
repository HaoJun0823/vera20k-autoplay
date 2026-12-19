#!/usr/bin/env python3
"""Review AP046 exact-front acquisition, stock duties and assembly evidence.

Use one match log. Values and time bounds are model quotes, not actual
cash receipts or results. Missing AP046 evidence is inconclusive.
"""
import argparse
import json
from collections import Counter
from pathlib import Path

LABELS = ("ap046_initiative", "ap042_portfolio", "ap046_assembly", "ap046_front_expired")


def analyze(lines):
    counts, phases = Counter(), Counter()
    current, windows, issues = {}, {}, []

    def issue(kind, row):
        issues.append({"issue": kind, "row": row})

    for line in lines:
        for label in LABELS:
            if label + " {" in line:
                try:
                    r = json.loads(line.split(label + " ", 1)[1])
                except ValueError:
                    counts["malformed"] += 1
                    break
                if not isinstance(r, dict) or "tick" not in r or "house" not in r:
                    counts["malformed"] += 1
                    break
                counts[label] += 1
                h, now = r["house"], r["tick"]
                if label == "ap046_initiative":
                    f = r.get("front")
                    old = current.get(h)
                    current[h] = r
                    if f:
                        phases[f["phase"]] += 1
                        if not f["started"] <= now < f["until"]:
                            issue("front_outside_window", r)
                        if f["physical"] != len(set(f["actors"])):
                            issue("duplicate_or_missing_actor_evidence", r)
                        if old and old.get("front"):
                            prev = old["front"]
                            if prev["target"] == f["target"] and prev["provider"] == f["provider"] and now < prev["until"]:
                                if f["started"] != prev["started"] or f["until"] != prev["until"]:
                                    issue("renewed_live_exact_window", r)
                        if f["purchase"]:
                            if f["phase"] != "Assemble" or f["provider"] is None:
                                issue("purchase_without_exact_preparation", r)
                            missing = max(0, f["required"] - f["physical"] - f["paid"])
                            if not missing or missing != f["missing"] or f["new_cost"] is None:
                                issue("incorrect_physical_deficit", r)
                            if not 0 < f["ticks_low"] <= f["ticks_high"] <= f["until"] - now:
                                issue("quote_outside_absolute_horizon", r)
                        elif f["phase"] == "Exploit" and (f["required"] <= 0 or f["physical"] < f["required"]):
                            issue("exploit_without_physical_cohort", r)
                        windows[(h, f["target"])] = f["until"]
                    for n in r["mandates"]:
                        if n["goal"].startswith("Attack("):
                            if f is None or n["goal"] != f'Attack({f["target"]})':
                                issue("attack_without_exact_front", r)
                            elif n["max_new"] > int(f["purchase"]):
                                issue("attack_purchase_without_quote", r)
                        if n["goal"] in ("Muster", "Reserve") and n["max_new"] > 0:
                            if not r["readiness_size"] or n["max_new"] != 1 or r["readiness_size"] <= r["existing_line"]:
                                issue("unapproved_readiness_purchase", r)
                elif label == "ap042_portfolio":
                    front = current.get(h, {}).get("front")
                    for opt in r["options"]:
                        if opt["root"].startswith("Attack("):
                            counts["priced_front_options"] += 1
                            if opt["phased"] or opt["chain_cost"] != opt["full_chain_cost"]:
                                issue("front_deficit_phased_away", opt)
                            if front and current[h]["tick"] == now:
                                if (not front["purchase"] or opt["root"] != f'Attack({front["target"]})'
                                        or opt["product"] != front["provider"] or opt["chain_cost"] != front["new_cost"]
                                        or opt["ticks_high"] != front["ticks_high"]):
                                    issue("portfolio_quote_mismatch", opt)
                elif label == "ap046_assembly":
                    if r["assembled"] > r["members"]:
                        issue("assembly_counts_nonphysical", r)
                    if r["outcome"] == "Ready" and r["assembled"] < r["required"]:
                        issue("premature_assembly_release", r)
                    if r["outcome"] == "Waiting" and now >= r["until"]:
                        issue("assembly_waited_past_deadline", r)
                    if (h, r["target"]) in windows and windows[(h, r["target"])] != r["until"]:
                        issue("assembly_changed_l1_deadline", r)
                elif label == "ap046_front_expired" and now < r["until"]:
                    issue("premature_expiry", r)
                break
    return {"counts": dict(counts), "phases": dict(phases), "issues": issues,
            "evidence_complete": bool(counts["ap046_initiative"] and counts["ap042_portfolio"]),
            "note": "Model quotes and observed assembly only; no native acceptance, wins, or realized gain inferred."}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("log", type=Path)
    p.add_argument("--output", type=Path)
    args = p.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        result = json.dumps(analyze(f), ensure_ascii=False, indent=2) + "\n"
    if args.output:
        args.output.write_text(result, encoding="utf-8")
    else:
        print(result, end="")


if __name__ == "__main__":
    main()
