#!/usr/bin/env python3
"""Measure offline large skirmish costs before changing the simulation host.

See docs/en/integrated-sim-prototype.md. Reuses the existing headless and client
benchmarks; never modifies the engine or the stock rules.
"""
from __future__ import annotations

import argparse
import csv
import hashlib
import json
import math
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys
import tempfile
import time
from typing import Sequence

from tools import scale_bench, scale_bench_client, scale_map

ROOT = scale_bench.ROOT
BenchError = scale_bench.BenchError
DEFAULT_SEED = 0x5EED0001
# Matches sim::frame_profile::BUILDING_PHASE_KEYS, not the dashboard ledger.
BUILDING_PHASE_KEYS = (
    'other', 'animation_income', 'mission', 'repair_power', 'factory',
    'factory_start', 'factory_exit', 'building_exit', 'ordinary_site',
    'ore_site', 'tech_site', 'open_site', 'safe_factory_site', 'placement',
    'navigation', 'follow_ups', 'common_ai',
)
LOADED = re.compile(r'^loaded .* seed 0x[0-9A-Fa-f]+ in [\d.]+s: \d+ houses \((\d+) computer\),', re.M)
STEP = re.compile(r'^simulation_tick_ms=(\d+)$', re.M)
COPY = re.compile(r'^presentation_copy_mean_ms=([\d.]+) frames=(\d+)$', re.M)
POPULATION = re.compile(r'^live_objects start=(\d+) end=(\d+)$', re.M)
PROGRESS = re.compile(r'^progress tick=(\d+) mean_ms=([\d.]+) live_objects=(\d+)$', re.M)
HOUSE = re.compile(
    r'^computer Computer(\d+) \(([^\n]+)\) defeated=(true|false) '
    r'buildings=(\d+) objects=(\d+) credits=-?\d+ spent=-?\d+ built=(\d+) '
    r'units_lost=(\d+) buildings_lost=(\d+)$', re.M)


def make_map(size: int, houses: int, stock_ai_rules: bool) -> str:
    if not 2 <= houses <= 120:
        raise ValueError('offline skirmish admits 2 through 120 player Houses')
    text = scale_map.build_map(size, houses)
    if not stock_ai_rules:
        # Rules of this generated fixture only; no installed INI is edited.
        text += '\n[General]\nAINearestEnemy=yes\nAIMassTeamPhase=yes\n'
    return text


def measures(csv_path: Path, ticks: int, warmup: int, step_ms: int) -> dict:
    with csv_path.open(encoding='utf-8', newline='') as source:
        reader = csv.DictReader(source)
        if reader.fieldnames != ['tick', 'ms', 'cpu_ms']:
            raise BenchError('unexpected sim-bench CSV header')
        rows = list(reader)
    try:
        if len(rows) != ticks or any(int(row['tick']) != i for i, row in enumerate(rows, 1)):
            raise BenchError(f'expected {ticks} consecutive CSV ticks, found {len(rows)}')
        times = [float(row['ms']) for row in rows]
        if any(not math.isfinite(t) or t < 0 for t in times):
            raise BenchError('invalid tick duration')
    except (TypeError, ValueError) as error:
        raise BenchError(f'invalid sim-bench CSV: {error}') from error
    steady = sorted(times[warmup:])
    mean = statistics.mean(steady)
    if mean <= 0:
        raise BenchError('mean tick duration must be positive')
    return {
        'ticks': len(steady),
        'mean_ms': mean,
        **{f'p{p}_ms': steady[math.ceil(len(steady) * p / 100) - 1] for p in (50, 95, 99)},
        'max_ms': steady[-1],
        'over_budget_ticks': sum(t > step_ms for t in steady),
        'budget_ms': step_ms,
        'ticks_per_second': 1000 / mean,
    }


