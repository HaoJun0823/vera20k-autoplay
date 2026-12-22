"""AP118 quote/entry review; never infer production, placement or combat success."""
from __future__ import annotations
import argparse
from collections import Counter
import json
from pathlib import Path

MARKERS = ("ap118_time_investment", "ap118_expansion_time", "ap118_expansion_bay",
           "ap118_expansion_hold", "ap118_garrison_capacity", "ap118_garrison_entry",
           "ap118_pressure_window", "ap081_garrison_installed", "ap109_capacity_muster")

def summarize(lines):
    houses = {}
    invalid = 0
    for line in lines:
        for marker in MARKERS:
            prefix = "auto play: " + marker + " "
            if prefix not in line:
                continue
            try:
                row = json.loads(line.split(prefix, 1)[1])
                house = row["house"]
                assert type(house) is int and house >= 0
                data = houses.setdefault(house, {"counts": Counter(), "native_installed": set(),
                                                  "capacity": Counter(), "tech_roots": set(), "plots": set()})
                if marker in ("ap118_garrison_capacity", "ap118_garrison_entry"):
                    cap, room, installed = (row[k] for k in ("capacity","room","installed"))
                    n = row["required"] if marker.endswith("capacity") else row["members"]
                    assert all(type(v) is int and v >= 0 for v in (cap, room, installed, n))
                    assert cap == room+installed and 0 < n <= room
                    if marker.endswith("entry"):
                        assert row["standing"] + row["proposed"] == n <= row["planned"]
                    else:
                        data["capacity"][cap] += 1
                elif marker == "ap118_time_investment":
                    assert row["conditional"] is True and 0 < row["first_effect"] < row["horizon"]
                    assert row["conditional_cycles"] >= 2 and 0 < row["chain_cost"] <= row["free"]
                    data["tech_roots"].add(row["root"])
                elif marker == "ap118_expansion_time":
                    assert row["conditional"] is True and row["follow_cost"] > 0 and row["follow_ticks"] > 0
                    assert row["cash"] >= row["follow_cost"]+row["ordinary_reserve"]
                    data["plots"].add(tuple(row["site"]))
                elif marker == "ap081_garrison_installed":
                    assert row["native_occupant"] is True
                    data["native_installed"].add((row["site"],row["actor"]))
                elif marker == "ap118_expansion_bay":
                    assert row["event"] == "placement_proposed"
                elif marker == "ap118_expansion_hold":
                    assert row["hold"] > 0 and (row["maker"] or row["unserved_yard"])
                elif marker == "ap118_pressure_window":
                    assert row["kind"] in ("Assist","Economy")
                data["counts"][marker] += 1
            except (AssertionError, ValueError, TypeError, KeyError):
                invalid += 1
            break
    return {"status":"INVALID" if invalid else "OBSERVED" if houses else "NOT_RECORDED",
            "invalid_rows":invalid,
            "houses":{str(h):{"counts":dict(d["counts"]), "capacity_choices":dict(d["capacity"]),
                              "native_installed_members":len(d["native_installed"]),
                              "distinct_tech_roots_quoted":len(d["tech_roots"]),
                              "distinct_expansion_sites_quoted":len(d["plots"])}
                      for h,d in sorted(houses.items())},
            "note":"Quotes/proposals are not native receipts. Check exact L2 delivery, occupancy, refinery placement, native fire and replay."}
def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log",type=Path)
    args=parser.parse_args()
    with args.log.open(encoding="utf-8",errors="replace") as f:
        print(json.dumps(summarize(f),indent=2))
if __name__=="__main__":
    main()
