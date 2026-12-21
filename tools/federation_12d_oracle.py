#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Validate/compare NativeStock oracle evidence; never a performance score.

A failing run is not silently dropped. Compare every recorded native owner
hash, initial/final identities, loaded registries, and receipt sequences.
Native-to-regional equivalence needs future global-ID and owner normalization.
"""
from __future__ import annotations

import argparse
import csv
from dataclasses import dataclass
from pathlib import Path
import re
import sys

SCHEMA = "12D-native-v1"
HASH = re.compile(r"[0-9a-f]{16}")
# Native world_hash.rs, 41 retained owners plus interner. Schema drift must
# trigger review, not permit a smaller subset to pass as full evidence.
NATIVE_OWNERS = ("clocks houses entities raw_occupation cell_memberships hidden_occupation "
                 "air_slots base_reservations navigation_history trigger_globals trigger_locals "
                 "trigger_definitions trigger_live team_script_vm fog_alliances power planning "
                 "projectiles scenario_rng mapgen_rng native_unique_ids tech_levels playfield "
                 "object_order game_options bridges terrain_cells burrowing map_objects effects "
                 "super_weapons shared_cell_dummy scenario_identity anims particles type_identities "
                 "object_lifecycle ext_modules batching production terminal_score interner").split()
FILES = {
    "catalog.csv": "registry,index,name,category,locomotor,regional_support",
    "houses.csv": "index,house,local,human,ai_profile,difficulty_index",
    "objects-start.csv": "id,house,type,rx,ry,z",
    "objects-end.csv": "id,house,type,rx,ry,z",
    "hash-owners.csv": "frame,tick,objects,owner,digest",
    "identity-deltas.csv": "frame,previous,added,removed,current",
    "terminal-hash-owners.csv": "frame,tick,objects,owner,digest",
    "receipts.csv": "sequence,frame,disposition",
}
MANIFEST = set(("schema backend mode mode_id compatibility map map_hash rules_hash rules_inputs_hash "
                "allies_allowed rule_policy difficulty seed computers requested_frames tick_ms interval "
                "paced committed_frames final_tick final_hash stop_reason workers probe_actor terminal_scope terminal_tick terminal_objects").split())


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def read_csv(dir: Path, name: str, header: str) -> list[dict[str, str]]:
    with (dir / name).open(newline="", encoding="utf-8") as file:
        reader = csv.DictReader(file, strict=True)
        require(reader.fieldnames == header.split(","), f"{name}: unexpected header")
        rows = list(reader)
    require(all(None not in row and None not in row.values() for row in rows), f"{name}: malformed row")
    return rows


def number(raw: str, label: str) -> int:
    require(raw.isascii() and raw.isdecimal(), f"{label}: invalid unsigned integer {raw!r}")
    return int(raw)


@dataclass
class Evidence:
    root: Path
    manifest: dict[str, str]
    tables: dict[str, list[dict[str, str]]]


def read_evidence(root: Path, *, allow_early_end: bool = False) -> Evidence:
    require((root / "COMPLETE").read_text(encoding="utf-8").strip() == SCHEMA,
            "missing/invalid completion marker")
    manifest_rows = read_csv(root, "manifest.csv", "key,value")
    m = {r["key"]: r["value"] for r in manifest_rows}
    require(set(m) == MANIFEST and len(m) == len(manifest_rows), "invalid/duplicate manifest fields")
    require((m["schema"], m["backend"], m["compatibility"]) ==
            (SCHEMA, "NativeStock", "Retail"), "not native-stock oracle")
    modes = {"1":"Battle", "2":"FreeForAll"}
    require(modes.get(m["mode_id"]) == m["mode"], "invalid native stock solo mode")
    for key in ("map_hash", "rules_hash", "rules_inputs_hash", "final_hash"):
        require(bool(HASH.fullmatch(m[key])), f"invalid {key}")
    for key in ("allies_allowed", "paced"):
        require(m[key] in {"true", "false"}, f"invalid {key}")
    require(m["difficulty"] == "Hard", "not Original Hard AI")
    for key in ("computers", "workers", "requested_frames", "tick_ms", "interval"):
        require(number(m[key], key) > 0, f"{key} must be positive")
    number(m["seed"], "seed")
    frames = number(m["committed_frames"], "committed_frames")
    requested = int(m["requested_frames"])
    interval = int(m["interval"])
    require(0 <= frames <= requested <= 1_000_000, "invalid frame limit")
    require(m["stop_reason"] in {"Limit", "MatchEnded", "Requested"}, "unexpected stop reason")
    require((m["stop_reason"] != "Limit" or frames == requested)
            and (m["stop_reason"] != "MatchEnded" or frames < requested), "stop reason/frame mismatch")
    if not allow_early_end:
        require(m["stop_reason"] == "Limit", "incomplete frame budget (explicitly allow early end to compare)")
    tables = {name: read_csv(root, name, header) for name, header in FILES.items()}
    catalog = tables["catalog.csv"]
    grouped: dict[str, list[int]] = {}
    names: set[tuple[str, str]] = set()
    for row in catalog:
        key = (row["registry"], row["name"])
        require(bool(row["name"]) and key not in names, f"duplicate/empty registry name: {key}")
        names.add(key)
        require(row["regional_support"] == "unverified", "unexpected migration coverage claim")
        grouped.setdefault(row["registry"], []).append(number(row["index"], "catalog index"))
    require(set(grouped) == {"object", "weapon", "warhead", "projectile", "superweapon"},
            "catalog missing a registry")
    for registry, indices in grouped.items():
        require(indices == list(range(len(indices))), f"{registry}: noncanonical order")
    houses = tables["houses.csv"]
    require([number(r["index"], "house index") for r in houses] == list(range(len(houses))),
            "noncanonical house order")
    require(len({r["house"] for r in houses}) == len(houses), "duplicate house")
    require(sum(r["local"] == "true" for r in houses) == 1 and
            all(r["local"] in {"true", "false"} for r in houses), "invalid local seat")
    by_house = {r["house"]: r for r in houses}
    for i in range(1, int(m["computers"]) + 1):
        r = by_house.get(f"Computer{i}", {})
        require((r.get("human"), r.get("local"), r.get("ai_profile"), r.get("difficulty_index"))
                == ("false", "false", "Original", "0"), f"Computer{i}: incorrect actual AI controller")
    ids: dict[str, list[int]] = {}
    for name in ("objects-start.csv", "objects-end.csv"):
        rows = tables[name]
        ids[name] = [number(r["id"], "entity id") for r in rows]
        require(ids[name] == sorted(set(ids[name])) and all(ids[name]), f"{name}: duplicate or unordered IDs")
        for r in rows:
            for key in ("rx", "ry", "z"):
                number(r[key], key)
            require(bool(r["house"] and r["type"]), f"{name}: missing house/type")

    expected_frames = list(range(0, frames + 1, interval))
    boundary = m["stop_reason"] != "MatchEnded"
    require(m["terminal_scope"] == ("committed_boundary" if boundary else "post_native_no_commit"),
            "incorrect terminal state scope")
    if boundary and expected_frames[-1] != frames:
        expected_frames.append(frames)
    hashes: dict[int, list[dict[str, str]]] = {}
    for row in tables["hash-owners.csv"]:
        frame = number(row["frame"], "hash frame")
        require(bool(HASH.fullmatch(row["digest"])), f"invalid owner digest at {frame}")
        hashes.setdefault(frame, []).append(row)
    require(list(hashes) == expected_frames, "missing/extra/unordered sample boundaries")
    owner_names = [r["owner"] for r in hashes[0]]
    require(owner_names == NATIVE_OWNERS, "missing, reordered or changed native owner schema")
    boot_tick = number(hashes[0][0]["tick"], "boot tick")
    counts = {}
    for frame, rows in hashes.items():
        require([r["owner"] for r in rows] == owner_names, f"owner list changed at {frame}")
        require(all(number(r["tick"], "tick") == boot_tick + frame for r in rows),
                f"native tick mismatch at {frame}")
        count = number(rows[0]["objects"], "objects")
        require(all(number(r["objects"], "objects") == count for r in rows),
                f"object count mismatch at {frame}")
        counts[frame] = count
    require(int(m["final_tick"]) == boot_tick + frames, "final tick mismatch")
    require(counts[0] == len(ids["objects-start.csv"]), "initial identity count mismatch")
    terminal = tables["terminal-hash-owners.csv"]
    require([r["owner"] for r in terminal] == NATIVE_OWNERS, "terminal owner schema mismatch")
    terminal_tick = number(m["terminal_tick"], "terminal tick")
    terminal_objects = number(m["terminal_objects"], "terminal objects")
    require(terminal_objects == len(ids["objects-end.csv"]), "terminal identity count mismatch")
    require(all(number(r["frame"], "terminal frame") == frames
                and number(r["tick"], "terminal tick") == terminal_tick
                and number(r["objects"], "terminal objects") == terminal_objects
                and HASH.fullmatch(r["digest"]) for r in terminal), "terminal evidence mismatch")
    if boundary:
        require(terminal_tick == int(m["final_tick"]) and terminal == hashes[frames],
                "terminal state differs from last committed boundary")
    deltas = tables["identity-deltas.csv"]
    require([number(r["frame"], "delta frame") for r in deltas] == expected_frames,
            "delta samples mismatch")
    previous = 0
    for row in deltas:
        prev, added, removed, current = (number(row[k], k) for k in ("previous", "added", "removed", "current"))
        frame = int(row["frame"])
        require(prev == previous and removed <= prev and prev + added - removed == current
                and current == counts[frame], f"identity conservation failed at {frame}")
        previous = current
    receipts = tables["receipts.csv"]
    seqs = [number(r["sequence"], "sequence") for r in receipts]
    require(seqs == list(range(1, len(seqs) + 1)), "receipt sequence gap or duplicate")
    for row in receipts:
        frame = number(row["frame"], "receipt frame")
        require(2 <= frame <= requested, "invalid reserved frame")
        require(row["disposition"] in {"NativeQueued", "NativeRefused", "NotCommitted"},
                "invalid receipt disposition")
        require((row["disposition"] == "NotCommitted") == (frame > frames),
                "receipt committed beyond owner frontier")
    if m["probe_actor"] != "none":
        actor = number(m["probe_actor"], "probe actor")
        require(actor in ids["objects-start.csv"], "probe actor absent at boot")
        require(len(receipts) == 1 and receipts[0]["frame"] == "2", "missing probe receipt")
        if frames >= 2:
            require(receipts[0]["disposition"] == "NativeQueued", "native probe was refused")
    else:
        require(not receipts, "CLI oracle has unexpected commands without probe")
    return Evidence(root, m, tables)


def compare(left: Evidence, right: Evidence) -> None:
    # Worker count is the only intentionally variable configuration.
    for k in sorted(MANIFEST - {"workers", "final_hash"}):
        require(left.manifest[k] == right.manifest[k],
                f"manifest mismatch: {k}: {left.manifest[k]!r} != {right.manifest[k]!r}")
    for name in FILES:
        a, b = left.tables[name], right.tables[name]
        require(len(a) == len(b), f"{name}: row count differs")
        for index, (x, y) in enumerate(zip(a, b), 2):
            if x != y:
                raise ValueError(f"{name}:{index}: mismatch {x!r} != {y!r}")
    require(left.manifest["final_hash"] == right.manifest["final_hash"], "native final hash mismatch")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directories", type=Path, nargs="+")
    parser.add_argument("--allow-early-end", action="store_true")
    args = parser.parse_args()
    try:
        evidence = [read_evidence(d, allow_early_end=args.allow_early_end) for d in args.directories]
        for run in evidence[1:]:
            compare(evidence[0], run)
        print(f"PASS: {len(evidence)} native oracle run(s), {evidence[0].manifest['committed_frames']} "
              "committed frames; sampled native state and recorded evidence agree")
        print("No regional gameplay equivalence or performance claim.")
        return 0
    except (OSError, ValueError, csv.Error) as exc:
        print(f"FAIL: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
