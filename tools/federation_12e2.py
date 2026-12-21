"""Recompute creation-lane evidence, not partition gameplay or timing evidence."""
from __future__ import annotations

import argparse
import csv
import json
from pathlib import Path
import re

BLOCK = 256
MAX_ORDINAL = (1 << 43) - 1
STREAMS = {"scenario", "main", "mapgen"}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def lane_id(owner, lanes, ordinal):
    require(1 <= lanes <= 1024 and 0 <= owner < lanes, "invalid creation lane")
    require(1 <= ordinal < MAX_ORDINAL, "creation ordinal exhausted")
    n = ordinal - 1
    return (n // BLOCK * lanes + owner) * BLOCK + n % BLOCK + 1


def read(path, columns):
    with path.open(newline="", encoding="utf-8") as f:
        reader = csv.DictReader(f)
        require(reader.fieldnames == columns.split(","), f"{path.name}: unexpected columns")
        rows = list(reader)
    require(all(None not in row and None not in row.values() for row in rows),
            f"{path.name}: malformed CSV row")
    return rows


def unique(rows, key, label):
    out = {}
    for row in rows:
        index = key(row)
        require(index not in out, f"{label}: duplicate {index}")
        out[index] = row
    return out


def unsigned(value):
    require(bool(re.fullmatch(r"[0-9]+", value)), f"invalid unsigned value: {value}")
    return int(value)


def signed(value):
    require(bool(re.fullmatch(r"-?[0-9]+", value)), f"invalid integer: {value}")
    return int(value)


def ascii_upper(value):
    return value.translate(str.maketrans("abcdefghijklmnopqrstuvwxyz", "ABCDEFGHIJKLMNOPQRSTUVWXYZ"))


def dictionary(rows):
    keyed = unique(rows, lambda r: unsigned(r["index"]), "dictionary")
    require(set(keyed) == set(range(len(keyed))), "dictionary has missing handle")
    names = [keyed[i]["name"] for i in range(len(keyed))]
    require(len(set(map(ascii_upper, names))) == len(names), "duplicate normalized dictionary name")
    return names


def frame_rows(root, label, name, columns, frames):
    rows = read(root / f"{label}-{name}.csv", "frame," + columns)
    groups = {i: [] for i in frames}
    for row in rows:
        n = unsigned(row.pop("frame"))
        require(n in groups, f"{label}-{name}: unexpected frame {n}")
        groups[n].append(row)
    return groups


def native_owner(rect, row):
    x0, y0, x1, y1 = rect
    # Use the real engine's native coordinate projection, not a reconstructed
    # approximation of its fixed-point rounding or height normalization.
    x = signed(row["world_x"]) // 256
    y = signed(row["world_y"]) // 256
    require(x0 <= x < x1 and y0 <= y < y1, "live actor outside native extent")
    return int(x >= x0 + (x1 - x0) // 2)


def load_samples(root, label, owner, manifest, names, frames):
    lanes = unsigned(manifest["lanes"])
    rect = [signed(manifest[k]) for k in ("x0", "y0", "x1", "y1")]
    require(rect[0] >= 0 and rect[1] >= 0 and rect[2]-rect[0] >= 2
            and rect[3] > rect[1] and max(rect[2:]) <= 65536, "invalid native extent")
    tables = {name: frame_rows(root, label, name, cols, frames) for name, cols in (
        ("summary", "tick,next_ordinal,objects,actors,native_numeric_cursor"),
        ("objects", "stable_id,ordinal,registry"),
        ("actors", "ordinal,native_numeric_id,house,type,category,rx,ry,level,sub_x,sub_y,exact_z,world_x,world_y,world_z,health,limbo,live_on_map,anchor_owner"),
        ("houses", "index,name"),
        ("dictionary", "index,name"),
        ("rng", "stream,disabled,index_a,index_b,words"),
    )}
    out = {}
    for frame in frames:
        require(len(tables["summary"][frame]) == 1, f"{label}: missing/duplicate summary")
        summary = tables["summary"][frame][0]
        next_ordinal = unsigned(summary["next_ordinal"])
        require(1 <= next_ordinal <= MAX_ORDINAL, "invalid next creation ordinal")
        ids = unique(tables["objects"][frame], lambda r: unsigned(r["stable_id"]), "stable IDs")
        by_ordinal = unique(ids.values(), lambda r: unsigned(r["ordinal"]), "creation ordinals")
        for native_id, row in ids.items():
            n = unsigned(row["ordinal"])
            require(0 < n < next_ordinal, f"{label}: unissued creation ordinal")
            expected = n if owner is None else lane_id(owner, lanes, n)
            require(expected == native_id, f"{label}: stable ID outside creation lane")
            require(bool(row["registry"]), "empty native registry")
        require(len(ids) == unsigned(summary["objects"]), f"{label}: incomplete object inventory")
        actors = unique(tables["actors"][frame], lambda r: unsigned(r["ordinal"]), "actors")
        entity_ordinals = {n for n, row in by_ordinal.items() if row["registry"] == "EntityStore"}
        require(set(actors) == entity_ordinals and len(actors) == unsigned(summary["actors"]),
                f"{label}: incomplete native actor inventory")
        local_dictionary = dictionary(tables["dictionary"][frame])
        if owner is None:
            require(local_dictionary == names[:len(local_dictionary)], "control dictionary prefix differs")
        else:
            require(local_dictionary == names, f"{label}: actual dictionary differs")
        houses = unique(tables["houses"][frame], lambda r: unsigned(r["index"]), "House handles")
        for index, row in houses.items():
            require(index < len(local_dictionary) and local_dictionary[index] == row["name"],
                    f"{label}: House handle has wrong dictionary binding")
        for row in actors.values():
            require(row["limbo"] in ("true", "false") and row["live_on_map"] in ("true", "false"),
                    "invalid actor lifecycle flags")
            require(row["house"] in local_dictionary and row["type"] in local_dictionary,
                    "actor name absent from native dictionary")
            for k in ("native_numeric_id", "sub_x", "sub_y", "world_x", "world_y", "world_z", "health"):
                require(-(1<<31) <= signed(row[k]) < 1<<31, f"invalid {k}")
            for k in ("rx", "ry", "level"):
                require(unsigned(row[k]) <= (255 if k == "level" else 65535), f"invalid {k}")
            if row["exact_z"]:
                require(-(1<<31) <= signed(row["exact_z"]) < 1<<31, "invalid z")
            if row["live_on_map"] == "true":
                require(unsigned(row["anchor_owner"]) == native_owner(rect, row), "incorrect world anchor owner")
            else:
                require(row["anchor_owner"] == "", "limbo/off-map actor has pose-derived owner")
        rng = unique(tables["rng"][frame], lambda r: r["stream"], "RNG streams")
        require(set(rng) == STREAMS, "missing native RNG stream")
        for row in rng.values():
            require(unsigned(row["disabled"]) <= 255 and
                    all(0 <= signed(row[k]) < 250 for k in ("index_a", "index_b")) and
                    bool(re.fullmatch(r"[0-9a-f]{2000}", row["words"])), "incomplete/invalid native RNG state")
        require(unsigned(summary["native_numeric_cursor"]) < 1<<32, "invalid numeric cursor")
        out[frame] = (summary, ids, {n: row["registry"] for n,row in by_ordinal.items()},
                      actors, tables["houses"][frame], rng, local_dictionary)
    for f in frames:
        require(unsigned(out[f][0]["tick"]) == unsigned(out[0][0]["tick"]) + f,
                f"{label}: committed tick mismatch")
    return out


def verify(root: Path):
    require((root/"COMPLETE").is_file(), "incomplete native namespace probe")
    manifest = {k:r["value"] for k,r in unique(read(root/"manifest.csv","key,value"),
                                                lambda r:r["key"],"manifest").items()}
    required = {"schema":"12E2-namespace-v1","backend":"NamespaceProbe","match_partitioned":"false",
                "client":"false","difficulty":"Hard","native_numeric_namespace_shared":"false",
                "lanes":"2","block":str(BLOCK)}
    require(all(manifest.get(k)==v for k,v in required.items()), "not an isolated namespace correctness probe")
    require(manifest.get("mode_id") in ("1","2"), "unexpected native mode")
    require(all(re.fullmatch(r"[0-9a-f]{16}", manifest.get(k,""))
                for k in ("map_hash","rules_hash","rules_inputs_hash")), "missing stock content identity")
    limit = unsigned(manifest["frames"])
    require(limit <= 900 and unsigned(manifest["tick_ms"]) > 0, "invalid probe frame limit")
    frames = (0,limit) if limit else (0,)
    names = dictionary(read(root/"dictionary.csv", "index,name"))
    require(len(names)==unsigned(manifest["names"]), "incomplete shared dictionary")
    control = load_samples(root,"control",None,manifest,names,frames)
    require(control[frames[-1]][-1]==names, "dictionary not discovered from control")
    lanes = [load_samples(root,f"lane-{n}",n,manifest,names,frames) for n in range(2)]
    comparison = unique(read(root/"comparison.csv","frame,unique_stable_ids,duplicate_native_numeric_values"),
                        lambda r:unsigned(r["frame"]),"comparison")
    require(set(comparison)==set(frames), "incomplete comparison checkpoints")
    result = {}
    for f in frames:
        stock=control[f]
        used=set()
        numeric=set()
        collisions=0
        for lane in lanes:
            actual=lane[f]
            require(actual[0]==stock[0], "native summary differs from control")
            require(actual[2]==stock[2], "native registry/ordinal differs from control")
            require(actual[3]==stock[3], "native entity projection differs from control")
            require(actual[4]==stock[4], "native House order differs from control")
            require(actual[5]==stock[5], "native RNG differs from control")
            require(not (used & actual[1].keys()), "cross-lane stable ID collision")
            used.update(actual[1])
            observed={signed(a["native_numeric_id"]) for a in actual[3].values()}
            collisions+=len(numeric & observed)
            numeric.update(observed)
        evidence=comparison[f]
        require(len(used)==unsigned(evidence["unique_stable_ids"]) and
                collisions==unsigned(evidence["duplicate_native_numeric_values"]),
                "comparison summary differs from raw evidence")
        result[f]={"unique_stable_ids":len(used),"duplicate_native_numeric_values":collisions}
    return {"backend":"NamespaceProbe","names":len(names),"checkpoints":result,
            "cross_owner_activation_ready":False,"performance_evidence":False}


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("evidence",type=Path)
    args=p.parse_args()
    try:
        print(json.dumps(verify(args.evidence),indent=2))
        return 0
    except (OSError,ValueError,KeyError) as error:
        print(f"FAIL: {error}")
        return 1


if __name__=="__main__":
    raise SystemExit(main())
