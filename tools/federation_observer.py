#!/usr/bin/env python3
"""View/record the actual paced joint authority runtime on localhost.

Native entities only; this is a tactical observation, not a game renderer,
a player client or an unpaced benchmark. Uses Python stdlib and a browser.
"""
import argparse
import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import subprocess
import threading
import time
import webbrowser

from tools.authority_bench import pin, sha256
from tools.federation_bench import compiled_layout
from tools.federation_split import read_map, project

MAX_LINE = 2 * 1024 * 1024
CATEGORIES = {"Unit", "Infantry", "Structure", "Aircraft"}


def make_world(layout_path):
    layout, maps, starts = compiled_layout(layout_path)
    cols, rows = map(int, layout["grid"].split("x"))
    size = layout["tile_size"]
    pitch = 2 * size
    terrain = []
    for region, path in enumerate(maps):
        m = read_map(path)
        if m.size != size or len(m.starts) != starts:
            raise ValueError("map does not match compiled layout")
        u0, v0 = region % cols * pitch, region // cols * pitch
        def xy(cell):
            u, v = project(size, *cell)
            return [u0 + u, v0 + v]
        terrain.append(dict(region=region, u=u0, v=v0,
                            ore=[xy(c) for c in m.ore], trees=[xy(c) for c in m.trees],
                            starts=[xy(c) for c in m.starts]))
    return dict(cols=cols, rows=rows, pitch=pitch, size=size, seats=starts*len(maps),
                starts_per_region=starts, terrain=terrain), maps, layout


def validate_frame(frame, world, last_sequence, last_stamps):
    """Validate native feed coverage and identity; no invented global frame."""
    n = world["cols"] * world["rows"]
    pitch = world["pitch"]
    if not isinstance(frame["sequence"], int) or frame["sequence"] <= last_sequence:
        raise ValueError("observer sequence regressed")
    stopped, pending = frame["stopped"], frame["pending"]
    if len(stopped) != n or any(type(s) is not bool for s in stopped):
        raise ValueError("invalid observer owner status")
    if len(set(pending)) != len(pending) or any(type(r) is not int or not 0 <= r < n for r in pending):
        raise ValueError("invalid pending region")
    seen = set(pending)
    new_stamps = dict(last_stamps)
    for sample in frame["regions"]:
        r, stamp = sample["region"], sample["frame"]
        if type(r) is not int or r in seen or not 0 <= r < n or stamp < 0 or stamp < last_stamps.get(r, 0):
            raise ValueError("invalid/regressing observer region")
        seen.add(r)
        new_stamps[r] = stamp
        rows = sample["rows"]
        if (len(rows) > 2048 or not len(rows) <= sample["matched"] <= sample["scanned"] <= 16384
                or type(sample["partial"]) is not bool or
                (sample["matched"] > len(rows) and not sample["partial"])):
            raise ValueError("observer scan bounds exceeded")
        u0, v0 = r % world["cols"] * pitch, r // world["cols"] * pitch
        ids = set()
        for row in rows:
            ident, u, v, player, category, health, strength, type_index = row
            if (not isinstance(ident, str) or not ident.isascii() or not ident.isdecimal()
                    or not 0 < int(ident) < 2**64 or ident in ids
                    or type(u) is not int or type(v) is not int
                    or not u0 < u < u0+pitch or not v0 <= v < v0+pitch or (u+v)%2 != 1
                    or (player is not None and (type(player) is not int or
                        not r*world["starts_per_region"] <= player < (r+1)*world["starts_per_region"]))
                    or category not in CATEGORIES or type(health) is not int or health<=0
                    or type(strength) is not int or type(type_index) is not int or type_index<0):
                raise ValueError("invalid observer actor")
            ids.add(ident)
    if seen != set(range(n)):
        raise ValueError("observer coverage missing a region")
    return frame["sequence"], new_stamps


class Feed:
    def __init__(self, world):
        self.world = world
        self.lock = threading.Lock()
        self.latest = b"null"
        self.status = dict(phase="loading", message="Waiting for native owners", sequence=0)

    def set_status(self, **kw):
        with self.lock:
            self.status.update(**kw)

    def follow(self, path, proc):
        sequence, stamps = 0, {}
        try:
            while not path.exists():
                if proc.poll() is not None:
                    raise ValueError("native process exited before capture")
                time.sleep(.1)
            with path.open("rb") as stream:
                while True:
                    pos = stream.tell()
                    raw = stream.readline(MAX_LINE+1)
                    if len(raw)>MAX_LINE:
                        raise ValueError("observer record exceeds cap")
                    if not raw.endswith(b"\n"):
                        if proc.poll() is not None:
                            if raw:
                                raise ValueError("incomplete final observer record")
                            break
                        stream.seek(pos)
                        time.sleep(.065)
                        continue
                    frame = json.loads(raw)
                    sequence, stamps = validate_frame(frame, self.world, sequence, stamps)
                    with self.lock:
                        self.latest = raw
                        self.status.update(phase="live",message="Native owner observations",sequence=sequence)
            rc=proc.wait()
            if sequence==0:
                raise ValueError("no committed observer samples")
            self.set_status(phase="finished" if rc==0 else "failed",
                            message=f"Native process exited ({rc}); last observation retained",returncode=rc)
        except (OSError, ValueError, TypeError, KeyError) as e:
            self.set_status(phase="failed",message=str(e))
            request_stop(proc)


