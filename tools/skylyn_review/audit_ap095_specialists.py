"""AP095 specialist decision telemetry; proposals are not native receipts."""
import argparse
from collections import Counter
import json
from pathlib import Path

EVENTS = {"hold_cycle", "fixed_fire_proposed", "obsolete_attack_review", "unqualified_veto"}
VALUES = {"Ordinary", "Utility", "Economy", "Production", "KeyDefense", "Strategic"}


def summarize(lines):
    counts, values = Counter(), Counter()
    actors, objectives = set(), set()
    invalid = 0
    for line in lines:
        for marker in ("ap095_launcher", "ap095_stock_breach"):
            prefix = "auto play: " + marker + " "
            if prefix not in line:
                continue
            try:
                row = json.loads(line.split(prefix, 1)[1])
                house, target = row["house"], row["target"]
                if type(house) is not int or type(target) is not int:
                    raise ValueError("invalid IDs")
                if marker == "ap095_launcher":
                    event, actor = row["event"], row["actor"]
                    if event not in EVENTS or type(actor) is not int:
                        raise ValueError("invalid event")
                    if event == "fixed_fire_proposed":
                        value = row["value"]
                        if value not in VALUES:
                            raise ValueError("invalid target value")
                        values[value] += 1
                    actors.add((house, actor))
                    counts[event] += 1
                else:
                    if type(row["max_new"]) is not int or row["max_new"] != 0 or type(row["threshold"]) is not int or not 1 <= row["threshold"] <= 3:
                        raise ValueError("stock-only constraint violated")
                    objectives.add((house, target))
                    counts["stock_nomination"] += 1
            except (ValueError, TypeError, KeyError):
                invalid += 1
            break
    return {"status": "invalid" if invalid else "recorded" if counts else "not_recorded",
            "events": {key: counts[key] for key in sorted(EVENTS | {"stock_nomination"})},
            "proposed_values": dict(values), "launcher_actors": len(actors),
            "stock_objectives": len(objectives), "invalid_rows": invalid,
            "missile_hits": "not_inferred", "mobile_attack_eliminated": "not_inferred"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        print(json.dumps(summarize(f), indent=2))
