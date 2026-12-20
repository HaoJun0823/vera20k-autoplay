#!/usr/bin/env python3
"""Short, evidence-based SkyLyn bootstrap regression gate.

Reads raw benchmark logs from a result directory or ZIP; never changes a
match. Does not infer a game outcome from the opening gate. Policy traces
are distinguished from observed native stock and receipts.
"""
from __future__ import annotations

import argparse
from collections import Counter
from dataclasses import asdict, dataclass, field
import csv
import io
import json
from pathlib import Path, PurePosixPath
import re
import zipfile

LABELS = (
    "ap035_opening_review",
    "ap042_portfolio",
    "ap044_income_snapshot",
    "ap034_snapshot",
    "ap031_l1_decision",
    "ap032_l2_ledger",
    "ap051_bootstrap_quote",
)
YARD = re.compile(r"p3_yard_deploy_observed\s+tick=(\d+)\b")
REVISION = re.compile(r"skylyn_revision\s+tick=\d+\s+candidate=([^\s]+)")
JSON_MARK = re.compile(r"\b(" + "|".join(LABELS) + r")\s+(\{.*\})")
FOUNDATION = {"Foundation(Refinery)", "Foundation(InfantryFactory)",
              "Foundation(VehicleFactory)", "Foundation(PowerPlant)", "Foundation(Harvester)"}


@dataclass
class Game:
    seed: str
    outcome: str | None = None
    candidate: str | None = None
    yard_tick: int | None = None
    first_foundation: int | None = None
    first_option: int | None = None
    first_selection: int | None = None
    first_allowance: int | None = None
    first_income_stock: int | None = None
    first_working_income: int | None = None
    first_new_earnings: int | None = None
    first_native_spend: int | None = None
    last_tick: int | None = None
    max_miners: int | None = None
    max_refineries: int | None = None
    max_spent: int | None = None
    portfolio_samples: int = 0
    empty_portfolios: int = 0
    income_samples: int = 0
    foundation_samples: int = 0
    joint_income: int = 0
    joint_support: int = 0
    malformed: int = 0
    multiple_houses: bool = False
    bootstrap_quotes: dict[str, int] = field(default_factory=dict)
    phase: str = "INCONCLUSIVE"
    reason: str = "no evidence"


def minimum(a, b):
    return b if a is None else min(a, b)


def maximum(a, b):
    return b if a is None else max(a, b)


def positive(value):
    return isinstance(value, int) and not isinstance(value, bool) and value > 0


