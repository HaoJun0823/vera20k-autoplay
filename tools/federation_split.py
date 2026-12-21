#!/usr/bin/env python3
"""Strict offline cutter for synthetic flat TEMPERATE skirmish maps.

Only the literal LZO / literal+RLE LCW profile written by tools.scale_map
is supported. Unsupported sections, geometry, overlays or content in
cut seams are errors, not best-effort transformations.
"""
import argparse
import base64
import configparser
import hashlib
import json
import math
import struct
from dataclasses import dataclass
from pathlib import Path

from tools.render_depth_fixture import (
    decode_fixture_lcw, decode_literal_lzo, pack_lcw, pack_lzo,
)
from tools.scale_map import (
    CLEAR_TILE, MIN_PITCH, ORE_OVERLAYS, TREES, grid_starts, in_diamond, match_layout,
)

RECORD = struct.Struct("<hHiBBB")
FLAT = (CLEAR_TILE, 0, 0, 0)
LIGHTING = {"Ambient": "1.0", "Red": "1.0", "Green": "1.0", "Blue": "1.0",
            "Ground": "0.0", "Level": "0.032"}
SECTIONS = {"Basic", "Map", "Lighting", "Waypoints", "Terrain",
            "OverlayPack", "OverlayDataPack", "IsoMapPack5"}
MAX_FILE_BYTES = 32 * 1024 * 1024


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def cells(n):
    return ((x, y) for y in range(1, 2*n) for x in range(1, 2*n)
            if in_diamond(n, x, y))


def project(n, x, y):
    return x-y+n, x+y-n-1


def local(n, u, v):
    if not (0 <= u < 2*n and 0 <= v < 2*n and (u+v) % 2 == 1):
        return None
    x, y = (u+v+1)//2, (v-u+2*n+1)//2
    return (x, y) if 0 < x < 2*n and 0 < y < 2*n and in_diamond(n, x, y) else None


def route(n, axis, xy):
    u, v = project(n*axis, *xy)
    pitch = 2*n
    col, row = u//pitch, v//pitch
    if not (0 <= col < axis and 0 <= row < axis):
        return None
    native = local(n, u % pitch, v % pitch)
    return (row*axis+col, native) if native else None


def playable(n, xy):
    # Exact flat height-zero bounds of the writer's LocalSize=2,4,n-4,n-8,
    # after the engine clips the height to n-10. Do not put source features
    # into nonplayable per-tile guards. This is not pathfinding validation.
    u, v = project(n, *xy)
    return 4 < u < 2*n-4 and 8 <= v <= 2*n-11


def unpack(section, decode, limit):
    entries = list(section.items())
    if [key for key, _ in entries] != [str(i) for i in range(1, len(entries)+1)]:
        raise ValueError("packed section must use ordered consecutive keys")
    raw = base64.b64decode("".join(value for _, value in entries), validate=True)
    output = bytearray()
    offset = 0
    while offset < len(raw):
        if offset+4 > len(raw):
            raise ValueError("truncated chunk header")
        src, dst = struct.unpack_from("<HH", raw, offset)
        offset += 4
        if not 0 < src <= 16384 or not 0 < dst <= 8192 or offset+src > len(raw):
            raise ValueError("invalid packed chunk extent")
        if len(output)+dst > limit:
            raise ValueError("packed section exceeds expected extent")
        # Fixture decoder is intentionally narrow. Bound pathological RLE
        # expansion by requiring canonical writer chunk size after decoding.
        if decode is decode_fixture_lcw:
            block = decode_lcw_bounded(raw[offset:offset+src], dst)
        else:
            block = decode(raw[offset:offset+src])
        if len(block) != dst:
            raise ValueError("packed chunk length mismatch")
        output.extend(block)
        offset += src
    return output


