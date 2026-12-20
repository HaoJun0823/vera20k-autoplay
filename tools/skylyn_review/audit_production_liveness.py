#!/usr/bin/env python3
"""Read AP068-style logs and v7 replay commands; no game/runtime dependencies.

'No product reported' does not imply a usable producer. Samples are observations,
not a claim that the queue is continuously empty between sample ticks.
"""
import argparse
from collections import Counter
import json
from pathlib import Path
import re


def parse_log(path, house):
    events = {}
    for line in path.open(encoding="utf-8", errors="replace"):
        marker = "auto play: "
        if marker not in line:
            continue
        name, _, payload = line.split(marker, 1)[1].strip().partition(" ")
        if not payload.startswith("{"):
            if name in {"ap032_queue_proposed", "ap032_budget_ledger",
                        "ap032_l2_review", "ap031_l1_review", "skylyn_revision"}:
                # Legacy text records have no house; never attribute in a
                # multi-house log without independent evidence.
                tick = re.search(r"\btick=(\d+)", payload)
                if tick:
                    events.setdefault(name, []).append(
                        {"tick": int(tick[1]), "text": payload, "house": None})
            continue
        try:
            data = json.loads(payload)
        except json.JSONDecodeError:
            continue
        if isinstance(data, dict) and data.get("house") == house:
            events.setdefault(name, []).append(data)
    return events


def analyze(log, replay, house, min_gap, cash_threshold):
    events = parse_log(log, house)
    replay = json.loads(replay.read_text(encoding="utf-8"))
    hz = replay["header"]["tick_hz"]
    if not isinstance(hz, (int, float)) or hz <= 0:
        raise ValueError("invalid replay tick rate")
    queue = []
    commands = Counter()
    captures = []
    for frame in replay["ticks"]:
        for row in frame.get("commands", []):
            if row.get("owner") != house:
                continue
            for name, payload in row.get("payload", {}).items():
                commands[name] += 1
                if name == "QueueProduction":
                    queue.append({"tick": row["execute_tick"], "type_id": payload["type_id"]})
                if name == "CaptureBuilding":
                    captures.append({"tick": row["execute_tick"], **payload})
    queue.sort(key=lambda x: x["tick"])
    snaps = sorted(events.get("ap068_snapshot", []), key=lambda x: x["tick"])
    if not snaps:
        raise ValueError("no AP068-style snapshots for requested house")
    def empty_sample(x):
        lines = x.get("lines", [])
        return bool(lines) and all("product" in line and line["product"] is None
                                   for line in lines)
    gaps = []
    for before, after in zip(queue, queue[1:]):
        delta = after["tick"] - before["tick"]
        if delta < min_gap:
            continue
        between = [s for s in snaps if before["tick"] < s["tick"] < after["tick"]]
        gaps.append({
            "start_order": before, "end_order": after, "delta_ticks": delta,
            "nominal_sim_seconds": round(delta / hz, 2),
            "samples": len(between), "no_product_reported_samples": sum(map(empty_sample, between)),
            "cash_start_sample": between[0]["credits"] if between else None,
            "cash_end_sample": between[-1]["credits"] if between else None,
            "paid_ready_samples": sum(bool(s.get("ready")) for s in between),
        })
    gaps.sort(key=lambda g: g["delta_ticks"], reverse=True)
    missing_authorization = []
    for d in events.get("ap031_l1_decision", []):
        v = d.get("detail")
        if not v or v.get("allowance") is not None:
            continue
        if v.get("threshold", 0) <= v.get("stock_hint", 0):
            continue
        missing_authorization.append({
            "tick": d["tick"], "goal": d["goal"], "revision": d["current"],
            "threshold": v["threshold"], "stock_hint": v["stock_hint"],
        })
    idle = []
    for s in snaps:
        roles = Counter(a.get("role", "?") for a in s.get("actors", [])
                        if a.get("idle_sample"))
        if roles:
            idle.append({"tick": s["tick"], "credits": s["credits"],
                         "idle_samples_by_role": dict(roles)})
    income_transitions = []
    state = {}
    for s in snaps:
        for site in s.get("income", []):
            key = site["site"]
            if site["status"] != state.get(key):
                income_transitions.append({"tick": s["tick"], **site})
                state[key] = site["status"]
    return {
        "map": replay["header"]["map_name"], "house": house, "tick_hz": hz,
        "snapshots": len(snaps), "first_tick": snaps[0]["tick"], "last_tick": snaps[-1]["tick"],
        "queue_commands": len(queue), "command_counts": dict(commands),
        "queue_orders": queue, "gaps": gaps,
        "no_product_reported_samples": sum(map(empty_sample, snaps)),
        "no_product_with_cash_threshold": {
            "threshold": cash_threshold,
            "samples": sum(empty_sample(s) and s["credits"] >= cash_threshold for s in snaps),
        },
        "paid_ready_samples": sum(bool(s.get("ready")) for s in snaps),
        "suspended_reported_samples": sum(any(x.get("suspended") for x in s.get("lines", [])) for s in snaps),
        "last_sample_cash": snaps[-1]["credits"],
        "unmet_hint_without_allowance": missing_authorization,
        "unattributed_legacy_review_records": {
            k: events.get(k, []) for k in ("ap032_l2_review", "ap031_l1_review")
        },
        "unattributed_legacy_budget_records": events.get("ap032_budget_ledger", []),
        "initial_asset_review": events.get("ap035_asset_review", [])[:1],
        "initial_regions": events.get("ap062_regions", [])[:1],
        "capture_commands": captures, "income_transitions": income_transitions,
        "rotation_event_counts": dict(Counter(x["event"] for x in events.get("ap067_rotation", []))),
        "cover_event_count": len(events.get("ap067_cover", [])),
        "idle_sample_counts": idle,
        "limitations": [
            "Replay records commands, not native effects or positions per frame.",
            "Queue commands are not proof of successful production.",
            "Snapshot absence of product/ready/suspension is not proof of factory capacity.",
            "A missing allowance with a stock gap is a review candidate, not necessarily a bug.",
            "Legacy text records lack house attribution; inspect separately.",
            "Idle samples include valid guard/standby; do not equate all idle samples with task failure.",
        ],
    }


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("log", type=Path)
    p.add_argument("replay", type=Path)
    p.add_argument("--house", type=int, default=0)
    p.add_argument("--min-gap", type=int, default=1200)
    p.add_argument("--cash-threshold", type=int, default=10000)
    p.add_argument("--out", type=Path)
    a = p.parse_args()
    result = analyze(a.log, a.replay, a.house, a.min_gap, a.cash_threshold)
    output = json.dumps(result, ensure_ascii=False, indent=2) + "\n"
    if a.out:
        a.out.write_text(output, encoding="utf-8")
    else:
        print(output, end="")
