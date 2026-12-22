"""AP090 reproducible engineering gate; never equate a build with game behavior."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]


def current_revision(root: Path) -> str:
    """Use the actual current Rust diagnostic identity, not a second stamp."""
    path = root / "src/sim/strategy/assist/mod.rs"
    matches = re.findall(r'^const SKYLYN_REVISION: &str = "(AP-\d+)";$', path.read_text(encoding="utf-8"), re.M)
    if len(matches) != 1:
        raise ValueError("missing or ambiguous native SKYLYN_REVISION")
    return matches[0]


def source_digest(root: Path) -> str:
    """Fingerprint relevant source/config, including uncommitted additions."""
    paths = [root / "Cargo.toml", root / "Cargo.lock", root / "rust-toolchain.toml",
             root / "src/Cargo.toml", root / "crates/skylyn-core/Cargo.toml",
             root / "src/sim/runtime_crate/Cargo.toml",
             root / "tools/autoplay_benchmark.py", root / "tools/group_tests.py",
             root / "tools/tests/test_autoplay_benchmark.py"]
    for folder, pattern in [
        ("crates/skylyn-core/src", "*.rs"), ("src/sim/strategy/assist", "*.rs"),
        ("src/sim/control", "*.rs"), ("tools/skylyn_review", "*.py"),
    ]:
        paths.extend((root / folder).rglob(pattern))
    paths.extend((root / "tools/skylyn_review").glob("native_regression_cases.json"))
    digest = hashlib.sha256()
    for path in sorted(set(paths)):
        # Normalize source line endings for Git checkout portability.
        data = path.read_bytes().replace(b"\r\n", b"\n")
        digest.update(path.relative_to(root).as_posix().encode("utf-8") + b"\0")
        digest.update(len(data).to_bytes(8, "big"))
        digest.update(data)
    return digest.hexdigest()


def command(root: Path, args: list[str], *, rust_tests: bool = False, minimum_tests: int = 1) -> dict:
    print("+", " ".join(args), flush=True)
    try:
        run = subprocess.run(args, cwd=root, stdout=subprocess.PIPE,
                             stderr=subprocess.STDOUT, encoding="utf-8", errors="replace")
    except OSError as exc:
        return {"status": "BLOCKED", "command": args, "detail": str(exc)}
    print(run.stdout, end="", flush=True)
    result = {"status": "PASS" if run.returncode == 0 else "FAIL",
              "command": args, "returncode": run.returncode}
    if rust_tests:
        counts = [int(n) for n in re.findall(r"test result: ok\. (\d+) passed;", run.stdout)]
        result["tests_passed"] = sum(counts)
        if run.returncode == 0 and sum(counts)<minimum_tests:
            result.update(status="FAIL", detail=f"expected at least {minimum_tests} successful native tests")
    if run.returncode != 0:
        result["output_tail"] = run.stdout[-8000:]
    return result


def verdict(stages: dict) -> str:
    states = {row["status"] for row in stages.values()}
    if "FAIL" in states:
        return "FAIL"
    if "BLOCKED" in states:
        return "BLOCKED"
    if states != {"PASS"}:
        return "NOT_RUN"
    return "PASS"


def run_gate(root: Path) -> dict:
    start = source_digest(root)
    results = {}
    results["python_review"] = command(root, [sys.executable, "-m", "unittest", "discover",
                                              "-s", "tools/skylyn_review", "-p", "test*.py"])
    results["test_group_manifest"] = command(root, [sys.executable, "-m", "tools.group_tests", "check"])
    results["benchmark_tests"] = command(root, [sys.executable, "-m", "unittest",
                                                "tools.tests.test_autoplay_benchmark"])
    native = ["native_check", "core_tests", "host_assist_tests", "host_cohort_tests", "host_withdrawal_tests"]
    missing = [name for name in ("cargo", "rustc") if shutil.which(name) is None]
    if missing:
        for name in native:
            results[name] = {"status": "BLOCKED", "detail": "Missing executable(s): " + ", ".join(missing)}
    else:
        prefix = [sys.executable, "-m", "tools.cargo_run", "--"]
        results["native_check"] = command(root, prefix + ["check", "--locked", "-p", "vera20k-core", "--lib"])
        results["core_tests"] = command(root, prefix + ["test", "--locked", "-p", "vera20k-skylyn-core", "--lib"],
                                        rust_tests=True)
        # Assist implementation/tests live in the runtime crate, not the
        # re-exporting core crate. Explicit group also covers stabilization tests.
        results["host_assist_tests"] = command(root, prefix + ["test", "--locked", "-p", "vera20k-sim-runtime", "--lib",
                                                               "--features", "tests-sim-p-s",
                                                               "sim::strategy::assist::"], rust_tests=True)
        # AP114's atomic Board and Outbox tests are in a different runtime
        # group. An assist-only pass cannot substantiate cohort admission.
        results["host_cohort_tests"] = command(root, prefix + ["test", "--locked", "-p", "vera20k-sim-runtime", "--lib",
                                                               "--features", "tests-sim-c-g", "ap114_"],
                                              rust_tests=True, minimum_tests=7)
        # AP112's Outbox withdrawal is outside both the assist and AP114 filters.
        results["host_withdrawal_tests"] = command(root, prefix + ["test", "--locked", "-p", "vera20k-sim-runtime", "--lib",
                                                                   "--features", "tests-sim-c-g",
                                                                   "ap112_withdrawal_preserves_other_asks_and_releases_actor"],
                                                   rust_tests=True)
    end = source_digest(root)
    results["source_stable"] = {"status": "PASS" if start == end else "FAIL"}
    return {"version": current_revision(root), "scope": "engineering checks, not game acceptance",
            "source_sha256_before": start, "source_sha256_after": end,
            "engineering": verdict(results), "stages": results,
            "native_match_acceptance": {"status": "NOT_RUN",
                                        "detail": "Stabilization: focused native tests and fixed Break 13 behavior comparison; no win-count gate"}}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", required=True, type=Path)
    args = parser.parse_args()
    result = run_gate(ROOT)
    args.report.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print("Engineering:", result["engineering"], "| Native match acceptance: NOT_RUN")
    return {"PASS": 0, "FAIL": 1, "BLOCKED": 2, "NOT_RUN": 2}[result["engineering"]]


if __name__ == "__main__":
    raise SystemExit(main())