def decode_lcw_bounded(raw, expected):
    # Validate the command stream and its expansion before using the existing
    # independent fixture decoder; never allocate a claimed overlarge repeat.
    i, expanded = 0, 0
    while i < len(raw):
        op = raw[i]
        i += 1
        if op == 0x80:
            if i != len(raw) or expanded != expected:
                raise ValueError("invalid LCW terminator or length")
            return decode_fixture_lcw(raw)
        if op == 0xfe:
            if i+3 > len(raw):
                raise ValueError("truncated LCW repeat")
            expanded += struct.unpack_from("<H", raw, i)[0]
            i += 3
        elif 0x81 <= op <= 0xbf:
            count = op & 63
            expanded += count
            i += count
        else:
            raise ValueError("unsupported LCW command")
        if i > len(raw) or expanded > expected:
            raise ValueError("LCW extent exceeded")
    raise ValueError("missing LCW terminator")


def key_cell(raw):
    if not raw.isdecimal() or len(raw) > 6:
        raise ValueError("invalid native cell key")
    y, x = divmod(int(raw), 1000)
    return x, y


@dataclass
class FlatMap:
    size: int
    starts: list
    ore: dict
    trees: dict
    local_size: tuple | None = None


def read_map(path, expected_local_size=None):
    if path.stat().st_size > MAX_FILE_BYTES:
        raise ValueError("input exceeds strict fixture size limit")
    ini = configparser.ConfigParser(interpolation=None, strict=True)
    ini.optionxform = str
    ini.read_string(path.read_text(encoding="utf-8-sig"))
    if ini.defaults() or not set(ini.sections()) <= SECTIONS:
        raise ValueError(f"unsupported sections: {sorted(set(ini.sections())-SECTIONS)}")
    required = SECTIONS-{"Terrain"}
    if not required <= set(ini.sections()):
        raise ValueError("missing required map section")
    basic = dict(ini["Basic"])
    if set(basic)-{"Name", "MaxPlayers", "NewINIFormat", "MultiplayerOnly", "Official"}:
        raise ValueError("unsupported Basic field")
    if basic.get("NewINIFormat") != "4" or basic.get("MultiplayerOnly") != "1" or basic.get("Official") != "no":
        raise ValueError("expected generated multiplayer map profile")
    header = dict(ini["Map"])
    values = [int(i) for i in header.get("Size", "").split(",")]
    if len(values) != 4 or values[:2] != [0, 0] or values[2] != values[3]:
        raise ValueError("only zero-origin square Size supported")
    n = values[2]
    raw = expected_local_size or (2,4,n-4,n-8)
    if not 16 <= n <= 500 or header != {
        "Theater": "TEMPERATE", "Size": f"0,0,{n},{n}",
        "LocalSize": ",".join(map(str,raw)),
    } or dict(ini["Lighting"]) != LIGHTING:
        raise ValueError("unsupported header or lighting profile")
    expected = set(cells(n))
    data = unpack(ini["IsoMapPack5"], decode_literal_lzo, len(expected)*RECORD.size)
    if len(data) != len(expected)*RECORD.size:
        raise ValueError("incomplete explicit terrain")
    for x,y,*tile in RECORD.iter_unpack(data):
        if tuple(tile) != FLAT or (x,y) not in expected:
            raise ValueError("non-flat, duplicate or out-of-bounds tile")
        expected.remove((x,y))
    if expected:
        raise ValueError("missing source terrain cells")
    # Native overlay grid may be explicitly 1024 even on a small map.
    overlay = unpack(ini["OverlayPack"], decode_fixture_lcw, 1024**2)
    density = unpack(ini["OverlayDataPack"], decode_fixture_lcw, 1024**2)
    width = math.isqrt(len(overlay))
    if width not in (512,1024) or width**2 != len(overlay) or len(density) != len(overlay) or width < 2*n:
        raise ValueError("invalid native overlay array")
    ore = {}
    for index, (kind, amount) in enumerate(zip(overlay, density)):
        if kind == 255 and amount == 0:
            continue
        y, x = divmod(index, width)
        if kind not in ORE_OVERLAYS or amount > 11 or not in_diamond(n, x, y):
            raise ValueError(f"unsupported overlay or density at {(x,y)}")
        ore[x,y] = (kind, amount)
    trees = {}
    for key, value in ini["Terrain"].items() if "Terrain" in ini else ():
        xy = key_cell(key)
        if value not in TREES or not in_diamond(n, *xy) or xy in trees or xy in ore:
            raise ValueError(f"unsupported or duplicate terrain at {xy}")
        trees[xy] = value
    waypoints = ini["Waypoints"]
    if not 2 <= len(waypoints) <= 120 or set(waypoints) != {str(i) for i in range(len(waypoints))}:
        raise ValueError("waypoints must be exactly contiguous player starts (2..120)")
    if basic.get("MaxPlayers", str(len(waypoints))) != str(len(waypoints)):
        raise ValueError("MaxPlayers must match starts")
    starts = [key_cell(waypoints[str(i)]) for i in range(len(waypoints))]
    if len(set(starts)) != len(starts) or any(
        not in_diamond(n,*xy) or xy in ore or xy in trees for xy in starts
    ):
        raise ValueError("invalid or occupied start")
    return FlatMap(n, starts, ore, trees, expected_local_size)