def observe(lines, seed, *, outcome=None, candidate=None, deadline=3600):
    """Observe only evidence at or before yard_tick + deadline.

    end-of-log before deadline without native income is not a pass. Native
    recurring income is a separate witness from policy judging income active.
    Old logs without required labels remain inconclusive.
    """
    g = Game(seed, outcome)
    earned_at_start = None
    home = None
    candidates = set()
    for line in lines:
        if match := REVISION.search(line):
            g.candidate = match[1]
            candidates.add(g.candidate)
        if match := YARD.search(line):
            g.yard_tick = minimum(g.yard_tick, int(match[1]))
        # Joint mechanism activity is counted over entire log; these counts
        # explicitly are not proof of opening success or gameplay outcomes.
        g.joint_income += "ap050_income_joint {" in line
        g.joint_support += "ap050_support_joint {" in line
        match = JSON_MARK.search(line)
        if not match:
            continue
        tag, payload = match.groups()
        try:
            row = json.loads(payload)
            tick = row["tick"]
            if not isinstance(tick, int) or tick < 0:
                raise ValueError("bad tick")
            house = row.get("house")
            if not isinstance(house, int):
                raise ValueError("missing house")
            # Native test log should contain one automated house. Don't
            # inadvertently treat an opponent's cash or stock as ours.
            if home is None:
                home = house
            if house != home:
                g.multiple_houses = True
                continue
            g.last_tick = maximum(g.last_tick, tick)
            # Maxima are full-game diagnostics, independent of the short gate.
            if tag == "ap044_income_snapshot":
                g.income_samples += 1
                for field, attr in (("miners", "max_miners"), ("refineries", "max_refineries"), ("spent", "max_spent")):
                    value = row[field]
                    if not isinstance(value, int) or value < 0:
                        raise ValueError("bad native counter")
                    setattr(g, attr, maximum(getattr(g, attr), value))
            if tag == "ap035_opening_review":
                goals = [n["goal"] for n in row["foundations"] if n.get("max_new", 0) > 0]
                if any(k in FOUNDATION for k in goals):
                    g.first_foundation = minimum(g.first_foundation, tick)
                    g.foundation_samples += 1
            if tag == "ap042_portfolio":
                if not isinstance(row["options"], list) or not isinstance(row["selected_indices"], list):
                    raise ValueError("bad portfolio")
                g.portfolio_samples += 1
                g.empty_portfolios += not row["options"]
                if row["options"]:
                    g.first_option = minimum(g.first_option, tick)
                # Validate selected indices before treating them as authority.
                if row["selected_indices"] and all(isinstance(i, int) and 0 <= i < len(row["options"]) for i in row["selected_indices"]):
                    g.first_selection = minimum(g.first_selection, tick)
                if row.get("working_income") is True:
                    g.first_working_income = minimum(g.first_working_income, tick)
            if tag == "ap051_bootstrap_quote":
                stage, reason = row["stage"], row["reason"]
                if not isinstance(stage, str) or not isinstance(reason, str):
                    raise ValueError("bad bootstrap quotation")
                # Trim diagnostic suffixes; keep the distinct stage/reason.
                key = f"{stage}:{reason.split(';', 1)[0]}"
                g.bootstrap_quotes[key] = g.bootstrap_quotes.get(key, 0) + 1
            if tag == "ap031_l1_decision":
                detail = row.get("detail")
                if isinstance(detail, dict) and detail.get("allowance") is not None:
                    g.first_allowance = minimum(g.first_allowance, tick)
            if tag in ("ap044_income_snapshot", "ap034_snapshot"):
                if positive(row.get("miners")) and positive(row.get("refineries")):
                    g.first_income_stock = minimum(g.first_income_stock, tick)
                if positive(row.get("spent")):
                    g.first_native_spend = minimum(g.first_native_spend, tick)
            if tag == "ap034_snapshot" and isinstance(row.get("earned"), int):
                if earned_at_start is None:
                    earned_at_start = row["earned"]
                elif row["earned"] > earned_at_start:
                    g.first_new_earnings = minimum(g.first_new_earnings, tick)
        except (ValueError, KeyError, TypeError, AttributeError):
            g.malformed += 1

    def finish(phase, reason):
        g.phase, g.reason = phase, reason
        return g

    if len(candidates) > 1 or candidate is not None and g.candidate != candidate:
        return finish("INCONCLUSIVE", "candidate identity mixed, missing or mismatched")
    if g.multiple_houses:
        return finish("INCONCLUSIVE", "multiple automated houses; use one controlled house per log")
    if g.malformed or not g.portfolio_samples or not g.income_samples:
        return finish("INCONCLUSIVE", "missing or malformed required telemetry")
    if g.yard_tick is None:
        return finish("INCONCLUSIVE", "no deployment witness; use a controlled MCV-opening suite")
    end = g.yard_tick + deadline
    def inside(t):
        return t is not None and g.yard_tick <= t <= end
    # Stock is a prerequisite, not proof that collection works. For maps
    # with a different legitimate income stream, require both native earned
    # growth and the contemporaneous policy's working-income witness.
    if inside(g.first_income_stock) and (inside(g.first_working_income) or inside(g.first_new_earnings)):
        return finish("PASS", "mining stock and income evidence within opening window")
    if inside(g.first_working_income) and inside(g.first_new_earnings):
        return finish("PASS", "alternative working income and native earned growth")
    if g.last_tick is None or g.last_tick < end:
        # A terminal defeat before the deadline is a failed opening; an
        # incomplete or truncated run cannot be counted as success.
        if outcome != "lost":
            return finish("INCONCLUSIVE", "log ends before opening deadline")
    if not inside(g.first_foundation):
        return finish("FAIL_DEMAND", "yard observed but no infrastructure demand")
    if not inside(g.first_option):
        return finish("FAIL_QUOTE", "infrastructure demand exists but no portfolio option")
    if not inside(g.first_selection):
        return finish("FAIL_SELECTION", "options exist but no valid portfolio selection")
    if not inside(g.first_allowance):
        return finish("FAIL_AUTHORIZATION", "selection exists but no L1 spending allowance observed")
    if not inside(g.first_native_spend):
        return finish("FAIL_EXECUTION", "authorization exists but no observed native spending")
    if not inside(g.first_income_stock):
        return finish("FAIL_DELIVERY", "spending occurred but no miner/refinery pair or alternative income")
    return finish("FAIL_WORKING_INCOME", "mining stock exists but no working-income evidence")


