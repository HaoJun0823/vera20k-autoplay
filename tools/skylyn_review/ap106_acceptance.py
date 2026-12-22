"""Audit a complete, fixed 120-case SkyLyn strength run; not a performance pass.
The historical AP106 default is retained. New versions require --candidate.
"""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from tools import autoplay_benchmark as bench

TARGET = 61
EXPECTED = 120


def assess_rows(cases: list[dict], rows: dict, candidate: str = "AP-106") -> dict:
    if not isinstance(candidate,str) or not re.fullmatch(r"AP-[0-9]{3}",candidate):
        raise ValueError("invalid explicit candidate identity")
    seeds = {c["seed"] for c in cases}
    if len(cases) != EXPECTED or len(seeds) != EXPECTED or not rows.keys() <= seeds:
        raise ValueError("requires the exact 120 distinct suite seeds")
    missing = sorted(seeds - rows.keys())
    counts = Counter()
    invalid = []
    execution_errors = []
    verified_wins = 0
    for seed, row in sorted(rows.items()):
        outcome = row["outcome"]
        counts[outcome] += 1
        if outcome not in bench.OUTCOMES[:4]:
            execution_errors.append(seed)
            continue
        if (row.get("skylyn_candidate") != candidate
                or row.get("profile_verified") is not True
                or row.get("ai_profile_observed") != "original"
                or row.get("opening_matches") is not True
                or not row.get("profile_rules_hash")):
            invalid.append(seed)
            continue
        verified_wins += outcome == "won"
    strength_pass = not missing and verified_wins >= TARGET
    if missing:
        status = "INCOMPLETE"
    elif invalid or execution_errors:
        status = "RECEIPT_OR_EXECUTION_ERRORS"
    elif not strength_pass:
        status = "STRENGTH_BELOW_TARGET"
    else:
        status = "READY_FOR_PAIRED_PERFORMANCE_AND_MANUAL_REVIEW"
    return dict(status=status, expected_cases=EXPECTED, completed=len(rows),
                required_verified_wins=TARGET, verified_wins=verified_wins,
                strength_threshold_met=strength_pass, outcomes=dict(counts),
                missing_seeds=missing, invalid_evidence_seeds=invalid,
                execution_error_seeds=execution_errors,
                performance="NOT_ASSESSED", manual_observation="PENDING")


def audit(run_dir: Path,candidate: str = "AP-106") -> dict:
    data, cases = bench.load_manifest(bench.DEFAULT_MANIFEST, "dev")
    meta = json.loads((run_dir / "run.json").read_text(encoding="utf-8"))
    required = dict(schema=1, suite="dev", required_candidate=candidate,
                    ai_profile="original", config=data["config"],
                    manifest_sha256=bench.sha(bench.DEFAULT_MANIFEST),
                    tracked_diff_sha256=hashlib.sha256(b"").hexdigest())
    for key, expected in required.items():
        if meta.get(key) != expected:
            raise ValueError(f"wrong or missing {key} in run.json")
    if (not re.fullmatch(r"[0-9a-f]{40,64}", meta.get("source_head") or "")
            or not re.fullmatch(r"[0-9a-f]{64}", meta.get("binary_sha256") or "")
            or not meta.get("retail_inputs")):
        raise ValueError("missing source, binary or retail fingerprint")
    rows = bench.load_receipts(run_dir, cases, meta["run_id"])
    bench.validate_strict_completion(run_dir, meta, rows)
    result = assess_rows(cases, rows,candidate)
    return dict(candidate=candidate, run_id=meta["run_id"],
                source_head=meta["source_head"], binary_sha256=meta["binary_sha256"],
                **result)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--run-dir", type=Path, required=True)
    p.add_argument("--report", type=Path)
    p.add_argument("--candidate", default="AP-106",help="explicit native identity, e.g. AP-115 (historical default AP-106)")
    args = p.parse_args()
    try:
        report = audit(args.run_dir,args.candidate)
    except (OSError, ValueError, KeyError, TypeError) as exc:
        report = dict(status="INVALID_RUN_EVIDENCE", detail=str(exc),
                      performance="NOT_ASSESSED", manual_observation="PENDING")
    text = json.dumps(report, ensure_ascii=False, indent=2) + "\n"
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(text, encoding="utf-8")
    print(text, end="")
    return 0 if report["status"] == "READY_FOR_PAIRED_PERFORMANCE_AND_MANUAL_REVIEW" else 2


if __name__ == "__main__":
    raise SystemExit(main())
