"""Tests of the validation orchestrator; never launch Cargo or matches."""
from __future__ import annotations

import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from tools import autoplay_candidate_check as native
from tools import skylyn_daily as daily


class DailyTests(unittest.TestCase):
    def setUp(self):
        self.plan = json.loads(native.PLAN.read_text(encoding="utf-8"))
        self.source = {"head": "a" * 40, "tree": "b" * 40, "clean": True}
        # The orchestration fixtures have ephemeral roots, not Rust source trees.
        # Source validation of the real manifest is tested separately.
        check = native.check_source_only
        check_mock = patch.object(native, "check_source_only",
                                  side_effect=lambda _root, plan: check(native.ROOT, plan))
        check_mock.start()
        self.addCleanup(check_mock.stop)
        def fake_semantic(_root, _out, receipt, groups, **_kwargs):
            receipt["passed_semantic_tests"] = {k: len(v) for k,v in groups.items()}
        self.semantic_mock = patch.object(native, "run_semantic_tests", side_effect=fake_semantic)
        self.semantic_run = self.semantic_mock.start()
        self.addCleanup(self.semantic_mock.stop)

    def test_capital_plan_is_pinned_and_missing_ignored_tests_fail(self):
        expected = native.capital_tests(self.plan)
        self.assertEqual(len(expected), 16)
        self.assertTrue({"capital_opportunity_revocation_does_not_resume_on_regrant",
                         "capital_opportunity_suspension_preserves_commitment_and_deadline"}
                        <= expected)
        self.assertTrue({"capital_engineer_delivery_requires_exact_admission_and_dispatch",
                         "capital_engineer_delivery_refusal_unknown_and_scope_do_not_bind",
                         "capital_engineer_delivery_observation_requires_release_and_matching_actor"}
                        <= expected)
        for names in ([], ["capital_wrong!", "capital_x"],
                      ["capital_x", "capital_x"]):
            with self.assertRaises(ValueError):
                native.capital_tests(dict(self.plan, expected_capital_tests=names))
        cases = {"capital_one", "capital_two"}
        listed = "m::capital_one: test\nn::capital_two: test\n"
        with patch.object(native, "run_step", side_effect=[listed,
                "test m::capital_one ... ok\ntest n::capital_two ... ok\n"]) as run:
            receipt = {}
            native.run_capital_tests(Path("."), Path("."), receipt, cases, jobs=2)
            self.assertEqual(receipt["passed_capital_tests"], 2)
            args = run.call_args_list[0].args[-1]
            self.assertIn("tools.cargo_run", args)
            self.assertIn("tests-sim-p-s", args[args.index("--features") + 1])
            self.assertEqual(args[-3:], ["capital_", "--", "--list"])
        for responses in ([listed.replace("n::capital_two: test\n", "")],
                          [listed, "test m::capital_one ... ok\ntest n::capital_two ... ignored\n"]):
            with patch.object(native, "run_step", side_effect=responses):
                with self.assertRaises(RuntimeError):
                    native.run_capital_tests(Path("."), Path("."), {}, cases)

    def test_missing_toolchain_preserves_a_blocked_not_failed_game_receipt(self):
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(daily, "clean_snapshot", return_value=self.source), \
                patch.object(native, "policy_environment", return_value={}), \
                patch.object(daily.shutil, "which", return_value=None), \
                patch.object(daily, "step", return_value="") as step, \
                patch.object(native, "run_capital_tests") as tests, \
                contextlib.redirect_stdout(io.StringIO()):
            root = Path(tmp)
            out = root / "daily"
            self.assertEqual(daily.execute(root, out, self.plan, "tests", None, 8, 2), 2)
            receipt = json.loads((out / "receipt.json").read_text())
            self.assertEqual(receipt["status"], "blocked_toolchain")
            self.assertTrue(receipt["python_tests_passed"])
            self.assertFalse(receipt["native_tests_passed"])
            self.assertFalse(receipt["native_build_passed"])
            self.assertIsNone(receipt["smoke_gate_passed"])
            self.assertEqual(step.call_count, 1)
            tests.assert_not_called()
            self.semantic_run.assert_not_called()
            self.assertFalse((out / "RUNNING.lock").exists())

    def test_test_stage_does_not_build_or_run_matches(self):
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(daily, "clean_snapshot", return_value=self.source), \
                patch.object(native, "policy_environment", return_value={}), \
                patch.object(daily.shutil, "which", return_value="mock"), \
                patch.object(daily, "step", return_value="") as step, \
                patch.object(native, "run_capital_tests") as tests, \
                contextlib.redirect_stdout(io.StringIO()):
            root = Path(tmp)
            out = root / "daily"
            self.assertEqual(daily.execute(root, out, self.plan, "tests", None, 8, 2), 0)
            receipt = json.loads((out / "receipt.json").read_text())
            self.assertEqual(receipt["status"], "native_tests_passed")
            self.assertTrue(receipt["native_tests_passed"])
            self.assertFalse(receipt["native_build_passed"])
            self.assertFalse(receipt["full_gameplay_verified"])
            self.assertEqual([c.args[3] for c in step.call_args_list],
                             ["python-tests", "cargo-version", "rustc-version", "space-preview"])
            self.assertEqual(tests.call_args.kwargs["jobs"], 2)
            self.semantic_run.assert_called_once()
            self.assertEqual(receipt["passed_semantic_tests"],
                             {k: len(v) for k,v in native.semantic_tests(self.plan).items()})

    def test_smoke_uses_preserved_binary_and_resume_never_rebuilds(self):
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(daily, "clean_snapshot", return_value=self.source), \
                patch.object(native, "policy_environment", return_value={}), \
                patch.object(daily.shutil, "which", return_value="mock"), \
                patch.object(native, "run_capital_tests") as tests, \
                patch.object(daily.gate, "report", side_effect=[
                    {"gate_pass": False, "complete_valid_smoke": False},
                    {"gate_pass": True, "complete_valid_smoke": True},
                ]), contextlib.redirect_stdout(io.StringIO()), \
                contextlib.redirect_stderr(io.StringIO()):
            root = Path(tmp)
            ra2 = root / "retail"
            ra2.mkdir()
            out = root / "daily"
            exe = root / "autoplay-match"
            exe.write_bytes(b"fresh preserved artifact")
            calls = []

            def fake_step(root, out, receipt, name, argv):
                calls.append((name, argv))
                if name == "resolve-build":
                    return str(exe) + "\n"
                if name.startswith("smoke-run-"):
                    daily.benchmark.atomic_json(out / "smoke/run.json", {
                        "binary_sha256": native.file_sha(exe),
                        "source_tree": self.source["tree"], "source_head": self.source["head"],
                        "required_candidate": self.plan["candidate"],
                    })
                return ""

            with patch.object(daily, "step", side_effect=fake_step):
                self.assertEqual(daily.execute(root, out, self.plan, "smoke", ra2, 5, 2), 2)
                first = json.loads((out / "receipt.json").read_text())
                self.assertEqual(first["status"], "smoke_incomplete_or_invalid")
                self.assertTrue(first["ready_for_smoke"])
                self.assertEqual(first["binary"]["sha256"], native.file_sha(exe))
                smoke = calls[-1][1]
                self.assertEqual(smoke[smoke.index("--suite")+1], "smoke")
                self.assertEqual(smoke[smoke.index("--tick-limit")+1], "100000")
                self.assertEqual(smoke[smoke.index("--ai-profile")+1], "original")
                self.assertEqual(smoke[smoke.index("--require-candidate")+1], self.plan["candidate"])
                self.assertEqual(smoke[smoke.index("--jobs")+1], "5")
                build = next(argv for name, argv in calls if name == "fast-build")
                resolve = next(argv for name, argv in calls if name == "resolve-build")
                self.assertEqual(build[build.index("--label")+1], resolve[resolve.index("--from-label")+1])
                prior_calls = len(calls)
                # Resume uses recorded five jobs despite different CLI defaults.
                self.assertEqual(daily.execute(root, out, self.plan, "smoke", None, 8, 2, True), 0)
                self.assertEqual(calls[prior_calls:], [("smoke-run-02", smoke)])
                self.assertEqual(tests.call_count, 1)
                final = (out / "receipt.json").read_bytes()
                self.assertEqual(json.loads(final)["status"], "screen_passed")
                self.assertEqual(daily.execute(root, out, self.plan, "smoke", None, 8, 2,
                                              resume=True, observe_only=True), 2)
                self.assertEqual((out / "receipt.json").read_bytes(), final)
                exe.write_bytes(b"wrong binary")
                self.assertEqual(daily.execute(root, out, self.plan, "smoke", None, 8, 2, True), 2)
                self.assertEqual((out / "receipt.json").read_bytes(), final)
                self.assertEqual(len(calls), prior_calls + 1)

    def test_observe_only_records_transport_evidence_without_strength_gate(self):
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(daily, "clean_snapshot", return_value=self.source), \
                patch.object(native, "policy_environment", return_value={}), \
                patch.object(daily.shutil, "which", return_value="mock"), \
                patch.object(native, "run_capital_tests") as tests, \
                patch.object(daily.gate, "report", side_effect=[
                    {"gate_pass": False, "complete_valid_smoke": False},
                    {"gate_pass": False, "complete_valid_smoke": True,
                     "ferry_service_evidence": {"required": True, "complete": False}},
                    {"gate_pass": True, "complete_valid_smoke": True,
                     "ferry_service_evidence": {"required": True, "complete": True},
                     "capital_opportunity_evidence": {"required": True, "complete": False}},
                    {"gate_pass": True, "complete_valid_smoke": True,
                     "ferry_service_evidence": {"required": True, "complete": True},
                     "capital_opportunity_evidence": {"required": True, "complete": True},
                     "capital_delivery_evidence": {"required": True, "complete": False}},
                    {"gate_pass": False, "complete_valid_smoke": True,
                     "ferry_service_evidence": {"required": True, "complete": True},
                     "capital_opportunity_evidence": {"required": True, "complete": True},
                     "capital_delivery_evidence": {"required": True, "complete": True}},
                    {"gate_pass": True, "complete_valid_smoke": True,
                     "ferry_service_evidence": {"required": True, "complete": True},
                     "capital_opportunity_evidence": {"required": True, "complete": True},
                     "capital_delivery_evidence": {"required": True, "complete": True}},
                ]), contextlib.redirect_stdout(io.StringIO()), \
                contextlib.redirect_stderr(io.StringIO()):
            root = Path(tmp)
            ra2 = root / "retail"
            ra2.mkdir()
            out = root / "daily"
            exe = root / "autoplay-match"
            exe.write_bytes(b"fresh preserved artifact")

            def fake_step(root, out, receipt, name, argv):
                if name == "resolve-build":
                    return str(exe) + "\n"
                if name.startswith("smoke-run-"):
                    daily.benchmark.atomic_json(out / "smoke/run.json", {
                        "binary_sha256": native.file_sha(exe),
                        "source_tree": self.source["tree"], "source_head": self.source["head"],
                        "required_candidate": self.plan["candidate"],
                    })
                return ""

            with patch.object(daily, "step", side_effect=fake_step):
                self.assertEqual(daily.execute(root, out, self.plan, "smoke", ra2, 5, 2,
                                              observe_only=True), 2)
                self.assertEqual(json.loads((out / "receipt.json").read_text())["status"],
                                 "smoke_incomplete_or_invalid")
                self.assertEqual(daily.execute(root, out, self.plan, "smoke", ra2, 5, 2,
                                              observe_only=True, resume=True), 2)
                self.assertEqual(json.loads((out / "receipt.json").read_text())["status"],
                                 "observation_evidence_incomplete")
                self.assertEqual(daily.execute(root, out, self.plan, "smoke", ra2, 5, 2,
                                              observe_only=True, resume=True), 2)
                missing = json.loads((out / "receipt.json").read_text())
                self.assertEqual(missing["status"], "observation_evidence_incomplete")
                self.assertIn("capital opportunity", missing["error"])
                # A strength pass cannot waive missing evidence or be rewritten.
                self.assertTrue(missing["smoke_gate_passed"])
                self.assertEqual(daily.execute(root, out, self.plan, "smoke", ra2, 5, 2,
                                              observe_only=True, resume=True), 2)
                missing = json.loads((out / "receipt.json").read_text())
                self.assertEqual(missing["status"], "observation_evidence_incomplete")
                self.assertIn("engineer delivery", missing["error"])
                self.assertTrue(missing["smoke_gate_passed"])
                self.assertEqual(daily.execute(root, out, self.plan, "smoke", ra2, 5, 2,
                                              observe_only=True, resume=True), 0)
                final = json.loads((out / "receipt.json").read_text())
                self.assertEqual(final["status"], "observation_complete")
                self.assertFalse(final["smoke_gate_passed"])
                self.assertEqual(daily.execute(root, out, self.plan, "smoke", ra2, 5, 2,
                                              observe_only=True, resume=True), 0)
                final = json.loads((out / "receipt.json").read_text())
                self.assertEqual(final["status"], "observation_complete")
                self.assertTrue(final["smoke_gate_passed"])
                self.assertEqual(tests.call_count, 1)

    def test_resume_rejects_capital_only_receipt_for_current_candidate(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.redirect_stdout(io.StringIO()), \
                contextlib.redirect_stderr(io.StringIO()), patch.object(daily, "run_smoke") as smoke:
            out = Path(tmp) / "daily"
            out.mkdir()
            receipt = out / "receipt.json"
            receipt.write_text(json.dumps({"schema": 1, "candidate": self.plan["candidate"],
                "ready_for_smoke": True, "native_tests_passed": True, "native_build_passed": True}))
            original = receipt.read_bytes()
            self.assertEqual(daily.execute(Path(tmp), out, self.plan, "smoke", None, 8, 2, True), 2)
            smoke.assert_not_called()
            self.assertEqual(receipt.read_bytes(), original)
            self.assertFalse((out / "RUNNING.lock").exists())

    def test_resume_rejects_directory_lock_without_touching_receipts(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.redirect_stderr(io.StringIO()):
            root = Path(tmp)
            out = root / "daily"
            out.mkdir()
            (out / "RUNNING.lock").write_text("other process\n")
            (out / "receipt.json").write_text("{}")
            with self.assertRaisesRegex(ValueError, "locked"):
                daily.execute(root, out, self.plan, "smoke", None, 8, 2, True)
            self.assertEqual((out / "receipt.json").read_text(), "{}")
            self.assertEqual((out / "RUNNING.lock").read_text(), "other process\n")

    def test_full_candidate_checker_also_executes_capital_plan(self):
        # Preserve the old ap0 coverage; only a successful legacy run is not
        # enough now that the explicit new native suite exists.
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(native, "source_snapshot", return_value={"clean": True}), \
                patch.object(native.shutil, "which", return_value="mock"), \
                patch.object(native, "run_step", side_effect=[
                    "", "", "", "m::ap010_a: test\n", "test m::ap010_a ... ok\n",
                    "m::capital_x: test\n", "test m::capital_x ... ignored\n",
                ]) as steps, contextlib.redirect_stdout(io.StringIO()), \
                contextlib.redirect_stderr(io.StringIO()):
            out = Path(tmp) / "full"
            code = native.validate(Path(tmp), out, {
                "candidate": "fixture",
                "expected_test_names": ["ap010_a"],
                "expected_capital_tests": ["capital_x"],
            }, release=False, require_clean=True)
            self.assertEqual(code, 1)
            self.assertEqual([call.args[3] for call in steps.call_args_list][-2:],
                             ["capital-list", "capital-tests"])
            receipt = json.loads((out / "receipt.json").read_text())
            self.assertEqual(receipt["passed_required_tests"], 1)
            self.assertNotIn("passed_capital_tests", receipt)
            self.assertFalse(receipt["gameplay_verified"])
