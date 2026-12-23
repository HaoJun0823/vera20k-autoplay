#!/usr/bin/env python3
"""Standalone read-only observer demo; players use the game Skirmish menu."""
import argparse
import json
import secrets
import subprocess
import time
from pathlib import Path


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ("server","client","watch","client-cwd","ra2-dir","output"):
        p.add_argument("--"+name,type=Path,required=True)
    p.add_argument("--map",default="Dustbowl.mmx")
    p.add_argument("--port",type=int,default=32021)
    p.add_argument("--spectate",action="store_true",help="reliable read-only AI vs AI instead of a local player")
    a=p.parse_args()
    if not a.spectate:
        p.error("Use Dedicated Instance in the game Skirmish menu for players; this helper is observer-only (--spectate).")
    out=a.output.resolve()
    out.mkdir(parents=True,exist_ok=False)
    background=out/"background.png"
    metadata=out/"background.json"
    subprocess.run([str(a.client.resolve()),"--map-picture",a.map,
        "--area","view","--max-size","2048x2048","--watch-background",str(metadata),
        "--output",str(background)],cwd=a.client_cwd.resolve(),check=True,timeout=180)
    token=secrets.token_urlsafe(32)
    address=f"127.0.0.1:{a.port}"
    argv=[str(a.server.resolve()),"--state-dir",str(out/"instance"),"--ra2-dir",str(a.ra2_dir.resolve()),
        "--map",a.map,"--opponents","2" if a.spectate else "1","--batch-ticks","3",
        "--local-view-listen",address,"--local-token",token]
    if a.spectate:
        argv.append("--spectate")
    with (out/"host.stdout.log").open("wb") as stdout,(out/"host.stderr.log").open("wb") as stderr:
        host=subprocess.Popen(argv,stdin=subprocess.PIPE,stdout=stdout,stderr=stderr,text=True,encoding="utf-8")
        viewer=None
        try:
            manifest=out/"instance"/"manifest.json"
            deadline=time.monotonic()+120
            while True:
                if host.poll() is not None:
                    raise RuntimeError("host exited: inspect host.stderr.log")
                try:
                    instance=json.loads(manifest.read_text(encoding="utf-8"))["instance"]
                    break
                except (FileNotFoundError,ValueError,KeyError):
                    if time.monotonic()>=deadline:
                        raise TimeoutError("manifest not created")
                    time.sleep(.1)
            watch=[str(a.watch.resolve()),"--connect",address,"--local-token",token,
                "--instance",str(instance),"--background",str(background),"--metadata",str(metadata),
                "--ra2-dir",str(a.ra2_dir.resolve())]
            def open_watch():
                return subprocess.Popen(watch,cwd=a.client_cwd.resolve())
            viewer=open_watch()
            print("Private reliable local demo. Close watcher without ending the match; type watch to reopen.")
            print("Host commands: pause, resume, save, status, stop. See host.stdout.log.")
            print("Observer: arrows pan, +/- zoom. No player or admin commands in the viewer.")
            while host.poll() is None:
                cmd=input("local demo> ").strip().lower()
                if cmd=="watch":
                    if viewer.poll() is not None: viewer=open_watch()
                    else: print("Watcher is already running.")
                elif cmd in ("pause","resume","save","status","stop"):
                    host.stdin.write(json.dumps({"cmd":cmd})+"\n")
                    host.stdin.flush()
                    if cmd=="stop":
                        host.wait(timeout=30);break
                else:
                    print("watch / pause / resume / save / status / stop")
        except (EOFError,KeyboardInterrupt):
            print("Explicit helper shutdown; saving/stopping owned host.")
        finally:
            if viewer is not None and viewer.poll() is None:
                viewer.terminate();viewer.wait(timeout=10)
            if host.poll() is None:
                try:
                    host.stdin.write('{"cmd":"stop"}\n');host.stdin.flush()
                    host.wait(timeout=30)
                except (OSError,subprocess.TimeoutExpired):
                    host.terminate();host.wait(timeout=10)


if __name__=="__main__":
    main()
