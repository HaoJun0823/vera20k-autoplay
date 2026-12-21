#!/usr/bin/env python3
"""11P opt-in local dedicated server launcher (Windows/Linux).

The server owns all 120 competitive seats; the native graphical client is
only a source-map presentation bootstrap. Both inherit the same CPU mask.
"""
import argparse
import csv
import ctypes
import json
import os
from pathlib import Path
import platform
import secrets
import shutil
import subprocess
import struct
import threading
import time

from tools.authority_bench import pin, sha256
from tools.federation_native_client import spawn_ini
from tools.federation_playable_layout import validate
from tools.federation_playable_smoke import VERSION, run_smoke

LOG_CAP = 16 * 1024 * 1024
READY_KEYS = {"version", "address", "session", "map_hash", "rules_hash",
              "cols", "rows", "tile_size", "focus_u", "focus_v"}
CLIENT_KEYS = {"version", "session", "frame", "local_tick", "actors"}


def read_fields(path, keys):
    if path.stat().st_size > 4096:
        raise ValueError(f"{path.name}: oversized metadata")
    result = {}
    for line in path.read_text(encoding="ascii").splitlines():
        k, sep, v = line.partition("=")
        if not sep or k in result or k not in keys or not v:
            raise ValueError(f"{path.name}: invalid metadata field")
        if k == "address":
            result[k] = v
        elif not v.isascii() or not v.isdecimal() or len(v) > 20 or int(v) > 2**64-1:
            raise ValueError(f"{path.name}: invalid integer")
        else:
            result[k] = int(v)
    if set(result) != keys:
        raise ValueError(f"{path.name}: missing metadata fields")
    return result


def read_ready(path, size):
    r = read_fields(path, READY_KEYS)
    host, sep, port = r["address"].partition(":")
    if (host != "127.0.0.1" or not sep or not port.isascii() or not port.isdecimal()
            or len(port) > 5 or not 1 <= int(port) <= 65535):
        raise ValueError("invalid managed loopback address")
    if (r["version"], r["cols"], r["rows"], r["tile_size"]) != (VERSION, 2, 2, size // 2):
        raise ValueError("server protocol or topology mismatch")
    if not r["session"] or not 0 <= r["focus_u"] < size or not 0 <= r["focus_v"] < size:
        raise ValueError("invalid session or home focus")
    if (r["focus_u"] + r["focus_v"]) % 2 != 1:
        raise ValueError("invalid home lattice parity")
    r.update(host=host, port=int(port))
    return r


def read_client_ready(path, session, smoke=False):
    r = read_fields(path, CLIENT_KEYS | {"receipt_frame", "delta"} if smoke else CLIENT_KEYS)
    if (r["version"] != VERSION or r["session"] != session or r["frame"] == 0
            or r["local_tick"] != 0 or not 0 < r["actors"] <= 2048):
        raise ValueError("client did not admit a committed no-local-tick picture")
    if smoke and (r["delta"]!=1 or not 0<r["receipt_frame"]<=r["frame"]):
        raise ValueError("GUI smoke missing committed order or delta")
    return r


def write_json(path, value):
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(value, indent=2) + "\n", encoding="utf-8")
    os.replace(tmp, path)


def clean_environment():
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("VERA20K_FEDERATION_")}
    env["RUST_LOG"] = "info"
    return env


