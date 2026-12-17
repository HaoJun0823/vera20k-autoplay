"""Validate the 120-house fixture, launch and benchmark receipts without assets."""
import argparse
import json
import math
from pathlib import Path
import tempfile
import unittest
from unittest import mock

from tools import large_skirmish_bench as bench
from tools.scale_map import in_diamond


def output(houses=120, copy=False, adaptive=False):
    text = ('loaded test.map seed 0x5EED0001 in 1.0s: '
            f'{houses+2} houses ({houses-1} computer), 0 spawned, 404 live objects\n'
            'simulation_tick_ms=22\n'
            'progress tick=2 mean_ms=30.5 live_objects=500\n'
            'measured ticks=4 mean_ms=42.50 p50_ms=30.00 p95_ms=100.00 p99_ms=100.00 max_ms=100.00'
            ' process_cpu_ms=80.00 cores=1.88\n'
            'live_objects start=404 end=501\nfinal_hash=0123456789abcdef\n')
    if copy:
        text += 'presentation_copy_mean_ms=5.125 frames=4\n'
    kind = 'computer, VERA AI' if adaptive else 'computer, Original AI'
    for n in range(1, houses):
        text += (f'computer Computer{n} ({kind}) defeated=false buildings=5 objects=17 '
                 'credits=500 spent=9500 built=3 units_lost=2 buildings_lost=1\n')
    return text


