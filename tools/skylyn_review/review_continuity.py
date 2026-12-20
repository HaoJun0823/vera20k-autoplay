#!/usr/bin/env python3
"""AP052/AP053: match evidence for production, survey and assembly continuity.

This is diagnostic, not a game script or a win/loss gate. Count native
purchase receipts separately from L1 choices and from mere order proposals.
A replay command stream is not an omniscient unit position recording.
"""
import argparse
import collections
import json
import re
from pathlib import Path

KV = re.compile(r"\b(\w+)=([^\s]+)")

def parse(log, replay, house=0, cash_threshold=5000):
    seed_matches = {int(x, 16) for x in re.findall(r"Match seed: (0x[0-9A-Fa-f]+)", log)}
    seed = replay["header"]["seed"]
    replay_matches = bool(seed_matches) and seed_matches == {seed}
    candidates = set(re.findall(r"skylyn_revision .*?candidate=(AP-\d+)", log))
    p_rows, initiative, steps, receipts = [], [], {}, {}
    purchases, terminals, journals, handoffs = {}, {}, [], []
    patrol_starts, patrol_ends, scout_waits, asset_reviews = [], [], [], []
    for line in log.splitlines():
        if "auto play: " not in line:
            continue
        name, _, data = line.split("auto play: ", 1)[1].partition(" ")
        if data.startswith("{"):
            try:
                row = json.loads(data)
            except ValueError:
                continue
            if row.get("house") != house:
                continue
            if name == "ap042_portfolio":
                p_rows.append(row)
            elif name == "ap046_initiative":
                initiative.append(row)
            elif name == "ap053_patrol_begin":
                patrol_starts.append(row)
            elif name == "ap053_patrol_end":
                patrol_ends.append(row)
            elif name == "ap053_survey_wait":
                scout_waits.append(row)
            elif name == "ap035_asset_review":
                asset_reviews.append(row)
            elif name == "ap033_step":
                key = (row["actor"], row["task"], row["serial"])
                if row["event"] == "proposed":
                    steps[key] = row
                elif row["event"] == "receipt":
                    receipts[key] = row["result"]
            continue
        fields = dict(KV.findall(data))
        if name == "ap032_queue_proposed" and "purchase" in fields:
            purchases[int(fields["purchase"])] = fields
        elif name == "ap032_purchase_terminal" and "purchase" in fields:
            terminals[int(fields["purchase"])] = fields
        elif name in ("stable_u5_observe_begin", "stable_u5_observe_end", "ap052_survey_handoff",
                      "ap052_capture_backoff", "ap052_income_startup"):
            journals.append((name, fields))
            if name == "ap052_survey_handoff":
                handoffs.append(fields)
    # Legacy plain text purchase rows have no house field. Accept them only
    # when every structured portfolio row in the log belongs to one house.
    all_houses = set()
    for line in log.splitlines():
        if "auto play: ap042_portfolio " in line:
            try:
                all_houses.add(json.loads(line.split("auto play: ap042_portfolio ", 1)[1])["house"])
            except (ValueError, KeyError):
                pass
    single_house = all_houses == {house}
    actors = {int(t["actor"]): purchases[i]["product"] for i,t in terminals.items()
              if i in purchases and t.get("effect") == "Present" and "actor" in t and "product" in purchases[i]}
    scout_actors = {int(r["actor"]) for n,r in journals
                    if n == "stable_u5_observe_begin" and r.get("borrowed") == "false" and "actor" in r}
    step_counts = collections.Counter()
    for key,row in steps.items():
        if receipts.get(key) not in ("Queued", "Standing"):
            continue
        if key[0] in scout_actors:
            step_counts["scout_" + row["local"] + "_" + row["action"]] += 1
        if row["local"].startswith("Capture("):
            step_counts["capture_" + row["action"]] += 1
    longest = (0, 0)
    start = None
    for row in sorted(p_rows, key=lambda p: p["tick"]):
        if row["working_income"] and row["free"] >= cash_threshold and not row["options"]:
            if start is None:
                start = row["tick"]
            if row["tick"] - start > longest[1] - longest[0]:
                longest = (start, row["tick"])
        else:
            start = None
    impossible = [r["tick"] for r in initiative if any(
        m["goal"] == "Muster" and m["max_new"] == 0 and m["threshold"] > r["existing_line"]
        for m in r.get("mandates", []))]
    commands = [(t["tick"], c) for t in replay["ticks"] for c in t.get("commands", [])
                if c.get("owner") == house]
    purchase_commands = [t for t,c in commands if "QueueProduction" in c.get("payload", {})]
    ledger = [dict(purchase=i, product=q["product"], proposed=int(q["tick"]),
                   terminal=int(terminals[i]["tick"]) if i in terminals else None,
                   effect=terminals.get(i, {}).get("effect")) for i,q in sorted(purchases.items())] if single_house else None
    return {
        "map": replay["header"]["map_name"], "seed": seed, "replay_ticks": len(replay["ticks"]),
        "match_seed_verified": replay_matches, "candidate": sorted(candidates),
        "single_house_purchase_rows": single_house, "house": house,
        "replay_queue_commands": len(purchase_commands),
        "purchase_proposed": len(purchases) if single_house else None,
        "purchase_present": sum(t.get("effect") == "Present" for t in terminals.values()) if single_house else None,
        "purchase_ledger": ledger, "delivered_actor_products": actors if single_house else None,
        "portfolio_epochs": len(p_rows), "empty_options": sum(not r["options"] for r in p_rows),
        "no_selected": sum(not r["selected_indices"] for r in p_rows),
        "cash_threshold_diagnostic": cash_threshold,
        "longest_sampled_empty_portfolio_with_income_and_cash": list(longest),
        "stock_only_muster_threshold_above_physical_stock_epochs": len(impossible),
        "stock_only_muster_examples": impossible[:10],
        "scout_actors": sorted(scout_actors), "accepted_step_counts": dict(step_counts),
        "survey_handoffs": len(handoffs),
        "patrol_started": len(patrol_starts),
        "patrol_arrived": sum(r.get("status") == "Arrived" for r in patrol_ends),
        "patrol_replanned": sum(r.get("status") == "Replan" for r in patrol_ends),
        "survey_wait_reasons": dict(collections.Counter(r["reason"] for r in scout_waits)),
        "peak_independent_capture_goals": max((sum(g.startswith("Capture(") for g in r.get("selected", []))
                                                for r in asset_reviews), default=0),
        "note": "Sampled and logged evidence, not a positional replay or proof of all native effects."
    }

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--log", type=Path, required=True)
    p.add_argument("--replay", type=Path, required=True)
    p.add_argument("--house", type=int, default=0)
    p.add_argument("--cash-threshold", type=int, default=5000)
    p.add_argument("--output", type=Path)
    a = p.parse_args()
    result = parse(a.log.read_text(encoding="utf-8", errors="replace"),
                   json.loads(a.replay.read_text(encoding="utf-8")), a.house, a.cash_threshold)
    encoded = json.dumps(result, ensure_ascii=False, indent=2)
    if a.output:
        a.output.write_text(encoded + "\n", encoding="utf-8")
    else:
        print(encoded)
    return 0 if result["match_seed_verified"] else 2

if __name__ == "__main__":
    raise SystemExit(main())
