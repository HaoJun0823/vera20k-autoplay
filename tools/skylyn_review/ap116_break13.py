"""Read-only evidence check for the fixed AP106 Break13 regression subset."""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import statistics
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from tools import autoplay_benchmark as bench

SEEDS = (20762, 20764, 20772, 20774, 20778, 20794, 20815, 20824, 20826,
         20833, 20843, 20844, 20845)


def assess_rows(rows: dict, candidate: str) -> dict:
    missing, invalid, execution_errors, samples = [], [], [], []
    for seed in SEEDS:
        row = rows.get(seed)
        if row is None:
            missing.append(seed)
            continue
        if row["outcome"] not in bench.OUTCOMES[:4]:
            execution_errors.append(seed)
            continue
        if (row.get("skylyn_candidate") != candidate
                or row.get("profile_verified") is not True
                or row.get("ai_profile_observed") != "original"
                or row.get("opening_matches") is not True
                or not row.get("profile_rules_hash")):
            invalid.append(seed)
            continue
        rate = bench.observed_tick_rate(row)
        if rate is None:
            invalid.append(seed)
            continue
        samples.append(dict(seed=seed, outcome=row["outcome"], tick=row["tick"],
                            tick_source=row.get("tick_source"), seconds=row["seconds"],
                            observed_ticks_per_second=rate, log=row.get("log")))
    status = ("RECEIPT_OR_EXECUTION_ERRORS" if invalid or execution_errors else
              "INCOMPLETE" if missing else "READY_FOR_MANUAL_REVIEW")
    rates = [row["observed_ticks_per_second"] for row in samples]
    return dict(status=status, expected_cases=len(SEEDS), verified_cases=len(samples),
                outcomes=dict(Counter(row["outcome"] for row in samples)),
                missing_seeds=missing, invalid_evidence_seeds=invalid,
                execution_error_seeds=execution_errors,
                observed_ticks_per_second_median=round(statistics.median(rates), 2) if rates else None,
                samples=samples, strength_gate="NOT_APPLICABLE",
                performance_gate="NOT_ASSESSED", manual_observation="PENDING",
                caveat="Whole-match wall-clock rates, including lower estimates for capped matches; not a controlled AP022 comparison.")


def audit(run_dir: Path, candidate: str) -> dict:
    if not re.fullmatch(r"AP-\d{3}", candidate):
        raise ValueError("invalid candidate")
    data, cases = bench.load_manifest(bench.DEFAULT_MANIFEST, "dev")
    if not set(SEEDS) <= {case["seed"] for case in cases}:
        raise ValueError("fixed Break13 seeds absent from dev manifest")
    meta = json.loads((run_dir / "run.json").read_text(encoding="utf-8"))
    required = dict(schema=1, suite="dev", required_candidate=candidate,
                    ai_profile="original", config=data["config"],
                    manifest_sha256=bench.sha(bench.DEFAULT_MANIFEST),
                    tracked_diff_sha256=hashlib.sha256(b"").hexdigest(),
                    strict_source=True)
    for key, value in required.items():
        if meta.get(key) != value:
            raise ValueError(f"wrong or missing {key} in run.json")
    if (not re.fullmatch(r"[0-9a-f]{40,64}", meta.get("source_head") or "")
            or not re.fullmatch(r"[0-9a-f]{40,64}", meta.get("source_tree") or "")
            or not re.fullmatch(r"[0-9a-f]{64}", meta.get("binary_sha256") or "")
            or not meta.get("retail_inputs")):
        raise ValueError("missing source, binary or retail fingerprint")
    if (run_dir / "RUNNING.lock").exists():
        raise ValueError("run still active")
    rows = bench.load_receipts(run_dir, cases, meta["run_id"])
    bench.validate_strict_completion(run_dir, meta, rows)
    return dict(candidate=candidate, run_id=meta["run_id"], source_head=meta["source_head"],
                source_tree=meta["source_tree"], jobs=meta["jobs"], binary_sha256=meta["binary_sha256"],
                **assess_rows(rows, candidate))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run-dir", type=Path, required=True)
    parser.add_argument("--candidate", required=True)
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    try:
        result = audit(args.run_dir, args.candidate)
    except (OSError, ValueError, KeyError, TypeError) as exc:
        result = dict(status="INVALID_RUN_EVIDENCE", detail=str(exc))
    text = json.dumps(result, ensure_ascii=False, indent=2) + "\n"
    if args.report:
        bench.atomic_text(args.report, text)
    print(text, end="")
    return 0 if result["status"] == "READY_FOR_MANUAL_REVIEW" else 2


if __name__ == "__main__":
    raise SystemExit(main())