def request_stop(proc):
    if proc.poll() is None:
        try:
            proc.stdin.write(b"stop\n")
            proc.stdin.flush()
        except OSError:
            pass


def handler(feed, html):
    world = json.dumps(feed.world,separators=(",",":")).encode()
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path=="/":
                data, content=html,"text/html; charset=utf-8"
            elif self.path=="/world":
                data, content=world,"application/json"
            elif self.path=="/frame":
                with feed.lock:
                    data=feed.latest
                content="application/json"
            elif self.path=="/status":
                with feed.lock:
                    data=json.dumps(feed.status).encode()
                content="application/json"
            else:
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Type",content)
            self.send_header("Content-Length",str(len(data)))
            self.send_header("Cache-Control","no-store")
            self.send_header("X-Content-Type-Options","nosniff")
            self.end_headers()
            try:
                self.wfile.write(data)
            except (BrokenPipeError, ConnectionResetError):
                pass
        def log_message(self,*args):
            pass
    return Handler


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ("exe","ra2-dir","layout","out"):
        p.add_argument("--"+name,required=True,type=Path)
    p.add_argument("--cpus",required=True,help="eight logical processor IDs")
    p.add_argument("--workers",type=int,default=3)
    p.add_argument("--ticks",type=int,default=9000)
    p.add_argument("--seed",type=int,default=24301)
    p.add_argument("--difficulty",choices=("mixed","easy","normal","hard","vera"),default="hard")
    p.add_argument("--no-open",action="store_true")
    a=p.parse_args()
    try:
        cpus=list(map(int,a.cpus.split(",")))
        if len(cpus)!=8 or len(set(cpus))!=8 or min(cpus)<0:
            raise ValueError("exactly eight distinct CPU IDs required")
        exe,retail,layout_path,out=(x.resolve() for x in (a.exe,a.ra2_dir,a.layout,a.out))
        if not exe.is_file() or not retail.is_dir() or out.exists():
            raise ValueError("existing executable/retail folder and new output folder required")
        world,maps,layout=make_world(layout_path)
        if world["cols"]!=2 or world["rows"]!=2 or world["seats"]!=120 or not 1<=a.workers<=4 or not 1<=a.ticks<=100000 or not 0<=a.seed<=2**32-4:
            raise ValueError("observer expects verified 2x2 120-seat layout and bounded frames/CPU budget")
        html=Path(__file__).with_name("federation_observer.html").read_bytes()
        actual=pin(cpus)
        cmd=[str(exe),"--ra2-dir",str(retail),"--out",str(out/"native"),
             "--instances","4","--computers","29","--workers",str(a.workers),"--ticks",str(a.ticks),
             "--seed",str(a.seed),"--difficulty",a.difficulty,"--grid",layout["grid"],
             "--tile-size",str(layout["tile_size"]),"--joint-observe"]
        for m in maps: cmd+=["--map",str(m)]
        out.mkdir()
        (out/"inputs.json").write_text(json.dumps(dict(cpus=actual,scope="live_tactical_observer",
            performance_comparison=False,command=cmd,exe_sha256=sha256(exe),layout_sha256=sha256(layout_path),
            layout=layout),indent=2),encoding="utf-8")
        feed=Feed(world)
        with ThreadingHTTPServer(("127.0.0.1",0),handler(feed,html)) as server, (out/"native.log").open("wb") as log:
            proc=subprocess.Popen(cmd,stdin=subprocess.PIPE,stdout=log,stderr=subprocess.STDOUT)
            follower=threading.Thread(target=feed.follow,args=(out/"native"/"observer.jsonl",proc),daemon=True)
            follower.start()
            url=f"http://127.0.0.1:{server.server_port}/"
            print(f"Observer: {url}\nRecord the browser window; Ctrl+C stops the server. It keeps the final observation after the match.",flush=True)
            if not a.no_open:
                webbrowser.open(url)
            try:
                server.serve_forever(poll_interval=.2)
            except KeyboardInterrupt:
                pass
            finally:
                request_stop(proc)
                try:
                    proc.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    proc.terminate()
                    proc.wait(timeout=10)
                follower.join(timeout=3)
        return 0 if proc.returncode==0 and feed.status.get("phase")!="failed" else 1
    except (ValueError,OSError,KeyError,subprocess.SubprocessError) as e:
        p.error(str(e))


if __name__=="__main__":
    raise SystemExit(main())
