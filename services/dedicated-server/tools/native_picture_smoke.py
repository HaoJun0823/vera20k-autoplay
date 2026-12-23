#!/usr/bin/env python3
"""DS-C1: two committed server frames through the actual native renderer.

Requires the server and GUI from the same checkout and a configured stock YR
client working directory. No rebuilds, public ports, replay verification or
stress matrix. Outputs local receipts, PNGs, evidence and subprocess logs.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import struct
import subprocess
from pathlib import Path

from checkpoint_smoke import checkpoint
from smoke import Probe


def digest(path: Path) -> str:
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def png_dimensions(path: Path) -> tuple[int, int]:
    with path.open("rb") as f:
        header = f.read(24)
    assert header[:8] == b"\x89PNG\r\n\x1a\n" and header[12:16] == b"IHDR", path
    width, height = struct.unpack("!II", header[16:24])
    assert width > 0 and height > 0, path
    return width, height


def render(args, receipt_path: Path, png: Path, *, reject: bool = False) -> dict:
    evidence_path = Path(str(png) + ".ds-c1.json")
    command = [str(args.client.resolve()), "--map-picture", args.map,
               "--area", "view", "--max-size", "2048x2048", "--server-checkpoint",
               str(receipt_path), "--output", str(png)]
    proc = subprocess.run(command, cwd=args.client_cwd.resolve(), capture_output=True,
                          timeout=180)
    png.with_suffix(".stdout.log").write_bytes(proc.stdout)
    png.with_suffix(".stderr.log").write_bytes(proc.stderr)
    # The GUI sends diagnostic detail to its dedicated map-picture log.
    log = args.client_cwd.resolve() / "logs" / "map-picture.log"
    log_bytes = b""
    if log.is_file():
        log_bytes = log.read_bytes()
        png.with_suffix(".client.log").write_bytes(log_bytes)
    if reject:
        assert proc.returncode != 0 and not png.exists() and not evidence_path.exists(), (
            "altered checkpoint was not rejected", proc.returncode)
        assert b"fixture digest mismatch" in (proc.stderr + proc.stdout + log_bytes), (
            "negative fixture did not establish the digest rejection cause", png)
        return {"exit_code": proc.returncode, "rejected": True, "reason": "fixture digest mismatch"}
    assert proc.returncode == 0, ("native renderer failed", proc.returncode, png)
    evidence = json.loads(evidence_path.read_text(encoding="utf-8"))
    receipt = json.loads(receipt_path.read_text(encoding="utf-8"))
    signature = receipt["candidate"]["signature"]
    witness = evidence["witness"]
    assert evidence["kind"] == "trusted_local_native_server_picture"
    assert evidence["instance"] == receipt["instance"]
    assert evidence["generation"] == receipt["generation"]
    assert evidence["prefix_steps"] == receipt["prefix_steps"]
    assert evidence["receipt_sha256"] == digest(receipt_path)
    assert evidence["checkpoint_sha256"] == receipt["candidate"]["sha256"]
    assert witness["restored_tick"] == evidence["final_tick"] == signature["tick"]
    assert witness["binary_frame"] == signature["binary_frame"]
    assert witness["state_hash"] == signature["hash"]
    assert witness["rng_sha256"] == receipt["candidate"]["rng_sha256"]
    assert witness["fresh_tick"] == evidence["local_ticks_advanced"] == 0
    assert evidence["frozen"] and witness["stored_entities"] > 0
    assert evidence["png_sha256"] == digest(png)
    assert png_dimensions(png) == (evidence["width"], evidence["height"])
    return evidence


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--server", type=Path, required=True)
    ap.add_argument("--client", type=Path, required=True)
    ap.add_argument("--client-cwd", type=Path, required=True,
                    help="working directory with configured, matching stock YR retail data")
    ap.add_argument("--ra2-dir", type=Path, required=True)
    ap.add_argument("--output", type=Path, required=True)
    ap.add_argument("--map", default="Dustbowl.mmx")
    ap.add_argument("--first-tick", type=int, default=90)
    ap.add_argument("--gap", type=int, default=180)
    args = ap.parse_args()
    assert args.first_tick >= 3 and args.gap >= 3
    args.output.mkdir(parents=True, exist_ok=False)
    out = args.output.resolve()
    instance = out / "instance"
    probe = Probe([str(args.server.resolve()), "--state-dir", str(instance),
                   "--ra2-dir", str(args.ra2_dir.resolve()), "--map", args.map,
                   "--spectate", "--opponents", "2", "--max-ticks",
                   str(args.first_tick + args.gap + 900), "--batch-ticks", "3"],
                  out / "host.stderr.log")
    try:
        first_status, first = checkpoint(probe, args.first_tick)
        probe.send("resume")
        second_status, second = checkpoint(probe, first["tick"] + args.gap)
        assert first_status["worker_pid"] == second_status["worker_pid"]
        assert first["tick"] < second["tick"]
    finally:
        probe.close()
    manifest = json.loads((instance / "manifest.json").read_text(encoding="utf-8"))
    assert manifest["executable_sha256"] == digest(args.server.resolve())
    a, b = (Path(event["receipt"]).resolve() for event in (first, second))
    evidence_a = render(args, a, out / "scene-a.png")
    evidence_b = render(args, b, out / "scene-b.png")
    assert evidence_a["map_sha256"] == evidence_b["map_sha256"]
    assert evidence_a["final_tick"] < evidence_b["final_tick"]
    # Image inequality is supporting evidence, not semantic graphics parity.
    # Examine the two actual pictures (buildings, units, positions, colours).
    images_differ = evidence_a["png_sha256"] != evidence_b["png_sha256"]

    bad = out / "negative"
    bad.mkdir()
    shutil.copyfile(instance / "manifest.json", bad / "manifest.json")
    altered = json.loads(a.read_text(encoding="utf-8"))
    altered["candidate"]["sha256"] = "0" * 64
    (bad / a.name).write_text(json.dumps(altered), encoding="utf-8")
    source = instance / altered["candidate"]["file"]
    target = bad / source.name
    try:
        target.hardlink_to(source)
    except OSError:
        # Only one small native fixture, not a build artifact or a second match.
        shutil.copyfile(source, target)
    negative = render(args, bad / a.name, out / "rejected.png", reject=True)
    result = {"server_sha256": digest(args.server.resolve()),
              "client_sha256": digest(args.client.resolve()),
              "first": evidence_a, "second": evidence_b,
              "images_differ": images_differ, "negative": negative,
              "visual_review_required": True}
    (out / "native_picture_result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
    print("PASS: native renderer checkpoint admission and immutable frontier; "
          "manual visual review pending" if images_differ else
          "INCONCLUSIVE: image hashes equal; inspect both before claiming visual evidence")
    if not images_differ:
        raise SystemExit(2)


if __name__ == "__main__":
    main()
