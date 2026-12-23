"""Fast, fixed-seed SkyLyn screening gate (not a statistical non-inferiority test).

Run autoplay_benchmark with --suite smoke --tick-limit 100000 for the
shortened daily gate. Full-cap smoke can instead be staged in Dev120.
No new build or game is launched by this receipt reader.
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
RECONCILED_CANDIDATE = "skylyn-native-capital-opportunity-reconciled"
CONTINUITY_CANDIDATE = "skylyn-native-capital-opportunity-continuity"
DELIVERY_CANDIDATE = "skylyn-native-capital-delivery-evidence"
CONTINUITY_CANDIDATES = {CONTINUITY_CANDIDATE, DELIVERY_CANDIDATE}
FERRY_EVIDENCE_CANDIDATES = {"skylyn-native-capital-transport-evidence", RECONCILED_CANDIDATE, *CONTINUITY_CANDIDATES}
CAPITAL_OPPORTUNITY_EVIDENCE_CANDIDATES = {"skylyn-native-capital-opportunity", RECONCILED_CANDIDATE, *CONTINUITY_CANDIDATES}


def case_review(seed, row, baseline):
    """Descriptive review hints, never a requirement to capture or buy."""
    metrics = {key: row.get(key) for key in b.ACQUISITION_FIELDS}
    service = {key: row.get(key) for key in (*b.FERRY_SERVICE_FIELDS,*b.FERRY_REASON_FIELDS)}
    tags = []
    if service["ferry_trace_errors"] is None:
        tags.append("ferry_service_unmeasured")
    elif service["ferry_trace_errors"] > 0:
        tags.append("ferry_service_trace_invalid")
    elif service["ferry_appointments"] and service["ferry_landed_passengers"] == 0:
        tags.append("ferry_appointments_without_observed_landing")
    if (metrics["engineer_native_bound"] or 0) > (metrics["engineer_field_delivered"] or 0):
        tags.append("engineer_bound_without_observed_field_delivery")
    if (metrics["capital_preparation_field_delivered"] or 0) > (metrics["capital_preparation_same_target_task"] or 0):
        tags.append("prepared_engineer_delivered_without_observed_same_target_task")
    if baseline["outcome"] == "won" and row["outcome"] != "won":
        tags.append("lost_reference_win")
    capital = metrics["asset_hostile_capital_owned"]
    if capital is None:
        tags.append("capital_ownership_unmeasured")
    elif capital == 0:
        tags.append("no_observed_hostile_capital_ownership")
        if (metrics["capital_preparation_proposed"] or 0) > 0:
            tags.append("preparation_without_observed_capital_ownership")
    else:
        downstream = [metrics[k] for k in ("capital_capability_products_bound",
                      "capital_factory_releases", "capital_front_handoffs")]
        if all(v is not None for v in downstream) and all(v == 0 for v in downstream):
            tags.append("capital_owned_no_measured_exploitation_events")
        elif all(v is None for v in downstream):
            tags.append("exploitation_unmeasured")
    if ((metrics["capital_capability_candidates"] or 0) > 0 and
            metrics["capital_capability_products_bound"] == 0):
        tags.append("capability_candidate_without_bound_product")
    if ((metrics["capital_front_proposals"] or 0) > 0 and
            metrics["capital_front_handoffs"] == 0):
        tags.append("front_proposal_without_observed_handoff")
    return dict(seed=seed, map=row["map"], local=row["local"], opponent=row["opponent"],
                outcome=row["outcome"], tick=row["tick"], reference_outcome=baseline["outcome"],
                reference_tick=baseline["tick"], acquisition=metrics, ferry_service=service,
                engineer_delivery=row.get("engineer_delivery_cases"), review_tags=tags)


def evaluate(rows, reference, candidate, wins_min=None, tick_limit=None):
    baseline = {int(seed): value for seed, value in reference["smoke"].items()}
    if len(baseline) != 24:
        raise ValueError("expected exactly 24 frozen smoke seeds")
    tick_limit = reference["screen_tick_limit"] if tick_limit is None else tick_limit
    if tick_limit not in (reference["screen_tick_limit"], b.CONFIG["ticks"]):
        raise ValueError("unknown screening tick limit")
    # Shorter cap projects what the historical outcomes would count as at the
    # deadline; this is NOT a historical run with changed runtime configuration.
    baseline = {s: dict(v, outcome=v["outcome"] if v["tick"] <= tick_limit else "timeout")
                for s, v in baseline.items()}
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
                     or not 0 <= rows[s]["tick"] <= tick_limit
                     or (rows[s]["outcome"] == "timeout" and rows[s]["tick"] != tick_limit)
                     or any(rows[s].get(k) != baseline[s][k]
                            for k in ("map", "local", "opponent")))
    valid = {s: rows[s] for s in baseline.keys() & rows.keys() if s not in invalid}
    outcomes = Counter(r["outcome"] for r in valid.values())
    old = Counter(r["outcome"] for r in baseline.values())
    rates = [b.observed_tick_rate(r) for r in valid.values()]
    rates = [r for r in rates if r is not None and r > 0]
    # Counts are descriptive, not a task attribution or win gate.
    def observed_metric(key):
        values = [r[key] for r in valid.values() if r.get(key) is not None]
        return {"observed_cases": len(values), "total": sum(values) if values else None,
                "matches_with_effect_or_event": sum(v > 0 for v in values) if values else None}
    def reason_totals(key):
        values = [r[key] for r in valid.values() if isinstance(r.get(key), dict)]
        counts = Counter()
        for value in values:
            counts.update(value)
        return {"observed_cases": len(values), "counts": dict(sorted(counts.items())) if values else None}
    ferry_unmeasured = sorted(s for s, r in valid.items() if r.get("ferry_trace_errors") is None)
    ferry_invalid = sorted(s for s, r in valid.items() if r.get("ferry_trace_errors") not in (0, None))
    # Keep the CAP-001 schema compatible with historical runs. CAP-002 must
    # additionally show the new lifecycle trace with no inconsistent events.
    opportunity_fields = b.CAPITAL_OPPORTUNITY_FIELDS
    if candidate in CONTINUITY_CANDIDATES:
        opportunity_fields += b.CAPITAL_CONTINUITY_FIELDS
    opportunity_unmeasured = sorted(s for s, r in valid.items()
                                    if any(r.get(k) is None for k in opportunity_fields))
    opportunity_invalid = sorted(s for s, r in valid.items()
                                 if any(r.get(k) is not None and (type(r[k]) is not int or r[k] < 0)
                                        for k in opportunity_fields)
                                 or (candidate in CONTINUITY_CANDIDATES
                                     and r.get("capital_opportunity_continuity_trace_errors") not in (None, 0)))
    delivery_unmeasured = sorted(s for s, r in valid.items()
                                 if any(r.get(k) is None for k in (*b.ENGINEER_DELIVERY_FIELDS, "capital_preparation_proposed",
                                                                 "engineer_delivery_cases")))
    delivery_invalid = sorted(s for s, r in valid.items()
                              if any(r.get(k) is not None and (type(r[k]) is not int or r[k] < 0)
                                     for k in b.ENGINEER_DELIVERY_FIELDS)
                              or r.get("engineer_delivery_trace_errors") not in (None, 0)
                              or (r.get("engineer_delivery_cases") is not None and
                                  (not isinstance(r["engineer_delivery_cases"], list)
                                   or len(r["engineer_delivery_cases"]) != r.get("engineer_target_proposals")))
                              or (r.get("engineer_preparation_proposals") is not None
                                  and r.get("capital_preparation_proposed") is not None
                                  and r["engineer_preparation_proposals"] != r["capital_preparation_proposed"]))
    common_wins = [s for s,r in valid.items() if r["outcome"] == "won" and baseline[s]["outcome"] == "won"]
    return {
        "gate_pass": not missing and not invalid and outcomes["won"] >= minimum,
        "complete_valid_smoke": not missing and not invalid,
        "wins_min": minimum,
        "tick_limit": tick_limit,
        "reference_dev_win_median_ticks": reference["dev_win_median_ticks"],
        "reference_outcomes": dict(old),
        "reference_is_historical_cap_projection": tick_limit != b.CONFIG["ticks"],
        "common_wins": len(common_wins),
        "median_common_win_tick_delta": statistics.median(valid[s]["tick"]-baseline[s]["tick"]
                                                            for s in common_wins) if common_wins else None,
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
        "acquisition": {key: observed_metric(key) for key in b.ACQUISITION_FIELDS},
        "capital_opportunity_evidence": {
            "required": candidate in CAPITAL_OPPORTUNITY_EVIDENCE_CANDIDATES,
            "complete": not missing and not invalid and not opportunity_unmeasured and not opportunity_invalid,
            "unmeasured": opportunity_unmeasured,
            "invalid_metrics": opportunity_invalid,
        },
        "capital_delivery_evidence": {
            "required": candidate == DELIVERY_CANDIDATE,
            "complete": not missing and not invalid and not delivery_unmeasured and not delivery_invalid,
            "unmeasured": delivery_unmeasured,
            "invalid_metrics": delivery_invalid,
        },
        "ferry_service_evidence": {
            "required": candidate in FERRY_EVIDENCE_CANDIDATES,
            "complete": not missing and not invalid and not ferry_unmeasured and not ferry_invalid,
            "unmeasured": ferry_unmeasured,
            "inconsistent_trace": ferry_invalid,
        },
        "ferry_service_reasons": {key: reason_totals(key) for key in b.FERRY_REASON_FIELDS},
        "ferry_service": {
            key: ({"observed_cases": len(values), "median_of_case_values": statistics.median(values) if values else None}
                  if key in ("ferry_peak_eligible_carriers", "ferry_median_boarding_wait_ticks",
                             "ferry_median_delivery_ticks") else observed_metric(key))
            for key in b.FERRY_SERVICE_FIELDS
            for values in [[r[key] for r in valid.values() if r.get(key) is not None]]
        },
        "case_review": [case_review(s, valid[s], baseline[s]) for s in sorted(valid)],
        "invalid_case_review": [
            dict(seed=s, **{k: rows[s].get(k) for k in ("outcome", "tick", "tick_source",
                "opening_matches", "profile_verified", "skylyn_candidate", "error")})
            for s in invalid
        ],
        "case_review_note": ("Tags are observational review hints, not causal diagnoses or extra gate criteria. "
                             "A zero event count does not prove a missed opportunity; captured asset types "
                             "and actual match logs determine whether utilization was relevant."),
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
    tick_limit = meta["config"].get("ticks")
    if (tick_limit not in (reference["screen_tick_limit"], b.CONFIG["ticks"])
            or meta["config"] != dict(b.CONFIG, ticks=tick_limit)
            or (tick_limit != b.CONFIG["ticks"] and meta["suite"] != "smoke")
            or meta.get("ai_profile") != "original"):
        raise ValueError("fixed full or shortened smoke configuration and verified original profile required")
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
    for row in rows.values():
        raw = (run_dir / row["log"]).read_bytes()
        # Verify the bytes actually parsed, including a change between the
        # initial receipt validation and this observation projection.
        if hashlib.sha256(raw).hexdigest() != row["log_sha256"]:
            raise ValueError("observation log changed during report")
        text = raw.decode("utf-8", errors="replace")
        # Reproject both capability families from the same verified raw log.
        # Old result JSON cannot fabricate a newly required marker or hide one.
        row.update(b.acquisition_diagnostics(text))
        row.update(b.ferry_service_diagnostics(text))
    result = evaluate(rows, reference, candidate, wins_min, tick_limit)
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
