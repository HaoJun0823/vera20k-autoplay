#!/usr/bin/env python3
"""Launch actual native VERA20k read-only client + four real region owners.

The original renderer is bootstrapped with region zero's exact map. A trusted
local latest-checkpoint file transports native state, not input or lockstep.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import time

from tools.authority_bench import pin, sha256
from tools.federation_observer import make_world, request_stop

COUNTRIES = (8, 2, 9, 6, 1, 7, 4, 0, 3, 5)


def spawn_ini(seed):
    # This is a presentation bootstrap only; its world never advances.
    # Priority 8 is reserved by the spawn reader for observers.
    priorities = [p for p in range(1, 31) if p != 8]
    rows = list(range(2, 31))
    settings = [
        "[Settings]", "Name=Player", "Scenario=spawnmap.ini", "PlayerCount=1",
        "Side=0", "Color=0", "AIPlayers=29", f"Seed={seed}", "GameMode=1",
        "GameSpeed=1", "Credits=10000", "UnitCount=10", "TechLevel=10",
        "AIDifficulty=0", "ShortGame=Yes", "Bases=Yes", "BridgeDestroy=Yes",
        "Superweapons=Yes", "BuildOffAlly=Yes", "Crates=Yes",
        "MCVRedeploy=Yes", "FogOfWar=No", "AlliesAllowed=Yes",
        "SpecialHouseIsAlly=No",
    ]
    for section, values in (
        ("HouseHandicaps", [0]*29),
        ("HouseCountries", [COUNTRIES[i % len(COUNTRIES)] for i in range(29)]),
        ("HouseColors", priorities),
    ):
        settings.extend(["", f"[{section}]"])
        settings.extend(f"Multi{row}={value}" for row, value in zip(rows, values))
    return "\n".join(settings) + "\n"


def server_command(exe, retail, native, maps, layout, ticks, seed, workers):
    cmd = [str(exe), "--ra2-dir", str(retail), "--out", str(native),
           "--instances", "4", "--computers", "29", "--workers", str(workers),
           "--ticks", str(ticks), "--seed", str(seed), "--difficulty", "hard",
           "--grid", layout["grid"], "--tile-size", str(layout["tile_size"]),
           "--joint-observe", "--native-view"]
    for path in maps:
        cmd.extend(["--map", str(path)])
    return cmd


def client_environment(retail, profile, native):
    env = os.environ.copy()
    env.update(VERA20K_GAME_DIR=str(retail), VERA20K_SETTINGS_DIR=str(profile),
               VERA20K_PAUSE_ON_FOCUS_LOSS="false",
               VERA20K_FEDERATION_VIEW_FILE=str(native / "native-view.bin"),
               VERA20K_FEDERATION_VIEW_RECEIPT=str(native.parent / "client-receipts.csv"),
               RUST_LOG="info")
    return env


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("server", "client", "ra2-dir", "layout", "out"):
        p.add_argument("--" + name, required=True, type=Path)
    p.add_argument("--cpus", required=True)
    p.add_argument("--ticks", type=int, default=9000)
    p.add_argument("--seed", type=int, default=24301)
    p.add_argument("--workers", type=int, default=3)
    a = p.parse_args()
    server, client, retail, layout_path, out = (
        x.resolve() for x in (a.server, a.client, a.ra2_dir, a.layout, a.out))
    try:
        cpus = [int(n) for n in a.cpus.split(",")]
        if len(cpus) != 8 or len(set(cpus)) != 8 or min(cpus) < 0:
            raise ValueError("exactly eight distinct CPU IDs required")
        if not server.is_file() or not client.is_file() or not retail.is_dir() or out.exists():
            raise ValueError("provide both executables, retail folder and a NEW output directory")
        if not 60 <= a.ticks <= 100000 or not 1 <= a.workers <= 4 or not 0 <= a.seed <= 2**31-1:
            raise ValueError("ticks 60..100000, workers 1..4, seed 0..i32::MAX required")
        probe = subprocess.run([str(client), "--federation-view-capability"],
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=15)
        if probe.returncode != 0:
            raise ValueError("client lacks the federation-client build feature")
        world, maps, layout = make_world(layout_path)
        if (world["cols"], world["rows"], world["seats"]) != (2, 2, 120):
            raise ValueError("verified 2x2 120-seat layout required")
        actual = pin(cpus)
        out.mkdir()
        client_dir, native, profile = out/"client", out/"native", out/"profile"
        client_dir.mkdir()
        profile.mkdir()
        (out/"client-receipts.csv").write_text("tick,objects,bytes,restore_ms\n", encoding="ascii")
        shutil.copyfile(maps[0], client_dir/"spawnmap.ini")
        (client_dir/"spawn.ini").write_text(spawn_ini(a.seed), encoding="utf-8")
        cmd = server_command(server, retail, native, maps, layout, a.ticks, a.seed, a.workers)
        client_cmd = [str(client), "-SPAWN"]
        (out/"inputs.json").write_text(json.dumps(dict(
            scope="native_region0_read_only", performance_comparison=False,
            cpus=actual, server_command=cmd, client_command=client_cmd,
            client_sha256=sha256(client), server_sha256=sha256(server),
            layout_sha256=sha256(layout_path), map_sha256=sha256(maps[0]),
            layout=layout), indent=2), encoding="utf-8")
        sp = cp = None
        try:
            with (out/"native.log").open("wb") as slog, (out/"client.log").open("wb") as clog:
                sp = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=slog, stderr=subprocess.STDOUT)
                cp = subprocess.Popen(client_cmd, cwd=client_dir,
                                      env=client_environment(retail, profile, native),
                                      stdout=clog, stderr=subprocess.STDOUT)
                print("Native region-0 client: wait for READ ONLY and server tick in the game window. "
                      "Arrows/wheel pan/zoom; Escape closes. Record the game window, not Python.",
                      flush=True)
                print("Both processes inherit the same eight-CPU mask. Logs:",out,flush=True)
                reported = False
                while cp.poll() is None:
                    if sp.poll() is not None and not reported:
                        print(f"Server exited ({sp.returncode}); client holds last admitted frame. "
                              "Close the client to finish.", flush=True)
                        reported = True
                    time.sleep(.25)
        except KeyboardInterrupt:
            print("Stopping local test.", flush=True)
        finally:
            if cp is not None and cp.poll() is None:
                cp.terminate()
                cp.wait(timeout=10)
            if sp is not None:
                request_stop(sp)
                try:
                    sp.wait(timeout=25)
                except subprocess.TimeoutExpired:
                    sp.terminate()
                    sp.wait(timeout=10)
        # Successful server exit alone does not prove that native state was drawn.
        # A client receipt and video are required to assess actual rendering.
        receipts = (out/"client-receipts.csv").read_text(encoding="ascii").splitlines()
        accepted = len(receipts)>1
        rc = dict(server=sp.returncode if sp else None, client=cp.returncode if cp else None,
                  client_accepted_snapshot=accepted)
        (out/"result.json").write_text(json.dumps(rc, indent=2), encoding="utf-8")
        print(json.dumps(rc), flush=True)
        return 0 if accepted and sp is not None and sp.returncode == 0 else 1
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as e:
        p.error(str(e))


if __name__ == "__main__":
    raise SystemExit(main())