def parse_run(stdout: str, csv_path: Path, *, houses: int, ticks: int,
              warmup: int, presentation: bool, adaptive: bool) -> dict:
    loaded, step = LOADED.search(stdout), STEP.search(stdout)
    measured, final_hash = scale_bench.MEASURED.search(stdout), scale_bench.FINAL_HASH.search(stdout)
    population = POPULATION.search(stdout)
    if not (loaded and step and measured and final_hash and population):
        raise BenchError('incomplete simulation output (see stdout.log)')
    if int(loaded[1]) != houses - 1:
        raise BenchError(f'expected {houses - 1} computer Houses, got {loaded[1]}')
    if int(measured['ticks']) != ticks:
        raise BenchError('skirmish ended before the requested tick count')
    step_ms = int(step[1])
    if step_ms <= 0:
        raise BenchError('simulation tick duration must be positive')
    computers = HOUSE.findall(stdout)
    if sorted(int(row[0]) for row in computers) != list(range(1, houses)):
        raise BenchError('end-of-run House roster missing, duplicated or incomplete')
    house_rows = [
        dict(seat=int(n), ai=kind, defeated=dead == 'true', buildings=int(buildings),
             objects=int(objects), built=int(built), units_lost=int(lost), buildings_lost=int(blost))
        for n, kind, dead, buildings, objects, built, lost, blost in computers
    ]
    if adaptive and any(row['ai'] != 'computer, VERA AI' for row in house_rows):
        raise BenchError('expected Adaptive VERA AI in every computer seat')
    copy = COPY.search(stdout)
    if presentation and (not copy or int(copy[2]) != ticks):
        raise BenchError('missing or incomplete presentation copy measurements')
    if not presentation and copy:
        raise BenchError('unexpected presentation copy measurement')
    return {
        **measures(csv_path, ticks, warmup, step_ms),
        'full_run_mean_ms': float(measured['mean']),
        'full_run_cores': float(measured['cores']) if measured['cores'] else None,
        'copy_mean_ms_full_run': float(copy[1]) if copy else None,
        'final_hash': final_hash[1],
        'objects_start': int(population[1]),
        'objects_end': int(population[2]),
        'population_samples': [
            dict(tick=int(tick), mean_ms=float(ms), live_objects=int(objects))
            for tick, ms, objects in PROGRESS.findall(stdout)
        ],
        'computers': house_rows,
        'active_computers_end': sum(not row['defeated'] for row in house_rows),
        'built_total': sum(row['built'] for row in house_rows),
        'units_lost_total': sum(row['units_lost'] for row in house_rows),
    }


