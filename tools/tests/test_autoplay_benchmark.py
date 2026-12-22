"""Focused tests of the manifest runner; no Rust binary or retail assets needed."""
from __future__ import annotations

from collections import Counter
from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import sys
import subprocess
import tempfile
import threading
import time
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from tools import autoplay_benchmark as b


def case(seed=20000):
    return dict(seed=seed, map="Arena.mmx", local="america", opponent="yuri",
                baseline=dict(outcome="lost", tick=1200))


def log(c, terminal="won at tick 2000", opening="10000 50000 0 1 1 0 0 0"):
    return (f"autoplay-match: Player on {c['map']}, seed {c['seed']:#x}, 200000 ticks, 512 per frame\n"
            f"0 {opening}\n"
            "1800 9000 40000 120 10 11 1 0 0\n"
            "[INFO] auto play: building=3 yard=1 fighters=4 pts=1500/1000\n"
            + (f"autoplay-match: {terminal}\n" if terminal else ""))


def fake_command(c, text, exit_code=0, delay=0):
    return [sys.executable, "-S", "-u", "-c",
            f"import time,sys; print({text!r},end='',flush=True); time.sleep({delay!r}); sys.exit({exit_code})"]


class ManifestTests(unittest.TestCase):
    def test_historical_counts_and_nested_tiers(self):
        data, cases = b.load_manifest(b.DEFAULT_MANIFEST, "all")
        self.assertEqual(len(cases), 1102)
        self.assertEqual([c['seed'] for c in cases], list(range(20000, 21102)))
        self.assertEqual(Counter(c['baseline']['outcome'] for c in cases),
                         {"won": 293, "lost": 709, "wallclock": 97, "timeout": 3})
        self.assertEqual(set(data['suites']['smoke']) <= set(data['suites']['dev']), True)
        self.assertEqual(len(data['suites']['smoke']), 24)
        self.assertEqual(len(data['suites']['dev']), 120)
        self.assertEqual(len(data['suites']['holdout']), 982)
        self.assertFalse(set(data['suites']['dev']) & set(data['suites']['holdout']))
        self.assertEqual(b.select_suites(cases), data['suites'])
        eb = next(c for c in cases if c['seed'] == 20145)
        self.assertEqual(eb['baseline']['wall_warnings'], 668)
        self.assertEqual(eb['baseline']['outcome'], 'wallclock')

    def test_all_manifest_cases_have_the_observed_opening(self):
        data, cases = b.load_manifest(b.DEFAULT_MANIFEST, "all")
        self.assertEqual({tuple(c['baseline']['opening']) for c in cases}, {(10000, 50000, 1, 1)})
        self.assertEqual(len({c['baseline']['log'] for c in cases}), 1102)
        self.assertEqual(len({c['baseline']['log_sha256'] for c in cases}), 1102)