def write_map(path, scene, name):
    n = scene.size
    raw = ",".join(map(str,scene.local_size or (2,4,n-4,n-8)))
    width = 512 if n <= 256 else 1024
    overlay, density = bytearray(b"\xff")*(width**2), bytearray(width**2)
    for (x,y),(kind,amount) in scene.ore.items():
        overlay[y*width+x], density[y*width+x] = kind,amount
    tiles = b"".join(RECORD.pack(x,y,*FLAT) for x,y in cells(n))
    waypoints = "\n".join(f"{i}={y*1000+x}" for i,(x,y) in enumerate(scene.starts))
    terrain = "\n".join(f"{y*1000+x}={kind}" for (x,y),kind in sorted(scene.trees.items()))
    path.write_text(f"""[Basic]
Name={name}
MaxPlayers={len(scene.starts)}
NewINIFormat=4
MultiplayerOnly=1
Official=no

[Map]
Theater=TEMPERATE
Size=0,0,{n},{n}
LocalSize={raw}

[Lighting]
"""+"\n".join(f"{k}={v}" for k,v in LIGHTING.items())+f"""

[Waypoints]
{waypoints}

[Terrain]
{terrain}

[OverlayPack]
{pack_lcw(overlay)}

[OverlayDataPack]
{pack_lcw(density)}

[IsoMapPack5]
{pack_lzo(tiles)}
""", encoding="ascii")


def padded_bounds(n,axis,r,pad=8):
    col,row=r%axis,r//axis
    left=pad+2 if col==0 else pad-1
    top=pad+4 if row==0 else pad
    right=pad+n-2 if col==axis-1 else pad+n
    bottom=pad+n-6 if row==axis-1 else pad+n-1
    return left,top,right-left,bottom-top


def padded_route(n,axis,xy,pad=8):
    u,v=project(n*axis,*xy)
    col,row=u//(2*n),v//(2*n)
    if not (0<=col<axis and 0<=row<axis):
        return None
    native=local(n+2*pad,u%(2*n)+2*pad,v%(2*n)+2*pad)
    return (row*axis+col,native) if native else None