def parse_slow_frames(stdout: str, csv_path: Path, threshold: int, *,
                      require_building_detail: bool = False) -> dict:
    """Match opt-in telemetry receipts to completed CSV frames.

    The CSV rounds to 0.001 ms, so a one-microsecond band around the threshold
    is ambiguous. An explicitly missing profiler sample remains visible.
    """
    if require_building_detail and 'building_detail_profile=1' not in stdout.splitlines():
        raise BenchError('missing building profiler marker; rebuild sim-bench without --no-build')
    with csv_path.open(encoding='utf-8', newline='') as source:
        elapsed = {int(row['tick']): float(row['ms']) for row in csv.DictReader(source)}
    rows = []
    seen = set()
    for line in stdout.splitlines():
        if not line.startswith('slow_frame_profile '):
            continue
        try:
            record = json.loads(line.removeprefix('slow_frame_profile '))
            tick = record['tick']
            time_ms = float(record['tick_ms'])
            if (type(tick) is not int or tick not in elapsed or tick in seen
                    or not math.isfinite(time_ms) or time_ms < threshold
                    or abs(time_ms - elapsed[tick]) > 0.001):
                raise ValueError('invalid, duplicate or unmatched slow frame')
            seen.add(tick)
            if record['sample'] == 'ok':
                phases = record['phases_ms']
                if not isinstance(phases, dict) or not phases:
                    raise ValueError('missing phase ledger')
                if any(not isinstance(v, (float, int)) or not math.isfinite(v) or v < 0
                       for v in phases.values()):
                    raise ValueError('invalid phase duration')
                record['dominant_phase'] = max(phases, key=phases.get)
                if (require_building_detail or 'building_phases_ms' in record
                        or 'building_phase_calls' in record):
                    details = record['building_phases_ms']
                    calls = record['building_phase_calls']
                    keys = set(BUILDING_PHASE_KEYS)
                    if (not isinstance(details, dict) or set(details) != keys
                            or not isinstance(calls, dict) or set(calls) != keys):
                        raise ValueError('missing or unknown building detail keys')
                    if any(type(v) not in (float, int) or not math.isfinite(v) or v < 0
                           for v in details.values()):
                        raise ValueError('invalid building detail duration')
                    if any(type(v) is not int or v < 0 for v in calls.values()):
                        raise ValueError('invalid building detail call count')
                    if calls['other'] != 0:
                        raise ValueError('residual building time cannot have scoped calls')
                    if not math.isclose(math.fsum(details.values()), phases['buildings'],
                                        rel_tol=1e-9, abs_tol=1e-6):
                        raise ValueError('building detail does not sum to buildings phase')
                    record['dominant_building_phase'] = (
                        max(details, key=details.get) if phases['buildings'] > 0 else None)
            elif record['sample'] != 'missing_or_ambiguous':
                raise ValueError('unknown profiler sample status')
            rows.append(record)
        except (ValueError, TypeError, KeyError, AttributeError) as error:
            raise BenchError(f'invalid slow-frame receipt: {error}') from error
    missing = sorted(tick for tick, ms in elapsed.items() if ms > threshold + 0.001 and tick not in seen)
    if missing:
        raise BenchError(f'missing slow-frame receipts, first ticks: {missing[:10]}')
    totals = {}
    building_totals = {}
    building_calls = {}
    detail_count = 0
    for row in rows:
        if row['sample'] == 'ok':
            for name, value in row['phases_ms'].items():
                totals[name] = totals.get(name, 0.0) + value
            if 'building_phases_ms' in row:
                detail_count += 1
                for name, value in row['building_phases_ms'].items():
                    building_totals[name] = building_totals.get(name, 0.0) + value
                for name, value in row['building_phase_calls'].items():
                    building_calls[name] = building_calls.get(name, 0) + value
    return {
        'threshold_ms': threshold,
        'count': len(rows),
        'missing_or_ambiguous': sum(row['sample'] != 'ok' for row in rows),
        'phase_totals_ms': totals,
        'building_detail_count': detail_count,
        'building_phase_totals_ms': building_totals,
        'building_phase_calls': building_calls,
        'worst_ticks': sorted(rows, key=lambda row: row['tick_ms'], reverse=True)[:12],
        'frames': rows,
    }


def run_sim(binary: Path, directory: Path, map_path: Path, args: argparse.Namespace,
            threads: int | None, presentation: bool) -> dict:
    directory.mkdir()
    csv_path = directory / 'ticks.csv'
    command = [str(binary), '--map', str(map_path), '--scenario', 'skirmish',
               '--computers', str(args.houses - 1), '--ticks', str(args.ticks),
               '--seed', str(args.seed), '--client-timing', '--csv', str(csv_path)]
    if args.adaptive:
        command += ['--difficulty', 'vera']
    if threads is not None:
        command += ['--threads', str(threads)]
    if presentation:
        command += ['--presentation-frame']
    if args.slow_frame_ms is not None:
        command += ['--slow-frame-ms', str(args.slow_frame_ms)]
    (directory / 'command.json').write_text(json.dumps(command, indent=2) + '\n', encoding='utf-8')
    started = time.monotonic()
    with (directory / 'stdout.log').open('w', encoding='utf-8') as log:
        done = subprocess.run(command, cwd=ROOT, stdout=log, stderr=subprocess.STDOUT,
                              timeout=args.timeout)
    if done.returncode != 0:
        raise BenchError(f'sim-bench exited {done.returncode}; see {directory / "stdout.log"}')
    stdout = (directory / 'stdout.log').read_text(encoding='utf-8', errors='replace')
    result = parse_run(stdout, csv_path, houses=args.houses, ticks=args.ticks,
                       warmup=args.warmup, presentation=presentation, adaptive=args.adaptive)
    if args.slow_frame_ms is not None:
        result['slow_frames'] = parse_slow_frames(
            stdout, csv_path, args.slow_frame_ms, require_building_detail=True)
        profile = result['slow_frames']
        for row in profile['worst_ticks'][:5]:
            print(f"slow tick={row['tick']} ms={row['tick_ms']:.2f} "
                  f"phase={row.get('dominant_phase', row['sample'])} "
                  f"building={row.get('dominant_building_phase') or '-'}", flush=True)
    result.update(seconds=round(time.monotonic() - started, 2), threads=threads,
                  presentation=presentation, directory=str(directory))
    return result


