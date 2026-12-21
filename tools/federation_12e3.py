"""Recompute one-bootstrap grant and receiver rollback evidence, not speedup."""
from __future__ import annotations

import argparse
from collections import Counter
import json
from pathlib import Path
import re

from tools.federation_12e2 import (BLOCK, MAX_ORDINAL, ascii_upper, read, require,
                                  signed, unique, unsigned)

MAX_NUMERIC = (1 << 31) - 1
GRANTS = "lane,demand,sequence_before,start_before,end_before,consumed_before,sequence_after,start_after,end_after,consumed_after,consumed_final"
ACTORS = "id,numeric_id,live,limbo,logic,display_entries,anchor_occupied,pending_delete,miner,bomb,spawn,slave,native_references"
KINDS = {"actor", "house", "superweapon", "terrain", "projectile", "animation",
         "voxel_animation", "particle_system", "particle", "spotlight", "load_overlay", "smudge"}


def verify(root: Path):
    require((root / "COMPLETE").is_file(), "incomplete receiver probe")
    manifest = {k: v["value"] for k, v in unique(
        read(root / "manifest.csv", "key,value"), lambda r: r["key"], "manifest").items()}
    required = {
        "schema": "12E3-handoff-v1", "backend": "NativeReceiverProbe",
        "stock_bootstraps": "1", "receivers": "1", "frames": "0",
        "published_migrations": "0", "match_partitioned": "false", "client": "false",
        "difficulty": "Hard", "lanes": "2", "receiver_objects": "0",
        "world_membership_published": "false", "numeric_inventory_complete": "false",
    }
    for k, v in required.items():
        require(manifest.get(k) == v, f"not a zero-turn receiver probe: {k}")
    count = lambda k: unsigned(manifest[k])
    require(count("session") > 0 and count("mode_id") in (1, 2), "invalid session")
    end = count("bootstrap_end")
    require(0 <= count("saved_prefix") <= end < MAX_NUMERIC, "invalid bootstrap fence")
    for k in ("map_hash", "rules_hash", "rules_inputs_hash", "source_hash_before",
              "source_hash_after", "receiver_hash_before", "receiver_hash_after"):
        require(bool(re.fullmatch(r"[0-9a-f]{16}", manifest[k])), f"invalid hash: {k}")
    for side in ("source", "receiver"):
        require(manifest[f"{side}_hash_before"] == manifest[f"{side}_hash_after"],
                f"{side} rollback hash differs")
    rows = unique(read(root / "grants.csv", GRANTS), lambda r: unsigned(r["lane"]), "grant")
    require(set(rows) == {0, 1}, "missing grant cohort")
    high_water = end
    for lane in sorted(rows):
        r = {k: unsigned(v) for k, v in rows[lane].items()}
        require(r["sequence_before"] == 0 and
                r["start_before"] == r["end_before"] == r["consumed_before"] == end,
                "invalid initial receipt")
        demand = r["demand"]
        require(demand == (64, 512)[lane], "unexpected diagnostic demand")
        available = MAX_NUMERIC - high_water
        require(demand <= available, "numeric exhaustion")
        size = min(max(256, demand), available)
        require(r["sequence_after"] == 1 and r["start_after"] == high_water
                and r["end_after"] == high_water + size, "overlapping or noncanonical grant")
        require(r["consumed_after"] == r["consumed_final"] == high_water,
                "zero-turn probe spent numeric IDs")
        high_water += size
    require(high_water == count("high_water"), "numeric high water differs")
    objects = unique(read(root / "objects.csv", "id,kind"), lambda r: unsigned(r["id"]), "object")
    require(len(objects) == count("source_objects"), "source registry incomplete")
    next_ordinal = count("source_next_ordinal")
    require(1 <= next_ordinal <= MAX_ORDINAL, "invalid creation cursor")
    for stable_id, row in objects.items():
        require(0 < stable_id < (1 << 53) and bool(row["kind"]), "invalid object")
        block, offset = divmod(stable_id - 1, BLOCK)
        require(block % 2 == 0 and block // 2 * BLOCK + offset + 1 < next_ordinal,
                "bootstrap object outside creation lane")
    actors = unique(read(root / "actors.csv", ACTORS), lambda r: unsigned(r["id"]), "actor")
    require(set(actors) == {i for i, row in objects.items() if row["kind"] == "EntityStore"},
            "actor registry incomplete")
    require(len(actors) == count("source_actors") == count("accepted") == count("rejected")
            and len(actors) > 0, "incomplete acceptance/rejection")
    actor_ids = []
    memberships = Counter()
    boolfields = ("live", "limbo", "logic", "anchor_occupied", "pending_delete", "miner", "bomb", "spawn", "slave")
    for row in actors.values():
        value = signed(row["numeric_id"])
        require(0 < value <= end, "actor numeric ID outside bootstrap fence")
        actor_ids.append(value)
        for k in boolfields:
            require(row[k] in ("true", "false"), f"invalid membership: {k}")
            memberships[k] += row[k] == "true"
        require(not (row["live"] == row["limbo"] == "true"), "live limbo actor")
        for k in ("display_entries", "native_references"):
            memberships[k] += unsigned(row[k])
    numeric = read(root / "numeric.csv", "kind,numeric_id")
    require(len(numeric) == count("numeric_rows"), "numeric census incomplete")
    positive = set()
    scanned_actors = []
    kinds = Counter()
    nonpositive = Counter()
    for row in numeric:
        kind = row["kind"]
        require(kind in KINDS, "unknown numeric kind")
        kinds[kind] += 1
        value = signed(row["numeric_id"]) if row["numeric_id"] else None
        if value is not None:
            require(-(1 << 31) <= value <= MAX_NUMERIC, "invalid numeric ID width")
        if value is None or value <= 0:
            require(kind != "actor", "invalid actor numeric ID")
            nonpositive[kind] += 1
        else:
            require(value <= end and value not in positive, "numeric census collision or future ID")
            positive.add(value)
            if kind == "actor":
                scanned_actors.append(value)
    require(sorted(scanned_actors) == sorted(actor_ids), "actor numeric census mismatch")
    dictionary = unique(read(root / "dictionary.csv", "index,source,receiver"),
                        lambda r: unsigned(r["index"]), "dictionary")
    require(set(dictionary) == set(range(count("dictionary_names"))), "dictionary incomplete")
    require(all(row["source"] == row["receiver"] for row in dictionary.values())
            and len({ascii_upper(row["source"]) for row in dictionary.values()}) == len(dictionary),
            "receiver dictionary mismatch")
    return {"stock_bootstraps": 1, "frames": 0, "actors": len(actors),
            "accepted": count("accepted"), "rejected": count("rejected"),
            "bootstrap_numeric_end": end, "high_water": high_water,
            "numeric_census_by_kind": dict(kinds), "numeric_sentinels_by_kind": dict(nonpositive),
            "source_memberships": dict(memberships), "dictionary_names": len(dictionary),
            "cross_owner_activation_ready": False, "performance_evidence": False}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    try:
        print(json.dumps(verify(args.directory), indent=2, sort_keys=True))
    except (ValueError, KeyError, OSError) as exc:
        parser.exit(1, f"handoff evidence rejected: {exc}\n")


if __name__ == "__main__":
    main()
