"""Review garrison choice, native-entry proposals, actual installation and release."""
import argparse
from collections import Counter
import json
from pathlib import Path

MARKERS = ("ap097_garrison_choice", "ap097_garrison_entry", "ap081_garrison_installed",
           "ap097_garrison_release")


def uint(row, key):
    value = row[key]
    if type(value) is not int or value < 0:
        raise ValueError(key)
    return value


def mode_check(row, count):
    mode, contact, installed = row["mode"], uint(row, "contacts"), uint(row, "installed")
    if "capacity" in row:
        cap, room = uint(row, "capacity"), uint(row, "room")
        if cap != installed + room or not 1 <= count <= room:
            raise ValueError("native capacity")
        if mode in ("QuietSingle", "QuietBatch") and contact == 0:
            if mode == "QuietSingle" and count != 1:
                raise ValueError("quiet single")
            return mode
        if mode == "Cohort" and contact > 0 and installed + count >= min(3, cap):
            return mode
        raise ValueError("entry policy")
    if mode == "QuietSingle" and count == 1 and contact == 0:
        return mode
    if mode == "Cohort" and contact > 0 and 1 <= count <= 4 and installed + count >= 3:
        return mode
    raise ValueError("entry policy")


def summarize(lines):
    counts, sites, installed = Counter(), set(), set()
    invalid = 0
    for line in lines:
        for marker in MARKERS:
            prefix = "auto play: " + marker + " "
            if prefix not in line:
                continue
            try:
                row = json.loads(line.split(prefix, 1)[1])
                house, site = uint(row, "house"), uint(row, "site")
                if marker == "ap097_garrison_choice":
                    mode = mode_check(row, uint(row, "required"))
                    counts["choice_" + mode] += 1
                    if uint(row, "traffic") >= 2:
                        counts["traffic_choices"] += 1
                    sites.add((house, site))
                elif marker == "ap097_garrison_entry":
                    n = uint(row, "members")
                    mode = mode_check(row, n)
                    proposed, standing = uint(row, "proposed"), uint(row, "standing")
                    if proposed + standing != n or uint(row, "mobile_after") < 2:
                        raise ValueError("member or reserve")
                    counts["entry_" + mode] += 1
                    counts["capture_proposals"] += proposed
                    counts["native_standing_members"] += standing
                elif marker == "ap081_garrison_installed":
                    if row["native_occupant"] is not True:
                        raise ValueError("not native")
                    installed.add((house, site, uint(row, "actor")))
                    counts["installation_observations"] += 1
                else:
                    if row["event"] != "unload_proposed" or uint(row, "occupants") == 0 or uint(row, "age") < 900 or row["recent_contact"] is not False:
                        raise ValueError("release policy")
                    counts["unload_proposals"] += 1
            except (KeyError, TypeError, ValueError):
                invalid += 1
            break
    return {"status": "invalid" if invalid else "recorded" if counts else "not_recorded",
            "counts": dict(counts), "nominated_sites": len(sites),
            "observed_installed_members": len(installed), "invalid_rows": invalid,
            "unload_success": "not_inferred", "combat_effect": "not_inferred"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    with args.log.open(encoding="utf-8", errors="replace") as f:
        print(json.dumps(summarize(f), indent=2))