def check_hashes(runs: Sequence[dict]) -> str:
    hashes = {row['final_hash'] for row in runs}
    if len(hashes) != 1:
        raise BenchError(f'same-build simulation/copy runs diverged: {sorted(hashes)}')
    return next(iter(hashes))


def parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('mode', nargs='?', default='compare',
                   choices=('prepare', 'sim', 'copy', 'compare', 'client', 'all'))
    p.add_argument('--houses', type=int, default=120, help='includes one human (default 120)')
    p.add_argument('--size', type=int, default=450, help='literal map Size (default 450)')
    p.add_argument('--seed', type=lambda text: int(text, 0), default=DEFAULT_SEED)
    p.add_argument('--ticks', type=int, default=9000)
    p.add_argument('--warmup', type=int, default=300, help='excluded initial ticks')
    p.add_argument('--pools', type=scale_bench.pools, default=(4, None))
    p.add_argument('--runs', type=int, default=1, help='repetitions per case (use 3 for repeatability)')
    p.add_argument('--adaptive', action='store_true')
    p.add_argument('--stock-ai-rules', action='store_true')
    p.add_argument('--no-build', action='store_true')
    p.add_argument('--slow-frame-ms', type=int, help='opt-in per-tick phase receipts at/above N ms; builds telemetry')
    p.add_argument('--out', type=Path, help='new output directory; must not exist')
    p.add_argument('--timeout', type=float, default=7200.0, help='per-run wall-clock timeout in seconds')
    p.add_argument('--wait-seconds', type=float, default=3600.0)
    return p


