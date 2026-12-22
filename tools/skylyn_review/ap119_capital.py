"""AP119 evidence review: neutral choices, exact latency, first service and idle-line samples."""
from __future__ import annotations
import argparse
from collections import Counter
import json
from pathlib import Path

MARKERS = ("ap119_capital_quote", "ap119_production_timeline",
           "ap119_production_service", "ap119_production_unserved",
           "ap119_expansion_income", "ap119_line_sample",
           "ap119_neutral_option", "ap119_neutral_reserve", "ap069_supply")


def summarize(lines, cash_floor=5000):
    houses = {}
    invalid = 0
    for line in lines:
        for marker in MARKERS:
            prefix = "auto play: " + marker + " "
            if prefix not in line:
                continue
            try:
                row = json.loads(line.split(prefix, 1)[1])
                house, tick = row["house"], row["tick"]
                assert type(house) is int and house >= 0
                assert type(tick) is int and tick >= 0
                d = houses.setdefault(house, {
                    "counts": Counter(), "quotes": {}, "deliveries": {},
                    "service": {}, "unserved": {}, "income": [], "line_ticks": Counter(),
                    "previous_lines": {}, "waits": {}, "reserve": Counter(), "chosen": Counter(),
                })
                if marker == "ap119_capital_quote":
                    p = row["purchase"]
                    assert p not in d["quotes"]
                    assert row["selected"] is None or 0 <= row["selected"] <= tick
                    d["quotes"][p] = tick
                elif marker == "ap119_production_timeline":
                    p = row["purchase"]
                    assert p not in d["deliveries"]
                    times = [row[k] for k in ("proposed", "admitted", "executed", "delivered")]
                    assert all(type(t) is int and t >= 0 for t in times)
                    assert times == sorted(times) and times[-1] == tick
                    assert row["selected"] is None or 0 <= row["selected"] <= times[0]
                    if p in d["quotes"]:
                        assert d["quotes"][p] == times[0]
                    d["deliveries"][p] = row
                elif marker in ("ap119_production_service", "ap119_production_unserved"):
                    p = row["purchase"]
                    assert p not in d["service"] and p not in d["unserved"]
                    if p in d["deliveries"]:
                        a = d["deliveries"][p]
                        assert a["actor"] == row["actor"] and tick >= a["delivered"]
                        if marker == "ap119_production_service":
                            assert row["delivery_to_service"] == tick - a["delivered"]
                    bucket = "unserved" if marker.endswith("unserved") else "service"
                    d[bucket][p] = row
                elif marker == "ap119_expansion_income":
                    assert row["deployed"] <= tick
                    assert row["deployment_to_income"] == tick - row["deployed"]
                    d["income"].append(row)
                elif marker == "ap119_neutral_option":
                    assert row["capacity"] == row["room"] + row["installed"]
                    assert 0 < row["required"] <= row["room"]
                    assert int(row["net"]) == row["realized"] - row["activation_cost"]
                    d["chosen"][str(row["capacity"])] += 1
                elif marker == "ap119_neutral_reserve":
                    assert row["activation_cost"] >= 0 and int(row["net"]) <= 0
                    d["reserve"][str(row["capacity"])] += 1
                elif marker == "ap119_line_sample":
                    for obj in row["lines"]:
                        kind = obj["line"]
                        # Observed eligible-looking producer/idle pair, not
                        # a proof that every product was legally buildable.
                        idle = (row["production_enabled"] and row["cash"] >= cash_floor
                                and obj["producer_count"] > 0 and obj["idle"] is True
                                and not obj["pending"] and not obj["switch_pending"])
                        old = d["previous_lines"].get(kind)
                        if idle and old == (tick - 120, True):
                            d["line_ticks"][kind] += 120
                        d["previous_lines"][kind] = (tick, idle)
                elif marker == "ap069_supply":
                    if "observed_status_ticks" not in row:
                        continue
                    age = row["observed_status_ticks"]
                    assert type(age) is int and age >= 0
                    key = row["status"]
                    d["waits"][key] = max(age, d["waits"].get(key, 0))
                d["counts"][marker] += 1
            except (AssertionError, KeyError, TypeError, ValueError):
                invalid += 1
            break
    result = {}
    for house, d in sorted(houses.items()):
        result[str(house)] = {
            "counts": dict(d["counts"]),
            "delivery_timelines": list(d["deliveries"].values()),
            "first_service": list(d["service"].values()),
            "censored": list(d["unserved"].values()),
            "delivered_without_observed_terminal": sorted(set(d["deliveries"]) - set(d["service"]) - set(d["unserved"])),
            "quoted_without_delivery": sorted(set(d["quotes"]) - set(d["deliveries"])),
            "expansion_income": d["income"],
            "high_cash_sampled_idle_line_ticks": dict(d["line_ticks"]),
            "max_contiguous_observed_status_ticks": d["waits"],
            "neutral_chosen_capacity": dict(d["chosen"]),
            "neutral_reserved_capacity": dict(d["reserve"]),
        }
    return {"status": "INVALID" if invalid else "OBSERVED" if result else "NOT_RECORDED",
            "invalid_rows": invalid, "cash_floor": cash_floor, "houses": result,
            "note": "Sampled witnesses, not exact revenue attribution, damage, successful orders or proven build eligibility. Unfinished chains remain censored."}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--cash-floor", type=int, default=5000)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        print(json.dumps(summarize(f, args.cash_floor), indent=2))


if __name__ == "__main__":
    main()
