"""Independently check 12G native Foot custody and committed anchor routes.

A complete receipt is not a partitioned match, native movement parity proof,
or timing result. Intra-frame excursions are not recoverable from snapshots.
"""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path

from tools.federation_12e2 import read, require, signed, unique, unsigned
from tools.federation_12f import digest, flag, integer, opt

COLUMNS = {
    "feet": "frame,id,numeric_id,house,type_ref,type_name,category,locomotor,rx,ry,world_x,world_y,world_z,level,exact_z,sub_x_bits,sub_y_bits,live,limbo,on_bridge,layer,logic,display_entries,occupation_enabled,pending_delete,tube_id,tube_cursor,nav_kind,nav_x,nav_y,nav_id,residence,revision,route_epoch,digest,memberships,air_slots",
    "actors": "frame,id,category",
    "memberships": "frame,id,x,y,cell_owner,ordinal,layer,sub_cell,building",
    "air-slots": "frame,id,x,y,cell_owner",
    "routes": "frame,id,from,to,old_epoch,new_epoch,crossing,command_target_entered",
    "orders": "frame,id,x,y,from,target_owner,accepted,source,route_epoch,foot_revision,read_route,cell_revision",
    "map-deltas": "frame,index,owner,prior_revision,revision,halo_writes",
    "staged": "frame,id,from,to,numeric_id,source_hash_before,source_hash_after",
    "frontiers": "frame,source_hash,feet,regional,suspended,outside,crossings,command_crossings,route_changes,cell_changes,halo_writes,staged",
}
CATEGORIES = {"Unit", "Infantry", "Aircraft"}
LOCOMOTORS = {"Drive", "Hover", "Walk", "Fly", "Teleport", "Ship", "Jumpjet", "Rocket", "Tunnel", "Mech", ""}
LAYERS = {"Ground", "Bridge", "Air", "Underground"}


