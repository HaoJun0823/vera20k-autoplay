"""Recompute native map ownership, halo, alias and publication evidence (not timing)."""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import re

from tools.federation_12e2 import ascii_upper, read, require, signed, unique, unsigned

COLUMNS = {
    "source-cells": "frame,index,x,y,digest,tile,subtile,level,slope,land,zone,outside,bridge_flags,bridge_deck,retained_flags,raw_tube,overlay,overlay_data,smudge,ground_bits,deck_bits,occupants,dynamic_tile,path_ground,path_bridge,native_zone_rows,hidden_count,air_slot,reservation_mask",
    "owner-cells": "frame,owner,index,revision,digest",
    "halo-cells": "frame,subscriber,owner,index,revision,digest",
    "frontiers": "frame,source_hash,allocated,owner_cells,halo_cells,changed_cells,halo_writes,globals_revision,globals_changed,source_globals,partition_globals,tubes,bridges,waypoints,tile_animations,houses,source_objects,source_trigger_hash,dictionary_names,fringe_cells",
    "publications": "frame,owner,index,prior_revision,revision,halo_writes",
    "queries": "frame,requester,raw_x,raw_y,native_index,route,owner,revision",
    "tubes": "frame,id,numeric_id,entry_x,entry_y,exit_x,exit_y,direction,path_steps,digest",
    "bridges": "frame,id,ax,ay,bx,by,active,high",
    "waypoints": "frame,index,x,y",
    "occupants": "frame,cell_index,ordinal,stable_id,layer,sub_cell,building",
    "anchors": "frame,stable_id,x,y,live,limbo,anchor_owner",
    "dictionary": "frame,index,name",
    "tile-animations": "frame,id,x,y,name,world_x,world_y,world_z,z_adjust",
    "fringe": "frame,x,y,digest,ground_bits,deck_bits,occupants,hidden_count,air_slot,reservation_mask",
}


def integer(value, low, high):
    n = signed(value)
    require(low <= n <= high, f"integer outside native range: {value}")
    return n


def digest(value):
    require(bool(re.fullmatch(r"[0-9a-f]{16}", value)), "invalid diagnostic digest")
    return value


def flag(value):
    require(value in ("true", "false"), f"invalid bool: {value}")
    return value == "true"


def opt(value, convert=unsigned):
    return convert(value) if value else None


