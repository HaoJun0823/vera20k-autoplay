#!/usr/bin/env python3
"""DS-C6: native TMP terrain and GPU sprite-batch window, short real server match, UDP loss.

No replay, private checkpoint, full stress suite, public socket or locally
advanced Simulation. GUI first produces one static native map-art background.
The projection window then accepts only complete VDS2 paged server baselines.
"""
from __future__ import annotations

import argparse
import json
import socket
import subprocess
import threading
import time
from pathlib import Path

from smoke import Probe, HEADER


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--server", type=Path, required=True)
    ap.add_argument("--client", type=Path, required=True)
    ap.add_argument("--watch", type=Path, required=True)
    ap.add_argument("--client-cwd", type=Path, required=True)
    ap.add_argument("--ra2-dir", type=Path, required=True)
    ap.add_argument("--output", type=Path, required=True)
    ap.add_argument("--map", default="Dustbowl.mmx")
    args = ap.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    out = args.output.resolve()
    background, metadata = out / "background.png", out / "background.json"
    proc = subprocess.run([str(args.client.resolve()), "--map-picture", args.map,
                          "--area", "view", "--max-size", "2048x2048",
                          "--watch-background", str(metadata), "--output", str(background)],
                         cwd=args.client_cwd.resolve(), capture_output=True, timeout=180)
    (out / "background.stdout.log").write_bytes(proc.stdout)
    (out / "background.stderr.log").write_bytes(proc.stderr)
    assert proc.returncode == 0 and background.is_file() and metadata.is_file(), proc.returncode
    backdrop = json.loads(metadata.read_text())
    assert backdrop["schema"] == 3 and backdrop["overlay_free"] is True, backdrop.get("schema")
    ground_base = backdrop["ground"]
    assert ground_base["version"] == 1 and ground_base["rows"]
    assert len(ground_base["signature"]) == 64

    # Viewer bind address is reserved momentarily; both endpoints are loopback.
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as tmp:
        tmp.bind(("127.0.0.1", 0))
        dest = tmp.getsockname()
    relay = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    relay.bind(("127.0.0.1", 0))
    relay.settimeout(0.1)
    stop = threading.Event()
    forward_enabled = threading.Event()
    counts = {"forwarded": 0, "dropped_chunks": 0, "max_baseline_bytes": 0, "max_chunks": 0}
    dropped_sequences = set()
    drop_actor = False

    def forward():
        nonlocal drop_actor
        # Drop one actor page chunk for every third manifest (even a
        # one-packet page). Other independently reusable pages still arrive.
        while not stop.is_set():
            try:
                packet, source = relay.recvfrom(1201)
            except (TimeoutError, ConnectionResetError):
                continue
            except OSError:
                break
            if not forward_enabled.is_set() or len(packet) < HEADER.size or source[0] != "127.0.0.1":
                continue
            magic, instance, generation, sequence, tick, index, count, total = HEADER.unpack_from(packet)
            if magic in (b"VDS2", b"VDM2", b"VDA2", b"VDS3", b"VDM3", b"VDA3"):
                counts["max_baseline_bytes"] = max(counts["max_baseline_bytes"], total)
                counts["max_chunks"] = max(counts["max_chunks"], count)
            if magic in (b"VDS2", b"VDS3") and index == 0:
                drop_actor = sequence % 3 == 0
            if magic in (b"VDA2", b"VDA3") and drop_actor and index == 0:
                drop_actor = False
                counts["dropped_chunks"] += 1
                dropped_sequences.add((instance, generation, sequence))
                continue
            try:
                relay.sendto(packet, dest)
                counts["forwarded"] += 1
            except OSError:
                if stop.is_set():
                    break
                raise

    thread = threading.Thread(target=forward, daemon=True)
    thread.start()
    host = None
    viewer = None
    try:
        host = Probe([str(args.server.resolve()), "--state-dir", str(out / "instance"),
                      "--ra2-dir", str(args.ra2_dir.resolve()), "--map", args.map,
                      "--spectate", "--opponents", "2", "--batch-ticks", "9",
                      "--watch-target", f"127.0.0.1:{relay.getsockname()[1]}",
                      "--max-ticks", "3600"], out / "host.stderr.log")
        before = host.status(lambda status: status["phase"] == "running" and status["tick"] >= 30)
        with (out / "watch.stdout.log").open("wb") as stdout, (out / "watch.stderr.log").open("wb") as stderr:
            viewer = subprocess.Popen([str(args.watch.resolve()), "--listen", f"127.0.0.1:{dest[1]}",
                                       "--instance", str(before["instance"]), "--background", str(background),
                                       "--metadata", str(metadata), "--ra2-dir", str(args.ra2_dir.resolve()),
                                       "--witness", str(out / "presented"),
                                       "--min-gap", "90"], cwd=args.client_cwd.resolve(),
                                      stdout=stdout, stderr=stderr)
            deadline = time.monotonic() + 45
            while time.monotonic() < deadline:
                if viewer.poll() is not None:
                    raise AssertionError(f"watch exited before binding: {viewer.returncode}")
                if b"WATCH_LISTENING" in (out / "watch.stdout.log").read_bytes():
                    forward_enabled.set()
                    break
                time.sleep(0.05)
            assert forward_enabled.is_set(), "native watch did not bind loopback in time"
            # Do not spend the full viewer timeout if the disposable match
            # has already ended or the worker has failed.
            deadline = time.monotonic() + 140
            while viewer.poll() is None:
                if time.monotonic() >= deadline:
                    raise TimeoutError("native watch did not produce a live witness")
                status = host.status(timeout=5)
                if status["phase"] != "running" or status["worker_pid"] != before["worker_pid"]:
                    raise AssertionError(f"live match stopped before witness: {status}")
                time.sleep(0.5)
            assert viewer.returncode == 0, "native watch did not produce a live witness"
            forward_enabled.clear()
        first = json.loads((out / "presented" / "first.json").read_text())
        later = json.loads((out / "presented" / "later.json").read_text())
        after = host.status(lambda status: status["phase"] == "running" and status["tick"] > later["tick"], timeout=10)
        assert before["host_pid"] == after["host_pid"] and before["worker_pid"] == after["worker_pid"]
        assert first["instance"] == later["instance"] == before["instance"] == after["instance"]
        assert first["generation"] == later["generation"] == before["generation"]
        assert first["tick"] >= before["tick"] and later["tick"] >= first["tick"] + 90
        assert first["map_hash"] == later["map_hash"]
        assert first["rgba_sha256"] != later["rgba_sha256"] and first["actors"] > 0 and later["actors"] > 0
        assert first["local_simulation"] is False and later["local_simulation"] is False
        for presented in (first, later):
            assert presented["art_mode"] is True, presented
            art = presented["art"]
            assert art["structures"] > 0 and art["voxel"] > 0, presented
            assert sum(art[k] for k in ("shp", "voxel", "fallback", "hidden", "clipped")) == presented["actors"]
            assert art["deferred"] <= art["fallback"]
            assert presented["kind"] == "native_batch_gpu_surface_readback", presented
            assert presented["width"] > 0 and presented["height"] > 0
            assert presented["effects_contract"] is True, presented
            assert sum(art[k] for k in ("animations", "projectiles", "effects_skipped", "effects_clipped")) == presented["effect_rows"]
            assert art["effects_deferred"] <= art["effects_skipped"]
            assert presented["overlay_contract"] is True, presented
            assert art["resources"] > 0 and art["resource_deferred"] == 0 and art["overlays_omitted"] == 0, presented
            assert sum(art[k] for k in ("overlays", "overlays_clipped", "overlays_missing", "overlays_deferred")) == presented["overlay_rows"], presented
            assert presented["overlay_rows"] + presented["overlay_ignored"] + art["overlays_omitted"] == presented["overlay_occupied"]
            assert art["resources"] + art["bridges"] <= art["overlays"]
            assert presented["ground_contract"] is True and presented["ground_omitted"] == 0
            assert presented["ground_base_signature"] == ground_base["signature"]
            assert presented["map_revision"] > 0 and presented["map_keyframes"] > 0
            assert presented["paged_map_pages"] > 0 and presented["paged_actor_pages"] > 0
            assert presented["paged_manifest_bytes"] > 0
            assert sum(art[k] for k in ("terrain_objects","smudges","scenery_clipped","scenery_missing","scenery_deferred")) == presented["scenery_rows"]
            gpu = presented["gpu"]
            assert gpu["ground_native_z"] is True and gpu["ground_instances"] > 0, presented
            assert gpu["ground_changed_rows"] == presented["ground_rows"], presented
            assert gpu["sprite_draw_calls"] == 1 and gpu["sprite_instances"] == (
                art["shp"] + art["voxel"] + art["fallback"] + art["animations"] + art["projectiles"] + art["overlays"] + art["terrain_objects"] + art["smudges"]
            ), presented
            assert gpu["atlas_upload_bytes"] <= 8 * 1024 * 1024
        assert later["art"]["animations"] + later["art"]["projectiles"] > 0, later
        assert first["resource_signature"] != later["resource_signature"], "no authoritative resource-cell change witnessed"
        assert first["resource_draw_signature"] != later["resource_draw_signature"], "no changed visible resource-cell submission witnessed"
        assert counts["dropped_chunks"] > 0, (
            "loss gate inconclusive: no actor page chunk dropped after viewer bound", counts, later)
        # Host is still progressing after the window has closed.
        result = {"before": before, "first": first, "later": later, "after": after,
                  "relay": dict(counts), "dropped_sequences": len(dropped_sequences),
                  "visual_review_required": True, "native_base_art": True, "native_gpu_surface_readback": True, "live_effect_art": True, "live_overlay_art": True, "resource_state_changed": True,
                  "bridge_state_changed": first["bridge_signature"] != later["bridge_signature"],
                  "native_tmp_ground": True,
                  "ground_patch_changed": first["ground_patch_sha256"] != later["ground_patch_sha256"],
                  "map_references_received": later["map_references"],
                  "paged_missing_scenes":later["paged_missing_scenes"],
                  "paged_pages_reused":later["paged_pages_reused"],
                  "loss_blocked_scene_observed":later["paged_missing_scenes"]>0,
                  "full_tactical_art": False}
        (out / "live_watch_result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
        print("PASS: native TMP/Z ground, GPU sprite batch, live effects and resource state change with UDP loss and continuing server")
    finally:
        if viewer is not None and viewer.poll() is None:
            viewer.kill()
            viewer.wait(timeout=10)
        try:
            if host is not None:
                host.close()
        finally:
            stop.set()
            thread.join(timeout=2)
            relay.close()


if __name__ == "__main__":
    main()
