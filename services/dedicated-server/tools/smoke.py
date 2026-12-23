#!/usr/bin/env python3
"""DS-A private supervised native smoke (requires compiled exe + retail files).

No networking is public. The process launched by this script is disposable.
It checks actual UDP baseline reassembly, pause, journal save, child death,
replay recovery, resume, terminal hold, and same-build host reopen.
"""
from __future__ import annotations

import argparse
import json
import queue
import socket
import struct
import subprocess
import threading
import time
from pathlib import Path
from watch_pages import PagedIngress, LANES

HEADER = struct.Struct("!4sQQQQHHI")
PAYLOAD = 1200 - HEADER.size
MAX_FRAME = 512 * 1024


class Probe:
    def __init__(self, argv: list[str], out: Path):
        self.events: queue.Queue[dict] = queue.Queue()
        self.err = out.open("wb")
        self.proc = subprocess.Popen(
            argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=self.err, text=True, encoding="utf-8", bufsize=1,
        )
        def collect():
            assert self.proc.stdout is not None
            for line in self.proc.stdout:
                try:
                    event = json.loads(line)
                except ValueError:
                    event = {"event": "invalid_stdout", "line": line}
                self.events.put(event)
        self.reader = threading.Thread(target=collect, daemon=True)
        self.reader.start()

    def send(self, cmd: str, **fields):
        if self.proc.poll() is not None:
            raise AssertionError(f"host exited ({self.proc.returncode})")
        assert self.proc.stdin is not None
        self.proc.stdin.write(json.dumps({"cmd": cmd, **fields}) + "\n")
        self.proc.stdin.flush()

    def until(self, predicate, timeout=120):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if self.proc.poll() is not None:
                raise AssertionError(f"host exited ({self.proc.returncode})")
            try:
                value = self.events.get(timeout=min(0.2, max(0.01, deadline-time.monotonic())))
            except queue.Empty:
                continue
            print(json.dumps(value)[:4000], flush=True)
            if value.get("phase") == "faulted":
                raise AssertionError(f"server faulted: {value}")
            if value.get("event") in {"admin_error", "invalid_stdout"}:
                raise AssertionError(value)
            if predicate(value):
                return value
        raise TimeoutError("operator event deadline elapsed")

    def status(self, predicate=lambda s: True, timeout=120):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            self.send("status")
            value = self.until(lambda e: e.get("event") == "status",
                               timeout=max(0.1, deadline-time.monotonic()))
            if predicate(value):
                return value
            time.sleep(0.05)
        raise TimeoutError("status condition deadline elapsed")

    def close(self):
        if self.proc.poll() is None:
            try:
                self.send("stop")
                self.proc.wait(timeout=20)
            except (OSError, TimeoutError, subprocess.TimeoutExpired, AssertionError):
                self.proc.kill()
                self.proc.wait(timeout=10)
        self.err.close()
        if self.proc.returncode != 0:
            raise AssertionError(f"host exit code {self.proc.returncode}")


