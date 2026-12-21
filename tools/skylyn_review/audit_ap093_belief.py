"""Review AP093 observation-only prediction telemetry; not a survival metric."""
import argparse
import json
from collections import Counter
from pathlib import Path

EVENTS = ("ap093_belief", "ap093_scout_replan", "ap093_scout_withdraw", "ap053_survey_wait")


def summarize(lines):
    snapshots = []
    actions = Counter()
    actors = set()
    invalid = 0
    for line in lines:
        for name in EVENTS:
            marker = "auto play: " + name + " "
            if marker not in line:
                continue
            try:
                row = json.loads(line.split(marker, 1)[1])
                if not isinstance(row, dict):
                    raise ValueError("expected event object")
                if name == "ap093_belief":
                    track, lost, cap = (row[k] for k in ("tracks", "lost", "cap"))
                    if not all(type(x) is int for x in (track, lost, cap)) or not 0 <= lost <= track <= cap == 128:
                        raise ValueError("invalid bounded memory counters")
                    snapshots.append(row)
                elif name != "ap053_survey_wait" or row.get("reason") == "fog_prediction":
                    key = (row["house"], row["actor"])
                    actors.add(key)
                    actions[name] += 1
            except (ValueError, KeyError, TypeError):
                invalid += 1
            break
    return {
        "status": "invalid" if invalid else "recorded" if snapshots or actions else "not_recorded",
        "snapshots": len(snapshots),
        "max_tracks": max((row["tracks"] for row in snapshots), default=None),
        "max_lost": max((row["lost"] for row in snapshots), default=None),
        "prediction_replans": actions["ap093_scout_replan"],
        "withdrawal_proposals": actions["ap093_scout_withdraw"],
        "fog_wait_samples": actions["ap053_survey_wait"],
        "affected_actors": len(actors),
        "invalid_rows": invalid,
        "native_withdrawal_acceptance": "not_inferred",
        "survival_effect": "not_inferred",
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        print(json.dumps(summarize(f), indent=2))
