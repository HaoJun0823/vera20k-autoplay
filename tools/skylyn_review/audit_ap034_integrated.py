#!/usr/bin/env python3
"""Integrate AP032/033 lineage and AP034 observed economic checkpoints.

One continuous game log per invocation. Snapshot changes are observations,
not proof of capture attribution, mining delivery, or combat causality.
"""
import argparse
import json
from pathlib import Path
from audit_ap032_procurement import audit as procurement
from audit_ap033_tasks import audit as tasks

MARKER = "ap034_snapshot "


def snapshots(lines):
    houses = {}
    version_seen = False
    malformed = 0
    for line in lines:
        version_seen |= "skylyn_revision" in line and any(f"candidate={v} " in line for v in ("AP-034","AP-035","AP-041","AP-042","AP-043"))
        if MARKER + "{" not in line:
            continue
        try:
            r = json.loads(line.split(MARKER, 1)[1])
            house = str(r["house"])
            tick = int(r["tick"])
            assets = set(r["income_asset_ids"])
            for key in ("earned", "spent", "cash", "miners", "idle_miners"):
                if not isinstance(r[key], int):
                    raise ValueError(key)
        except (KeyError, ValueError, TypeError):
            malformed += 1
            continue
        h = houses.setdefault(house, {"checkpoints": [], "first_observed_assets": {},
                                      "asset_absences": [], "unknown": []})
        prior = h["checkpoints"][-1] if h["checkpoints"] else None
        if prior and tick <= prior["tick"]:
            h["unknown"].append({"tick": tick, "kind": "nonmonotonic_tick"})
        elif prior:
            if tick - prior["tick"] > 300:
                h["unknown"].append({"tick": tick, "kind": "snapshot_gap"})
            if any(r[k] < prior[k] for k in ("earned", "spent")):
                h["unknown"].append({"tick": tick, "kind": "counter_decrease"})
            gone = sorted(set(prior["income_asset_ids"]) - assets)
            if gone:
                h["asset_absences"].append({"tick": tick, "ids": gone})
        for ident in sorted(assets):
            h["first_observed_assets"].setdefault(str(ident), tick)
        h["checkpoints"].append(r)
    return {"version_seen": version_seen, "malformed_snapshots": malformed,
            "houses": houses, "evidence_complete": version_seen and bool(houses)
            and not malformed and all(not h["unknown"] for h in houses.values())}


def audit(path):
    with path.open(encoding="utf-8", errors="replace") as log:
        economy = snapshots(log)
    with path.open(encoding="utf-8", errors="replace") as log:
        purchases = procurement(log)
    with path.open(encoding="utf-8", errors="replace") as log:
        duties = tasks(log)
    return {"economy_observations": economy, "procurement_lineage": purchases,
            "task_lineage": duties}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    result = audit(args.log)
    data = json.dumps(result, indent=2, ensure_ascii=False) + "\n"
    if args.output:
        args.output.write_text(data, encoding="utf-8")
    else:
        print(data, end="")
    return int(any(row["violations"] for k in ("procurement_lineage", "task_lineage")
                   for row in result[k].values()))


if __name__ == "__main__":
    raise SystemExit(main())