class ClassificationTests(unittest.TestCase):
    def test_ap025_pair_requires_fixed_parents_and_binary(self):
        base = dict(config={}, retail_inputs={}, jobs=1, platform="test", cpu_count=1,
                    runner_sha256="runner", binary_sha256="bin", ai_profile="original",
                    source_head="head", tracked_diff_sha256="diff", required_candidate="AP-025")
        before = dict(base, performance_env={"AUTOPLAY_SKYLYN_AP023":"1","AUTOPLAY_SKYLYN_AP024":"1","AUTOPLAY_SKYLYN_AP025":"0"})
        after = dict(base, performance_env=dict(before["performance_env"],AUTOPLAY_SKYLYN_AP025="1"))
        b.validate_pair_identity(before, after, skylyn_ap025_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(before, dict(after, performance_env=dict(after["performance_env"],AUTOPLAY_SKYLYN_AP024="0")), skylyn_ap025_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(before, dict(after, binary_sha256="other"), skylyn_ap025_ab=True)

    def test_ap025_receipts_distinguish_admission_and_unconfirmed_effect(self):
        stamp = "auto play: skylyn_revision tick=0 candidate=AP-025 parent=AP-024 contract=1\n"
        flag = "auto play: skylyn_opportunity_policy tick=0 enabled=true\n"
        log = stamp + flag + "auto play: skylyn_policy tick=0 strategic_projects=true\n"
        log += "auto play: skylyn_advantage_policy tick=0 enabled=true\n"
        log += "auto play: skylyn_pressure_proposed tick=30 task=7 actor=3 target=4\n"
        row = b.skylyn_diagnostics(log)
        self.assertIs(row["skylyn_opportunity_observed"], True)
        self.assertIs(row["skylyn_advantage_observed"], True)
        self.assertIs(row["skylyn_policy_observed"], True)
        self.assertEqual(row["skylyn_pressure_proposed"], 1)
        self.assertEqual(row["skylyn_pressure_admitted"], 0)
        self.assertEqual(row["skylyn_pressure_target_health"], 0)
        self.assertIsNone(b.skylyn_diagnostics(log + flag.replace("true", "false"))["skylyn_pressure_proposed"])
        self.assertIsNone(b.skylyn_diagnostics(stamp)["skylyn_pressure_proposed"])
        self.assertIs(b.skylyn_diagnostics(stamp + flag.replace("true", "false"))["skylyn_opportunity_observed"], False)

    def test_skylyn_candidate_and_distinct_delivery_receipt(self):
        old = "auto play: ap020_revision tick=0 revision=AP-020"
        self.assertIsNone(b.skylyn_diagnostics(old)["skylyn_candidate"])
        stamp = "auto play: skylyn_revision tick=0 candidate=AP-022 parent=AP-021 contract=1\n"
        delivery = "auto play: skylyn_operation_delivery tick=100 id=1 actor=9 delivered=1 remaining=1\n"
        row = b.skylyn_diagnostics(stamp + delivery + delivery)
        self.assertEqual(row["skylyn_candidate"], "AP-022")
        self.assertEqual(row["skylyn_operation_deliveries"], 1)
        mixed = b.skylyn_diagnostics(stamp + stamp.replace("AP-022", "AP-023"))
        self.assertIsNone(mixed["skylyn_candidate"])
        self.assertEqual(mixed["skylyn_candidate_observed"], "AP-022,AP-023")

    def test_ap023_policy_and_real_project_proposals(self):
        stamp = "auto play: skylyn_revision tick=0 candidate=AP-023 parent=AP-022 contract=1\n"
        policy = "auto play: skylyn_policy tick=0 strategic_projects=true\n"
        attempt = "auto play: skylyn_project_attempt tick=5 kind=CrossUnit proposed=true price=900\n"
        row = b.skylyn_diagnostics(stamp + policy + attempt + attempt.replace("=true", "=false"))
        self.assertIs(row["skylyn_policy_observed"], True)
        self.assertEqual(row["skylyn_project_proposals"], 1)
        self.assertEqual(row["skylyn_project_receipts"], 0)
        self.assertIsNone(b.skylyn_diagnostics(stamp)["skylyn_project_proposals"])
        self.assertIsNone(b.skylyn_diagnostics(stamp + policy + policy.replace("true", "false"))["skylyn_policy_observed"])

    def test_ap024_policy_and_effect_counts_are_independent(self):
        stamp = "auto play: skylyn_revision tick=0 candidate=AP-024 parent=AP-023 contract=1\n"
        policy = "auto play: skylyn_policy tick=0 strategic_projects=true\n"
        advantage = "auto play: skylyn_advantage_policy tick=0 enabled=true\n"
        activity = "auto play: skylyn_advantage_raid_activity tick=100 actor=7 target=8\n"
        end = "auto play: skylyn_advantage_raid_end tick=101 actor=7 target=Some(8) reason=Unconfirmed\n"
        effect = end.replace("Unconfirmed", "EffectObserved")
        row = b.skylyn_diagnostics(stamp + policy + advantage + activity + end + effect)
        self.assertIs(row["skylyn_policy_observed"], True)
        self.assertIs(row["skylyn_advantage_observed"], True)
        self.assertEqual(row["skylyn_advantage_raid_effects"], 1)
        self.assertEqual(row["skylyn_advantage_raid_unconfirmed"], 1)
        self.assertEqual(row["skylyn_advantage_raid_activity"], 1)
        self.assertIsNone(b.skylyn_diagnostics(stamp + advantage + advantage.replace("true", "false"))["skylyn_advantage_observed"])

    def test_ap024_ab_identity_requires_fixed_ap023(self):
        before = dict(config={}, retail_inputs={}, jobs=1, platform="win32", cpu_count=8,
                      runner_sha256="runner", ai_profile="original", binary_sha256="binary",
                      source_head="head", tracked_diff_sha256="diff", required_candidate="AP-024",
                      performance_env={"AUTOPLAY_SKYLYN_AP023": "1", "AUTOPLAY_SKYLYN_AP024": "0"})
        after = dict(before, performance_env={"AUTOPLAY_SKYLYN_AP023": "1", "AUTOPLAY_SKYLYN_AP024": "1"})
        b.validate_pair_identity(before, after, skylyn_ap024_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(before, dict(after, performance_env={"AUTOPLAY_SKYLYN_AP023": "0", "AUTOPLAY_SKYLYN_AP024": "1"}), skylyn_ap024_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(before, dict(after, binary_sha256="other"), skylyn_ap024_ab=True)

    def test_ap023_ab_identity_requires_same_binary_and_explicit_receipts(self):
        before = dict(config={}, retail_inputs={}, jobs=1, platform="win32", cpu_count=8,
                      runner_sha256="runner", ai_profile="original", binary_sha256="binary",
                      source_head="head", tracked_diff_sha256="diff", required_candidate="AP-023",
                      performance_env={"AUTOPLAY_SKYLYN_AP023": "0"})
        after = dict(before, performance_env={"AUTOPLAY_SKYLYN_AP023": "1"})
        b.validate_pair_identity(before, after, skylyn_ap023_ab=True)
        for key, val in (("binary_sha256", "other"), ("source_head", "other"),
                         ("required_candidate", "AP-022"), ("ai_profile", None)):
            with self.assertRaises(ValueError):
                b.validate_pair_identity(before, dict(after, **{key: val}), skylyn_ap023_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(before, after)

    def test_paired_effect_counts_timeout_as_nonwin_and_keeps_denominator(self):
        def pair(a, z): return ({}, {"outcome": a}, {"outcome": z})
        effect = b.paired_win_effect([pair("timeout", "won"), pair("lost", "won"),
                                      pair("won", "lost"), pair("won", "won")])
        self.assertEqual(effect["n"], 4)
        self.assertEqual((effect["gained"], effect["lost"], effect["delta_pp"]), (2, 1, 25.0))
        self.assertEqual(effect["exact_p"], 1.0)
        self.assertIsNone(b.paired_win_effect([])["exact_p"])

    def test_terminal_requires_clean_exit_and_exact_header(self):
        c = case()
        self.assertEqual(b.classify(log(c), c, b.CONFIG, 0, False)['outcome'], 'won')
        self.assertEqual(b.classify(log(c), c, b.CONFIG, 2, False)['outcome'], 'nonzero_exit')
        self.assertEqual(b.classify(log(c), c, b.CONFIG, -11, False)['outcome'], 'crash')
        self.assertEqual(b.classify(log(case(20001)), c, b.CONFIG, 0, False)['outcome'], 'protocol_error')
        self.assertEqual(b.classify(log(c, 'timeout at tick 1800'), c, b.CONFIG, 0, False)['outcome'], 'protocol_error')

    def test_opening_diagnostics_distinguish_missing_ready_and_deadline(self):
        self.assertIsNone(b.diagnostics('')['opening_purchase_requests'])
        self.assertIsNone(b.diagnostics('')['wave_ready_tick'])
        events = ('auto play: mobilization tick=45 active=true vehicles=0 points=0 floor=None\n'
                  'auto play: mobilization_purchase tick=900 type=MTNK free=700 floor=700\n'
                  'auto play: mobilization_exit tick=3000 reason=wave-ready vehicles=3 points=900\n'
                  'auto play: local_counter_purchase tick=4000 type=SNIPE\n')
        row = b.diagnostics(events)
        self.assertEqual(row['wave_ready_tick'], 3000)
        self.assertEqual(row['opening_purchase_requests'], 1)
        self.assertEqual(row['local_counter_requests'], 1)
        self.assertIsNone(row['opening_deadline_tick'])
        row = b.diagnostics('auto play: mobilization_exit tick=9000 reason=deadline\n')
        self.assertEqual(row['opening_deadline_tick'], 9000)
        self.assertIsNone(row['wave_ready_tick'])

    def test_safety_diagnostics_distinguish_unknown_from_zero(self):
        self.assertIsNone(b.diagnostics('')['safety_veto_reports'])
        events = 'auto play: safety_continuity tick=0\n'
        self.assertEqual(b.diagnostics(events)['casualty_entries'], 0)
        events += ('auto play: safety_veto tick=50 actor=4 engineer=true\n'
                   'auto play: casualty_enter tick=60 actor=8 hp=200\n'
                   'auto play: casualty_recovered tick=900 actor=8 hp=600\n')
        row = b.diagnostics(events)
        self.assertEqual((row['safety_veto_reports'], row['casualty_entries'], row['casualty_recovered']), (1,1,1))

    def test_readiness_and_siege_diagnostics_distinguish_absent_and_zero(self):
        old = b.diagnostics('')
        self.assertIsNone(old['readiness_samples'])
        self.assertIsNone(old['siege_post_requests'])
        initial = 'auto play: readiness tick=0 roster=0 available=0 raw_hp=0 available_hp=0 attack=0\n'
        self.assertEqual(b.diagnostics(initial)['siege_post_requests'], 0)
        self.assertIsNone(b.diagnostics(initial)['median_available_hp_pct'])
        row = b.diagnostics(initial +
            'auto play: readiness tick=600 roster=8 available=4 raw_hp=2000 available_hp=1000 attack=2\n'
            'auto play: readiness tick=1200 roster=10 available=8 raw_hp=3000 available_hp=2400 attack=5\n'
            'auto play: siege_post_request tick=750 actor=17 target=38\n')
        self.assertEqual(row['readiness_samples'], 3)
        self.assertEqual(row['peak_available_hp'], 2400)
        self.assertEqual(row['max_unavailable_hp'], 1000)
        self.assertEqual(row['median_available_hp_pct'], 65.0)
        self.assertEqual(row['siege_post_requests'], 1)

    def test_convergence_diagnostics_preserve_missing_and_count_events(self):
        self.assertIsNone(b.diagnostics('')['front_deferred_events'])
        initial = 'auto play: convergence tick=0 economy_rest=false\n'
        self.assertEqual(b.diagnostics(initial)['economy_rest_entries'], 0)
        row = b.diagnostics(initial +
            'auto play: economy_rest tick=300 active=true credits=200 income=Some(300)\n'
            'auto play: convergence tick=600 economy_rest=true\n'
            'auto play: local_contact tick=1200 target=8 cell=(3, 4)\n'
            'auto play: front_deferred tick=2400 lane=9 target=10 cell=(7, 8)\n')
        self.assertEqual(tuple(row[key] for key in b.CONVERGENCE_FIELDS), (1,1,1,1))

    def test_factory_handoff_reports_distinguish_observed_release_and_loss(self):
        self.assertTrue(all(b.diagnostics('')[k] is None for k in b.FACTORY_FIELDS))
        initial = 'auto play: factory_handoff tick=0 pending=0\n'
        self.assertEqual(b.diagnostics(initial)['factory_handoff_stalled'], 0)
        row = b.diagnostics(initial +
            'auto play: factory_handoff tick=600 pending=2\n'
            'auto play: factory_handoff_end tick=615 actor=7 factory=1 elapsed=15 orderable=true\n'
            'auto play: factory_handoff_end tick=617 actor=8 factory=1 elapsed=17 orderable=false\n'
            'auto play: factory_handoff_stalled tick=1050 actor=9 factory=1 elapsed=450\n'
            'auto play: factory_handoff_veto tick=1051 actor=9\n'
            'auto play: expansion_risk_veto tick=1100 actor=11 plot=Some((3, 4)) native=None exposed=false\n')
        self.assertEqual(tuple(row[k] for k in b.FACTORY_FIELDS), (2,2,2,1,1,1,1))

    def test_assault_diagnostics_are_reports_not_confirmed_kills(self):
        self.assertTrue(all(b.diagnostics('')[k] is None for k in b.ASSAULT_FIELDS))
        row = b.diagnostics('auto play: combat_doctrine tick=0\n'
            'auto play: readiness tick=600 roster=8 available=7 raw_hp=2400 available_hp=2100 attack=0\n'
            'auto play: readiness tick=1200 roster=8 available=7 raw_hp=2400 available_hp=2100 attack=5\n'
            'auto play: assault_commit tick=1220 target=8 count=5 hp=1500\n'
            'auto play: assault_end tick=1300 target=8 reason=forecast-changed start_hp=1500 remaining_hp=1200\n'
            'auto play: assault_end tick=1400 target=9 reason=target-not-visible\n'
            'auto play: assault_end tick=1600 target=10 reason=no-damage-progress\n'
            'auto play: front_guard_veto tick=1400 actor=3 infantry=true released=false\n')
        self.assertEqual(tuple(row[k] for k in b.ASSAULT_FIELDS), (1,3,1,1,1,1,1))
        old = b.diagnostics('auto play: readiness tick=600 roster=8 available=7 raw_hp=2400 available_hp=2100 attack=0\n')
        self.assertEqual(old['empty_fist_samples'], 1)
        self.assertIsNone(old['assault_commits'])

    def test_budget_and_cohort_feedback_keep_missing_distinct_from_zero(self):
        self.assertTrue(all(b.diagnostics("")[k] is None for k in (*b.ECONOMY_FIELDS,*b.FEEDBACK_FIELDS)))
        idle=b.diagnostics("auto play: combat_feedback tick=0\n")
        self.assertEqual(idle["assault_feedback_reports"],0)
        self.assertIsNone(idle["budget_samples"])
        self.assertIsNone(b.diagnostics("")["assault_feedback_reports"])
        row=b.diagnostics("auto play: economy_budget tick=0 cash=10000 spent=0 committed=0 bank=0 proposed=800 rest=false\n"
            "auto play: economy_budget tick=600 cash=900 spent=2000 committed=900 bank=2000 proposed=0 rest=true\n"
            "auto play: economy_budget tick=1200 cash=1400 spent=2100 committed=100 bank=0 proposed=200 rest=true\n"
            "auto play: assault_feedback tick=1200 target=8 missing_owned=1 removed_value=900 damage_value=450 target_damage=100 failures=2 cooldown=1800 visible=true\n")
        self.assertEqual(tuple(row[k] for k in b.ECONOMY_FIELDS),(3,1,2100,900,2000,1))
        self.assertEqual(tuple(row[k] for k in b.FEEDBACK_FIELDS),(1,1,900,450,100,1800))

    def test_tick_rate_is_observed_not_estimated_terminal_tick(self):
        self.assertEqual(b.observed_tick_rate(dict(tick=1800, seconds=9, tick_source='last_sample')), 200)
        self.assertIsNone(b.observed_tick_rate(dict(tick=1800, seconds=0)))
        self.assertIsNone(b.observed_tick_rate(dict(tick=None, seconds=20)))

    def test_wallclock_tick_is_last_sample_not_zero(self):
        c = case()
        row = b.classify(log(c, None), c, b.CONFIG, -9, True)
        self.assertEqual((row['outcome'], row['tick'], row['tick_source']), ('wallclock', 1800, 'last_sample'))
        self.assertEqual(b.classify('', c, b.CONFIG, -9, True)['outcome'], 'protocol_error')
        self.assertEqual(b.classify(log(c, None), c, b.CONFIG, 0, False)['outcome'], 'protocol_error')

    def test_opening_drift_and_observed_diagnostics(self):
        c = case()
        text = log(c, opening='10000 10000 0 1 1 0 0 0') + (
            'auto play: force_recovery tick=100 recent_peak=4000 fighting_points=1000\n'
            'auto play: force_recovery_exit tick=1900 elapsed=1800 recent_peak=4000 fighting_points=100 reason=timeout\n'
            'auto play: site_release tick=2000\n'
            'auto play: site_release_observed tick=2001 product_departed=false\n'
            'auto play: site_release_observed tick=2002 product_departed=true\n')
        row = b.classify(text, c, b.CONFIG, 0, False)
        self.assertFalse(row['opening_matches'])
        self.assertEqual((row['recovery_entries'], row['recovery_timeout_exits'], row['recovery_ready_exits']), (1, 1, 0))
        self.assertEqual((row['site_release_requests'], row['wall_product_departures']), (1, 1))


class ProcessTests(unittest.TestCase):
    def test_required_candidate_fails_closed_without_losing_log(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            c = case()
            with patch.object(b, 'command', return_value=fake_command(c, log(c))):
                row = b.run_case(Path(sys.executable), root, c, b.CONFIG, root, 'test',
                                 threading.Event(), required_candidate="AP-022")
            self.assertEqual(row["outcome"], "protocol_error")
            self.assertTrue((root / row["log"]).is_file())
            self.assertEqual(row["reported_terminal"], ("won", "2000"))

    def test_real_child_timeout_and_durable_receipt(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            c = case()
            # Allow the child interpreter to start on a loaded CI host;
            # the simulated match still sleeps well past the test-only cap.
            config = dict(b.CONFIG, wall_seconds=2.5)
            with patch.object(b, 'command', return_value=fake_command(c, log(c, None), delay=10)):
                row = b.run_case(Path(sys.executable), root, c, config, root, 'test', threading.Event())
            self.assertEqual(row['outcome'], 'wallclock')
            self.assertEqual(row['tick'], 1800)
            self.assertEqual(b.load_receipts(root, [c], 'test')[c['seed']], row)
            (root / row['log']).write_text('tampered', encoding='utf-8')
            with self.assertRaisesRegex(ValueError, 'changed log'):
                b.load_receipts(root, [c], 'test')

    def test_cancelled_child_preserves_log_not_a_result(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            c = case()
            stop = threading.Event()
            timer = threading.Timer(.3, stop.set)
            timer.start()
            try:
                with patch.object(b, 'command', return_value=fake_command(c, log(c, None), delay=5)):
                    row = b.run_case(Path(sys.executable), root, c, b.CONFIG, root, 'test', stop)
            finally:
                timer.cancel()
            self.assertIsNone(row)
            self.assertTrue((root / 'logs' / '20000.log').exists())
            self.assertFalse((root / 'results' / '20000.json').exists())

    def test_real_child_nonzero_exit_is_not_a_loss(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            c = case()
            with patch.object(b, 'command', return_value=fake_command(c, log(c), exit_code=2)):
                row = b.run_case(Path(sys.executable), root, c, b.CONFIG, root, 'test', threading.Event())
            self.assertEqual(row['outcome'], 'nonzero_exit')
            self.assertEqual(row['exit_code'], 2)


class RunnerTests(unittest.TestCase):
    def test_staged_resume_compare_and_identity_guards(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            retail = root / 'retail'; retail.mkdir()
            (retail / 'rulesmd.ini').write_text('[General]\n', encoding='utf-8')
            cases = [case(20000), case(20001), case(20002)]
            manifest = root / 'manifest.json'
            b.atomic_json(manifest, dict(schema=1, config=b.CONFIG, cases=cases,
                                        suites=dict(smoke=[20000], dev=[20000, 20001], all=[20000, 20001, 20002], holdout=[20002])))
            binary = root / 'test-binary'; binary.write_bytes(b'build one')
            args = SimpleNamespace(manifest=manifest, suite='all', stage='smoke', binary=binary, source_dir=root,
                                   ra2_dir=retail, run_dir=root / 'run', label='candidate', jobs=2)
            def child(binary, ra2, c, config):
                return fake_command(c, log(c))
            with patch.object(b, 'command', side_effect=child) as cmd, redirect_stdout(io.StringIO()):
                self.assertEqual(b.execute(args), 0)
                self.assertEqual(cmd.call_count, 1)
                first_log = (args.run_dir / 'results' / '20000.json').read_bytes()
                self.assertEqual(b.execute(args), 0)
                self.assertEqual(cmd.call_count, 1)
                args.stage = 'dev'
                self.assertEqual(b.execute(args), 0)
                self.assertEqual(cmd.call_count, 2)
                self.assertEqual((args.run_dir / 'results' / '20000.json').read_bytes(), first_log)
                compare_args = SimpleNamespace(manifest=manifest, suite='dev', run_dir=args.run_dir,
                                               before=None, output=root / 'paired.csv')
                self.assertEqual(b.compare(compare_args), 0)
                self.assertEqual(len((root / 'paired.csv').read_text().splitlines()), 3)
                compare_args.suite = 'all'
                compare_args.all_pairs_output = root / 'all-pairs.csv'
                self.assertEqual(b.compare(compare_args), 2)  # 1 missing
                import csv
                with compare_args.all_pairs_output.open(newline="", encoding="utf-8") as f:
                    rows = list(csv.DictReader(f))
                self.assertEqual(len(rows), 3)
                self.assertEqual(sum(row["pair_status"] == "missing" for row in rows), 1)
                self.assertEqual(sum(row["pair_status"] == "paired" for row in rows), 2)
                args.jobs = 3
                with self.assertRaisesRegex(ValueError, 'jobs'):
                    b.execute(args)
                args.jobs = 2
                binary.write_bytes(b'build two')
                with self.assertRaisesRegex(ValueError, 'binary_sha256'):
                    b.execute(args)
                binary.write_bytes(b'build one')
                (retail / 'rulesmd.ini').write_text('[General]\nBuildSpeed=.1', encoding='utf-8')
                with self.assertRaisesRegex(ValueError, 'retail_inputs'):
                    b.execute(args)
                self.assertEqual(cmd.call_count, 2)


class StrictSourceTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.repo = self.root / "source"
        self.repo.mkdir()
        def git(*args):
            subprocess.run(["git", *args], cwd=self.repo, check=True,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        git("init")
        self.stamp = self.repo / "src/sim/strategy/assist/mod.rs"
        self.stamp.parent.mkdir(parents=True)
        self.stamp.write_text('const SKYLYN_REVISION: &str = "AP-116";\n')
        git("add", ".")
        git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.com",
            "commit", "-m", "fixture")
        self.binary = self.root / "binary"
        self.binary.write_bytes(b"build")
        retail = self.root / "retail"
        retail.mkdir()
        (retail / "rules.ini").write_text("[General]\n")
        manifest = self.root / "manifest.json"
        b.atomic_json(manifest, dict(schema=1, config=b.CONFIG, cases=[case()],
                                    suites=dict(dev=[20000])))
        self.args = SimpleNamespace(manifest=manifest, suite="dev", stage=None,
                                    binary=self.binary, source_dir=self.repo,
                                    ra2_dir=retail, run_dir=self.root / "run", label="AP116",
                                    jobs=1, strict_source=True, require_candidate="AP-116")

    def child(self, binary, ra2, c, config):
        return fake_command(c, log(c) + "auto play: skylyn_revision tick=0 candidate=AP-116 parent=AP-115 contract=1\n")

    def test_dirty_and_wrong_stamp_fail_before_launch(self):
        with patch.object(b, "run_case") as child:
            self.args.require_candidate = "AP-115"
            with self.assertRaisesRegex(ValueError, "revision"):
                b.execute(self.args)
            self.args.require_candidate = "AP-116"
            self.stamp.write_text("changed")
            with self.assertRaisesRegex(ValueError, "clean Git"):
                b.execute(self.args)
            self.stamp.write_text('const SKYLYN_REVISION: &str = "AP-116";\n')
            (self.repo / "new.rs").write_text("untracked")
            with self.assertRaisesRegex(ValueError, "clean Git"):
                b.execute(self.args)
            child.assert_not_called()
            self.assertFalse(self.args.run_dir.exists())

    def test_clean_run_and_resume_then_missing_completion_rejected(self):
        with patch.object(b, "command", side_effect=self.child) as child, redirect_stdout(io.StringIO()):
            self.assertEqual(b.execute(self.args), 0)
            self.assertEqual(b.execute(self.args), 0)
            self.assertEqual(child.call_count, 1)
            meta = json.loads((self.args.run_dir / "run.json").read_text())
            rows = b.load_receipts(self.args.run_dir, [case()], meta["run_id"])
            b.validate_strict_completion(self.args.run_dir, meta, rows)
            (self.args.run_dir / "strict-completion.json").unlink()
            with self.assertRaises(OSError):
                b.execute(self.args)
            self.assertEqual(child.call_count, 1)

    def test_binary_mutation_invalidates_and_fences_resume(self):
        def child(*args):
            self.binary.write_bytes(b"changed during run")
            return self.child(*args)
        with patch.object(b, "command", side_effect=child), redirect_stdout(io.StringIO()):
            with self.assertRaisesRegex(ValueError, "invalidated"):
                b.execute(self.args)
            self.assertTrue((self.args.run_dir / "STRICT_SOURCE_INVALID.json").exists())
            self.assertFalse((self.args.run_dir / "strict-completion.json").exists())
            self.binary.write_bytes(b"build")
            with self.assertRaisesRegex(ValueError, "invalidated"):
                b.execute(self.args)


if __name__ == '__main__':
    unittest.main()

class Ap026Diagnostics(unittest.TestCase):
    def test_ap026_policy_and_events_do_not_alias_parent(self):
        log = ("auto play: skylyn_revision tick=0 candidate=AP-026 parent=AP-025 contract=2\n"
               "auto play: skylyn_policy tick=0 strategic_projects=true\n"
               "auto play: skylyn_advantage_policy tick=0 enabled=true\n"
               "auto play: skylyn_opportunity_policy tick=0 enabled=true\n"
               "auto play: skylyn_commitment_policy tick=0 enabled=true\n"
               "auto play: ap026_combat_no_net_effect tick=450 actor=2 target=3\n")
        row=b.skylyn_diagnostics(log)
        self.assertEqual(row["skylyn_candidate"],"AP-026")
        self.assertIs(row["skylyn_opportunity_observed"],True)
        self.assertIs(row["skylyn_commitment_observed"],True)
        self.assertEqual(row["ap026_combat_no_net_effect"],1)
        self.assertIsNone(b.skylyn_diagnostics(log+"auto play: skylyn_commitment_policy tick=600 enabled=false\n")["skylyn_commitment_observed"])

class Ap027Diagnostics(unittest.TestCase):
    def test_ap027_own_policy_and_events(self):
        log=("auto play: skylyn_revision tick=0 candidate=AP-027 parent=AP-026 contract=3\n"
             "auto play: skylyn_policy tick=0 strategic_projects=true\n"
             "auto play: skylyn_advantage_policy tick=0 enabled=true\n"
             "auto play: skylyn_opportunity_policy tick=0 enabled=true\n"
             "auto play: skylyn_commitment_policy tick=0 enabled=true\n"
             "auto play: skylyn_combat_value_policy tick=0 enabled=true\n"
             "auto play: ap027_manifest_return tick=200 carrier=2 target=3\n")
        row=b.skylyn_diagnostics(log)
        self.assertEqual(row["skylyn_candidate"],"AP-027")
        self.assertIs(row["skylyn_commitment_observed"],True)
        self.assertIs(row["skylyn_combat_value_observed"],True)
        self.assertEqual(row["ap027_manifest_return"],1)
        self.assertIsNone(b.skylyn_diagnostics(log+"auto play: skylyn_combat_value_policy tick=600 enabled=false\n")["skylyn_combat_value_observed"])

class Ap028Diagnostics(unittest.TestCase):
    def test_ap028_requires_unmixed_policy_and_preserves_parent(self):
        log=("auto play: skylyn_revision tick=0 candidate=AP-028 parent=AP-027 contract=4\n"
             "auto play: skylyn_combat_value_policy tick=0 enabled=true\n"
             "auto play: skylyn_tempo_policy tick=0 enabled=true\n"
             "auto play: ap028_miner_resume tick=900 actor=2\n")
        row=b.skylyn_diagnostics(log)
        self.assertEqual(row["skylyn_candidate"], "AP-028")
        self.assertIs(row["skylyn_combat_value_observed"], True)
        self.assertIs(row["skylyn_tempo_observed"], True)
        self.assertEqual(row["ap028_miner_resume"],1)
        self.assertIsNone(b.skylyn_diagnostics(log+"auto play: skylyn_tempo_policy tick=600 enabled=false\n")["skylyn_tempo_observed"])
