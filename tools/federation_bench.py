#!/usr/bin/env python3
"""Compare matched region skirmishes; optional same-source single-world reference."""
import argparse
import csv
import json
import math
from pathlib import Path
import subprocess

from tools.authority_bench import pin, read_samples, sha256, stats


def table(path):
    with path.open(newline="", encoding="utf-8") as stream:
        return list(csv.DictReader(stream))


def collect(path, mode, n, computers, workers, ticks, warmup):
    manifest, = table(path / "run.csv")
    expected = {"mode": mode.capitalize(), "instances": str(n),
                "shared_workers": str(workers), "seats": str(n * (computers + 1)),
                "computers": str(n * computers), "ticks": str(ticks),
                "total_frames": str(n * ticks), "all_completed": "true"}
    if any(manifest.get(k) != v for k, v in expected.items()):
        raise ValueError(f"{path}: run manifest mismatch")
    elapsed = float(manifest["elapsed_ms"])
    if not math.isfinite(elapsed) or elapsed <= 0:
        raise ValueError(f"{path}: invalid elapsed time")
    regions = table(path / "regions.csv")
    if len(regions) != n:
        raise ValueError(f"{path}: missing regions")
    seats = table(path / "seats.csv")
    planned = [{"global_id": str(r*(computers+1)+s), "region": str(r),
                "local_slot": str(s), "kind": "Local" if s == 0 else "Computer"}
               for r in range(n) for s in range(computers+1)]
    if seats != planned:
        raise ValueError(f"{path}: incorrect seat directory")
    results = []
    signatures = []
    for region, row in enumerate(regions):
        if row["region"] != str(region) or row["reason"] != "Limit" or int(row["frames"]) != ticks:
            raise ValueError(f"{path}: incomplete region {region}")
        samples = read_samples(path / f"region-{region}.csv", ticks, "federation")
        last = samples[-1]
        if (int(row["world_tick"]), int(row["objects"])) != (last["world_tick"], last["objects"]):
            raise ValueError(f"{path}: final sample mismatch")
        if len(row["hash"]) != 16 or any(c not in "0123456789abcdef" for c in row["hash"]):
            raise ValueError(f"{path}: invalid final hash")
        signatures.append((row["hash"], [(s["world_tick"], s["objects"]) for s in samples]))
        own_elapsed = float(row["elapsed_ms"])
        if not math.isfinite(own_elapsed) or own_elapsed <= 0:
            raise ValueError(f"{path}: invalid region elapsed time")
        results.append(dict(region=region, final_hash=row["hash"], objects=last["objects"],
                            elapsed_ms=own_elapsed,
                            **stats([s["host_ms"] for s in samples[warmup:]])))
    return dict(elapsed_ms=elapsed, aggregate_frames_per_second=n*ticks*1000/elapsed,
                worst_region_p95_ms=max(r["p95_ms"] for r in results),
                regions=results), signatures