def split_padded(scene,axis,pad=8):
    if pad!=8 or not 2<=axis<=5 or scene.size%axis or scene.size//axis<16:
        raise ValueError("padded split requires padding 8 and an evenly divisible square grid")
    n=scene.size//axis
    native=n+2*pad
    regions=[FlatMap(native,[],{}, {},padded_bounds(n,axis,r,pad)) for r in range(axis**2)]
    routes=[]
    def locate(xy):
        hit=padded_route(n,axis,xy,pad)
        if hit is None or not playable(scene.size,xy):
            raise ValueError(f"source feature outside playable map at {xy}")
        return hit
    for i,xy in enumerate(scene.starts):
        r,p=locate(xy)
        routes.append(dict(source_start=i,region=r,local_waypoint=len(regions[r].starts),
                           source_cell=list(xy),local_cell=list(p)))
        regions[r].starts.append(p)
    for field in ("ore","trees"):
        for xy,data in getattr(scene,field).items():
            r,p=locate(xy)
            getattr(regions[r],field)[p]=data
    counts={len(r.starts) for r in regions}
    if len(counts)!=1 or not 2<=next(iter(counts))<=120:
        raise ValueError("regions must have equal 2..120 starts")
    source=covered=playable_count=0
    for xy in cells(scene.size):
        source+=1
        r,p=padded_route(n,axis,xy,pad)
        u,v=project(native,*p)
        restored=local(scene.size,u-2*pad+r%axis*2*n,v-2*pad+r//axis*2*n)
        if restored!=xy:
            raise ValueError("padded coordinate failed exact source round trip")
        if playable(scene.size,xy):
            playable_count+=1
            left,top,width,height=regions[r].local_size
            if not (2*left<u<2*(left+width) and 2*top<=v<=2*(top+height)+1):
                raise ValueError("padded local playfield lost a source playable cell")
        covered+=1
    return regions,routes,dict(source=source,copied=covered,omitted_clear_seam=0,
                               source_playable=playable_count)


def split(scene, axis):
    if not 2 <= axis <= 5 or scene.size % axis or scene.size//axis < 16:
        raise ValueError("square grid must divide source Size into 2..5 tiles per axis")
    n = scene.size//axis
    regions = [FlatMap(n, [], {}, {}) for _ in range(axis**2)]
    start_routes = []
    def locate(xy):
        result = route(n, axis, xy)
        if result is None or not playable(n, result[1]):
            raise ValueError(f"authored feature at {xy} would enter a cut seam/guard")
        return result
    for i, xy in enumerate(scene.starts):
        r, point = locate(xy)
        start_routes.append(dict(source_start=i, region=r, local_waypoint=len(regions[r].starts),
                                 source_cell=list(xy), local_cell=list(point)))
        regions[r].starts.append(point)
    for xy, data in scene.ore.items():
        r, point = locate(xy)
        regions[r].ore[point] = data
    for xy, data in scene.trees.items():
        r, point = locate(xy)
        regions[r].trees[point] = data
    counts = {len(r.starts) for r in regions}
    if len(counts) != 1 or not 2 <= next(iter(counts)) <= 120:
        raise ValueError("regions must have equal 2..120 starts for existing federation runner")
    # Check the real source lattice, not merely the expected cell count.
    # Unique reversible ownership follows from the half-open tile origins.
    owned = [0]*len(regions)
    source = 0
    for xy in cells(scene.size):
        source += 1
        hit = route(n,axis,xy)
        if hit is not None:
            r,p = hit
            u,v = project(n,*p)
            restored = local(scene.size,u+r%axis*2*n,v+r//axis*2*n)
            if restored != xy:
                raise ValueError("source cell failed coordinate round trip")
            owned[r] += 1
    per_tile = sum(1 for _ in cells(n))
    if owned != [per_tile]*len(regions):
        raise ValueError("source lattice does not cover each local allocation diamond")
    copied = sum(owned)
    return regions, start_routes, dict(source=source, copied=copied, omitted_clear_seam=source-copied)


def generate_source(size, axis, seats, *, padded=False):
    if not 16 <= size <= 500 or not 2 <= axis <= 5 or size % axis or size//axis < 16:
        raise ValueError("invalid source size/grid")
    if not 2 <= seats or seats*axis**2 > 120:
        raise ValueError("fixture requires 2..120 total seats")
    n = size//axis
    starts, pitch = grid_starts(n, seats)
    if pitch < MIN_PITCH:
        raise ValueError(f"base spacing {pitch:.1f} below {MIN_PITCH}; enlarge source")
    # Author one global source with balanced start geometry and a single
    # global decoration pass. The source is intentionally designed with
    # empty tile guards BEFORE writing it, not by silently deleting content
    # during cutting.
    global_starts = []
    for r in range(axis**2):
        for xy in starts:
            u,v = project(n,*xy)
            point = local(size, u+r%axis*2*n, v+r//axis*2*n)
            if point is None:
                raise ValueError("fixture start cannot be composed")
            global_starts.append(point)
    ore,trees = match_layout(size, global_starts, pitch)
    def safe(xy):
        if padded:
            return playable(size,xy)
        hit = route(n,axis,xy)
        return hit is not None and playable(n, hit[1])
    scene = FlatMap(size, global_starts,
                    {xy:data for xy,data in ore.items() if safe(xy)},
                    {xy:data for xy,data in trees.items() if safe(xy)})
    # Authoring may reserve empty guard space; the cutter itself never
    # removes authored ore/trees/starts.
    return scene, dict(guard_excluded_ore=len(ore)-len(scene.ore),
                       guard_excluded_trees=len(trees)-len(scene.trees))


def compile_map(source, output, axis, padding=0):
    scene = read_map(source)
    regions, routes, terrain = split_padded(scene,axis,padding) if padding else split(scene, axis)
    output.mkdir()
    entries = []
    for i, region in enumerate(regions):
        name = f"region-{i}.map"
        path = output/name
        write_map(path, region, f"Federation region {i}")
        if read_map(path,region.local_size) != region:
            raise ValueError(f"output region {i} failed exact data round trip")
        entries.append(dict(region=i, map=name, sha256=digest(path),
                            starts=len(region.starts), ore=len(region.ore), trees=len(region.trees)))
    manifest = dict(version=1, source_sha256=digest(source), source_size=scene.size,
                    grid=f"{axis}x{axis}", tile_size=scene.size//axis,
                    source_starts=len(scene.starts), source_ore=len(scene.ore),
                    source_trees=len(scene.trees), terrain=terrain,
                    regions=entries, start_routes=routes)
    if padding:
        manifest.update(version=2,padding=padding,native_size=scene.size//axis+2*padding)
    (output/"layout.json").write_text(json.dumps(manifest,indent=2)+"\n",encoding="utf-8")
    return manifest


def main():
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="action", required=True)
    fixture = sub.add_parser("fixture", help="author one seam-safe flat source")
    fixture.add_argument("--out", type=Path, required=True)
    fixture.add_argument("--size", type=int, default=500)
    fixture.add_argument("--axis", type=int, default=2)
    fixture.add_argument("--seats-per-tile", type=int, default=30)
    fixture.add_argument("--padded", action="store_true", help="author content across internal seams")
    cutter = sub.add_parser("split", help="compile supported source, fail closed")
    cutter.add_argument("--source", type=Path, required=True)
    cutter.add_argument("--out", type=Path, required=True)
    cutter.add_argument("--axis", type=int, default=2)
    cutter.add_argument("--padded", action="store_true", help="opt-in 12C padded native owners")
    a = p.parse_args()
    try:
        if a.action == "fixture":
            if a.out.exists():
                raise ValueError("output already exists")
            scene, report = generate_source(a.size,a.axis,a.seats_per_tile,padded=a.padded)
            write_map(a.out,scene,"Federation global flat fixture")
            print(json.dumps(report))
        else:
            manifest = compile_map(a.source,a.out,a.axis,8 if a.padded else 0)
            print(json.dumps({k:v for k,v in manifest.items() if k!="start_routes"},indent=2))
    except (ValueError, OSError, configparser.Error, struct.error) as error:
        p.exit(1, f"federation split: {error}\n")


if __name__ == "__main__":
    main()
