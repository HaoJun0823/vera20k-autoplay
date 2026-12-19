#!/usr/bin/env python3
"""Reconcile opening orders and task churn with an optional command replay.

A replay contains commands, not per-tick world state. A placed building
command is not proof of a successful placement. Snapshot IDs and receipts
are independent observed evidence.
"""
import argparse
import json
import re
from collections import Counter
from pathlib import Path

QUOTE = re.compile(r"ap032_queue_proposed tick=(\d+) goal=(.*?) decision=.*? purchase=(\d+) product=(\S+) line=(\S+) .*?price=(\d+)")
VERSION = re.compile(r"skylyn_revision tick=\d+ candidate=(AP-\d+)")


def analyze(lines, replay=None):
    versions = set()
    quotes = {}
    named = {}
    observed = []
    assigned = []
    duty_counts = Counter()
    review = []
    for line in lines:
        m = VERSION.search(line)
        if m:
            versions.add(m[1])
        m = QUOTE.search(line)
        if m:
            tick, goal, purchase, product, category, cost = m.groups()
            named[(int(tick), int(purchase))] = dict(goal=goal, product=product,
                                                    line=category, cost=int(cost))
        for marker in ("ap032_native_quote", "ap034_snapshot", "ap033_duty"):
            if marker + " {" not in line:
                continue
            r = json.loads(line.split(marker + " ", 1)[1])
            if marker == "ap032_native_quote":
                quotes[(r["tick"], r["purchase"])] = r
            elif marker == "ap034_snapshot":
                observed.append(r)
            else:
                duty_counts[r["event"]] += 1
                if r["event"] == "assigned":
                    assigned.append(r)
        if "ap033_task_review " in line or "ap034_native_review " in line or "ap035_capture_review " in line:
            review.append(line.split("auto play: ", 1)[-1].strip())

    purchases = [dict(q, **{k: v for k, v in named.get(key, {}).items() if k != "cost"})
                 for key, q in sorted(quotes.items())]
    by_type = {}
    for q in purchases:
        if q.get("product"):
            by_type.setdefault(q["type_id"], set()).add(q["product"])
    replay_summary = None
    if replay is not None:
        cmds = [(r["tick"], c) for r in replay["ticks"] for c in r["commands"]]
        queues = {(c["execute_tick"], c["owner"], c["payload"]["QueueProduction"]["type_id"])
                  for _, c in cmds if "QueueProduction" in c["payload"]}
        for q in purchases:
            q["replay_queue_matched"] = (q["tick"], q["house"], q["type_id"]) in queues
        placements = []
        captures = []
        for record_tick, c in cmds:
            payload = c["payload"]
            if "PlaceReadyBuilding" in payload:
                v = payload["PlaceReadyBuilding"]
                names = by_type.get(v["type_id"], set())
                placements.append(dict(tick=c["execute_tick"], record_tick=record_tick,
                    owner=c["owner"], type_id=v["type_id"], products=sorted(names)))
            elif "CaptureBuilding" in payload:
                captures.append(dict(tick=c["execute_tick"], record_tick=record_tick,
                                     owner=c["owner"], **payload["CaptureBuilding"]))
        replay_summary = dict(map=replay["header"]["map_name"], seed=replay["header"]["seed"],
            tick_hz=replay["header"]["tick_hz"], last_tick=replay["ticks"][-1]["tick"],
            commands=len(cmds), placements=placements, capture_commands=captures,
            terminal_score_present=replay["ending"].get("terminal_score_snapshot") is not None)
    return dict(candidate_versions=sorted(versions), purchases=purchases, replay=replay_summary,
        duty_events=dict(duty_counts), assigned_actors=len({(r["house"], r["actor"]) for r in assigned}),
        assignments_by_goal=dict(Counter(r["goal"].split("(")[0] for r in assigned)),
        engineering_assignments=[r for r in assigned if r["goal"]=="EngineerStandby" or r["goal"].startswith("Capture(")],
        task_reviews=review, snapshots=len(observed),
        observed_income_asset_ids=sorted({i for r in observed for i in r["income_asset_ids"]}),
        latest_observation=observed[-1] if observed else None,
        notes=["Commands and orders are not successful game effects.",
               "No observed income asset is not proof of absence between samples.",
               "A missing terminal score is not a confirmed loss or win."])


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("log",type=Path)
    p.add_argument("--replay",type=Path)
    p.add_argument("--output",type=Path)
    a=p.parse_args()
    replay=json.loads(a.replay.read_text(encoding="utf-8")) if a.replay else None
    with a.log.open(encoding="utf-8",errors="replace") as f:
        data=json.dumps(analyze(f,replay),ensure_ascii=False,indent=2)+"\n"
    if a.output:
        a.output.write_text(data,encoding="utf-8")
    else:
        print(data,end="")


if __name__=="__main__":
    main()