class LargeSkirmishTests(unittest.TestCase):
    def test_fixture_and_manual_launch(self):
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            out = root / 'new'
            with mock.patch.dict(bench.os.environ, {'RA2_DIR': str(root)}):
                result = bench.main(['prepare', '--out', str(out)])
                self.assertEqual(result, 0)
                # Re-running must not destroy the existing output.
                with self.assertRaises(SystemExit):
                    bench.main(['prepare', '--out', str(out)])
            report = json.loads((out / 'report.json').read_text())
            self.assertEqual(report['houses'], 120)
            text = (out / 'skirmish.map').read_text()
            self.assertIn('MaxPlayers=120\n', text)
            self.assertIn('AINearestEnemy=yes\nAIMassTeamPhase=yes\n', text)
            waypoints = text.split('[Waypoints]\n', 1)[1].split('\n[', 1)[0]
            starts = {int(key): int(value) for line in waypoints.splitlines() if '=' in line
                      for key, value in [line.split('=', 1)]}
            self.assertEqual(set(starts), set(range(120)))
            self.assertEqual(len(set(starts.values())), 120)
            points = [(cell % 1000, cell // 1000) for cell in starts.values()]
            self.assertTrue(all(in_diamond(450, *point) for point in points))
            self.assertGreater(min(math.dist(a, b) for a in points for b in points if a != b), 52)
            spawn = (out / 'launch' / 'spawn.ini').read_text()
            self.assertIn('PlayerCount=1\nAIPlayers=119\n', spawn)
            self.assertIn('Multi120=119\n', spawn)
            self.assertEqual((out / 'launch' / 'spawnmap.ini').read_bytes(),
                             (out / 'skirmish.map').read_bytes())

    def test_stock_ai_rules_and_invalid_house_count(self):
        self.assertNotIn('AIMassTeamPhase=', bench.make_map(100, 2, True))
        with self.assertRaises(ValueError):
            bench.make_map(450, 121, False)

    def test_receipt_rejects_invalid_roster_missing_copy_and_partial_csv(self):
        with tempfile.TemporaryDirectory() as scratch:
            csv = Path(scratch) / 'ticks.csv'
            csv.write_text('tick,ms,cpu_ms\n1,100,\n2,10,\n3,20,\n4,40,\n')
            def parse(text, **kwargs):
                options = dict(houses=120, ticks=4, warmup=1, presentation=True, adaptive=True)
                options.update(kwargs)
                return bench.parse_run(text, csv, **options)
            text = output(copy=True, adaptive=True)
            row = parse(text)
            self.assertEqual((row['ticks'], row['p99_ms'], row['over_budget_ticks']), (3, 40, 1))
            self.assertAlmostEqual(row['mean_ms'], 70 / 3)
            self.assertEqual(row['active_computers_end'], 119)
            self.assertEqual(row['units_lost_total'], 238)
            self.assertEqual(row['copy_mean_ms_full_run'], 5.125)
            self.assertEqual(row['population_samples'][0]['live_objects'], 500)
            for bad in (output(30, copy=True, adaptive=True),
                        output(copy=False, adaptive=True),
                        output(copy=True, adaptive=False),
                        text.replace('Computer119 (', 'Computer118 ('),
                        text.replace('measured ticks=4', 'measured ticks=3'),
                        text.replace('presentation_copy_mean_ms=5.125 frames=4',
                                     'presentation_copy_mean_ms=5.125 frames=3')):
                with self.assertRaises(bench.BenchError):
                    parse(bad)
            with self.assertRaises(bench.BenchError):
                parse(text, presentation=False)
            csv.write_text('tick,ms,cpu_ms\n1,100,\n2,NaN,\n3,20,\n4,40,\n')
            with self.assertRaises(bench.BenchError):
                parse(text)
            csv.write_text('tick,ms,cpu_ms\n1,100,\n2,10,\n3,20,\n')
            with self.assertRaises(bench.BenchError):
                parse(text)

    def test_sim_runner_requests_offline_client_timing_and_optional_copy(self):
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            args = argparse.Namespace(houses=120, ticks=4, warmup=1, seed=bench.DEFAULT_SEED,
                                      timeout=5, adaptive=True, slow_frame_ms=None)
            def fake_run(command, *, cwd, stdout, stderr, timeout):
                Path(command[command.index('--csv') + 1]).write_text(
                    'tick,ms,cpu_ms\n1,100,\n2,10,\n3,20,\n4,40,\n')
                stdout.write(output(copy='--presentation-frame' in command, adaptive=True))
                return mock.Mock(returncode=0)
            with mock.patch.object(bench.subprocess, 'run', side_effect=fake_run) as run:
                for idx, mode in enumerate((False, True)):
                    row = bench.run_sim(Path('sim-bench'), root / f'run{idx}', root / 'test.map',
                                        args, 4, mode)
                    command = run.call_args.args[0]
                    self.assertEqual(command[command.index('--computers') + 1], '119')
                    self.assertEqual(command[command.index('--threads') + 1], '4')
                    self.assertIn('--client-timing', command)
                    self.assertNotIn('--lan', command)
                    self.assertEqual('--presentation-frame' in command, mode)
                    self.assertEqual(row['presentation'], mode)

    def test_slow_phase_receipts_preserve_tick_identity_and_missing_samples(self):
        with tempfile.TemporaryDirectory() as scratch:
            csv_path = Path(scratch) / 'ticks.csv'
            csv_path.write_text('tick,ms,cpu_ms\n1,5,\n2,274.5,\n3,23,\n4,22,\n')
            row = dict(tick=2, tick_ms=274.5, sample='ok',
                       phases_ms={'team_ai': 260.1, 'unit_ai': 10})
            missing = dict(tick=3, tick_ms=23, sample='missing_or_ambiguous')
            stdout = '\n'.join('slow_frame_profile ' + json.dumps(r) for r in (row, missing))
            result = bench.parse_slow_frames(stdout, csv_path, 22)
            self.assertEqual(result['count'], 2)
            self.assertEqual(result['missing_or_ambiguous'], 1)
            self.assertEqual(result['worst_ticks'][0]['dominant_phase'], 'team_ai')
            self.assertEqual(result['phase_totals_ms']['team_ai'], 260.1)
            with self.assertRaises(bench.BenchError):
                bench.parse_slow_frames(stdout.splitlines()[0], csv_path, 22)
            with self.assertRaises(bench.BenchError):
                bench.parse_slow_frames(stdout + '\n' + stdout, csv_path, 22)
            with self.assertRaises(bench.BenchError):
                bench.parse_slow_frames(stdout.replace('274.5', '280'), csv_path, 22)

    def test_building_detail_receipts_are_exclusive_and_require_fresh_binary(self):
        with tempfile.TemporaryDirectory() as scratch:
            csv_path = Path(scratch) / 'ticks.csv'
            csv_path.write_text('tick,ms,cpu_ms\n1,400,\n2,23,\n')
            phases = dict.fromkeys(bench.BUILDING_PHASE_KEYS, 0.0)
            phases.update(other=2.5, ordinary_site=360.0, placement=25.0)
            calls = dict.fromkeys(bench.BUILDING_PHASE_KEYS, 0)
            calls.update(ordinary_site=3, placement=3)
            row = dict(tick=1, tick_ms=400, sample='ok',
                       phases_ms={'buildings': 387.5, 'unit_ai': 12.5},
                       building_phases_ms=phases, building_phase_calls=calls)
            missing = dict(tick=2, tick_ms=23, sample='missing_or_ambiguous')

            def parse(candidate, marker=True):
                stdout = ('building_detail_profile=1\n' if marker else '') + '\n'.join(
                    'slow_frame_profile ' + json.dumps(r) for r in (candidate, missing))
                return bench.parse_slow_frames(stdout, csv_path, 22, require_building_detail=True)

            result = parse(row)
            self.assertEqual(result['building_detail_count'], 1)
            self.assertEqual(result['building_phase_totals_ms']['ordinary_site'], 360.0)
            self.assertEqual(result['building_phase_calls']['placement'], 3)
            self.assertEqual(result['worst_ticks'][0]['dominant_building_phase'], 'ordinary_site')
            self.assertEqual(result['missing_or_ambiguous'], 1)
            for invalid in (
                dict(row, building_phases_ms=dict(phases, placement=30.0)),
                dict(row, building_phases_ms=dict(phases, unknown=0.0)),
                dict(row, building_phases_ms=dict(phases, placement=float('nan'))),
                dict(row, building_phase_calls=dict(calls, placement=-1)),
                dict(row, building_phase_calls=dict(calls, placement=1.5)),
                dict(row, building_phase_calls=dict(calls, other=1)),
                {k: v for k, v in row.items() if k != 'building_phases_ms'},
            ):
                with self.assertRaises(bench.BenchError):
                    parse(invalid)
            with self.assertRaises(bench.BenchError):
                parse(row, marker=False)

    def test_same_build_hashes_must_match_across_copy_modes_and_threads(self):
        rows = [{'final_hash': 'a'}, {'final_hash': 'a'}]
        self.assertEqual(bench.check_hashes(rows), 'a')
        with self.assertRaises(bench.BenchError):
            bench.check_hashes([*rows, {'final_hash': 'b'}])


if __name__ == '__main__':
    unittest.main()
