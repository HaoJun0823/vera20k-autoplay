"""AP098 quote evidence: never infer delivery or combat success."""
import argparse
from collections import Counter
import json
from pathlib import Path


def uint(row, key):
    value = row[key]
    if type(value) is not int or value < 0:
        raise ValueError(key)
    return value


def summarize(lines):
    counts = Counter()
    invalid = 0
    for line in lines:
        for marker in ("ap098_reserve_mix", "ap098_cohort_mix"):
            prefix = "auto play: " + marker + " "
            if prefix not in line:
                continue
            try:
                row = json.loads(line.split(prefix, 1)[1])
                uint(row, "tick")
                uint(row, "house")
                if marker == "ap098_reserve_mix":
                    stock = uint(row, "stock")
                    if (uint(row, "foot") + uint(row, "mobile") > stock
                            or max(uint(row, "soft"), uint(row, "hard")) > stock * 400
                            or max(uint(row, "infantry_pressure"), uint(row, "armor_pressure")) > 3):
                        raise ValueError("stock or pressure")
                    quotes = row["quotes"]
                    if not isinstance(quotes, list) or len(quotes) > 4:
                        raise ValueError("quotes")
                    for q in quotes:
                        if uint(q, "bonus") > 600 or uint(q, "score") > 4000:
                            raise ValueError("quote bounds")
                        uint(q, "type")
                        uint(q, "soft")
                        uint(q, "hard")
                    counts["reserve_reviews"] += 1
                    counts["complement_quotes"] += sum(q["bonus"] > 0 for q in quotes)
                else:
                    if not 2 <= uint(row, "members") <= 8 or uint(row, "mixed_balance") <= uint(row, "ordinary_balance"):
                        raise ValueError("cohort")
                    retained = uint(row, "retained_score")
                    accepted = row["accepted_quote"]
                    candidate = row["candidate_score"]
                    if type(accepted) is not bool or (candidate is not None and (type(candidate) is not int or candidate < 0)):
                        raise ValueError("score")
                    if accepted and (candidate is None or retained != candidate):
                        raise ValueError("accepted score")
                    if not accepted and candidate is not None and candidate >= retained:
                        raise ValueError("rejected score")
                    counts["cohort_comparisons"] += 1
                    counts["accepted_cohort_quotes"] += int(accepted)
            except (KeyError, TypeError, ValueError):
                invalid += 1
            break
    return {"status": "invalid" if invalid else "recorded" if counts else "not_recorded",
            "counts": dict(counts), "invalid_rows": invalid,
            "native_delivery": "not_inferred", "combat_effect": "not_inferred"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        print(json.dumps(summarize(f), indent=2))
