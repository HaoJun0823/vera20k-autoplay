"""Review counter-watch proposals, native observations and visible risk signals."""
import argparse
import json
from collections import Counter
from pathlib import Path

EVENTS = ("ap094_guard_post", "ap094_detector_hold", "ap094_visible_infiltration")
GUARD = {"move_proposed", "guard_proposed", "area_guard_observed"}


def summarize(lines):
    counts = Counter()
    watchers = set()
    holds = set()
    contacts = set()
    invalid = 0
    for line in lines:
        for name in EVENTS:
            marker = "auto play: " + name + " "
            if marker not in line:
                continue
            try:
                row = json.loads(line.split(marker, 1)[1])
                house = row["house"]
                if name == "ap094_guard_post":
                    state = row["event"]
                    if state not in GUARD:
                        raise ValueError("unknown guard event")
                    watchers.add((house, row["actor"]))
                    counts[state] += 1
                elif name == "ap094_detector_hold":
                    holds.add((house, row["actor"]))
                    counts["protected_native_proposals"] += 1
                else:
                    risks = row["risks"]
                    if not isinstance(risks, list) or not risks:
                        raise ValueError("empty or invalid risk list")
                    found = set()
                    for target, asset, urgency in risks:
                        if not all(type(x) is int for x in (target, asset, urgency)) or not 1 <= urgency <= 5:
                            raise ValueError("invalid risk")
                        found.add((house, target))
                    contacts.update(found)
                    counts["visible_infiltration_signals"] += 1
            except (ValueError, KeyError, TypeError):
                invalid += 1
            break
    return {
        "status": "invalid" if invalid else "recorded" if counts else "not_recorded",
        "guard_move_proposals": counts["move_proposed"],
        "guard_order_proposals": counts["guard_proposed"],
        "native_area_guard_samples": counts["area_guard_observed"],
        "watch_actors": len(watchers),
        "suppressed_soft_proposals": counts["protected_native_proposals"],
        "detector_hold_actors": len(holds),
        "visible_infiltration_signals": counts["visible_infiltration_signals"],
        "visible_infiltrators": len(contacts),
        "invalid_rows": invalid,
        "spy_kills": "not_inferred",
        "infiltration_prevented": "not_inferred",
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        print(json.dumps(summarize(f), indent=2))
