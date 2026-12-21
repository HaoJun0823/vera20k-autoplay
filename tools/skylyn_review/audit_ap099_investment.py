"""Audit capacity and branch-defense quotes, not native receipts or installed coverage."""
import argparse
from collections import Counter
import json
from pathlib import Path


def uint(row, key):
    value = row[key]
    if type(value) is not int or value < 0:
        raise ValueError(key)
    return value


def boolean(row, key):
    value = row[key]
    if type(value) is not bool:
        raise ValueError(key)
    return value


def summarize(lines):
    counts = Counter()
    invalid = 0
    for line in lines:
        for marker in ("ap099_capacity", "ap099_branch_offer", "ap099_branch_queue", "ap099_branch_fallback"):
            prefix = "auto play: " + marker + " "
            if prefix not in line:
                continue
            try:
                row = json.loads(line.split(prefix, 1)[1])
                uint(row, "tick")
                uint(row, "house")
                if marker == "ap099_capacity":
                    for name in ("infantry", "vehicle"):
                        n = uint(row, name + "_owned")
                        work = row[name + "_work"]
                        if not isinstance(work, list) or len(work) != 3 or any(type(x) is not int or x < 0 for x in work):
                            raise ValueError("work")
                        elapsed, busy, progress = work
                        if busy > elapsed:
                            raise ValueError("busy")
                        if boolean(row, name + "_offer"):
                            if n != 1 or elapsed < 600 or busy * 100 < elapsed * 85 or progress < 4:
                                raise ValueError("capacity")
                            if type(row["income"]) is not int or row["income"] <= 0:
                                raise ValueError("income")
                            counts[name + "_offers"] += 1
                    counts["capacity_samples"] += 1
                else:
                    uint(row, "asset")
                    air = boolean(row, "air")
                    if marker == "ap099_branch_offer":
                        boolean(row, "threat")
                        if uint(row, "free") < 1800 or not 1 <= len(row["quotes"]) <= 3:
                            raise ValueError("quote")
                        counts["air_offers" if air else "ground_offers"] += 1
                    elif marker == "ap099_branch_queue":
                        if uint(row, "price") == 0:
                            raise ValueError("price")
                        uint(row, "type")
                        uint(row, "purchase")
                        counts["queue_proposals"] += 1
                    else:
                        uint(row, "attempt")
                        counts["paid_fallbacks"] += 1
            except (KeyError, TypeError, ValueError):
                invalid += 1
            break
    return {"status": "invalid" if invalid else "recorded" if counts else "not_recorded",
            "counts": dict(counts), "invalid_rows": invalid,
            "native_admission": "not_inferred", "installed_coverage": "not_inferred"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        print(json.dumps(summarize(f), indent=2))