def main(argv: Sequence[str] | None = None) -> int:
    p = parser()
    args = p.parse_args(argv)
    if (not 2 <= args.houses <= 120 or not 0 <= args.warmup < args.ticks
            or args.runs < 1 or not 0 <= args.seed <= 0xffffffff
            or not math.isfinite(args.timeout) or not args.timeout > 0
            or not math.isfinite(args.wait_seconds) or args.wait_seconds < 0
            or len(set(args.pools)) != len(args.pools)):
        p.error('invalid Houses, ticks/warm-up, repetitions, seed, timeout, wait or duplicate pools')
    if args.slow_frame_ms is not None and (
            args.slow_frame_ms < 1 or args.mode not in ('sim', 'copy', 'compare')):
        p.error('--slow-frame-ms must be positive and is supported by sim, copy or compare')
    if not os.environ.get('RA2_DIR') or not Path(os.environ['RA2_DIR']).is_dir():
        p.error('RA2_DIR must name your local game directory')
    os.environ['RA2_DIR'] = str(Path(os.environ['RA2_DIR']).resolve())
    if args.out is None:
        parent = ROOT / 'target' / 'large-skirmish'
        parent.mkdir(parents=True, exist_ok=True)
        out = Path(tempfile.mkdtemp(prefix=f'h{args.houses}-', dir=parent))
    else:
        out = args.out.resolve()
        try:
            out.mkdir(parents=True)
        except FileExistsError:
            p.error('--out must be a new directory')
    report = {
        'mode': args.mode, 'houses': args.houses, 'size': args.size, 'seed': args.seed,
        'ticks': args.ticks, 'warmup': args.warmup, 'pools': args.pools,
        'ai': 'adaptive' if args.adaptive else 'mixed',
        'large_ai_rules': not args.stock_ai_rules,
        'slow_frame_ms': args.slow_frame_ms,
        'telemetry': args.slow_frame_ms is not None,
        'commit': scale_bench.cargo_run.git(ROOT, 'rev-parse', 'HEAD'),
        'dirty': bool(scale_bench.cargo_run.git(ROOT, 'status', '--porcelain')),
        'machine': scale_bench.machine(), 'profile': 'shipping', 'sim_runs': [], 'client_runs': [],
    }
    print(f'Output: {out}', flush=True)
    try:
        map_path = out / 'skirmish.map'
        map_path.write_text(make_map(args.size, args.houses, args.stock_ai_rules),
                            encoding='ascii', newline='\n')
        report['map_sha256'] = hashlib.sha256(map_path.read_bytes()).hexdigest()
        launch = scale_bench_client.launch_folder(
            out / 'launch', map_path, computers=args.houses - 1,
            seed=args.seed, adaptive=args.adaptive, fixed_starts=True)
        print(f'Manual playtest: launch the game with -SPAWN from {launch}', flush=True)
        if args.mode in ('sim', 'copy', 'compare', 'all'):
            if args.no_build:
                binary = scale_bench.built_binary('sim-bench')
            elif args.slow_frame_ms is not None:
                binary = scale_bench.shipping_binary('vera20k-core', 'sim-bench', ('--features', 'telemetry'))
            else:
                binary = scale_bench.shipping_binary('vera20k-core', 'sim-bench')
            modes = (False, True) if args.mode in ('compare', 'all') else (args.mode == 'copy',)
            for threads in args.pools:
                for presentation in modes:
                    name = f'{scale_bench.pool_name(threads)}-{"copy" if presentation else "sim"}'
                    rows = []
                    for i in range(args.runs):
                        with scale_bench.quiet_machine(args.wait_seconds):
                            row = run_sim(binary, out / f'{name}-{i+1}', map_path, args, threads, presentation)
                        rows.append(row)
                        report['sim_runs'].append(row)
                        check_hashes(report['sim_runs'])
                    summary = scale_bench.summarize(name, rows, ('mean_ms', 'p95_ms', 'p99_ms'), 5.0)
                    if not summary['repeatable']:
                        report.setdefault('noisy_cases', []).append(name)
            report['final_hash'] = check_hashes(report['sim_runs'])
        if args.mode in ('client', 'all'):
            binary = (scale_bench.built_binary('vera20k') if args.no_build else
                      scale_bench.shipping_binary('vera20k', 'vera20k', ('--no-default-features',)))
            for i in range(args.runs):
                with scale_bench.quiet_machine(args.wait_seconds):
                    folder = scale_bench_client.launch_folder(
                        out / f'client-{i+1}', map_path, computers=args.houses-1, seed=args.seed,
                        adaptive=args.adaptive, fixed_starts=True)
                    cost = scale_bench_client.client_run(binary, folder, (args.warmup, args.ticks),
                                                         timeout=args.timeout)
                report['client_runs'].append(cost)
            keys = ('frame_ms', 'draw_ms', 'service_ms', 'tick_ms')
            summary = scale_bench.summarize('client', report['client_runs'], keys, 5.0)
            if not summary['repeatable']:
                report.setdefault('noisy_cases', []).append('client')
    except (BenchError, OSError, ValueError, TimeoutError, subprocess.SubprocessError) as error:
        report['failed'] = str(error)
        print(f'large_skirmish_bench: {error}', file=sys.stderr)
    finally:
        (out / 'report.json').write_text(json.dumps(report, indent=2) + '\n', encoding='utf-8')
    return int('failed' in report or bool(report.get('noisy_cases')))


if __name__ == '__main__':
    raise SystemExit(main())
