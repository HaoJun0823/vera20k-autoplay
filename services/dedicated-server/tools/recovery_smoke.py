#!/usr/bin/env python3
"""DS-B2: periodic capture, rotation, verified tail recovery and fail-closed fallback."""
from __future__ import annotations

import argparse
import json
import socket
import time
from pathlib import Path

from smoke import Probe, baseline


def segments(directory: Path) -> list[Path]:
    return [directory / "journal.jsonl", *sorted(directory.glob("journal-*.jsonl"))]


def records(directory: Path) -> list[dict]:
    return [json.loads(line) for p in segments(directory)
            for line in p.read_text(encoding="utf-8").splitlines()]


def terminal(directory: Path) -> dict:
    return [r["step"] for r in records(directory) if r["record"] == "step"][-1]


def settled(probe: Probe, phase: str, generation: int = 0, timeout=180) -> dict:
    return probe.status(lambda s: s["phase"] == phase and s["generation"] > generation
                        and not s["operation_in_flight"], timeout=timeout)


def recovery(status: dict, mode: str, tick: int) -> dict:
    assert status["tick"] == tick, status
    result = status["last_recovery"]
    assert result["mode"] == mode, result
    assert result["generation"] == status["generation"], result
    if mode == "checkpoint_tail":
        assert result["prefix_steps_skipped"] > 0 and result["tail_steps_verified"] > 0, result
        assert result["rng_witnessed_suffix"] and result["fallback_reason"] is None, result
    else:
        assert result["prefix_steps_skipped"] == 0 and not result["rng_witnessed_suffix"], result
    return result


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", type=Path, required=True)
    ap.add_argument("--ra2-dir", type=Path, required=True)
    ap.add_argument("--output", type=Path, required=True)
    ap.add_argument("--map", default="Dustbowl.mmx")
    args = ap.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    out = args.output.resolve()
    state_dir = out / "instance"
    server = str(args.server.resolve())
    result = {}
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        sock.bind(("127.0.0.1", 0))
        target = f"127.0.0.1:{sock.getsockname()[1]}"
        launch = ["--ra2-dir", str(args.ra2_dir.resolve()), "--map", args.map,
                  "--spectate", "--opponents", "2", "--max-ticks", "180",
                  "--batch-ticks", "3", "--watch-target", target,
                  "--checkpoint-recovery", "--journal-segment-steps", "8"]
        # Periodic snapshots every 18 ticks, retaining two healthy binaries.
        # At least three captures prove actual retention and segment rotation.
        host = Probe([server, "--state-dir", str(state_dir), *launch,
                      "--checkpoint-every-ticks", "18", "--checkpoint-retain", "2"],
                     out / "host.stderr.log")
        start = time.monotonic()
        try:
            host.status(lambda s: s["phase"] == "running" and s["checkpoint_count"] >= 3
                        and s["tick"] >= 57 and s["tick"] % 18 != 0, timeout=180)
            host.send("pause")
            paused = settled(host, "paused")
            assert paused["checkpoint_count"] >= 3 and paused["journal_segments"] > 1
            host.send("save")
            host.until(lambda e: e.get("event") == "saved_replay_prefix")
            committed = records(state_dir)
            refs = [r["checkpoint"] for r in committed if r["record"] == "checkpoint"]
            binaries = list(state_dir.glob("checkpoint-*.bin"))
            assert len(binaries) == 2 and len(refs) >= 3, (binaries, refs)
            result["paused"] = paused
            result["capture_count"] = len(refs)
            result["retained_binary_count"] = len(binaries)
            result["segment_names"] = [p.name for p in segments(state_dir)]
            # Genuine child death, not an artificial supervisor call to restore.
            host.send("kill_worker")
            recovered = settled(host, "paused", paused["generation"])
            assert recovered["host_pid"] == paused["host_pid"]
            assert recovered["worker_pid"] != paused["worker_pid"]
            recovery(recovered, "checkpoint_tail", paused["tick"])
            baseline(sock, lambda e: e["phase"] == "paused" and e["generation"] == recovered["generation"]
                     and e["tick"] == paused["tick"] and e["observer"] is not None)
            result["recovered"] = recovered
        finally:
            host.close()

        # Reopening sealed segments across a supervisor restart must select the
        # same committed frontier. Periodic capture disabled for this phase.
        reopened = Probe([server, "--resume", str(state_dir), "--watch-target", target,
                          "--checkpoint-recovery", "--journal-segment-steps", "8"],
                         out / "reopen.stderr.log")
        try:
            restored = settled(reopened, "paused", recovered["generation"])
            assert restored["instance"] == paused["instance"]
            selected = recovery(restored, "checkpoint_tail", paused["tick"])
            result["reopened"] = restored

            # Corrupt ONLY a disposable selected binary; preserve original
            # bytes as a separate file. Candidate must actually enter a trial
            # and fail the digest, not be silently skipped.
            receipt_name = selected["checkpoint"]["receipt"]
            candidate = (state_dir / receipt_name).with_suffix(".bin")
            original = candidate.with_suffix(".bin.original")
            candidate.rename(original)
            candidate.write_bytes(b"deliberately corrupted DS-B2 test fixture")
            reopened.send("kill_worker")
            fallback = settled(reopened, "paused", restored["generation"])
            info = recovery(fallback, "initial_replay", paused["tick"])
            assert fallback["host_pid"] == restored["host_pid"]
            assert fallback["generation"] >= restored["generation"] + 2
            assert "digest mismatch" in info["fallback_reason"], info
            assert any(r.get("record") == "checkpoint_rejected" and r["receipt"] == receipt_name
                       for r in records(state_dir)), "bad candidate was not durably quarantined"
            assert original.is_file()
            result["fallback"] = fallback
            result["rejected_receipt"] = receipt_name
            baseline(sock, lambda e: e["phase"] == "paused" and e["generation"] == fallback["generation"]
                     and e["tick"] == paused["tick"] and e["observer"] is not None)
            reopened.send("resume")
            ended = settled(reopened, "ended")
            time.sleep(0.1)
            assert reopened.status()["tick"] == ended["tick"]
            result["ended"] = ended
        finally:
            reopened.close()

        # Same launch, no pauses or faults. Same-binary RNG receipts included.
        control_dir = out / "control"
        control = Probe([server, "--state-dir", str(control_dir), *launch], out / "control.stderr.log")
        try:
            result["control"] = settled(control, "ended")
        finally:
            control.close()
        actual, expected = terminal(state_dir), terminal(control_dir)
        assert actual["signature"] == expected["signature"], (actual, expected)
        assert actual["rng_sha256"] == expected["rng_sha256"] and actual["rng_sha256"], (actual, expected)
        result["terminal_signature"] = actual["signature"]
        result["terminal_rng_sha256"] = actual["rng_sha256"]
        result["wall_seconds"] = time.monotonic() - start
        (out / "recovery_result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
        print("PASS: periodic capture, sealed segments, checkpoint tail, cold reopen, quarantine/full fallback")


if __name__ == "__main__":
    main()
