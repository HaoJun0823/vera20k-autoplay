#!/usr/bin/env python3
"""One short native match; two paused checkpoints, cold load + suffix proof."""
from __future__ import annotations

import argparse
import json
import subprocess
import time
from pathlib import Path

from smoke import Probe


def checkpoint(probe: Probe, min_tick: int) -> tuple[dict, dict]:
    probe.status(lambda e: e["phase"] == "running" and e["tick"] >= min_tick)
    probe.send("pause")
    status = probe.status(lambda e: e["phase"] == "paused" and not e["operation_in_flight"]
                          and e["tick"] >= min_tick)
    probe.send("checkpoint")
    event = probe.until(lambda e: e.get("event") in {
        "checkpoint_candidate_saved", "checkpoint_rejected"
    }, timeout=180)
    assert event["event"] == "checkpoint_candidate_saved", event
    assert event["tick"] == status["tick"] and not event["recovery_eligible"], event
    return status, event


def verify(server: str, state_dir: Path, receipt: Path, output: Path) -> dict:
    start = time.monotonic()
    proc = subprocess.run([server, "--verify-checkpoint", str(state_dir), receipt.name],
                          capture_output=True, text=True, encoding="utf-8", timeout=180)
    output.with_suffix(".stdout.log").write_text(proc.stdout, encoding="utf-8")
    output.with_suffix(".stderr.log").write_text(proc.stderr, encoding="utf-8")
    assert proc.returncode == 0, (proc.returncode, proc.stderr, proc.stdout)
    result = json.loads(proc.stdout.strip())
    assert result["event"] == "checkpoint_verified", result
    result["wall_seconds"] = time.monotonic() - start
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
    probe = Probe([server, "--state-dir", str(state_dir), "--ra2-dir", str(args.ra2_dir.resolve()),
                   "--map", args.map, "--spectate", "--opponents", "2",
                   "--max-ticks", "900", "--batch-ticks", "3"], out / "host.stderr.log")
    try:
        first_status, first = checkpoint(probe, 90)
        probe.send("resume")
        second_status, second = checkpoint(probe, first["tick"] + 45)
        assert second_status["host_pid"] == first_status["host_pid"]
        assert second_status["worker_pid"] == first_status["worker_pid"]
        assert second["prefix_steps"] > first["prefix_steps"]
    finally:
        probe.close()

    # Live host has stopped. The second receipt records a witness from the
    # original uninterrupted worker at exactly the final journal frontier.
    first_receipt = Path(first["receipt"])
    second_receipt = Path(second["receipt"])
    witness = json.loads(second_receipt.read_text(encoding="utf-8"))
    earlier = verify(server, state_dir, first_receipt, out / "first_verify")
    assert earlier["tail_steps_verified"] == second["prefix_steps"] - first["prefix_steps"]
    assert earlier["tail_verified"] and earlier["prefix_steps_skipped"] == first["prefix_steps"]
    assert earlier["terminal_signature"] == witness["candidate"]["signature"]
    assert earlier["terminal_rng_sha256"] == witness["candidate"]["rng_sha256"]
    later = verify(server, state_dir, second_receipt, out / "second_verify")
    assert later["tail_steps_verified"] == 0 and not later["tail_verified"]
    assert later["terminal_signature"] == earlier["terminal_signature"]
    assert later["terminal_rng_sha256"] == earlier["terminal_rng_sha256"]

    # A copied receipt whose digest is wrong cannot admit its binary. Temporarily
    # add a separate basename via hardlink (no second binary copy), then remove
    # only these disposable test paths. If hardlinks are unavailable, skip with
    # reason; the positive continuation proof is still independent.
    negative = {"attempted": False}
    bad_binary = state_dir / "checkpoint-negative.bin"
    bad_receipt = bad_binary.with_suffix(".json")
    try:
        try:
            bad_binary.hardlink_to(first_receipt.with_suffix(".bin"))
        except OSError as e:
            negative["skip_reason"] = str(e)
        else:
            altered = json.loads(first_receipt.read_text(encoding="utf-8"))
            altered["candidate"]["file"] = bad_binary.name
            altered["candidate"]["sha256"] = "0" * 64
            bad_receipt.write_text(json.dumps(altered), encoding="utf-8")
            proc = subprocess.run([server, "--verify-checkpoint", str(state_dir), bad_receipt.name],
                                  capture_output=True, text=True, encoding="utf-8", timeout=180)
            (out / "negative.stderr.log").write_text(proc.stderr, encoding="utf-8")
            assert proc.returncode != 0 and "digest mismatch" in proc.stderr, proc.stderr
            negative = {"attempted": True, "rejected": True, "exit_code": proc.returncode}
    finally:
        bad_receipt.unlink(missing_ok=True)
        bad_binary.unlink(missing_ok=True)

    result = {"first": first, "second": second, "first_verify": earlier,
              "second_verify": later, "negative": negative}
    (out / "checkpoint_result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
    print("PASS: cold checkpoint + verified native tail + uninterrupted RNG witness")


if __name__ == "__main__":
    main()