def verify(root: Path):
    require((root / "COMPLETE").is_file(), "incomplete native map probe")
    m = {k: r["value"] for k, r in unique(read(root / "manifest.csv", "key,value"),
                                          lambda r: r["key"], "manifest").items()}
    for k, v in {"schema": "12F-native-map-v1", "backend": "NativeMapProbe", "stock_bootstraps": "1",
                 "partitioned_match": "false", "client": "false", "performance_evidence": "false",
                 "difficulty": "Hard", "digest": "fnv1a64-debug-v1"}.items():
        require(m.get(k) == v, f"not a stock projection probe: {k}")
    n = lambda k: unsigned(m[k])
    for k in ("map_hash", "rules_hash", "rules_inputs_hash"):
        digest(m[k])
    require(n("mode_id") in (1, 2) and n("tick_ms") > 0, "invalid source config")
    width, height, stride, cols, rows, halo = (n(k) for k in ("width", "height", "stride", "cols", "rows", "halo"))
    x0, y0, x1, y1 = (n(k) for k in ("x0", "y0", "x1", "y1"))
    require(1 <= width <= 1024 and 1 <= height <= 1024 and
            stride == (1024 if max(width, height) > 512 else 512), "wrong native addressing")
    require(1 <= cols <= x1-x0 and 1 <= rows <= y1-y0 and cols*rows <= 1024 and halo <= 32
            and 0 <= x0 < x1 <= stride and 0 <= y0 < y1 <= stride, "invalid owner geometry")
    require(1 <= n("frames") <= 900 and n("interval") > 0, "invalid sampled frontiers")
    frames = sorted({0, n("frames"), *range(n("interval"), n("frames"), n("interval"))})
    parts = cols*rows

    def owner(x, y):
        require(x0 <= x < x1 and y0 <= y < y1, "allocated cell outside layout")
        c = ((x-x0+1)*cols-1)//(x1-x0)
        r = ((y-y0+1)*rows-1)//(y1-y0)
        return r*cols+c

    def subscribers(x, y):
        a = owner(max(x0,x-halo),max(y0,y-halo))
        b = owner(min(x1-1,x+halo),min(y1-1,y+halo))
        return {r*cols+c for r in range(a//cols,b//cols+1)
                for c in range(a%cols,b%cols+1)}-{owner(x,y)}

    tables = {}
    for name, header in COLUMNS.items():
        groups = {f: [] for f in frames}
        for row in read(root / (name+".csv"), header):
            tick = unsigned(row.pop("frame"))
            require(tick in groups, f"{name}: unexpected frontier")
            groups[tick].append(row)
        tables[name] = groups

    stats = {}
    prior_source = prior_owned = prior_global = prior_dict = prior_global_rows = None
    globals_revision = 0
    for frame in frames:
        tab = lambda name: tables[name][frame]
        require(len(tab("frontiers")) == 1, "missing or repeated summary")
        summary = tab("frontiers")[0]
        sv = lambda k: unsigned(summary[k])
        for key in ("source_hash", "source_globals", "partition_globals", "source_trigger_hash"):
            digest(summary[key])
        require(summary["source_globals"] == summary["partition_globals"], "global registry differs")
        source = unique(tab("source-cells"), lambda r: unsigned(r["index"]), "source")
        require(source and len(source) == sv("allocated"), "source cell count differs")
        coordinates = {}
        expected_halos = {}
        for index, cell in source.items():
            x,y = unsigned(cell["x"]),unsigned(cell["y"])
            require(x < width and y < height and index == y*width+x, "wrong native storage index")
            coordinates[(x,y)] = index
            expected_halos[index] = subscribers(x,y)
            digest(cell["digest"])
            integer(cell["tile"], -(1<<31), (1<<31)-1)
            for k in ("subtile","level","slope","land","zone","ground_bits","deck_bits"):
                integer(cell[k],0,255)
            integer(cell["hidden_count"],0,(1<<32)-1)
            if cell["air_slot"]: require(unsigned(cell["air_slot"])>0,"invalid air slot")
            integer(cell["reservation_mask"],0,(1<<128)-1)
            integer(cell["raw_tube"],-32768,32767)
            integer(cell["bridge_flags"],0,(1<<32)-1)
            for k,limit in (("bridge_deck",255),("retained_flags",65535),("overlay",65535),
                            ("overlay_data",255),("smudge",65535)):
                if cell[k]:
                    integer(cell[k],0,limit)
            for k in ("outside","dynamic_tile"):
                flag(cell[k])
            for k in ("path_ground","path_bridge"):
                if cell[k]: flag(cell[k])
            if cell["native_zone_rows"]:
                labels=cell["native_zone_rows"].split(":")
                require(len(labels)==13,"incomplete native zone rows")
                for label in labels:
                    if label: integer(label,0,(1<<32)-1)
        if prior_source is not None:
            require(source.keys()==prior_source.keys(),"allocated native membership changed")
        owned=unique(tab("owner-cells"),lambda r:unsigned(r["index"]),"owner")
        require(owned.keys()==source.keys() and len(owned)==sv("owner_cells"),"incomplete or duplicate owner allocation")
        halos=unique(tab("halo-cells"),lambda r:(unsigned(r["subscriber"]),unsigned(r["index"])),"halo")
        expected_keys={(peer,index) for index,peers in expected_halos.items() for peer in peers}
        require(halos.keys()==expected_keys and len(halos)==sv("halo_cells"),"missing or surplus halo")
        expected_changes={}
        for index,cell in source.items():
            row=owned[index]
            actual_owner=owner(unsigned(cell["x"]),unsigned(cell["y"]))
            require(unsigned(row["owner"])==actual_owner and row["digest"]==cell["digest"],"owner value differs from source")
            revision=0
            if prior_owned is not None:
                revision=unsigned(prior_owned[index]["revision"])
                if cell["digest"]!=prior_source[index]["digest"]:
                    expected_changes[index]=(actual_owner,revision,revision+1,len(expected_halos[index]))
                    revision+=1
                else:
                    require(cell==prior_source[index],"equal digest but changed source projection")
            require(unsigned(row["revision"])==revision,"incorrect owner revision")
            for peer in expected_halos[index]:
                r=halos[(peer,index)]
                require(unsigned(r["owner"])==actual_owner and unsigned(r["revision"])==revision
                        and r["digest"]==cell["digest"],"stale or incorrect halo")
        changes=unique(tab("publications"),lambda r:unsigned(r["index"]),"publication")
        require(changes.keys()==expected_changes.keys() and len(changes)==sv("changed_cells"),
                "publication does not match changed cells")
        for index,r in changes.items():
            require(tuple(unsigned(r[k]) for k in ("owner","prior_revision","revision","halo_writes"))==expected_changes[index],
                    "invalid publication receipt")
        require(sum(x[3] for x in expected_changes.values())==sv("halo_writes"),"halo write count differs")

        def canonical(raw_x,raw_y):
            linear=raw_y*stride+raw_x
            if not 0<=linear<stride*stride: return None
            y,x=divmod(linear,stride)
            return coordinates.get((x,y))

        routes=defaultdict(set)
        alias_owners=set()
        for query in tab("queries"):
            peer=unsigned(query["requester"])
            require(peer<parts,"invalid query owner")
            rx,ry=(integer(query[k],-32768,32767) for k in ("raw_x","raw_y"))
            index=canonical(rx,ry)
            require(opt(query["native_index"])==index,"native fixed-index alias mismatch")
            if index is None:
                expected=("global_dummy",None,None)
            else:
                auth=unsigned(owned[index]["owner"])
                kind="owned" if auth==peer else "halo" if peer in expected_halos[index] else "remote"
                expected=(kind,auth,unsigned(owned[index]["revision"]) if kind!="remote" else None)
                if kind=="owned" and (rx,ry)!=(unsigned(source[index]["x"]),unsigned(source[index]["y"])):
                    alias_owners.add(peer)
            require((query["route"],opt(query["owner"]),opt(query["revision"]))==expected,"incorrect native query route")
            routes[peer].add(expected[0])
        owned_peers={unsigned(r["owner"]) for r in owned.values()}
        halo_peers={peer for peer,_ in halos}
        for peer in range(parts):
            require("global_dummy" in routes[peer],"missing global Dummy route evidence")
            if peer in owned_peers:
                require("owned" in routes[peer] and peer in alias_owners,"missing owned/alias query evidence")
            if peer in halo_peers:
                require("halo" in routes[peer],"missing halo query evidence")

        # Preserve object-list order and multi-owner footprint evidence.
        occ=unique(tab("occupants"),lambda r:(unsigned(r["cell_index"]),unsigned(r["ordinal"])),"occupants")
        present=defaultdict(list)
        object_owners=defaultdict(set)
        for (index,ordinal),r in occ.items():
            require(index in source and unsigned(r["stable_id"])>0,"occupant outside source registry")
            require(r["layer"] in ("Ground","Bridge","Air","Underground"),"unknown movement layer")
            if r["sub_cell"]: integer(r["sub_cell"],0,255)
            flag(r["building"])
            present[index].append(ordinal)
            object_owners[unsigned(r["stable_id"])].add(unsigned(owned[index]["owner"]))
        require(all(sorted(present[index])==list(range(unsigned(cell["occupants"]))) for index,cell in source.items()),
                "native occupant order/count differs")
        anchors=unique(tab("anchors"),lambda r:unsigned(r["stable_id"]),"actor anchors")
        require(len(anchors)<=sv("source_objects"),"actor count exceeds original object registry")
        for id,r in anchors.items():
            require(id>0,"invalid actor identity")
            x,y=integer(r["x"],0,65535),integer(r["y"],0,65535)
            x=x if x<32768 else x-65536
            y=y if y<32768 else y-65536
            index=canonical(x,y) if flag(r["live"]) else None
            require(not (flag(r["limbo"]) and flag(r["live"])),"limbo actor is live")
            require(opt(r["anchor_owner"])==(unsigned(owned[index]["owner"]) if index is not None else None),
                    "wrong initial entity anchor owner")

        global_rows={}
        for name, key, count_key in (("tubes","id","tubes"),("bridges","id","bridges"),
                ("waypoints","index","waypoints"),("tile-animations","id","tile_animations"),("dictionary","index","dictionary_names")):
            current=unique(tab(name),lambda r:unsigned(r[key]),name)
            require(len(current)==sv(count_key),"global registry count differs")
            if name!="waypoints":
                require(set(current)==set(range(len(current))),"global registry renumbered or missing")
            global_rows[name]=current
        fringe=unique(tab("fringe"),lambda r:(unsigned(r["x"]),unsigned(r["y"])),"fringe")
        require(len(fringe)==sv("fringe_cells"),"fringe count differs")
        for coord,r in fringe.items():
            require(max(coord)<=65535 and coord not in coordinates,"fringe overlaps real Cell")
            digest(r["digest"])
            for k in ("ground_bits","deck_bits"): integer(r[k],0,255)
            unsigned(r["occupants"])
            integer(r["hidden_count"],0,(1<<32)-1)
            if r["air_slot"]: require(unsigned(r["air_slot"])>0,"invalid fringe air slot")
            integer(r["reservation_mask"],0,(1<<128)-1)
        global_rows["fringe"]=fringe
        for r in global_rows["tubes"].values():
            for k in ("entry_x","entry_y","exit_x","exit_y"): integer(r[k],0,65535)
            integer(r["direction"],-(1<<31),(1<<31)-1)
            if r["numeric_id"]: integer(r["numeric_id"],-(1<<31),(1<<31)-1)
            for step in r["path_steps"].split(":") if r["path_steps"] else []: integer(step,-(1<<31),(1<<31)-1)
            digest(r["digest"])
        for r in global_rows["bridges"].values():
            for k in ("ax","ay","bx","by"): integer(r[k],0,65535)
            flag(r["active"]); flag(r["high"])
        for r in global_rows["waypoints"].values():
            integer(r["x"],-32768,32767); integer(r["y"],-32768,32767)
        for r in global_rows["tile-animations"].values():
            integer(r["x"],0,65535); integer(r["y"],0,65535)
            for k in ("world_x","world_y","world_z","z_adjust"): integer(r[k],-(1<<31),(1<<31)-1)
        names=[global_rows["dictionary"][i]["name"] for i in range(sv("dictionary_names"))]
        require(len(set(map(ascii_upper,names)))==len(names),"duplicate native dictionary names")
        if prior_dict is not None: require(names[:len(prior_dict)]==prior_dict,"dictionary prefix changed")
        changed_global=prior_global is not None and prior_global!=summary["source_globals"]
        require(flag(summary["globals_changed"])==changed_global,"incorrect global publication")
        if changed_global: globals_revision+=1
        elif prior_global_rows is not None: require(global_rows==prior_global_rows,"global rows changed with unchanged digest")
        require(sv("globals_revision")==globals_revision,"incorrect global revision")
        stats[frame]={"allocated":len(source),"halo_cells":len(halos),"changed_cells":len(changes),
            "halo_writes":sv("halo_writes"),"tubes":sv("tubes"),"bridge_records":sv("bridges"),
            "waypoints":sv("waypoints"),"fringe_cells":len(fringe),"raw_occupants":len(occ),"live_anchors":sum(flag(r["live"]) for r in anchors.values()),
            "multi_owner_occupants":sum(len(owners)>1 for owners in object_owners.values())}
        prior_source,prior_owned,prior_global,prior_dict,prior_global_rows=source,owned,summary["source_globals"],names,global_rows
    return {"stock_bootstraps":1,"partitioned_match":False,"performance_evidence":False,
            "cross_owner_activation_ready":False,"layout":[cols,rows],"halo":halo,"checkpoints":stats}


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory",type=Path)
    args=parser.parse_args()
    try: print(json.dumps(verify(args.directory),indent=2))
    except (ValueError,KeyError,OSError) as exc: parser.exit(1,f"native map evidence rejected: {exc}\n")


if __name__=="__main__":
    main()
