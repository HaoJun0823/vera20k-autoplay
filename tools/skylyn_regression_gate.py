"""Fast, fixed-seed SkyLyn screening gate (not a statistical non-inferiority test).

Run autoplay_benchmark with --suite dev --stage smoke to retain the option
of extending the SAME frozen executable/run to Dev120 later. No new build
or game is launched by this receipt reader.
"""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import statistics
import sys

from tools import autoplay_benchmark as b

REFERENCE = b.ROOT / "autoplay/benchmarks/skylyn-native-smoke-reference.json"
TERMINAL = ("won", "lost", "timeout")


def evaluate(rows, reference, candidate, wins_min=None):
    baseline = {int(seed): value for seed, value in reference["smoke"].items()}
    if len(baseline) != 24:
        raise ValueError("expected exactly 24 frozen smoke seeds")
    minimum = reference["default_wins_min"] if wins_min is None else wins_min
    if not 1 <= minimum <= len(baseline):
        raise ValueError("invalid win floor")
    missing = sorted(set(baseline) - set(rows))
    invalid = sorted(s for s in baseline.keys() & rows.keys()
                     if rows[s].get("outcome") not in TERMINAL
                     or rows[s].get("opening_matches") is not True
                     or rows[s].get("profile_verified") is not True
                     or rows[s].get("skylyn_candidate") != candidate
                     or rows[s].get("tick_source") != "terminal"
                     or type(rows[s].get("tick")) is not int
                     or not 0 <= rows[s]["tick"] <= b.CONFIG["ticks"]
                     or any(rows[s].get(k) != baseline[s][k]
                            for k in ("map", "local", "opponent")))
    valid = {s: rows[s] for s in baseline.keys() & rows.keys() if s not in invalid}
    outcomes = Counter(r["outcome"] for r in valid.values())
    old = Counter(r["outcome"] for r in baseline.values())
    rates = [b.observed_tick_rate(r) for r in valid.values()]
    rates = [r for r in rates if r is not None and r > 0]
    return {
        "gate_pass": not missing and not invalid and outcomes["won"] >= minimum,
        "complete_valid_smoke": not missing and not invalid,
        "wins_min": minimum,
        "reference_outcomes": dict(old),
        "candidate_outcomes": {k: outcomes[k] for k in TERMINAL},
        "missing": missing, "invalid_or_nonterminal": invalid,
        "lost_reference_wins": sorted(s for s, r in valid.items()
                                      if baseline[s]["outcome"] == "won" and r["outcome"] != "won"),
        "gained_wins": sorted(s for s, r in valid.items()
                              if baseline[s]["outcome"] != "won" and r["outcome"] == "won"),
        "median_ticks_per_second": statistics.median(rates) if rates else None,
        "throughput_samples": len(rates),
        "median_win_ticks": statistics.median(r["tick"] for r in valid.values()
                                               if r["outcome"] == "won") if outcomes["won"] else None,
        "note": "Screening only. No same-hardware timing claim; inspect effects and paired regressions separately.",
    }


def report(run_dir, manifest=b.DEFAULT_MANIFEST, reference_path=REFERENCE, wins_min=None):
    reference = json.loads(reference_path.read_text(encoding="utf-8"))
    meta = json.loads((run_dir / "run.json").read_text(encoding="utf-8"))
    candidate = meta.get("required_candidate", "")
    if not re.fullmatch(r"skylyn-native-[a-z0-9]+(?:-[a-z0-9]+)*", candidate):
        raise ValueError("require a semantic native candidate stamp")
    if meta["manifest_sha256"] != b.sha(manifest) or meta["manifest_sha256"] != reference["manifest_sha256"]:
        raise ValueError("run or reference manifest mismatch")
    if meta["config"] != b.CONFIG or meta.get("ai_profile") != "original":
        raise ValueError("fixed match configuration and verified original profile required")
    if not all(re.fullmatch(r"[0-9a-f]{40}", str(meta.get(k, ""))) for k in ("source_head", "source_tree")):
        raise ValueError("missing source commit or tree identity")
    if meta.get("tracked_diff_sha256") != hashlib.sha256(b"").hexdigest():
        raise ValueError("benchmark source must be a clean tracked tree")
    if not re.fullmatch(r"[0-9a-f]{64}", str(meta.get("binary_sha256", ""))):
        raise ValueError("missing binary identity")
    _, smoke = b.load_manifest(manifest, "smoke")
    _, target = b.load_manifest(manifest, meta["suite"])
    if {c["seed"] for c in smoke} != set(map(int, reference["smoke"])) or not {c["seed"] for c in smoke} <= {c["seed"] for c in target}:
        raise ValueError("run must contain frozen smoke suite")
    rows = b.load_receipts(run_dir, target, meta["run_id"])
    result = evaluate(rows, reference, candidate, wins_min)
    result.update(candidate=candidate, source_head=meta["source_head"], source_tree=meta["source_tree"],
                  binary_sha256=meta["binary_sha256"], jobs=meta["jobs"], reference_tree=reference["reference_tree"])
    return result


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--run-dir", required=True, type=Path)
    parser.add_argument("--manifest", type=Path, default=b.DEFAULT_MANIFEST)
    parser.add_argument("--wins-min", type=int, help="explicit predeclared floor (default 16/24)")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args(argv)
    try:
        result = report(args.run_dir, args.manifest, wins_min=args.wins_min)
        if args.output:
            b.atomic_json(args.output, result)
        print(json.dumps(result, indent=2, sort_keys=True))
        return 0 if result["gate_pass"] else 2
    except (OSError, ValueError, KeyError, TypeError) as exc:
        print(f"skylyn regression gate: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