def verify(root: Path):
    require((root/"COMPLETE").is_file(), "incomplete Foot probe or coverage gate CLOSED")
    manifest = unique(read(root/"manifest.csv","key,value"),lambda r:r["key"],"manifest")
    m = {k:r["value"] for k,r in manifest.items()}
    for k,v in {"schema":"12G-native-foot-v1","backend":"NativeFootProbe","stock_bootstraps":"1",
                "partitioned_match":"false","native_region_turns":"0","world_membership_published":"false",
                "client":"false","performance_evidence":"false","difficulty":"Hard","digest":"fnv1a64-debug-v1"}.items():
        require(m.get(k)==v,f"not a native Foot correctness probe: {k}")
    n = lambda k: unsigned(m[k])
    for k in ("map_hash","rules_hash","rules_inputs_hash"):
        digest(m[k])
    require(n("mode_id") in (1,2) and n("tick_ms")>0 and 1<=n("frames")<=900,"invalid source configuration")
    require(m["order_source"] in ("auto","file"),"invalid order source")
    width,height,stride,cols,rows,halo=(n(k) for k in ("width","height","stride","cols","rows","halo"))
    x0,y0,x1,y1=(n(k) for k in ("x0","y0","x1","y1"))
    require(1<=width<=1024 and 1<=height<=1024 and stride==(1024 if max(width,height)>512 else 512),"invalid native stride")
    require(0<=x0<x1<=stride and 0<=y0<y1<=stride and 1<=cols<=x1-x0 and 1<=rows<=y1-y0
            and cols*rows<=1024 and halo<=32,"invalid Foot geometry")
    def owner(x,y):
        require(x0<=x<x1 and y0<=y<y1,"real Cell outside layout")
        return str((((y-y0+1)*rows-1)//(y1-y0))*cols+((x-x0+1)*cols-1)//(x1-x0))
    cells={}
    for r in read(root/"cells.csv","index,x,y,owner"):
        x,y=unsigned(r["x"]),unsigned(r["y"])
        require(x<width and y<height and unsigned(r["index"])==y*width+x,"invalid real Cell identity")
        require((x,y) not in cells and r["owner"]==owner(x,y),"duplicate or wrong Cell owner")
        cells[x,y]=r["owner"]
    require(cells,"empty native map")
    by_index={y*width+x:(x,y) for x,y in cells}
    def halo_count(x,y):
        a=int(owner(max(x0,x-halo),max(y0,y-halo)))
        b=int(owner(min(x1-1,x+halo),min(y1-1,y+halo)))
        return (b//cols-a//cols+1)*(b%cols-a%cols+1)-1
    cell_revisions={index:0 for index in by_index}
    previous_members_by_cell={}
    previous_member_rows={}
    previous_air_rows={}
    catalog=unique(read(root/"catalog.csv","type_name,category,configured_locomotor"),
                   lambda r:r["type_name"].upper(),"native Foot catalog")
    require(catalog and all(r["category"] in CATEGORIES for r in catalog.values()),"invalid Foot catalog")
    frames=range(n("frames")+1)
    tables={}
    for name,header in COLUMNS.items():
        groups={t:[] for t in frames}
        for r in read(root/(name+".csv"),header):
            t=unsigned(r.pop("frame"))
            require(t in groups,f"{name}: unexpected frontier")
            groups[t].append(r)
        tables[name]=groups

    prior={}
    retired=set()
    active_orders={}
    total=total_command=orders_count=accepted_count=0
    observed_types=set()
    moved_types=Counter()
    moved_locomotors=Counter()
    moved_layers=Counter()
    crossing_pairs=Counter()
    missed_orders=0
    maxima=Counter()
    for t in frames:
        feet=unique(tables["feet"][t],lambda r:unsigned(r["id"]),"Foot")
        actors=unique(tables["actors"][t],lambda r:unsigned(r["id"]),"source actor")
        require(all(id>0 and row["category"] in CATEGORIES|{"Structure"} for id,row in actors.items()),"invalid native actor census")
        require(feet.keys()=={id for id,r in actors.items() if r["category"] in CATEGORIES}
                and all(r["category"]==actors[id]["category"] for id,r in feet.items()),"native Foot census and rows differ")
        require(not retired.intersection(actors),"retired Foot stable ID reappeared")
        frows=tables["frontiers"][t]
        require(len(frows)==1,"missing or duplicate committed frontier")
        summary=frows[0]
        source_hash=digest(summary["source_hash"])
        memberships=defaultdict(list)
        air=defaultdict(list)
        # These are the Foot subset of ordered native occupancy. Ordinals may
        # contain gaps occupied by buildings/other native objects.
        member_keys=set()
        air_keys=set()
        members_by_cell=defaultdict(list)
        for r in tables["memberships"][t]:
            id=unsigned(r["id"])
            coord=(integer(r["x"],0,65535),integer(r["y"],0,65535))
            key=(*coord,unsigned(r["ordinal"]))
            require(id in feet and key not in member_keys,"orphan or duplicate native occupancy membership")
            member_keys.add(key)
            require(r["cell_owner"]==cells.get(coord,""),"wrong native membership owner")
            require(r["layer"] in LAYERS,"invalid membership layer")
            opt(r["sub_cell"],lambda v:integer(v,0,255))
            flag(r["building"])
            memberships[id].append(r)
            if coord in cells:
                members_by_cell[coord].append(("list",unsigned(r["ordinal"]),id,r["layer"],r["sub_cell"],r["building"]))
        for r in tables["air-slots"][t]:
            id=unsigned(r["id"])
            coord=(integer(r["x"],0,65535),integer(r["y"],0,65535))
            require(id in feet and coord not in air_keys,"orphan or duplicate air slot")
            air_keys.add(coord)
            require(r["cell_owner"]==cells.get(coord,""),"wrong native air slot owner")
            air[id].append(r)
            if coord in cells:
                members_by_cell[coord].append(("air",id))
        members_by_cell={coord:sorted(values) for coord,values in members_by_cell.items()}
        deltas=unique(tables["map-deltas"][t],lambda r:unsigned(r["index"]),"native Cell publication")
        require(t or not deltas,"boot cannot publish Cell changes")
        halo_writes=0
        for index,r in deltas.items():
            require(index in by_index,"publication of unallocated native Cell")
            coord=by_index[index]
            require(r["owner"]==cells[coord] and unsigned(r["prior_revision"])==cell_revisions[index]
                    and unsigned(r["revision"])==cell_revisions[index]+1,"stale/foreign native Cell publication")
            expected_halos=halo_count(*coord)
            require(unsigned(r["halo_writes"])==expected_halos,"wrong native Cell halo publication")
            cell_revisions[index]+=1
            halo_writes+=expected_halos
        if t:
            affected={y*width+x for x,y in previous_members_by_cell.keys()|members_by_cell.keys()
                      if previous_members_by_cell.get((x,y),[])!=members_by_cell.get((x,y),[])}
            require(affected<=deltas.keys(),"Foot membership changed without same-frontier Cell publication")
        previous_members_by_cell=members_by_cell

        orders=unique(tables["orders"][t],lambda r:unsigned(r["id"]),"orders per actor/frame")
        require(t>0 or not orders,"boot cannot execute Foot orders")
        for id,r in orders.items():
            orders_count+=1
            dest=(integer(r["x"],0,65535),integer(r["y"],0,65535))
            expected_from=prior[id]["residence"] if id in prior else ""
            expected_target=cells.get(dest,"")
            require(r["from"]==expected_from and r["target_owner"]==expected_target and r["source"]==m["order_source"],
                    "order origin or target owner mismatch")
            ticket=expected_from.isdigit() and not flag(prior[id]["pending_delete"])
            if ticket:
                require(r["route_epoch"]==prior[id]["route_epoch"] and r["foot_revision"]==prior[id]["revision"],
                        "stale command route ticket")
            else:
                require(not r["route_epoch"] and not r["foot_revision"],"ticket for non-resident Foot")
            if ticket and expected_target:
                requester=int(expected_from)
                c,rr=requester%cols,requester//cols
                rx0=x0+(x1-x0)*c//cols
                rx1=x0+(x1-x0)*(c+1)//cols
                ry0=y0+(y1-y0)*rr//rows
                ry1=y0+(y1-y0)*(rr+1)//rows
                x,y=dest
                route="Owned" if expected_from==expected_target else "Halo" if (
                    rx0-halo<=x<rx1+halo and ry0-halo<=y<ry1+halo) else "Remote"
                index=y*width+x
                # Command happens before this frame's map publication.
                prior_rev=cell_revisions[index]-int(index in deltas)
                require(r["read_route"]==route and unsigned(r["cell_revision"])==prior_rev,"wrong or stale command Cell read")
            else:
                require(not r["read_route"] and not r["cell_revision"],"unexpected command Cell read")
            if flag(r["accepted"]):
                require(id in prior and unsigned(prior[id]["house"])==n("local_house"),"accepted order for missing/foreign Foot")
                accepted_count+=1
                active_orders.pop(id,None)
                if expected_from.isdigit() and expected_target.isdigit() and expected_from!=expected_target:
                    active_orders[id]=expected_target
            else:
                missed_orders+=1

        places=Counter()
        expected_routes={}
        expected_staged={}
        commanded=set()
        for id,r in feet.items():
            type_name=r["type_name"].upper()
            observed_types.add(type_name)
            require(type_name in catalog and r["category"] in CATEGORIES and catalog[type_name]["category"]==r["category"],
                    "observed Foot missing from native class catalog")
            require(r["locomotor"] in LOCOMOTORS and r["layer"] in LAYERS,"unknown native locomotor/layer")
            numeric=integer(r["numeric_id"],-(2**31),2**31-1)
            for k in ("house","type_ref","revision","route_epoch","display_entries","memberships","air_slots"):
                unsigned(r[k])
            coord=(integer(r["rx"],0,65535),integer(r["ry"],0,65535))
            for k in ("world_x","world_y","world_z","sub_x_bits","sub_y_bits"):
                integer(r[k],-(2**31),2**31-1)
            for axis,cell in zip(("x","y"),coord):
                bits=signed(r[f"sub_{axis}_bits"])
                # Fixed point conversion has no whole-cell rounding step.
                # Allow truncation vs sign extension for negative fractions.
                raw=cell*256
                require(signed(r[f"world_{axis}"]) in (raw+(bits//65536),raw+int(bits/65536)),"lost exact Foot world/sub-cell coordinate")
            integer(r["level"],0,255)
            exact=opt(r["exact_z"],signed)
            if exact is not None:
                require(signed(r["world_z"])==exact,"lost exact Foot elevation")
            live,limbo=flag(r["live"]),flag(r["limbo"])
            for k in ("on_bridge","logic","occupation_enabled","pending_delete"):
                flag(r[k])
            require(bool(r["tube_id"])==bool(r["tube_cursor"]),"partial Tube movement state")
            opt(r["tube_id"],lambda v:integer(v,0,65535))
            opt(r["tube_cursor"],lambda v:integer(v,0,255))
            nav=r["nav_kind"]
            require((nav=="none" and not any(r[k] for k in ("nav_x","nav_y","nav_id"))) or
                    (nav=="cell" and r["nav_x"]!="" and r["nav_y"]!="" and not r["nav_id"]) or
                    (nav=="object" and r["nav_id"]!="" and not r["nav_x"] and not r["nav_y"]),"invalid native NavCom")
            opt(r["nav_x"],lambda v:integer(v,0,65535))
            opt(r["nav_y"],lambda v:integer(v,0,65535))
            opt(r["nav_id"],unsigned)
            physical=(signed(r["world_x"])//256,signed(r["world_y"])//256)
            expected="suspended" if not live or limbo else cells.get(physical,"outside")
            require(r["residence"]==expected,"wrong physical Foot owner")
            places["regional" if expected.isdigit() else expected]+=1
            require(unsigned(r["memberships"])==len(memberships[id]) and unsigned(r["air_slots"])==len(air[id]),
                    "lost Foot occupancy or air membership")
            maxima["foreign_foot_memberships"]=max(maxima["foreign_foot_memberships"],
                len([a for a in memberships[id] if a["cell_owner"] and a["cell_owner"]!=expected]))
            new_digest=digest(r["digest"])
            old=prior.get(id)
            if old is None:
                require(r["revision"]=="0" and r["route_epoch"]=="0","new Foot did not start at epoch/revision zero")
                if t:
                    expected_routes[id]=("",expected,"","0",False,False)
                continue
            require(numeric==signed(old["numeric_id"]),"native numeric identity changed")
            old_place=old["residence"]
            changed=old_place!=expected
            require(unsigned(r["route_epoch"])==unsigned(old["route_epoch"])+int(changed),"stale or skipped route epoch")
            require(unsigned(r["revision"])==unsigned(old["revision"])+int(new_digest!=old["digest"]),"stale or skipped Foot revision")
            visible_keys=set(r)-{"digest","revision","route_epoch"}
            require(new_digest!=old["digest"] or (all(r[k]==old[k] for k in visible_keys)
                and previous_member_rows.get(id,[])==memberships[id] and previous_air_rows.get(id,[])==air[id]),
                "visible Foot state changed under unchanged digest")
            if changed:
                crossing=old_place.isdigit() and expected.isdigit()
                is_command=crossing and active_orders.get(id)==expected
                if crossing:
                    expected_staged[id]=(old_place,expected,numeric)
                    moved_types[type_name]+=1
                    moved_locomotors[r["locomotor"] or "unresolved"]+=1
                    moved_layers[r["layer"]]+=1
                    crossing_pairs[f"{old_place}->{expected}"]+=1
                    if is_command:
                        commanded.add(id)
                        active_orders.pop(id,None)
                elif expected in ("suspended","outside"):
                    active_orders.pop(id,None)
                expected_routes[id]=(old_place,expected,old["route_epoch"],r["route_epoch"],crossing,is_command)
        for id in prior.keys()-feet.keys():
            if id not in actors:
                retired.add(id)
            active_orders.pop(id,None)
            expected_routes[id]=(prior[id]["residence"],"",prior[id]["route_epoch"],"",False,False)
        routes=unique(tables["routes"][t],lambda r:unsigned(r["id"]),"route delta")
        require(routes.keys()==expected_routes.keys(),"missing or surplus Foot route delta")
        for id,r in routes.items():
            actual=(r["from"],r["to"],r["old_epoch"],r["new_epoch"],flag(r["crossing"]),flag(r["command_target_entered"]))
            require(actual==expected_routes[id],"incorrect Foot route delta/crossing")
        staged=unique(tables["staged"][t],lambda r:unsigned(r["id"]),"native custody")
        require(staged.keys()==expected_staged.keys(),"missing or surplus native custody receipt")
        for id,r in staged.items():
            require((r["from"],r["to"],signed(r["numeric_id"]))==expected_staged[id],"custody target or native identity mismatch")
            require(digest(r["source_hash_before"])==digest(r["source_hash_after"])==source_hash,"custody modified stock source")
        checks={"feet":len(feet),"regional":places["regional"],"suspended":places["suspended"],"outside":places["outside"],
                "crossings":len(expected_staged),"command_crossings":len(commanded),"route_changes":len(expected_routes),"staged":len(staged)}
        for k,v in checks.items():
            require(unsigned(summary[k])==v,f"incorrect frontier {k}")
        require(unsigned(summary["cell_changes"])==len(deltas) and unsigned(summary["halo_writes"])==halo_writes,
                "incorrect Cell publication totals")
        total+=len(expected_staged)
        total_command+=len(commanded)
        maxima["feet"]=max(maxima["feet"],len(feet))
        maxima["crossings_per_frame"]=max(maxima["crossings_per_frame"],len(expected_staged))
        prior=feet
        previous_member_rows=dict(memberships)
        previous_air_rows=dict(air)

    require(orders_count==n("orders"),"order count mismatch")
    cov=read(root/"coverage.csv","crossings,command_crossings")
    require(len(cov)==1 and unsigned(cov[0]["crossings"])==total and unsigned(cov[0]["command_crossings"])==total_command,
            "coverage summary differs from raw routes")
    require(total>=n("min_crossings") and total_command>=n("min_command_crossings"),"Foot coverage gate CLOSED")
    return {"frames":n("frames"),"crossings":total,"command_crossings":total_command,
            "orders":orders_count,"accepted_orders":accepted_count,"refused_orders":missed_orders,
            "catalog_types":len(catalog),"observed_types":len(observed_types),"crossed_types":dict(sorted(moved_types.items())),
            "uncrossed_catalog_types":sorted(set(catalog)-moved_types.keys()),
            "locomotors":dict(sorted(moved_locomotors.items())),"layers":dict(sorted(moved_layers.items())),
            "crossing_pairs":dict(sorted(crossing_pairs.items())),"maxima":dict(maxima),
            "actual_crossings_observed":total>0,"directed_crossings_observed":total_command>0,
            "partitioned_match":False,"cross_owner_activation_ready":False,"performance_evidence":False}


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("directory",type=Path)
    p.add_argument("--require-crossings",type=int,default=1)
    p.add_argument("--require-command-crossings",type=int,default=1)
    args=p.parse_args()
    try:
        require(args.require_crossings>=0 and args.require_command_crossings>=0,"negative coverage threshold")
        result=verify(args.directory)
        require(result["crossings"]>=args.require_crossings and result["command_crossings"]>=args.require_command_crossings,
                "independent Foot coverage gate CLOSED")
    except (OSError,ValueError,KeyError) as exc:
        p.exit(1,f"12G evidence rejected: {exc}\n")
    print(json.dumps(result,indent=2,sort_keys=True))

if __name__=="__main__":
    main()