def server_command(server, retail, native, maps, size, ticks, seed, workers):
    cmd = [str(server), "--ra2-dir", str(retail), "--out", str(native),
           "--mode", "playable", "--instances", "4", "--computers", "29",
           "--workers", str(workers), "--ticks", str(ticks), "--seed", str(seed),
           "--difficulty", "hard", "--grid", "2x2", "--tile-size", str(size // 2)]
    for path in maps:
        cmd.extend(["--map", str(path)])
    return cmd


def server_env(token, world, timeout):
    env = clean_environment()
    env.update(VERA20K_FEDERATION_PLAY_MANAGED="1",
               VERA20K_FEDERATION_PLAY_ADDR="127.0.0.1:0",
               VERA20K_FEDERATION_PLAY_TOKEN=token,
               VERA20K_FEDERATION_PLAY_WORLD_MAP=str(world),
               VERA20K_FEDERATION_PLAY_START_TIMEOUT=str(timeout))
    return env


def client_env(token, ready, retail, profile, out, workers, gui_smoke):
    env = clean_environment()
    env.update(VERA20K_GAME_DIR=str(retail), VERA20K_SETTINGS_DIR=str(profile),
               VERA20K_PAUSE_ON_FOCUS_LOSS="false", RAYON_NUM_THREADS=str(workers),
               VERA20K_FEDERATION_PLAY_ADDR=ready["address"],
               VERA20K_FEDERATION_PLAY_TOKEN=token,
               VERA20K_FEDERATION_PLAY_SESSION=str(ready["session"]),
               VERA20K_FEDERATION_PLAY_CLIENT_READY=str(out / "client-ready.txt"),
               VERA20K_FEDERATION_PLAY_CLIENT_ERROR=str(out / "client-error.txt"))
    if gui_smoke:
        env["VERA20K_FEDERATION_PLAY_GUI_SMOKE_FRAME"] = "90"
    return env


def verify_child_mask(proc, cpus):
    if platform.system() == "Linux":
        actual = sorted(os.sched_getaffinity(proc.pid))
    elif platform.system() == "Windows":
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        size = ctypes.c_size_t
        kernel.OpenProcess.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_uint32]
        kernel.OpenProcess.restype = ctypes.c_void_p
        kernel.GetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.POINTER(size), ctypes.POINTER(size)]
        kernel.GetProcessAffinityMask.restype = ctypes.c_int
        kernel.CloseHandle.argtypes = [ctypes.c_void_p]
        handle = kernel.OpenProcess(0x0400, 0, proc.pid)
        if not handle:
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            current, system = size(), size()
            if not kernel.GetProcessAffinityMask(handle, ctypes.byref(current), ctypes.byref(system)):
                raise ctypes.WinError(ctypes.get_last_error())
            actual = [i for i in range(ctypes.sizeof(size)*8) if current.value & (1 << i)]
        finally:
            kernel.CloseHandle(handle)
    else:
        raise ValueError("child CPU affinity verification requires Linux/Windows")
    if actual != sorted(cpus):
        raise ValueError(f"child {proc.pid} CPU mask mismatch: {actual}")
    return actual


