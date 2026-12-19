#!/usr/bin/env python3
"""AP032 L1/L2 lineage audit. One game/log per invocation; no replay inference.

Open tickets are not failures. Missing prefixes, quotes or sequence gaps
are evidence limitations, not proof of compliant procurement or misconduct.
"""
import argparse
import json
from collections import Counter
from pathlib import Path

PREFIXES = ("ap031_l1_decision", "ap032_native_quote", "ap032_l2_ledger")


def audit(lines):
    houses = {}

    def issue(s, tick, code, subject, uncertain=False):
        s["unknown" if uncertain else "violations"].append([tick, code, subject])

    for line in lines:
        marker = next((m for m in PREFIXES if m + " {" in line), None)
        if marker is None:
            continue
        row = json.loads(line.split(marker + " ", 1)[1])
        tick, house = row["tick"], str(row["house"])
        s = houses.setdefault(house, dict(last=0, gaps=0, counts=Counter(),
            active={}, records={}, usage={}, quotes={}, purchases={}, stock={},
            violations=[], unknown=[]))
        if marker == PREFIXES[0]:
            if row["previous"] is not None:
                s["active"].pop(tuple(row["previous"]), None)
            if row["current"] is not None and row["detail"] is not None:
                d = tuple(row["current"])
                s["active"][d] = row["detail"]
                s["records"][d] = row["detail"]
            continue
        if marker == PREFIXES[1]:
            ident, d = row["purchase"], tuple(row["decision"])
            if ident in s["quotes"]:
                issue(s, tick, "duplicate_quote", ident)
            s["quotes"][ident] = row
            r = s["active"].get(d)
            if r is None:
                issue(s, tick, "inactive_or_missing_decision", ident,
                      uncertain=d not in s["records"])
                continue
            a = r["allowance"]
            if row["slot"] != 0 or a is None or (
                    r["deadline"] is not None and tick >= r["deadline"]):
                issue(s, tick, "no_live_purchase_authority", ident)
                continue
            if row["cost"] < 0 or not any(
                x["type_id"] == row["type_id"] and x["category"] == row["category"]
                and row["cost"] <= x["max_price"] for x in r["substitutes"]
            ):
                issue(s, tick, "unauthorized_exact_product_or_price", ident)
            qty, cost = s["usage"].get(d, (0, 0))
            qty, cost = qty + 1, cost + row["cost"]
            s["usage"][d] = (qty, cost)
            if qty > a["quantity"] or cost > a["total_cost"]:
                issue(s, tick, "allowance_exceeded", ident)
            continue
        seq, e = row["seq"], row["event"]
        if seq != s["last"] + 1:
            s["gaps"] += 1
            issue(s, tick, "ledger_sequence_gap", [s["last"], seq], uncertain=True)
            s["stock"].clear()
            s["purchases"].clear()
        s["last"] = seq
        kind = e["kind"]
        s["counts"][kind] += 1
        if kind.startswith("stock_"):
            actor, lease = e["actor"], (e["lease"], tuple(e["demand"]))
            old = s["stock"].get(actor)
            if kind == "stock_reserved":
                if old is not None:
                    issue(s, tick, "duplicate_stock_owner", actor)
                s["stock"][actor] = lease
            else:
                if old != lease:
                    issue(s, tick, "wrong_stock_release", actor,
                          uncertain=old is None and s["gaps"] > 0)
                s["stock"].pop(actor, None)
            continue
        ident = e["purchase"]
        previous = s["purchases"].get(ident)
        if kind == "proposed":
            if previous is not None:
                issue(s, tick, "duplicate_purchase", ident)
            q = s["quotes"].get(ident)
            if q is None:
                issue(s, tick, "missing_native_quote", ident, uncertain=True)
            elif (q["decision"] + [q["slot"]] != e["origin"] or
                  q["cost"] != e["cost"] or q["tick"] != tick):
                issue(s, tick, "quote_lineage_mismatch", ident)
            if e["origin"] != e["beneficiary"]:
                issue(s, tick, "proposal_origin_mismatch", ident)
        elif previous is None:
            issue(s, tick, "missing_purchase_predecessor", ident,
                  uncertain=s["gaps"] > 0)
        else:
            if any(previous[k] != e[k] for k in ("origin", "need", "cost")):
                issue(s, tick, "immutable_origin_changed", ident)
            stage = previous["state"].split("(", 1)[0]
            expected = {"admitted": "Proposed", "executing": "Admitted",
                        "transferred": "Executing"}.get(kind)
            if expected is not None and stage != expected:
                issue(s, tick, "invalid_transition", [ident, stage, kind])
            if kind == "transferred":
                if e["detail"]["from"] != previous["beneficiary"]:
                    issue(s, tick, "wrong_transfer_predecessor", ident)
            elif e["beneficiary"] != previous["beneficiary"]:
                issue(s, tick, "implicit_transfer", ident)
            if kind == "ended" and e["detail"]["outcome"].startswith("Delivered") and stage != "Executing":
                issue(s, tick, "delivery_without_execution", ident)
        if kind == "ended":
            s["counts"]["outcome:" + e["detail"]["outcome"].split("(", 1)[0]] += 1
            s["purchases"].pop(ident, None)
        else:
            s["purchases"][ident] = e
    return {h: dict(events=dict(s["counts"]), quotes=len(s["quotes"]),
        last_sequence=s["last"], gaps=s["gaps"], known_open_tickets=len(s["purchases"]),
        known_stock_leases=len(s["stock"]), violations=s["violations"],
        evidence_limits=s["unknown"],
        complete_observed_lineage=not s["gaps"] and not s["unknown"] and s["last"] > 0)
        for h, s in houses.items()}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("log", type=Path)
    p.add_argument("--out", type=Path)
    args = p.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        result = audit(f)
    output = json.dumps(result, indent=2, ensure_ascii=False) + "\n"
    if args.out:
        args.out.write_text(output, encoding="utf-8")
    else:
        print(output, end="")
    return 1 if any(s["violations"] for s in result.values()) else 0


if __name__ == "__main__":
    raise SystemExit(main())
