"""AP120 evidence: separate advisory stock, movement, native proposal and ownership."""
from __future__ import annotations
import argparse
from collections import Counter
import json
from pathlib import Path

MARKERS = ("ap120_capture_plan", "ap120_capture_approach", "ap120_capture_ownership")


def identifier(value):
    return type(value) is int and value >= 0


def summarize(lines):
    houses = {}
    invalid = 0
    for line in lines:
        for marker in MARKERS:
            prefix = f"auto play: {marker} "
            if prefix not in line:
                continue
            try:
                r = json.loads(line.split(prefix, 1)[1])
                assert identifier(r["tick"]) and identifier(r["house"])
                d = houses.setdefault(r["house"], {
                    "events": Counter(), "opening_authored_sites": set(),
                    "opening_assigned_actors": set(), "owned_sites": set(),
                    "engineer_claim_sites": set(), "first_proposals": {},
                    "first_owned": {}, "max_simultaneous_distinct_assignments": 0,
                })
                if marker == MARKERS[0]:
                    assignments = r["assignments"]
                    sites = [a["site"] for a in assignments]
                    actors = [a["actor"] for a in assignments]
                    assert all(map(identifier, sites + actors))
                    assert len(set(sites)) == len(sites) and len(set(actors)) == len(actors)
                    projects = {p["site"]: p for p in r["projects"]}
                    assert len(projects) == len(r["projects"])
                    assert set(sites).issubset(projects)
                    assert not set(sites).intersection(r["incoming"])
                    qualified = {a["site"] for a in assignments if a["qualified"] is True}
                    for p in projects.values():
                        assert p["stock_hint"] == int(p["site"] in qualified)
                        assert p["max_new"] in (0, 1)
                    d["max_simultaneous_distinct_assignments"] = max(
                        d["max_simultaneous_distinct_assignments"], len(sites))
                    if r["opening"]:
                        d["opening_authored_sites"].update(
                            a["site"] for a in assignments if a["authored"])
                        d["opening_assigned_actors"].update(actors)
                    d["events"]["advisory_plan"] += 1
                elif marker == MARKERS[1]:
                    assert identifier(r["actor"]) and identifier(r["site"])
                    event = r["event"]
                    assert event in ("coordinate_move", "stage_reached", "native_capture_proposed")
                    if event == "native_capture_proposed":
                        assert all(r[k] is True for k in ("visible", "native_legal", "site_safe", "approach_safe"))
                        d["first_proposals"].setdefault(r["site"], r["tick"])
                    else:
                        assert len(r["post"]) == 2 and all(map(identifier, r["post"]))
                        if event == "stage_reached":
                            assert r["authored"] is True
                    d["events"][event] += 1
                else:
                    assert identifier(r["site"]) and r["owned"] is True
                    d["owned_sites"].add(r["site"])
                    d["first_owned"].setdefault(r["site"], r["tick"])
                    if r["engineer_claim"] is True:
                        d["engineer_claim_sites"].add(r["site"])
                    d["events"]["ownership_observed"] += 1
            except (AssertionError, KeyError, TypeError, ValueError, AttributeError):
                invalid += 1
    for d in houses.values():
        d["proposal_to_owned_ticks"] = {
            site: tick-d["first_proposals"][site] for site, tick in d["first_owned"].items()
            if site in d["first_proposals"] and tick >= d["first_proposals"][site]
        }
        for key, value in list(d.items()):
            if isinstance(value, set):
                d[key] = sorted(value)
    return {"status": "INVALID" if invalid else "RECORDED" if houses else "NOT_RECORDED",
            "invalid_rows": invalid, "houses": houses}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        report = summarize(f)
    output = json.dumps(report, indent=2, ensure_ascii=False)
    if args.report:
        args.report.write_text(output+"\n", encoding="utf-8")
    print(output)
    return int(report["status"] == "INVALID")


if __name__ == "__main__":
    raise SystemExit(main())