def iter_games(source):
    """Yield seed, outcome, lazy line iterator, using exactly the given path."""
    def rows(raw):
        return {str(r["seed"]): r.get("outcome") for r in csv.DictReader(io.StringIO(raw))}
    if source.is_file():
        with zipfile.ZipFile(source) as z:
            files = z.namelist()
            results = [n for n in files if PurePosixPath(n).name == "results.csv"]
            if len(results) > 1:
                raise ValueError("archive contains more than one results.csv")
            outcomes = rows(z.read(results[0]).decode("utf-8-sig")) if results else {}
            for name in sorted(n for n in files if PurePosixPath(n).parent.name == "logs" and n.endswith(".log")):
                seed = PurePosixPath(name).stem
                with z.open(name) as raw, io.TextIOWrapper(raw, encoding="utf-8", errors="replace") as lines:
                    yield seed, outcomes.get(seed), lines
    else:
        results = source / "results.csv"
        outcomes = rows(results.read_text(encoding="utf-8-sig")) if results.is_file() else {}
        logs = source / "logs" if (source / "logs").is_dir() else source
        for path in sorted(logs.glob("*.log")):
            with path.open(encoding="utf-8", errors="replace") as lines:
                yield path.stem, outcomes.get(path.stem), lines


def audit(source, *, candidate=None, deadline=3600):
    games = [observe(lines, seed, outcome=outcome, candidate=candidate, deadline=deadline)
             for seed, outcome, lines in iter_games(source)]
    if not games:
        raise ValueError("no benchmark logs")
    counts = Counter(g.phase for g in games)
    bootstrap = Counter()
    for g in games:
        bootstrap.update(g.bootstrap_quotes)
    return {
        "schema": 1, "deadline_after_yard_ticks": deadline,
        "required_candidate": candidate, "games": len(games),
        "outcomes": dict(Counter(g.outcome or "unknown" for g in games)),
        "phases": dict(counts), "gate_pass": counts["PASS"] == len(games),
        "yard_observed_games": sum(g.yard_tick is not None for g in games),
        "zero_portfolio_options_games": sum(g.portfolio_samples > 0 and g.empty_portfolios == g.portfolio_samples for g in games),
        "zero_miner_games": sum(g.max_miners == 0 for g in games),
        "zero_refinery_games": sum(g.max_refineries == 0 for g in games),
        "zero_spend_games": sum(g.max_spent == 0 for g in games),
        "joint_income_events": sum(g.joint_income for g in games),
        "joint_support_events": sum(g.joint_support for g in games),
        "bootstrap_quote_reasons": dict(bootstrap),
        "note": "Opening evidence gate, not win-rate or a proof of native execution for unobserved events.",
        "per_game": [asdict(g) for g in games],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("--candidate")
    parser.add_argument("--deadline", type=int, default=3600)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--require-pass", action="store_true")
    args = parser.parse_args()
    if args.deadline <= 0:
        parser.error("deadline must be positive")
    report = audit(args.source, candidate=args.candidate, deadline=args.deadline)
    data = json.dumps(report, ensure_ascii=False, indent=2) + "\n"
    if args.output:
        args.output.write_text(data, encoding="utf-8")
    else:
        print(data, end="")
    return 1 if args.require_pass and not report["gate_pass"] else 0


if __name__ == "__main__":
    raise SystemExit(main())