class Child:
    """Own exactly one spawned process and continuously drain capped logs."""
    def __init__(self, command, path, env, cwd=None, control=False):
        self.log_error = None
        self.truncated = False
        self.forced = False
        self.log = path.open("xb")
        group = ({"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP}
                 if platform.system() == "Windows" else {"start_new_session": True})
        try:
            self.proc = subprocess.Popen(command, cwd=cwd, env=env, stdin=subprocess.PIPE if control else subprocess.DEVNULL,
                                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, **group)
        except BaseException:
            self.log.close()
            raise
        self.thread = threading.Thread(target=self.drain, daemon=True, name="federation-log")
        self.thread.start()

    def drain(self):
        written = 0
        try:
            with self.log, self.proc.stdout:
                while True:
                    block = self.proc.stdout.read(65536)
                    if not block:
                        break
                    kept = block[:max(0, LOG_CAP - written)]
                    if kept:
                        try:
                            self.log.write(kept)
                            written += len(kept)
                        except OSError as exc:
                            self.log_error = str(exc)
                            written = LOG_CAP
                    if len(kept) != len(block):
                        self.truncated = True
                if self.truncated and self.log_error is None:
                    self.log.write(b"\n[managed launcher: output capped]\n")
        except OSError as exc:
            self.log_error = str(exc)

    def stop(self, grace=30):
        if self.proc.poll() is None:
            if self.proc.stdin:
                try:
                    self.proc.stdin.write(b"stop\n")
                    self.proc.stdin.flush()
                except OSError:
                    pass
                finally:
                    try:
                        self.proc.stdin.close()
                    except OSError:
                        pass
            try:
                self.proc.wait(timeout=grace)
            except subprocess.TimeoutExpired:
                self.forced = True
                self.proc.terminate()
                try:
                    self.proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    self.proc.kill()
                    self.proc.wait(timeout=5)
        elif self.proc.stdin and not self.proc.stdin.closed:
            self.proc.stdin.close()
        self.thread.join(timeout=5)
        if self.thread.is_alive():
            raise ValueError("child log drain did not finish")
        return self.proc.returncode


def wait_file(path, children, seconds, error=None):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if error is not None and error.exists():
            raise ValueError(f"native client rejected launch: {error.read_text(encoding='utf-8')[:512]}")
        if path.exists():
            return
        for child in children:
            if child.proc.poll() is not None:
                raise ValueError(f"child exited before {path.name}: {child.proc.returncode}")
        time.sleep(.05)
    raise TimeoutError(f"timed out waiting for {path.name}")


def verify_server_report(native, ready, observed, ticks):
    def records(name):
        with (native/name).open(newline="", encoding="utf-8") as source:
            return list(csv.DictReader(source))
    ended = read_fields(native/"local-ended.txt", {"session", "frame"})
    if ended["session"] != ready["session"] or not observed <= ended["frame"] <= ticks:
        raise ValueError("invalid final server watermark")
    rows = records("regions.csv")
    if sorted(int(row["region"]) for row in rows) != list(range(4)):
        raise ValueError("missing regional report")
    if any(int(row["frames"]) != ended["frame"] or int(row["world_tick"]) != ended["frame"]
           for row in rows):
        raise ValueError("regions did not stop at one committed boundary")
    reason = {row["reason"] for row in rows}
    if reason != ({"Limit"} if ended["frame"] == ticks else {"Requested"}):
        raise ValueError("invalid server stop reason")
    roster = records("seats.csv")
    if (len(roster) != 120 or sorted(int(row["global_id"]) for row in roster) != list(range(120))
            or sum(row["kind"] == "Local" for row in roster) != 1
            or sum(row["kind"] == "Computer" for row in roster) != 119):
        raise ValueError("server did not report 1+119 competitive roster")
    global_row, = records("strict-commit.csv")
    if int(global_row["global_committed"]) != ended["frame"] or int(global_row["owners"]) != 4:
        raise ValueError("global commit report mismatch")
    run, = records("run.csv")
    if run["scope"] != "managed_local_play" or int(run["total_frames"]) != ended["frame"] * 4:
        raise ValueError("managed run report mismatch")
    return dict(global_frame=ended["frame"], reason=next(iter(reason)), seats=120, regions=4)


def verify_journal(path, smoke=None, gui_smoke=None):
    if path.stat().st_size > 16*1024*1024:
        raise ValueError("command journal exceeded bound")
    orders, admissions, receipts = {}, {}, {}
    truncated = False
    with path.open("rb") as stream:
        while (header := stream.read(4)):
            if len(header)!=4 or truncated:
                raise ValueError("invalid command journal framing")
            size, = struct.unpack("<I", header)
            if not 0<size<=4*1024*1024:
                raise ValueError("invalid journal record size")
            payload=stream.read(size)
            if len(payload)!=size:
                raise ValueError("incomplete command journal record")
            event=json.loads(payload)
            if event=="Truncated":
                truncated=True
            elif "Order" in event:
                order=event["Order"]["order"]
                if order["request"] in orders:
                    raise ValueError("duplicate journal order")
                orders[order["request"]]=next(iter(order["command"]))
            elif "Admission" in event:
                admission=event["Admission"]
                if admission["request"] not in orders or admission["request"] in admissions:
                    raise ValueError("unmatched journal admission")
                admissions[admission["request"]]=admission
            elif "Receipt" in event:
                receipt=event["Receipt"]
                if receipt["sequence"] in receipts:
                    raise ValueError("duplicate journal receipt")
                receipts[receipt["sequence"]]=receipt
            else:
                raise ValueError("unknown command journal record")
    if smoke:
        if truncated:
            raise ValueError("smoke journal truncated")
        by_sequence={a["sequence"]:(orders[request],a) for request,a in admissions.items() if a["sequence"] is not None}
        for order in smoke["orders"]:
            name, admission=by_sequence[order["sequence"]]
            receipt=receipts[order["sequence"]]
            if (name!=order["command"] or admission["frame"]!=order["frame"]
                    or not receipt["admitted"] or receipt["frame"]!=order["receipt_frame"]):
                raise ValueError("wire smoke journal evidence mismatch")
    if gui_smoke:
        if truncated or not any(orders[request]=="Stop" and a["sequence"] in receipts
            and receipts[a["sequence"]]["admitted"] and receipts[a["sequence"]]["frame"]==gui_smoke["receipt_frame"]
            for request,a in admissions.items()):
            raise ValueError("GUI smoke command missing from authority journal")
    return dict(orders=len(orders), admissions=len(admissions), receipts=len(receipts), truncated=truncated)


def stage_maps(source, layout_path, out):
    # Snapshot precisely the verified inputs used by the server and client.
    original = validate(source, layout_path)
    if original["grid"] != "2x2" or original["seats"] != 120:
        raise ValueError("11P requires exact 2x2 / 120-seat source layout")
    stage = out/"maps"
    stage.mkdir()
    copy = stage/"source.map"
    shutil.copyfile(source, copy)
    layout = stage/"layout.json"
    shutil.copyfile(layout_path, layout)
    for name in original["region_maps"]:
        path = Path(name)
        shutil.copyfile(path, stage/path.name)
    verified = validate(copy, layout)
    if verified["source_sha256"] != original["source_sha256"]:
        raise ValueError("source changed while staging")
    return copy, layout, verified


def launch(a):
    server, retail, source, layout, out = (x.resolve() for x in
        (a.server, a.ra2_dir, a.source_map, a.layout, a.out))
    client = a.client.resolve() if a.client is not None else None
    if (not server.is_file() or not retail.is_dir() or out.exists()
            or (not a.wire_smoke and (client is None or not client.is_file()))):
        raise ValueError("provide existing executables, retail assets and a NEW output directory")
    cpus = [int(n) for n in a.cpus.split(",")]
    if len(cpus) != 8 or len(set(cpus)) != 8 or min(cpus) < 0:
        raise ValueError("exactly eight distinct nonnegative logical CPU IDs required")
    if (not 120 <= a.ticks <= 1_000_000 or not 0 <= a.seed <= 2**31-4
            or not 1 <= a.workers <= 4 or not 1 <= a.client_workers <= 2
            or not 5 <= a.startup_timeout <= 600 or not 10 <= a.smoke_timeout <= 600):
        raise ValueError("invalid tick/seed/worker/deadline option")
    actual = pin(cpus)
    out.mkdir()
    token = secrets.token_hex(32)
    sp = cp = None
    ready = client_ready = smoke = None
    error = None
    interrupted = False
    result = {}
    try:
        world, staged_layout, info = stage_maps(source, layout, out)
        native, profile, client_dir = out/"server", out/"profile", out/"client"
        profile.mkdir(); client_dir.mkdir()
        # Exactly 30 palette Houses, not 120 duplicate active AI simulations.
        shutil.copyfile(world, client_dir/"spawnmap.ini")
        (client_dir/"spawn.ini").write_text(spawn_ini(a.seed), encoding="utf-8")
        if sha256(client_dir/"spawnmap.ini") != info["source_sha256"]:
            raise ValueError("client bootstrap map changed")
        if not a.wire_smoke:
            # Capability probe is a separate short-lived child on the same mask.
            capability = subprocess.run([str(client), "--federation-play-capability"], env=clean_environment(),
                                        capture_output=True, timeout=15)
            if capability.returncode or capability.stdout.strip() != str(VERSION).encode():
                raise ValueError("native client lacks protocol-v2 federation-client feature")
        cmd = server_command(server, retail, native, info["region_maps"], info["size"], a.ticks, a.seed, a.workers)
        client_cmd = [str(client), "-SPAWN"] if not a.wire_smoke else None
        meta = dict(scope="managed_local_play", mode="wire_smoke" if a.wire_smoke else "gui_smoke" if a.gui_smoke else "native",
                    cpus=actual, workers=a.workers, client_workers=a.client_workers, seed=a.seed, ticks=a.ticks,
                    protocol=VERSION, server_command=cmd, client_command=client_cmd, server_sha256=sha256(server),
                    client_sha256=sha256(client) if client_cmd else None, layout_sha256=sha256(staged_layout), world=info,
                    retail_directory=str(retail), performance_comparison=False)
        write_json(out/"inputs.json", meta)
        sp = Child(cmd, out/"server.log", server_env(token, world, a.startup_timeout), control=True)
        meta["server_cpu_mask"] = verify_child_mask(sp.proc, actual)
        wait_file(native/"local-ready.txt", [sp], a.startup_timeout)
        ready = read_ready(native/"local-ready.txt", info["size"])
        meta["session"] = ready["session"]
        meta["bootstrap_map_hash"], meta["rules_hash"] = ready["map_hash"], ready["rules_hash"]
        write_json(out/"inputs.json", meta)
        if a.wire_smoke:
            smoke = run_smoke(ready, token, a.smoke_timeout)
            write_json(out/"wire-smoke.json", smoke)
        else:
            cp = Child(client_cmd, out/"client.log", client_env(token, ready, retail, profile, out,
                       a.client_workers, a.gui_smoke), cwd=client_dir)
            meta["client_cpu_mask"] = verify_child_mask(cp.proc, actual)
            write_json(out/"inputs.json", meta)
            wait_file(out/"client-ready.txt", [sp, cp], a.startup_timeout, out/"client-error.txt")
            client_ready = read_client_ready(out/"client-ready.txt", ready["session"])
            print(f"Live local session {ready['session']}, first frame {client_ready['frame']}; logs: {out}", flush=True)
            deadline = time.monotonic() + a.smoke_timeout if a.gui_smoke else None
            while cp.proc.poll() is None and sp.proc.poll() is None:
                if (out/"client-error.txt").exists() and not (native/"local-ended.txt").exists():
                    raise ValueError("native client disconnected unexpectedly; inspect client-error.txt")
                if deadline is not None and time.monotonic() >= deadline:
                    raise TimeoutError("GUI smoke did not complete")
                time.sleep(.10)
            if cp.proc.poll() not in (None, 0):
                raise ValueError(f"native client exited {cp.proc.returncode}")
            if (out/"client-error.txt").exists() and not (native/"local-ended.txt").exists():
                raise ValueError("native client failed; inspect client-error.txt")
            if a.gui_smoke:
                final=read_client_ready(out/"client-smoke.txt",ready["session"],smoke=True)
                if final["frame"]<90:
                    raise ValueError("native smoke did not reach target frame")
                result["gui_smoke"]=final
    except KeyboardInterrupt:
        interrupted = True
    except (ValueError, OSError, KeyError, TypeError, subprocess.SubprocessError) as exc:
        error = str(exc)
    finally:
        # Close the authority at its next common fence. A normal terminal socket
        # closure tells managed GUI to exit; OS termination is fallback only.
        for child, label, grace in ((sp, "server", 30), (cp, "client", 10)):
            if child is not None:
                try:
                    result[label+"_exit"] = child.stop(grace)
                    result[label+"_forced"] = child.forced
                    result[label+"_log_truncated"] = child.truncated
                    if child.log_error:
                        error = error or child.log_error
                except (OSError, ValueError, subprocess.SubprocessError) as exc:
                    error = error or str(exc)
        if ready is not None and (client_ready is not None or smoke is not None):
            try:
                observed = result.get("gui_smoke",client_ready)["frame"] if client_ready else smoke["final_observed_frame"]
                result["server_report"] = verify_server_report(out/"server", ready, observed, a.ticks)
                result["command_journal"] = verify_journal(out/"server"/"commands.bin",smoke,result.get("gui_smoke"))
                if smoke and result["server_report"]["global_frame"] <= observed:
                    raise ValueError("server failed to advance after probe disconnect")
            except (ValueError, OSError, KeyError, TypeError) as exc:
                error = error or str(exc)
        result.update(error=error, interrupted=interrupted, client_ready=client_ready,
                      wire_smoke_passed=smoke is not None)
        result["success"] = bool(error is None and (client_ready is not None or smoke is not None)
                                 and result.get("server_report") and result.get("server_exit") == 0
                                 and not result.get("server_forced") and not result.get("client_forced")
                                 and (a.wire_smoke or result.get("client_exit") == 0)
                                 and (not a.gui_smoke or "gui_smoke" in result))
        write_json(out/"result.json", result)
        print(json.dumps(result, indent=2), flush=True)
    return 0 if result["success"] else 1


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("server","ra2-dir","source-map","layout","out"):
        p.add_argument("--"+name, required=True, type=Path)
    p.add_argument("--client", type=Path)
    p.add_argument("--cpus", required=True)
    p.add_argument("--ticks", type=int, default=100000)
    p.add_argument("--seed", type=int, default=24301)
    p.add_argument("--workers", type=int, default=3)
    p.add_argument("--client-workers", type=int, default=1)
    p.add_argument("--startup-timeout", type=int, default=240)
    p.add_argument("--smoke-timeout", type=int, default=180)
    mode = p.add_mutually_exclusive_group()
    mode.add_argument("--wire-smoke", action="store_true")
    mode.add_argument("--gui-smoke", action="store_true")
    try:
        return launch(p.parse_args())
    except (ValueError, OSError, KeyError, subprocess.SubprocessError) as exc:
        p.error(str(exc))


if __name__ == "__main__":
    raise SystemExit(main())
