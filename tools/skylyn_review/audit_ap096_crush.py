"""AP096 collision advice and observed native short-leg audit."""
import argparse
from collections import Counter
import json
from pathlib import Path

EVENTS = {"escape_proposed", "reload_step_proposed", "native_escape_observed",
          "no_legal_escape", "soft_order_veto"}


def cell(value):
    if not isinstance(value, list) or len(value) != 2 or any(type(x) is not int or not 0 <= x <= 65535 for x in value):
        raise ValueError("invalid cell")
    return value


def summarize(lines):
    counts, actors = Counter(), set()
    invalid = 0
    for line in lines:
        marker = "auto play: ap096_crush "
        if marker not in line:
            continue
        try:
            row = json.loads(line.split(marker, 1)[1])
            event, house, actor = row["event"], row["house"], row["actor"]
            if event not in EVENTS or type(house) is not int or type(actor) is not int:
                raise ValueError("invalid event or ID")
            if event != "soft_order_veto":
                at = cell(row["cell"])
                if type(row["hazards"]) is not int or not 1 <= row["hazards"] <= 32:
                    raise ValueError("invalid hazard count")
                if event != "no_legal_escape":
                    post = cell(row["post"])
                    distance = max(abs(a-b) for a, b in zip(at, post))
                    if not 1 <= distance <= (1 if event == "reload_step_proposed" else 2):
                        raise ValueError("invalid leg")
                if event == "reload_step_proposed" and (type(row["remaining"]) is not int or row["remaining"] <= 0):
                    raise ValueError("no observed reload")
            actors.add((house, actor))
            counts[event] += 1
        except (KeyError, TypeError, ValueError):
            invalid += 1
    return {"status": "invalid" if invalid else "recorded" if counts else "not_recorded",
            "events": {name: counts[name] for name in sorted(EVENTS)},
            "actors": len(actors), "invalid_rows": invalid,
            "crush_deaths_prevented": "not_inferred", "shots_landed": "not_inferred"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        print(json.dumps(summarize(f), indent=2))
