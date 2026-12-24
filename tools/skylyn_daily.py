"""Short native SkyLyn validation loop; does not change game policy.

Run the pinned capital tests, build a preserved host binary, and optionally
run the fixed shortened Smoke24. A smoke result is screening evidence only.
Use --resume with the same --out to continue missing smoke cases; never
rebuild or mix binaries inside a run.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import uuid

from tools import autoplay_benchmark as benchmark
from tools import autoplay_candidate_check as native
from tools import skylyn_regression_gate as gate

ROOT = native.ROOT
PYTHON_TESTS = (
    "tools.tests.test_skylyn_regression_gate",
    "tools.tests.test_autoplay_benchmark",
    "tools.tests.test_autoplay_candidate_check",
    "tools.tests.test_autoplay_recovery_report",
    "tools.tests.test_skylyn_daily",
    "tools.tests.test_skylyn_ferry_service",
)
CARGO = [sys.executable, "-m", "tools.cargo_run"]


def candidate_name(plan: dict) -> str:
    candidate = plan.get("candidate", "")
    if not re.fullmatch(r"skylyn-native-[a-z0-9]+(?:-[a-z0-9]+)*", candidate):
        raise ValueError("a semantic native candidate stamp is required")
    return candidate


def clean_snapshot(root: Path) -> dict:
    snapshot = native.source_snapshot(root)
    if not snapshot["clean"]:
        raise ValueError("commit source changes first; use an ignored report directory or one outside the checkout")
    tree = benchmark.source_provenance(root)
    if (tree["source_head"] != snapshot["head"] or
            not re.fullmatch(r"[0-9a-f]{40}", str(tree["source_tree"])) or
            tree["tracked_diff_sha256"] != hashlib.sha256(b"").hexdigest()):
        raise ValueError("source changed or could not be identified")
    return dict(snapshot, tree=tree["source_tree"])


def verify_source(root: Path, receipt: dict) -> None:
    if clean_snapshot(root) != receipt["source"]:
        raise ValueError("source changed since validation began; use a new output directory")
    if native.policy_environment() != receipt["policy_environment"]:
        raise ValueError("policy inputs changed since validation began; use a new output directory")


def save(out: Path, receipt: dict) -> None:
    benchmark.atomic_json(out / "receipt.json", receipt)


def step(root: Path, out: Path, receipt: dict, name: str, args: list[str]) -> str:
    try:
        return native.run_step(root, out, receipt, name, args)
    finally:
        save(out, receipt)


def smoke_command(root: Path, out: Path, receipt: dict) -> list[str]:
    config = receipt["smoke_config"]
    return [sys.executable, "-m", "tools.autoplay_benchmark", "run",
            "--manifest", str(benchmark.DEFAULT_MANIFEST), "--suite", "smoke",
            "--tick-limit", str(config["tick_limit"]), "--ai-profile", "original",
            "--require-candidate", receipt["candidate"],
            "--binary", receipt["binary"]["path"], "--source-dir", str(root),
            "--ra2-dir", config["ra2_dir"], "--run-dir", str(out / "smoke"),
            "--label", receipt["build_label"], "--jobs", str(config["jobs"])]


def verify_binary(receipt: dict) -> None:
    binary = Path(receipt["binary"]["path"])
    if not binary.is_file() or native.file_sha(binary) != receipt["binary"]["sha256"]:
        raise ValueError("preserved benchmark binary missing or changed")


def run_smoke(root: Path, out: Path, receipt: dict) -> int:
    if not receipt.get("ready_for_smoke"):
        raise ValueError("no completed native tests and preserved build for this smoke run")
    verify_source(root, receipt)
    verify_binary(receipt)
    # Preserve previous runner summaries and native per-seed receipts.
    attempt = 1 + receipt.get("smoke_attempts", 0)
    receipt.update(smoke_attempts=attempt, status="smoke_running", smoke_gate_passed=None)
    save(out, receipt)
    runner_error = None
    try:
        step(root, out, receipt, f"smoke-run-{attempt:02d}", smoke_command(root, out, receipt))
    except RuntimeError as exc:
        # The runner can exit 2 with invalid/incomplete cases. Still report
        # the real receipts, rather than treating these as gameplay losses.
        runner_error = str(exc)
    verify_source(root, receipt)
    verify_binary(receipt)
    run_dir = out / "smoke"
    if not (run_dir / "run.json").is_file():
        raise RuntimeError(runner_error or "smoke runner produced no metadata")
    meta = json.loads((run_dir / "run.json").read_text(encoding="utf-8"))
    if (meta.get("binary_sha256") != receipt["binary"]["sha256"] or
            meta.get("source_tree") != receipt["source"]["tree"] or
            meta.get("source_head") != receipt["source"]["head"] or
            meta.get("required_candidate") != receipt["candidate"]):
        raise ValueError("smoke provenance does not match the validated build")
    result = gate.report(run_dir)
    benchmark.atomic_json(out / "smoke-gate.json", result)
    receipt["smoke_gate_passed"] = result["gate_pass"] and runner_error is None
    receipt["smoke_summary"] = "smoke-gate.json"
    # Required observations are independent of the historical strength floor.
    # A valid zero count is fine; an absent schema/invalid evidence is not.
    if result["complete_valid_smoke"] and runner_error is None:
        missing_evidence = [label for key, label in (
            ("ferry_service_evidence", "transport lifecycle"),
            ("capital_opportunity_evidence", "capital opportunity"),
            ("capital_delivery_evidence", "engineer delivery"),
        ) if result.get(key, {}).get("required") and not result[key].get("complete")]
        if missing_evidence:
            receipt.update(status="observation_evidence_incomplete",
                           error="observation missing or inconsistent: " + ", ".join(missing_evidence))
            return 2
        if receipt.get("observe_only"):
            receipt["status"] = "observation_complete"
            return 0
    if receipt["smoke_gate_passed"]:
        receipt["status"] = "screen_passed"
        return 0
    if not result["complete_valid_smoke"] or runner_error:
        receipt["status"] = "smoke_incomplete_or_invalid"
        if runner_error:
            receipt["error"] = runner_error
    else:
        receipt["status"] = "screen_below_win_floor"
    return 2


def run_new(root: Path, out: Path, receipt: dict, plan: dict, stage: str,
            ra2: Path | None, jobs: int, build_jobs: int) -> int:
    name = candidate_name(plan)
    expected = native.capital_tests(plan)
    semantic = native.semantic_tests(plan)
    receipt["source_plan_check"] = native.check_source_only(root, plan)
    if not expected:
        raise ValueError("no pinned capital tests; this is the capital-development daily loop")
    receipt.update(candidate=name, source=clean_snapshot(root),
                   policy_environment=native.policy_environment(),
                   rust_min_stack=os.environ.get("RUST_MIN_STACK"),
                   expected_capital_tests=sorted(expected), stage=stage)
    if stage == "smoke":
        reference = json.loads(gate.REFERENCE.read_text(encoding="utf-8"))
        if benchmark.sha(benchmark.DEFAULT_MANIFEST) != reference["manifest_sha256"]:
            raise ValueError("frozen smoke manifest mismatch")
        if ra2 is None or not ra2.is_dir():
            receipt.update(status="blocked_inputs", error="set --ra2-dir or RA2_DIR to an existing retail directory")
            return 2
        receipt["smoke_config"] = {
            "tick_limit": reference["screen_tick_limit"], "ra2_dir": str(ra2.resolve()),
            "jobs": jobs, "wins_min": reference["default_wins_min"],
        }
    missing = [exe for exe in ("cargo", "rustc") if shutil.which(exe) is None]
    # The Python diagnostics still have value on patch-generation machines.
    step(root, out, receipt, "python-tests", [sys.executable, "-m", "unittest", *PYTHON_TESTS])
    receipt["python_tests_passed"] = True
    if missing:
        receipt.update(status="blocked_toolchain", error="missing on PATH: " + ", ".join(missing))
        return 2
    step(root, out, receipt, "cargo-version", ["cargo", "--version"])
    step(root, out, receipt, "rustc-version", ["rustc", "--version", "--verbose"])
    step(root, out, receipt, "space-preview", CARGO + ["--trim-cache", "--dry-run", "--if-low-space"])
    native.run_capital_tests(root, out, receipt, expected, jobs=build_jobs)
    if semantic:
        native.run_semantic_tests(root, out, receipt, semantic, jobs=build_jobs)
    verify_source(root, receipt)
    receipt.update(native_tests_passed=True, status="native_tests_passed")
    save(out, receipt)
    if stage == "tests":
        return 0

    # A unique label preserves an immutable copy rather than pointing to a
    # shared target/fast executable that another checkout can overwrite.
    label = "skylyn-daily-" + uuid.uuid4().hex
    receipt["build_label"] = label
    step(root, out, receipt, "fast-build", CARGO + ["--label", label, "--", "build", "--locked",
         "--profile", "fast", "-j", str(build_jobs), "-p", "vera20k-core", "--bin", "autoplay-match"])
    resolved = step(root, out, receipt, "resolve-build", CARGO + [
        "--resolve", "autoplay-match", "--profile", "fast", "--from-label", label]).strip()
    binary = Path(resolved)
    if not binary.is_absolute() or not binary.is_file():
        raise ValueError("cargo_run did not resolve one preserved host binary")
    verify_source(root, receipt)
    receipt.update(native_build_passed=True, status="native_build_passed",
                   binary={"path": str(binary), "sha256": native.file_sha(binary)})
    if stage == "build":
        return 0
    receipt["ready_for_smoke"] = True
    save(out, receipt)
    return run_smoke(root, out, receipt)


def execute(root: Path, out: Path, plan: dict, stage: str, ra2: Path | None,
            jobs: int, build_jobs: int, resume: bool = False,
            observe_only: bool = False) -> int:
    if jobs < 1 or build_jobs < 1:
        raise ValueError("jobs and build-jobs must be positive")
    if resume:
        if not out.is_dir():
            raise ValueError("--resume requires an existing validation directory")
    else:
        out.mkdir(parents=True, exist_ok=False)
    lock = out / "RUNNING.lock"
    try:
        fd = os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
    except FileExistsError as exc:
        raise ValueError(f"validation directory is locked: {lock}; check live processes before any manual recovery") from exc
    receipt = None
    try:
        with os.fdopen(fd, "w") as file:
            file.write(f"{os.getpid()}\n")
        if resume:
            previous = json.loads((out / "receipt.json").read_text(encoding="utf-8"))
            if (previous.get("schema") != 1 or previous.get("candidate") != candidate_name(plan)
                    or not previous.get("ready_for_smoke") or not previous.get("native_tests_passed")
                    or not previous.get("native_build_passed")):
                raise ValueError("resume requires a validated build for the current candidate")
            # A new source-plan contract cannot resume an old capital-only
            # receipt, even if its candidate string was copied.
            semantic = native.semantic_tests(plan)
            if semantic:
                native.check_source_only(root, plan)
                if previous.get("passed_semantic_tests") != {k: len(v) for k,v in semantic.items()}:
                    raise ValueError("resume requires complete native semantic test evidence")
            if observe_only and not previous.get("observe_only"):
                raise ValueError("resume cannot change the recorded strength policy")
            # A rejected resume must not overwrite the original evidence.
            verify_source(root, previous)
            verify_binary(previous)
            receipt = previous
            receipt.pop("error", None)
            return run_smoke(root, out, receipt)

        receipt = {"schema": 1, "status": "starting", "steps": [], "python_tests_passed": False,
                   "native_tests_passed": False, "native_build_passed": False,
                   "ready_for_smoke": False, "smoke_gate_passed": None,
                   "full_gameplay_verified": False, "observe_only": observe_only}
        return run_new(root, out, receipt, plan, stage, ra2, jobs, build_jobs)
    except KeyboardInterrupt:
        if receipt is not None:
            receipt["status"] = "interrupted"
        print("Interrupted; completed receipts retained.", file=sys.stderr)
        return 130
    except (OSError, ValueError, RuntimeError, KeyError, TypeError, subprocess.CalledProcessError) as exc:
        if receipt is not None:
            receipt.update(status="failed", error=str(exc), smoke_gate_passed=None)
        print(f"SkyLyn daily validation: {exc}", file=sys.stderr)
        return 2
    finally:
        try:
            if receipt is not None:
                save(out, receipt)
                print(f"Receipt: {out / 'receipt.json'} ({receipt['status']})", flush=True)
        finally:
            lock.unlink(missing_ok=True)


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stage", choices=("tests", "build", "smoke"), default="smoke")
    parser.add_argument("--out", type=Path, help="new report directory (default target/skylyn-daily/<stamp>)")
    parser.add_argument("--ra2-dir", type=Path, default=Path(os.environ["RA2_DIR"]) if os.environ.get("RA2_DIR") else None)
    parser.add_argument("--jobs", type=int, default=8, help="parallel matches, fixed for this run")
    parser.add_argument("--build-jobs", type=int, default=2)
    parser.add_argument("--resume", action="store_true", help="reuse original smoke inputs, source, and preserved binary")
    parser.add_argument("--observe-only", action="store_true",
                        help="collect valid capability evidence without requiring the historical win floor")
    args = parser.parse_args(argv)
    if args.resume and args.out is None:
        parser.error("--resume requires --out")
    # On resume these settings are taken from the verified original receipt,
    # not silently altered by CLI defaults.
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    out = (args.out or ROOT / "target/skylyn-daily" / stamp).resolve()
    os.environ.setdefault("RUST_MIN_STACK", "134217728")
    try:
        plan = json.loads(native.PLAN.read_text(encoding="utf-8"))
        return execute(ROOT, out, plan, args.stage, args.ra2_dir, args.jobs, args.build_jobs, args.resume,
                        args.observe_only)
    except (OSError, ValueError, RuntimeError, KeyError, subprocess.CalledProcessError) as exc:
        print(f"SkyLyn daily validation: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