def baseline(sock: socket.socket, predicate, timeout=60):
    """Accept only a complete valid baseline; ignore loss and stale chunks."""
    deadline = time.monotonic() + timeout
    current = None
    parts: dict[int, bytes] = {}
    paged = PagedIngress()
    while time.monotonic() < deadline:
        sock.settimeout(min(0.5, max(0.01, deadline-time.monotonic())))
        try:
            data, _ = sock.recvfrom(1201)
        except TimeoutError:
            continue
        if not HEADER.size <= len(data) <= 1200:
            continue
        magic, instance, generation, seq, tick, index, count, size = HEADER.unpack_from(data)
        if magic in LANES:
            value = paged.ingest(data)
            if value is not None and predicate(value):
                return value
            continue
        if magic != b"VDS1" or not 1 <= size <= MAX_FRAME or count != (size+PAYLOAD-1)//PAYLOAD or not 0 <= index < count:
            continue
        chunk = data[HEADER.size:]
        if len(chunk) != min(PAYLOAD, size-index*PAYLOAD):
            continue
        identity = (instance, generation, seq, tick, count, size)
        if current != identity:
            # Keep a newer sequence within a generation; a new generation
            # is accepted when the expected state predicate permits it.
            if current and identity[:2] == current[:2] and seq < current[2]:
                continue
            current, parts = identity, {}
        parts[index] = chunk
        if len(parts) != count:
            continue
        payload = b"".join(parts[i] for i in range(count))
        if len(payload) != size:
            continue
        value = json.loads(payload)
        assert value["instance"] == instance and value["generation"] == generation and value["tick"] == tick
        if value.get("observer") is not None:
            assert value["observer"]["tick"] == tick
        if predicate(value):
            return value
    raise TimeoutError("no complete matching UDP baseline")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", type=Path, required=True)
    ap.add_argument("--ra2-dir", type=Path, required=True)
    ap.add_argument("--output", type=Path, required=True)
    ap.add_argument("--map", default="Dustbowl.mmx")
    args = ap.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    output = args.output.resolve()
    state_dir = output / "instance"
    server = str(args.server.resolve())
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        sock.bind(("127.0.0.1", 0))
        target = f"127.0.0.1:{sock.getsockname()[1]}"
        argv = [server, "--state-dir", str(state_dir), "--ra2-dir",
                str(args.ra2_dir.resolve()), "--map", args.map,
                "--spectate", "--opponents", "2", "--max-ticks", "180",
                "--batch-ticks", "3", "--watch-target", target]
        test = Probe(argv, output / "worker.stderr.log")
        result = {}
        try:
            ready = test.until(lambda e: e.get("phase") == "running")
            frame = baseline(sock, lambda e: e["phase"] == "running" and e["tick"] > 0 and e["observer"] is not None)
            assert frame["observer"]["objects"], "AI-vs-AI view is empty"
            test.send("pause")
            paused = test.status(lambda e: e["phase"] == "paused" and not e["operation_in_flight"])
            time.sleep(0.25)
            assert test.status()["tick"] == paused["tick"], "paused match advanced"
            test.send("save")
            saved = test.until(lambda e: e.get("event") == "saved_replay_prefix")
            assert saved["tick"] == paused["tick"] and saved["native_checkpoint"] is False
            test.send("kill_worker")
            test.until(lambda e: e.get("phase") == "recovering")
            recovered = test.status(lambda e: e["phase"] == "paused" and
                                    e["generation"] > paused["generation"] and not e["operation_in_flight"])
            assert recovered["host_pid"] == ready["host_pid"]
            assert recovered["worker_pid"] != paused["worker_pid"]
            assert recovered["tick"] == paused["tick"]
            baseline(sock, lambda e: e["phase"] == "paused" and e["generation"] == recovered["generation"] and e["tick"] == paused["tick"])
            test.send("resume")
            ended = test.status(lambda e: e["phase"] == "ended", timeout=180)
            assert ended["tick"] >= recovered["tick"]
            time.sleep(0.25)
            held = test.status()
            assert held["phase"] == "ended" and held["tick"] == ended["tick"]
            baseline(sock, lambda e: e["phase"] == "ended" and e["tick"] == ended["tick"])
            result.update(initial=ready, paused=paused, recovered=recovered, ended=ended)
        finally:
            test.close()

        # New host process must recover the terminal match, not rotate rounds.
        resumed = Probe([server, "--resume", str(state_dir), "--watch-target", target],
                        output / "reopen.stderr.log")
        try:
            restored = resumed.status(lambda e: e["phase"] == "ended", timeout=180)
            assert restored["instance"] == result["ended"]["instance"]
            assert restored["generation"] > result["ended"]["generation"]
            assert restored["tick"] == result["ended"]["tick"]
            result["restored"] = restored
            baseline(sock, lambda e: e["phase"] == "ended" and e["generation"] == restored["generation"])
        finally:
            resumed.close()
        # Uninterrupted control with identical manifest inputs and batch size.
        control_dir = output / "control"
        control = Probe([server, "--state-dir", str(control_dir),
                         "--ra2-dir", str(args.ra2_dir.resolve()), "--map", args.map,
                         "--spectate", "--opponents", "2", "--max-ticks", "180",
                         "--batch-ticks", "3", "--watch-target", target],
                        output / "control.stderr.log")
        try:
            result["control"] = control.status(lambda e: e["phase"] == "ended", timeout=180)
        finally:
            control.close()
        def terminal_signature(directory):
            records = [json.loads(line) for line in
                       (directory / "journal.jsonl").read_text(encoding="utf-8").splitlines()]
            return [r["step"]["signature"] for r in records if r["record"] == "step"][-1]
        original_signature = terminal_signature(state_dir)
        control_signature = terminal_signature(control_dir)
        assert original_signature == control_signature, (original_signature, control_signature)
        result["terminal_signature"] = original_signature
        (output / "result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
        print("PASS: supervised observer, pause, replay recovery and terminal reopen")


if __name__ == "__main__":
    main()