def collect_projection(path, cols, rows, size, viewport, regions):
    """Validate real final owner records, not a synthetic timing comparison."""
    pitch = 2 * size
    expected = [(r, r % cols * pitch, r // cols * pitch, pitch, pitch, size)
                for r in range(cols * rows)]
    fields = ("region", "origin_u", "origin_v", "width", "height", "native_size")
    tiles = [tuple(int(row[f]) for f in fields) for row in table(path / "topology.csv")]
    if tiles != expected:
        raise ValueError(f"{path}: topology mismatch")
    view, = table(path / "viewport-bounds.csv")
    if tuple(int(view[f]) for f in ("u", "v", "width", "height")) != viewport:
        raise ValueError(f"{path}: viewport mismatch")
    run = table(path / "regions.csv")
    audits = table(path / "projection-audit.csv")
    if len(audits) != len(expected):
        raise ValueError(f"{path}: missing projection audits")
    counts = [0] * len(expected)
    seen, entity_rows = set(), []
    u0, v0, width, height = viewport
    for row in table(path / "viewport.csv"):
        r, eid, tick, x, y, u, v = (int(row[f]) for f in (
            "region", "local_id", "world_tick", "local_x", "local_y", "global_u", "global_v"))
        if not 0 <= r < len(expected) or (r, eid) in seen or eid < 0:
            raise ValueError(f"{path}: invalid or duplicate region-local identity")
        _, ox, oy, _, _, _ = expected[r]
        if not (0 < x < pitch and 0 < y < pitch and abs(x-y) < size
                and size < x+y <= 3*size and u == ox+x-y+size
                and v == oy+x+y-size-1 and u0 <= u < u0+width
                and v0 <= v < v0+height and tick == int(run[r]["world_tick"])):
            raise ValueError(f"{path}: invalid projected coordinate or tick")
        seen.add((r, eid))
        counts[r] += 1
        entity_rows.append((r, eid, tick, x, y, u, v))
    for r, audit in enumerate(audits):
        total, projected, omitted, visible = (int(audit[f]) for f in (
            "total_records", "projectable", "unprojectable", "in_viewport"))
        if not (int(audit["region"]) == r and int(audit["world_tick"]) == int(run[r]["world_tick"])
                and total == regions[r]["objects"] and total == projected+omitted
                and 0 <= visible <= projected <= total and omitted >= 0 and counts[r] == visible):
            raise ValueError(f"{path}: projection audit mismatch")
    return (tiles, audits, sorted(entity_rows))


def compiled_layout(path, *, allow_padded=False):
    """Resolve only compiler-emitted sibling maps with checked identities."""
    info = json.loads(path.read_text(encoding="utf-8"))
    cols, rows = map(int, info["grid"].split("x"))
    size = info["tile_size"]
    entries = info["regions"]
    version=info["version"]
    padding=info.get("padding",0)
    if not ((version==1 and padding==0) or
            (version==2 and padding==8 and info.get("native_size")==size+2*padding)):
        raise ValueError("invalid layout version/padding")
    if padding and not allow_padded:
        raise ValueError("padded layout is supported by 12A/12B headless runners only")
    if not (2 <= cols == rows <= 5
            and 16 <= size <= 500 and info["source_size"] == cols*size <= 500
            and len(entries) == cols*rows):
        raise ValueError("invalid compiled layout geometry")
    starts = entries[0]["starts"]
    if not 2 <= starts <= 120 or starts*len(entries) != info["source_starts"]:
        raise ValueError("invalid compiled start count")
    maps = []
    for i, entry in enumerate(entries):
        if (entry["region"],entry["map"],entry["starts"]) != (i,f"region-{i}.map",starts):
            raise ValueError("invalid compiled region order or start count")
        m = path.parent/entry["map"]
        if sha256(m) != entry["sha256"]:
            raise ValueError(f"compiled region hash mismatch: {m}")
        maps.append(m)
    for key in ("ore","trees"):
        if sum(e[key] for e in entries) != info[f"source_{key}"]:
            raise ValueError(f"compiled {key} conservation mismatch")
    terrain = info["terrain"]
    if terrain["source"] != terrain["copied"]+terrain["omitted_clear_seam"] or terrain["omitted_clear_seam"] < 0:
        raise ValueError("invalid seam audit")
    return info, maps, starts



def collect_control_smoke(path, n, computers, ticks):
    """Reject an incomplete or falsely successful in-process control smoke."""
    roster = table(path/"control-roster.csv")
    expected = [(r*(computers+1)+slot, r, slot, "Local" if slot == 0 else "Computer")
                for r in range(n) for slot in range(computers+1)]
    got = [(int(row["player"]),int(row["region"]),int(row["slot"]),row["kind"]) for row in roster]
    if got != expected or any(not row["native_house"] for row in roster):
        raise ValueError("control native House roster mismatch")
    if len({(int(row["region"]),row["native_house"]) for row in roster}) != len(roster):
        raise ValueError("duplicate region-native House mapping")
    reports = table(path/"control-smoke.csv")
    if len(reports) != n:
        raise ValueError("missing control reports")
    for i,row in enumerate(reports):
        if not (int(row["region"]) == i and row["reason"] == "Limit"
                and int(row["frames"]) == ticks and row["pass"] == "true"
                and int(row["owner_admitted"]) == (1 if i == 0 else 0)
                and int(row["owner_rejected"]) == (1 if i == 1 else 0)):
            raise ValueError(f"control admission or detached progression failed: {row}")
    return reports


def collect_economy_smoke(path, n, computers, ticks, reports):
    """Validate native-wallet observations, not a synthetic global balance."""
    expected = [(r*(computers+1)+slot, r, slot) for r in range(n)
                for slot in range(computers+1)]
    start = table(path/"economy-start.csv")
    final = table(path/"economy-final.csv")
    stats_rows = table(path/"economy-regions.csv")
    if len(stats_rows) != n or len(reports) != n:
        raise ValueError("missing economy region statistics")
    for phase, rows, frame in (("start",start,0),("final",final,ticks)):
        got = [(int(row["player"]),int(row["region"]),int(row["slot"])) for row in rows]
        if got != expected:
            raise ValueError(f"{phase}: economy roster mismatch")
        for row in rows:
            r, slot = int(row["region"]), int(row["slot"])
            presence = "RegionStopped" if phase == "final" else ("Offline" if slot == 0 else "Computer")
            if (row["presence"] != presence or int(row["frame"]) != frame
                    or row["present"] != "true" or row["defeated"] not in ("true","false")):
                raise ValueError(f"{phase}: invalid wallet or presence")
            for field in ("cash","available","spent","score"):
                value = int(row[field])
                if not -(2**31) <= value < 2**31:
                    raise ValueError(f"{phase}: out-of-range native wallet value")
            if phase == "final" and int(row["tick"]) != int(reports[r]["tick"]):
                raise ValueError("economy final tick mismatch")
    expected_captures = 1+ticks//15+int(ticks%15 != 0)
    timings = []
    for r, row in enumerate(stats_rows):
        if (int(row["region"]) != r or int(row["frame"]) != ticks
                or int(row["tick"]) != int(reports[r]["tick"])
                or int(row["captures"]) != expected_captures
                or not 0 <= int(row["skipped"]) < expected_captures):
            raise ValueError("economy sample count or stamp mismatch")
        total, maximum = float(row["total_capture_ms"]), float(row["max_capture_ms"])
        if not (math.isfinite(total) and math.isfinite(maximum) and 0 <= maximum <= total):
            raise ValueError("invalid economy sample timing")
        region_start = start[r*(computers+1):(r+1)*(computers+1)]
        initial_ticks = {int(p["tick"]) for p in region_start}
        if len(initial_ticks) != 1 or not 0 <= next(iter(initial_ticks)) <= int(row["tick"]):
            raise ValueError("economy boot tick mismatch")
        timings.append(dict(region=r,captures=expected_captures,skipped=int(row["skipped"]),
                            total_capture_ms=total,max_capture_ms=maximum,
                            amortized_capture_ms_per_frame=total/ticks))
    return dict(players=len(final),changed_cash=sum(a["cash"] != b["cash"] for a,b in zip(start,final)),
                regions=timings)


def collect_view_smoke(path, grid, computers, ticks, reports, expected_scope=None):
    """Check indexed/physical scope, bounded work and independent stamps."""
    cols, rows, size = grid
    n, pitch = cols*rows, 2*size
    query, = table(path/"view-query.csv")
    generation, u0, v0, width, height = (int(query[k]) for k in ("generation","u","v","width","height"))
    scope = query["scope"]
    if (generation != 2 or scope not in ("Stored","Indexed")
            or (expected_scope is not None and scope != expected_scope)
            or not (0 <= u0 < u0+width <= cols*pitch and 0 <= v0 < v0+height <= rows*pitch)):
        raise ValueError("invalid viewport query")
    def clip(r):
        u,v = r%cols*pitch,r//cols*pitch
        return (max(u,u0),max(v,v0),min(u+pitch,u0+width),min(v+pitch,v0+height))
    areas = {r:max(0,x1-x0)*max(0,y1-y0) for r in range(n) for x0,y0,x1,y1 in [clip(r)]}
    selected = {r for r in areas if areas[r]}
    def allocated_cells(r):
        x0,y0,x1,y1 = clip(r)
        ubase,vbase = r%cols*pitch,r//cols*pitch
        count = 0
        for v in range(y0,y1):
            for u in range(x0,x1):
                a,b = u-ubase,v-vbase
                if (a+b)%2 != 1:
                    continue
                x,y = (a+b+1)//2,(b-a+2*size+1)//2
                if 1 <= x < pitch and 1 <= y < pitch and abs(x-y) < size and size < x+y <= 3*size:
                    count += 1
        return count
    if scope == "Indexed" and any(a > 4096 for a in areas.values()):
        raise ValueError("oversized indexed viewport")
    native_cells = {r:allocated_cells(r) for r in selected} if scope == "Indexed" else {}
    result = dict(scope=scope,query=dict(u=u0,v=v0,width=width,height=height),selected_regions=sorted(selected))
    for phase in ("live", "final"):
        summaries = table(path/f"view-{phase}-regions.csv")
        entities = table(path/f"view-{phase}-entities.csv")
        by_region = {}
        for row in summaries:
            r, gen, frame, tick, total, scanned, matched, count = (
                int(row[k]) for k in ("region","generation","frame","tick","total_slots","scanned","matched","rows"))
            lattice, cells, ground, air = (int(row[k]) for k in
                ("lattice_positions","cell_queries","cell_members","air_members"))
            caps = (row["cell_cap"],row["air_cap"])
            if (r in by_region or r not in selected or gen != generation
                    or not 0 < frame <= ticks or (frame != ticks and frame % 6)
                    or not 0 <= tick <= int(reports[r]["tick"])
                    or total < 0 or not 0 <= matched <= scanned or count != min(matched,2048)
                    or any(c not in ("true","false") for c in caps)):
                raise ValueError(f"invalid {phase} viewport sample: {row}")
            if scope == "Stored":
                valid = scanned == min(total,16384) and (lattice,cells,ground,air) == (0,0,0,0) and caps == ("false","false")
                partial = scanned < total or matched > count
            else:
                valid = (0 <= cells <= lattice <= areas[r] <= 4096
                         and 0 <= ground <= 8192 and 0 <= air <= 4096
                         and scanned == ground+air
                         and (caps[0] == "true" and ground == 8192 or caps[0] == "false" and lattice == areas[r] and cells == native_cells[r])
                         and (caps[1] == "false" or air == 4096))
                partial = "true" in caps or matched > count
            if not valid or row["partial"] != str(partial).lower():
                raise ValueError(f"invalid {phase} viewport sample: {row}")
            if phase == "final" and (frame != ticks or tick != int(reports[r]["tick"])):
                raise ValueError("stale final viewport sample")
            by_region[r] = (count, frame, partial)
        if not by_region or (phase == "final" and set(by_region) != selected):
            raise ValueError("missing final viewport region")
        counts, seen = {r:0 for r in by_region}, set()
        for row in entities:
            r, gen, entity, x, y, u, v, type_index = (
                int(row[k]) for k in ("region","generation","local_id","x","y","u","v","type_index"))
            if (r not in by_region or gen != generation or (r,entity) in seen
                    or not 0 <= entity < 2**64 or not 0 <= type_index < 2**32
                    or not (1 <= x < pitch and 1 <= y < pitch and abs(x-y) < size and size < x+y <= 3*size)
                    or (u,v) != (r%cols*pitch+x-y+size, r//cols*pitch+x+y-size-1)
                    or not (u0 <= u < u0+width and v0 <= v < v0+height)
                    or (row["local_slot"] and not 0 <= int(row["local_slot"]) <= computers)
                    or row["global_player"] != (str(r*(computers+1)+int(row["local_slot"])) if row["local_slot"] else "")):
                raise ValueError(f"invalid {phase} viewport entity: {row}")
            seen.add((r,entity))
            counts[r] += 1
        if any(counts[r] != sample[0] for r,sample in by_region.items()):
            raise ValueError("viewport row count mismatch")
        result[phase] = dict(regions=len(by_region), entities=len(entities),
            partial_regions=sum(s[2] for s in by_region.values()),
            frames={r:s[1] for r,s in by_region.items()})
    stats_rows = table(path/"view-stats.csv")
    expected_captures = ticks//6+int(ticks%6 != 0)
    if len(stats_rows) != n:
        raise ValueError("missing view timing")
    timings = []
    for r,row in enumerate(stats_rows):
        captures, missed, skipped, scanned, published = (int(row[k]) for k in
            ("captures","skipped_reads","skipped_publishes","scanned","published_rows"))
        indexed,lattice,cells,ground,air,partial = (int(row[k]) for k in
            ("indexed_captures","lattice_positions","cell_queries","cell_members","air_members","partial_captures"))
        total, maximum = float(row["total_capture_ms"]), float(row["max_capture_ms"])
        if scope == "Indexed":
            valid = (indexed == captures and 0 <= cells <= lattice <= captures*areas[r]
                     and 0 <= ground <= captures*8192 and 0 <= air <= captures*4096 and scanned == ground+air)
        else:
            valid = (indexed,lattice,cells,ground,air) == (0,0,0,0,0) and 0 <= scanned <= captures*16384
        if (int(row["region"]) != r or captures != (expected_captures if r in selected else 0) or missed != 0
                or not valid or not 0 <= partial <= captures or not 0 <= skipped <= captures
                or not 0 <= published <= min(scanned,(captures-skipped)*2048)
                or not (math.isfinite(total) and math.isfinite(maximum) and 0 <= maximum <= total)
                or (captures == 0 and total != 0)):
            raise ValueError("invalid viewport capture statistics")
        timings.append(dict(region=r,captures=captures,skipped_publishes=skipped,
            scanned=scanned,published_rows=published,total_capture_ms=total,max_capture_ms=maximum,
            indexed_captures=indexed,lattice_positions=lattice,cell_queries=cells,
            cell_members=ground,air_members=air,partial_captures=partial,
            amortized_capture_ms_per_frame=total/ticks))
    result["timing"] = timings
    result["nonempty_observation"] = bool(result["live"]["entities"] or result["final"]["entities"])
    return result


def border_strip(grid, source, dest):
    cols, rows, size = grid
    pitch = 2*size
    x,y = source%cols,source//cols
    dx,dy = dest%cols-x,dest//cols-y
    if abs(dx)+abs(dy) != 1:
        return None
    u,v = x*pitch,y*pitch
    if dx:
        return (u+(pitch-4 if dx>0 else 0),v,4,pitch)
    return (u,v+(pitch-4 if dy>0 else 0),pitch,4)


def collect_border_smoke(path, grid, computers, ticks, reports):
    """Validate direct owner observations without assuming synchronized ticks."""
    cols,rows,size = grid
    n,pitch = cols*rows,2*size
    expected = {(a,b) for a in range(n) for b in range(n) if border_strip(grid,a,b)}
    cadence = 1+ticks//6+int(ticks%6 != 0)  # boot + committed samples
    links, samples = {}, {}
    def sample(row,prefix,source,required):
        fields = [row[prefix+"_"+k] for k in ("frame","tick","lattice","members","rows","partial")]
        if all(x=="" for x in fields) and not required:
            return None
        frame,tick,lattice,members,count = map(int,fields[:5])
        partial = fields[5]
        if (not 0<=frame<=ticks or (frame not in (0,ticks) and frame%6)
                or not 0<=tick<=int(reports[source]["tick"]) or not 0<=lattice<=4*pitch
                or not 0<=members<=8192 or not 0<=count<=min(members,2048)
                or partial not in ("true","false")
                or (partial=="false" and lattice!=4*pitch)):
            raise ValueError("invalid border sample")
        return (frame,tick,lattice,members,count,partial)
    for row in table(path/"border-links.csv"):
        owner,peer = int(row["owner"]),int(row["peer"])
        key=(owner,peer)
        if key not in expected or key in links:
            raise ValueError("invalid border link")
        captures,skipped,polls,busy,updates = (int(row[k]) for k in
            ("captures","skipped_publishes","polls","busy_reads","updates"))
        times = [float(row[k]) for k in ("capture_ms","poll_ms")]
        if (captures!=cadence or polls!=cadence or not 0<=skipped<captures
                or not 0<=busy<=polls or not 0<=updates<=polls-busy
                or not all(math.isfinite(t) and t>=0 for t in times)):
            raise ValueError("invalid border counters")
        tx=sample(row,"tx",owner,True)
        rx=sample(row,"rx",peer,updates>0)
        if tx[:2] != (ticks,int(reports[owner]["tick"])) or (rx is None)!=(updates==0):
            raise ValueError("invalid border stamps")
        if rx is None and busy!=polls:
            raise ValueError("border boot sample should be available on successful read")
        links[key]=dict(owner=owner,peer=peer,captures=captures,skipped_publishes=skipped,
                        polls=polls,busy_reads=busy,updates=updates,capture_ms=times[0],poll_ms=times[1],
                        received_frame=rx[0] if rx else None,received_rows=rx[4] if rx else None)
        samples[owner,peer,"capture"]=tx
        if rx is not None:
            samples[owner,peer,"received"]=rx
    if set(links)!=expected:
        raise ValueError("missing border links")
    payloads={k:{} for k in samples}
    for row in table(path/"border-entities.csv"):
        owner,peer,source,dest,frame,tick,entity,x,y,u,v,typ = (int(row[k]) for k in
            ("owner","peer","source","destination","frame","tick","local_id","x","y","u","v","type_index"))
        direction=row["direction"]
        key=(owner,peer,direction)
        if key not in samples or (source,dest)!=((owner,peer) if direction=="capture" else (peer,owner)):
            raise ValueError("invalid border entity route")
        a,b,w,h=border_strip(grid,source,dest)
        if ((frame,tick)!=samples[key][:2] or entity in payloads[key] or not 0<=entity<2**64
                or not 0<=typ<2**32 or not (1<=x<pitch and 1<=y<pitch and abs(x-y)<size and size<x+y<=3*size)
                or (u,v)!=(source%cols*pitch+x-y+size,source//cols*pitch+x+y-size-1)
                or not (a<=u<a+w and b<=v<b+h)
                or (row["local_slot"] and not 0<=int(row["local_slot"])<=computers)):
            raise ValueError("invalid border entity projection")
        payloads[key][entity]=(x,y,u,v,row["local_slot"],typ)
    for key,s in samples.items():
        if len(payloads[key])!=s[4]:
            raise ValueError("border row count mismatch")
        a,b,direction=key
        if direction=="received" and s[0]==ticks:
            other=(b,a,"capture")
            if s!=samples[other] or payloads[key]!=payloads[other]:
                raise ValueError("final received border summary differs from source")
    return dict(directed_links=len(links),all_received=all(l["updates"]>0 for l in links.values()),
                nonempty_received_links=sum((l["received_rows"] or 0)>0 for l in links.values()),
                links=list(links.values()))


MIGRATION_CASES = (
    "lost_ack_and_roundtrip", "abort_before_offer", "abort_after_reservation",
    "rejected_occupied", "invalid_and_duplicate", "competing_reservations", "fault_schedules",
)


def collect_migration_smoke(path):
    """Verify the executable ran the actual Rust mock cases, not native migration."""
    rows = table(path/"migration-smoke.csv")
    expected = [{"scenario":case,"pass":"true"} for case in MIGRATION_CASES]
    if rows != expected:
        raise ValueError("missing, failed or duplicate mock migration case")
    return dict(scope="mock_only",cases=list(MIGRATION_CASES),fault_schedule_count=64)


TRANSPORT_CASES = ("duplex", "abort_full", "reply_full_and_lost_ack",
                   "independent_neighbor", "disconnected", "threaded_stall")


def collect_transport_smoke(path):
    """Check executable receipts; not native gameplay or performance data."""
    rows = table(path/"migration-transport-smoke.csv")
    if rows != [{"scenario":case,"pass":"true"} for case in TRANSPORT_CASES]:
        raise ValueError("missing, failed or duplicate migration transport case")
    return dict(scope="threaded_mock",cases=list(TRANSPORT_CASES),
                per_lane_capacity=2, fast_pumps_while_peer_paused=128,
                native_gameplay=False, performance_comparison=False)


IDENTITY_CASES = ("missing_proxy", "commit_and_fence", "reject_and_reuse", "binding_collision")


def collect_identity_smoke(path):
    rows = table(path/"identity-smoke.csv")
    if rows != [{"scenario":case,"pass":"true"} for case in IDENTITY_CASES]:
        raise ValueError("missing, failed or duplicate identity case")
    return dict(scope="identity_contract_only", cases=list(IDENTITY_CASES),
                native_proxy_creation=False, gameplay_routing=False)


def collect_native_probe(path, grid):
    """Validate the disposable lifecycle receipt, not gameplay migration."""
    cols, rows, size = grid
    pitch = 2*size
    peer = 1 if cols > 1 else cols
    reports = table(path/"native-probe.csv")
    if len(reports) != 2:
        raise ValueError("native probe requires exactly two receipts")
    parsed = []
    for row, region, other, retired in zip(reports, (0, peer), (peer, 0), (True, False)):
        if (row["scope"] != "disposable" or int(row["region"]) != region
                or int(row["peer"]) != other or row["retired"] != str(retired).lower()
                or row["active_after_frame"] != str(not retired).lower()
                or not row["native_owner"]):
            raise ValueError("native probe receipt roles or lifecycle flags")
        vals = {k:int(row[k]) for k in ("tangent","depth","u","v","x","y","candidates",
                                         "native_id","tick","initial_health","after_health")}
        t,d,x,y = (vals[k] for k in ("tangent","depth","x","y"))
        u,v = x-y+size, x+y-size-1
        normal = pitch-1-d if retired else d
        expected = (normal,t) if cols > 1 else (t,normal)
        if (not (0 <= t < pitch and 0 <= d < min(32,pitch)
                 and 1 <= x < pitch and 1 <= y < pitch
                 and abs(x-y) < size and size < x+y <= 3*size)
                or (u,v) != expected
                or (vals["u"],vals["v"]) != (region%cols*pitch+u,region//cols*pitch+v)
                or not 1 <= vals["candidates"] <= pitch):
            raise ValueError("native probe gate projection invalid")
        if (vals["native_id"] <= 0 or vals["tick"] <= 0 or vals["initial_health"] <= 0
                or (vals["after_health"] != 0 if retired else vals["after_health"] <= 0)):
            raise ValueError("native probe health or tick receipt invalid")
        parsed.append(dict(row, **vals))
    if any(parsed[0][k] != parsed[1][k] for k in ("tangent","initial_health")):
        raise ValueError("native probe paired gate or type health mismatch")
    return dict(scope="disposable", source_retired=True, destination_active=True,
                gameplay_transfer=False, performance_comparison=False, regions=parsed)


def collect_native_staging(path, lifecycle):
    """Cross-check new same-ID thaw and held constructor receipts."""
    rows = table(path/"native-staging.csv")
    if len(rows) != 1:
        raise ValueError("native staging requires exactly one receipt")
    row, = rows
    if row["scope"] != "disposable" or any(row[k] != "true" for k in
                                          ("source_thaw","discard","staged_hidden")):
        raise ValueError("native staging lifecycle flags")
    values = {k:int(row[k]) for k in ("source_id","source_restored_id","source_frozen_tick",
        "source_retired_tick","destination_discarded_id","destination_staged_id",
        "destination_staged_tick","destination_active_tick","health","facing","rank")}
    a,b = lifecycle["regions"]
    if (values["source_id"] != a["native_id"] or values["source_restored_id"] != a["native_id"]
            or values["source_retired_tick"] != a["tick"]
            or values["destination_staged_id"] != b["native_id"]
            or values["destination_active_tick"] != b["tick"]
            or values["destination_discarded_id"] <= 0
            or values["destination_discarded_id"] == b["native_id"]):
        raise ValueError("native staging identity mismatch")
    if (values["source_frozen_tick"] <= 0 or values["destination_staged_tick"] <= 0
            or values["source_frozen_tick"]+1 != a["tick"]
            or values["destination_staged_tick"]+1 != b["tick"]
            or values["health"] != a["initial_health"] or values["health"] != b["after_health"]
            or values["facing"] != 64 or values["rank"] != 0):
        raise ValueError("native staging tick or narrow snapshot mismatch")
    return dict(row, **values)


def collect_native_async(path, grid, frame_limit, foreign=False):
    """Cross-check independently ticking native disposable transfer receipts."""
    lifecycle = collect_native_probe(path, grid)
    rows = table(path/"native-async.csv")
    if len(rows) != 1:
        raise ValueError("native async requires exactly one receipt")
    row, = rows
    if row["scope"] != "disposable" or row["cancelled"] != "true" or row["committed"] != "true":
        raise ValueError("native async missing terminal results")
    fields = ("source_id","restored_id","destination_id","discarded_id",
              "source_frozen_tick","source_restored_tick","source_activation_ack_tick","source_retired_tick",
              "destination_staged_tick","destination_active_tick","destination_finalized_tick","source_frames",
              "destination_frames","first_wait_frames","destination_before_poll_frames",
              "source_full","destination_full","health","facing","rank")
    v = {k:int(row[k]) for k in fields}
    a,b = lifecycle["regions"]
    if (v["source_id"] != a["native_id"] or v["restored_id"] != a["native_id"]
            or v["destination_id"] != b["native_id"] or v["discarded_id"] <= 0
            or v["discarded_id"] == v["destination_id"]
            or v["source_retired_tick"] != a["tick"] or v["destination_active_tick"] != b["tick"]):
        raise ValueError("native async identity mismatch")
    if (not 0 <= v["source_frozen_tick"] < v["source_restored_tick"] < v["source_activation_ack_tick"]
            or v["source_activation_ack_tick"]+1 != v["source_retired_tick"]
            or not 0 < v["destination_staged_tick"] < v["destination_active_tick"] <= v["destination_finalized_tick"]
            or not 3 <= v["first_wait_frames"] <= v["source_frames"] <= frame_limit
            or not 1 <= v["destination_before_poll_frames"] < v["destination_frames"] <= frame_limit
            or v["source_restored_tick"]-v["source_frozen_tick"] < v["first_wait_frames"]
            or v["source_retired_tick"]-v["source_frozen_tick"] > v["source_frames"]
            or v["destination_active_tick"]-v["destination_staged_tick"] > v["destination_frames"]
            or v["source_full"] < 1 or v["destination_full"] < 0):
        raise ValueError("native async frame progress or saturation mismatch")
    if (v["health"] != a["initial_health"] or v["health"] != b["after_health"]
            or not 0 <= v["facing"] <= 255 or v["rank"] != 0):
        raise ValueError("native async narrow snapshot mismatch")
    routes = table(path/"native-route.csv")
    if len(routes) != 1:
        raise ValueError("native handoff requires one global route receipt")
    route, = routes
    expected = dict(match_id=1, origin=int(a["region"]), serial=1, player=0,
                    source_id=v["source_id"], destination_region=int(b["region"]),
                    destination_id=v["destination_id"], final_epoch=2)
    if route["scope"] != "disposable" or any(int(route[k]) != value for k,value in expected.items()):
        raise ValueError("native global identity or epoch mismatch")
    movements = table(path/"native-movement.csv")
    if len(movements) != 1:
        raise ValueError("native handoff requires one movement receipt")
    movement, = movements
    m = {k:int(movement[k]) for k in ("region","source_id","start_x","start_y","gate_x","gate_y","movement_frames","facing")}
    x,y=m["start_x"],m["start_y"]
    _,_,size=grid
    if (movement["scope"] != "disposable" or m["region"] != int(a["region"])
            or m["source_id"] != v["source_id"] or (m["gate_x"],m["gate_y"]) != (a["x"],a["y"])
            or not (1 <= x < 2*size and 1 <= y < 2*size and abs(x-y)<size and size<x+y<=3*size)
            or max(abs(x-m["gate_x"]),abs(y-m["gate_y"])) != 1
            or not 1 <= m["movement_frames"] <= v["source_frozen_tick"]
            or m["movement_frames"] + v["source_retired_tick"] - v["source_frozen_tick"] > v["source_frames"]
            or m["facing"] != v["facing"]):
        raise ValueError("native approach movement receipt invalid")
    proxies = table(path/"native-proxy-house.csv")
    if len(proxies) != 1:
        raise ValueError("native parking probe requires exactly one proxy receipt")
    proxy, = proxies
    before, after = int(proxy["houses_before"]), int(proxy["houses_after"])
    if (proxy["scope"] != ("disposable_foreign" if foreign else "disposable_parking") or int(proxy["player"]) != 0
            or int(proxy["source_region"]) != int(a["region"])
            or int(proxy["destination_region"]) != int(b["region"])
            or proxy["source_home"] != a["native_owner"]
            or proxy["proxy_house"] != b["native_owner"]
            or proxy["proxy_house"].upper() != "VERA_FED_PROXY_0"
            or not proxy["destination_home"] or proxy["destination_home"].upper() == proxy["proxy_house"].upper()
            or not proxy["country"] or before < 2 or after != before + 1
            or proxy["passive"] != str(not foreign).lower()
            or any(proxy[k] != "true" for k in ("wallet_zero","owner_verified","sole_actor"))):
        raise ValueError("native parking proxy binding or wallet receipt invalid")
    combat=None
    if foreign:
        combat_rows=table(path/"native-combat.csv")
        if len(combat_rows)!=1:
            raise ValueError("foreign unit requires one damage receipt")
        record,=combat_rows
        combat={k:int(record[k]) for k in ("region","attacker","target","before","after","frames")}
        if (record["scope"]!="disposable_foreign" or combat["region"]!=int(b["region"])
                or combat["target"]!=v["destination_id"] or combat["attacker"]<=0
                or combat["attacker"] in (v["discarded_id"],v["destination_id"])
                or combat["before"]!=v["health"] or not 0<combat["after"]<combat["before"]
                or not 1<=combat["frames"]<=v["destination_frames"]):
            raise ValueError("foreign combat damage receipt invalid")
    return dict(scope="disposable_native_async", lifecycle=lifecycle,
                transfer=dict(row, **v), route=route, movement=m, parking_proxy=proxy, combat_proxy=foreign, combat_damage=combat, gameplay_transfer=False,
                performance_comparison=False)


def collect_joint_live(path, grid, computers):
    """Check actual server evidence, not benchmark comparability."""
    cols, rows, size = grid
    n, pitch = cols*rows, 2*size
    roster = table(path/"joint-roster.csv")
    if len(roster) != n*(computers+1):
        raise ValueError("joint home roster count mismatch")
    names = set()
    for i, p in enumerate(roster):
        region, slot = divmod(i, computers+1)
        key = region, p["native_house"].strip().lower()
        if (int(p["player"]), int(p["region"]), int(p["local_slot"]), p["kind"]) != (
                i, region, slot, "Local" if slot == 0 else "Computer") or not key[1] or key in names:
            raise ValueError("joint home roster identity mismatch")
        names.add(key)
    routes = table(path/"joint-route.csv")
    if [r["leg"] for r in routes] != ["seed", "outbound", "inside", "return"]:
        raise ValueError("joint roundtrip evidence missing")
    peer = int(routes[1]["region"])
    if peer not in {1 if cols>1 else -1, cols if rows>1 else -1}:
        raise ValueError("joint non-cardinal seam")
    for i, r in enumerate(routes):
        region = peer if i in (1,2) else 0
        epoch = (0,1,1,2)[i]
        u,v = int(r["u"]),int(r["v"])
        lu,lv = u-region%cols*pitch,v-region//cols*pitch
        if (int(r["match_id"]),int(r["origin"]),int(r["serial"]),int(r["player"]),
                int(r["epoch"]),int(r["region"])) != (1,0,1,0,epoch,region):
            raise ValueError("joint identity/epoch mismatch")
        x,y=(lu+lv+1)//2,(lv-lu+2*size+1)//2
        if (not (0<=lu<pitch and 0<=lv<pitch and 1<=x<pitch and 1<=y<pitch
                and abs(x-y)<size and size<x+y<=3*size) or (lu+lv+1)%2!=0
                or int(r["native_id"])<=0 or int(r["health"])<=0
                or r["health"]!=routes[0]["health"] or r["stale_refused"]!=str(i in (1,3)).lower()):
            raise ValueError("joint observed cell, life or stale fence mismatch")
    if (routes[1]["u"],routes[1]["v"]) == (routes[2]["u"],routes[2]["v"]) or routes[1]["native_id"] != routes[2]["native_id"]:
        raise ValueError("joint destination continuation not proven")
    regions = table(path/"joint-regions.csv")
    if len(regions)!=n:
        raise ValueError("joint missing owner report")
    for i,r in enumerate(regions):
        if (int(r["region"])!=i or r["reason"]!="Requested" or min(int(r[k]) for k in
                ("frames","tick","objects","total_work_us","max_frame_work_us"))<=0
                or int(r["max_frame_work_us"])>int(r["total_work_us"])):
            raise ValueError("joint owner termination or progress mismatch")
    return dict(scope="live_fixture",roundtrip=True,stale_refused=True,
                home_seats=len(roster),regions=regions,routes=routes,
                performance_comparison=False,complete_gameplay=False)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("exe", "ra2-dir", "out"):
        p.add_argument("--" + name, type=Path, required=True)
    source = p.add_mutually_exclusive_group(required=True)
    source.add_argument("--map", type=Path, action="append")
    source.add_argument("--layout", type=Path, help="verified compiler layout.json")
    p.add_argument("--source-map", type=Path, help="optional same-source monolithic 120-seat reference (requires --layout)")
    p.add_argument("--cpus", required=True, help="eight logical CPU IDs, e.g. 0,1,2,3,4,5,6,7")
    p.add_argument("--instances", type=int)
    p.add_argument("--computers", type=int)
    p.add_argument("--workers", type=int, default=4)
    p.add_argument("--ticks", type=int)
    p.add_argument("--warmup", type=int)
    p.add_argument("--seed", type=int, default=24301)
    p.add_argument("--difficulty", choices=("mixed", "easy", "normal", "hard", "vera"), default="hard")
    p.add_argument("--grid", help="logical region grid COLSxROWS")
    p.add_argument("--tile-size", type=int, help="native square Map Size")
    p.add_argument("--viewport", help="U,V,W,H, defaults to whole grid")
    p.add_argument("--control-smoke-only", action="store_true",
                   help="short active local control test, no timing comparison")
    p.add_argument("--native-transfer-probe-only", action="store_true",
                   help="two disposable native worlds; no timing comparison or live handoff")
    p.add_argument("--native-async-probe-only", action="store_true",
                   help="two independently ticking disposable native worlds; cancel and commit")
    p.add_argument("--joint-live-smoke-only", action="store_true", help="live native roundtrip fixture; no timing comparison")
    p.add_argument("--native-combat-proxy", action="store_true",help="with async probe: non-passive foreign role and local attack damage")
    p.add_argument("--stored-view-smoke", action="store_true",
                   help="with --control-smoke-only, use old whole-grid physical scan")
    p.add_argument("--parallel-first", action="store_true", help="reverse order for a repeat")
    a = p.parse_args()
    try:
        a.ticks = (256 if a.native_async_probe_only else 2 if a.native_transfer_probe_only else 60 if a.control_smoke_only else 3000) if a.ticks is None else a.ticks
        a.warmup = (0 if a.control_smoke_only or a.native_transfer_probe_only or a.native_async_probe_only or a.joint_live_smoke_only else 300) if a.warmup is None else a.warmup
        layout = None
        if a.layout:
            layout, a.map, starts = compiled_layout(a.layout.resolve())
            n = len(a.map)
            if (a.instances not in (None,n) or a.computers not in (None,starts-1)
                    or a.grid not in (None,layout["grid"])
                    or a.tile_size not in (None,layout["tile_size"])):
                raise ValueError("requested options conflict with compiled layout")
            a.instances, a.computers = n, starts-1
            a.grid, a.tile_size = layout["grid"], layout["tile_size"]
        else:
            a.instances = 4 if a.instances is None else a.instances
            a.computers = 29 if a.computers is None else a.computers
        if a.source_map:
            if not layout or not 2 <= layout["source_starts"] <= 120:
                raise ValueError("--source-map requires compiled layout with 2..120 seats")
            if sha256(a.source_map) != layout["source_sha256"]:
                raise ValueError("source map hash does not match compiler layout")
        cpus = [int(i) for i in a.cpus.split(",")]
        if len(cpus) != 8 or len(set(cpus)) != 8 or min(cpus) < 0:
            raise ValueError("exactly eight distinct nonnegative CPU IDs required")
        if not (1 <= a.instances <= 7 and 1 <= a.workers <= 8-a.instances
                and 1 <= a.computers <= 119 and 0 <= a.warmup < a.ticks <= 1_000_000
                and 0 <= a.seed <= 2**32-a.instances
                and len(a.map) in (1, a.instances)):
            raise ValueError("invalid frame, map, seat or eight-thread budget")
        grid = None
        view = None
        if a.grid is not None or a.tile_size is not None or a.viewport is not None:
            if a.grid is None or a.tile_size is None:
                raise ValueError("grid requires --grid and --tile-size")
            cols, rows = map(int, a.grid.split("x"))
            if not (cols > 0 and rows > 0 and cols*rows == a.instances and 16 <= a.tile_size <= 500):
                raise ValueError("grid count or tile size invalid")
            grid = (cols, rows, a.tile_size)
            view = tuple(map(int, a.viewport.split(","))) if a.viewport else (
                0, 0, 2*a.tile_size*cols, 2*a.tile_size*rows)
            if len(view) != 4 or not all(0 <= v <= 2**32-1 for v in view) or min(view[2:]) == 0:
                raise ValueError("invalid viewport")
        if a.joint_live_smoke_only and (a.control_smoke_only or a.native_transfer_probe_only
                or a.native_async_probe_only or a.native_combat_proxy or a.stored_view_smoke
                or grid is None or a.instances < 2 or a.source_map or a.viewport or a.warmup):
            raise ValueError("joint smoke needs exclusive grid mode (>=2 regions), no source-map/viewport/warmup")
        if a.native_combat_proxy and not a.native_async_probe_only:
            raise ValueError("--native-combat-proxy requires --native-async-probe-only")
        if a.stored_view_smoke and not a.control_smoke_only:
            raise ValueError("--stored-view-smoke requires --control-smoke-only")
        if a.control_smoke_only and (grid is None or a.instances < 2 or a.source_map or a.viewport):
            raise ValueError("control smoke requires a grid, >=2 regions, no source-map or viewport")
        if a.native_transfer_probe_only and (a.control_smoke_only or grid is None
                or a.instances < 2 or a.source_map or a.viewport or a.ticks != 2 or a.warmup != 0):
            raise ValueError("native probe requires grid >=2 regions, two frames, no control smoke/source-map/viewport")
        if a.native_async_probe_only and (a.control_smoke_only or a.native_transfer_probe_only
                or grid is None or a.instances < 2 or a.source_map or a.viewport
                or not 16 <= a.ticks <= 1024 or a.warmup != 0):
            raise ValueError("native async probe needs exclusive grid mode, frame limit 16..1024, no source-map/viewport")
        actual = pin(cpus)
        exe, retail, out = a.exe.resolve(), a.ra2_dir.resolve(), a.out.resolve()
        maps = [m.resolve() for m in a.map]
        metadata = dict(cpus=actual, executable_sha256=sha256(exe),
                        maps=[dict(path=str(m), sha256=sha256(m)) for m in maps],
                        instances=a.instances, computers=a.computers, workers=a.workers,
                        ticks=a.ticks, warmup=a.warmup, seed=a.seed, difficulty=a.difficulty)
        metadata.update(grid=grid, viewport=view)
        if a.joint_live_smoke_only:
            metadata.update(ticks=None,viewport=None,termination="explicit roundtrip shutdown")
        if layout:
            metadata.update(compiled_layout=layout, layout_sha256=sha256(a.layout))
        if a.source_map:
            metadata["source_map"] = dict(path=str(a.source_map.resolve()),sha256=sha256(a.source_map))
        out.mkdir()
        (out / "inputs.json").write_text(json.dumps(metadata, indent=2), encoding="utf-8")
        if a.joint_live_smoke_only:
            command = [str(exe), "--ra2-dir", str(retail), "--out", str(out/"joint"),
                       "--instances", str(a.instances), "--computers", str(a.computers),
                       "--workers", str(a.workers), "--seed", str(a.seed),
                       "--difficulty", a.difficulty, "--grid", a.grid, "--tile-size", str(a.tile_size),
                       "--joint-live-smoke"]
            for m in maps:
                command.extend(("--map", str(m)))
            log_path=out/"joint-live.log"
            with log_path.open("w", encoding="utf-8") as log:
                subprocess.run(command, stdout=log, stderr=subprocess.STDOUT, check=True)
            if "joint_live_finished roundtrip=true stale_refused=true detached=true scope=live_fixture" not in log_path.read_text(encoding="utf-8"):
                raise ValueError("missing live roundtrip success marker")
            result=collect_joint_live(out/"joint",grid,a.computers)
            summary=dict(**metadata,joint_live=result)
            (out/"joint-live-summary.json").write_text(json.dumps(summary,indent=2),encoding="utf-8")
            print(json.dumps(summary,indent=2))
            return
        if a.native_async_probe_only:
            command = [str(exe), "--ra2-dir", str(retail), "--out", str(out/"native"),
                       "--instances", str(a.instances), "--computers", str(a.computers),
                       "--workers", str(a.workers), "--ticks", str(a.ticks), "--seed", str(a.seed),
                       "--difficulty", a.difficulty, "--grid", a.grid, "--tile-size", str(a.tile_size),
                       "--native-async-probe"]
            if a.native_combat_proxy:
                command.append("--native-combat-proxy")
            for m in maps:
                command.extend(("--map", str(m)))
            log_path = out/"native-async.log"
            with log_path.open("w", encoding="utf-8") as log:
                subprocess.run(command, stdout=log, stderr=subprocess.STDOUT, check=True)
            if "native_async_finished cancelled=true committed=true source_retired=true destination_active=true activation_before_retire=true scope=disposable" not in log_path.read_text(encoding="utf-8"):
                raise ValueError("missing native async success marker")
            report = collect_native_async(out/"native", grid, a.ticks,a.native_combat_proxy)
            summary = dict(**metadata, native_async=report)
            (out/"native-async-summary.json").write_text(json.dumps(summary,indent=2),encoding="utf-8")
            print(json.dumps(summary,indent=2))
            return
        if a.native_transfer_probe_only:
            command = [str(exe), "--ra2-dir", str(retail), "--out", str(out/"native"),
                       "--instances", str(a.instances), "--computers", str(a.computers),
                       "--workers", str(a.workers), "--ticks", "2", "--seed", str(a.seed),
                       "--difficulty", a.difficulty, "--grid", a.grid, "--tile-size", str(a.tile_size),
                       "--native-transfer-probe"]
            for m in maps:
                command.extend(("--map", str(m)))
            log_path = out/"native-probe.log"
            with log_path.open("w", encoding="utf-8") as log:
                subprocess.run(command, stdout=log, stderr=subprocess.STDOUT, check=True)
            if "native_probe_finished source_retired=true destination_active=true scope=disposable" not in log_path.read_text(encoding="utf-8"):
                raise ValueError("missing native probe success marker")
            report = collect_native_probe(out/"native", grid)
            if "native_staging_finished thaw=true discard=true staged_hidden=true scope=disposable" not in log_path.read_text(encoding="utf-8"):
                raise ValueError("missing native staging success marker")
            staging = collect_native_staging(out/"native", report)
            summary = dict(**metadata, native_probe=report, native_staging=staging)
            (out/"native-probe-summary.json").write_text(json.dumps(summary,indent=2),encoding="utf-8")
            print(json.dumps(summary,indent=2))
            return
        if a.control_smoke_only:
            command = [str(exe), "--ra2-dir", str(retail), "--out", str(out/"control"),
                       "--instances", str(a.instances), "--computers", str(a.computers),
                       "--workers", str(a.workers), "--ticks", str(a.ticks),
                       "--seed", str(a.seed), "--difficulty", a.difficulty,
                       "--grid", a.grid, "--tile-size", str(a.tile_size), "--control-smoke"]
            if a.stored_view_smoke:
                command.append("--stored-view-smoke")
            for m in maps:
                command.extend(("--map", str(m)))
            log_path = out/"control.log"
            with log_path.open("w", encoding="utf-8") as log:
                subprocess.run(command, stdout=log, stderr=subprocess.STDOUT, check=True)
            if "control_smoke_finished coordinator_checks=true all_regions_pass=true" not in log_path.read_text(encoding="utf-8"):
                raise ValueError("missing coordinator control smoke success marker")
            reports = collect_control_smoke(out/"control", a.instances, a.computers, a.ticks)
            economy = collect_economy_smoke(out/"control", a.instances, a.computers, a.ticks, reports)
            viewport = collect_view_smoke(out/"control", grid, a.computers, a.ticks, reports,
                                          "Stored" if a.stored_view_smoke else "Indexed")
            border = collect_border_smoke(out/"control", grid, a.computers, a.ticks, reports)
            migration = collect_migration_smoke(out/"control")
            transport = collect_transport_smoke(out/"control")
            identity = collect_identity_smoke(out/"control")
            summary = dict(**metadata, control_smoke_passed=True, economy_projection_passed=True,
                           viewport_projection_passed=True, border_exchange_validated=True, regions=reports, economy=economy, live_view=viewport, border=border, migration_mock=migration, migration_transport=transport, identity_contract=identity)
            (out/"control-summary.json").write_text(json.dumps(summary,indent=2),encoding="utf-8")
            print(json.dumps(summary,indent=2))
            return
        summaries, signatures, projections = {}, {}, {}
        order = ("parallel", "serial") if a.parallel_first else ("serial", "parallel")
        for mode in order:
            command = [str(exe), "--ra2-dir", str(retail), "--out", str(out / mode),
                       "--instances", str(a.instances), "--computers", str(a.computers),
                       "--workers", str(a.workers), "--ticks", str(a.ticks),
                       "--seed", str(a.seed), "--difficulty", a.difficulty, "--mode", mode]
            if grid:
                command.extend(("--grid", a.grid, "--tile-size", str(a.tile_size),
                                "--viewport", ",".join(map(str, view))))
            for m in maps:
                command.extend(("--map", str(m)))
            with (out / f"{mode}.log").open("w", encoding="utf-8") as log:
                subprocess.run(command, stdout=log, stderr=subprocess.STDOUT, check=True)
            summaries[mode], signatures[mode] = collect(out / mode, mode, a.instances,
                a.computers, a.workers, a.ticks, a.warmup)
            if grid:
                projections[mode] = collect_projection(out / mode, *grid, view, summaries[mode]["regions"])
        matched = signatures["serial"] == signatures["parallel"]
        projection_equal = projections["serial"] == projections["parallel"] if grid else None
        matched = matched and projection_equal is not False
        summary = dict(**metadata, workload_equal=matched, projection_equal=projection_equal, order=order, **summaries,
                       speedup=summaries["serial"]["elapsed_ms"]/summaries["parallel"]["elapsed_ms"])
        (out / "comparison.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
        # Optional same authored source, but not an equivalent simulation:
        # one native battle has 1 passive player and N-1 AI; partition has
        # one passive player in each region and no cross-region combat.
        if a.source_map and matched:
            source_computers = layout["source_starts"]-1
            source_workers = 7
            command = [str(exe), "--ra2-dir", str(retail), "--out", str(out/"source"),
                       "--map", str(a.source_map.resolve()), "--instances", "1",
                       "--computers", str(source_computers), "--workers", str(source_workers),
                       "--ticks", str(a.ticks), "--seed", str(a.seed),
                       "--difficulty", a.difficulty, "--mode", "parallel",
                       "--grid", "1x1", "--tile-size", str(layout["source_size"])]
            with (out/"source.log").open("w", encoding="utf-8") as log:
                subprocess.run(command, stdout=log, stderr=subprocess.STDOUT, check=True)
            reference, _ = collect(out/"source", "parallel", 1, source_computers,
                                   source_workers, a.ticks, a.warmup)
            size = layout["source_size"]
            collect_projection(out/"source", 1, 1, size, (0,0,2*size,2*size), reference["regions"])
            summary.update(source_reference=reference, source_reference_workers=source_workers,
                           source_reference_ai=source_computers,
                           source_reference_elapsed_ratio=reference["elapsed_ms"]/summaries["parallel"]["elapsed_ms"],
                           source_reference_comparable_gameplay=False)
        (out / "comparison.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
        print(json.dumps(summary, indent=2))
        if not matched:
            raise ValueError("hash, object trajectory or projected entity records differ; speedup invalid")
    except (ValueError, OSError, KeyError, subprocess.CalledProcessError) as error:
        p.exit(1, f"federation benchmark: {error}\n")


if __name__ == "__main__":
    main()
