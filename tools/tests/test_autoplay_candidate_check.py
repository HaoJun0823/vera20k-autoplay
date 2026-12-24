"""Regression checks of the build gate, not substitutes for Rust tests."""
import contextlib
import io
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from tools import autoplay_candidate_check as gate


class CandidateCheckTests(unittest.TestCase):
    def test_integrated_observation_source_and_semantic_inventory(self):
        plan = json.loads(gate.PLAN.read_text(encoding="utf-8"))
        report = gate.check_source_only(gate.ROOT, plan)
        self.assertEqual(report["runtime_stamp"]["candidate"], plan["candidate"])
        self.assertEqual(report["semantic_source_definitions"],
                         {"l0_": 43, "runtime_simplification_": 23, "r0": 11, "skylyn_combat_": 3, "skylyn_capture_": 4, "skylyn_economy_": 7, "skylyn_front_": 5, "skylyn_special_": 4, "skylyn_integration_": 2})
        self.assertFalse(report["native_tests_verified"])
        wrong = dict(plan, candidate=plan["candidate"] + "-mismatch")
        with self.assertRaisesRegex(ValueError, "stamp mismatch"):
            gate.verify_source_stamp(gate.ROOT, wrong)
        # Reverting to the old CAP-only plan must not skip source comparison.
        legacy = {k:v for k,v in plan.items() if k not in ("runtime_stamp", "expected_semantic_tests")}
        legacy["candidate"] = "skylyn-native-capital-delivery-evidence"
        with self.assertRaisesRegex(ValueError, "stamp mismatch"):
            gate.verify_source_stamp(gate.ROOT, legacy)
        missing = dict(plan, expected_semantic_tests=dict(plan["expected_semantic_tests"]))
        missing["expected_semantic_tests"]["l0_"] = missing["expected_semantic_tests"]["l0_"][1:]
        with self.assertRaisesRegex(ValueError, "source/plan mismatch"):
            gate.check_source_only(gate.ROOT, missing)
        with self.assertRaises(ValueError):
            gate.semantic_tests(dict(plan, expected_semantic_tests={}))
        with self.assertRaises(ValueError):
            gate.semantic_tests({"candidate": plan["candidate"]})
        missing_combat = dict(plan, expected_semantic_tests=dict(plan["expected_semantic_tests"]))
        missing_combat["expected_semantic_tests"].pop("skylyn_combat_")
        with self.assertRaisesRegex(ValueError, "semantic test group"):
            gate.semantic_tests(missing_combat)
        missing_capture = dict(plan, expected_semantic_tests=dict(plan["expected_semantic_tests"]))
        missing_capture["expected_semantic_tests"].pop("skylyn_capture_")
        with self.assertRaisesRegex(ValueError, "semantic test group"):
            gate.semantic_tests(missing_capture)
        missing_economy = dict(plan, expected_semantic_tests=dict(plan["expected_semantic_tests"]))
        missing_economy["expected_semantic_tests"].pop("skylyn_economy_")
        with self.assertRaisesRegex(ValueError, "semantic test group"):
            gate.semantic_tests(missing_economy)
        missing_front = dict(plan, expected_semantic_tests=dict(plan["expected_semantic_tests"]))
        missing_front["expected_semantic_tests"].pop("skylyn_front_")
        with self.assertRaisesRegex(ValueError, "semantic test group"):
            gate.semantic_tests(missing_front)
        missing_special = dict(plan, expected_semantic_tests=dict(plan["expected_semantic_tests"]))
        missing_special["expected_semantic_tests"].pop("skylyn_special_")
        with self.assertRaisesRegex(ValueError, "semantic test group"):
            gate.semantic_tests(missing_special)

    def test_g07_cannot_omit_identity_or_integration_suite(self):
        plan = json.loads(gate.PLAN.read_text(encoding="utf-8"))
        for bad in (
            {k: v for k, v in plan.items() if k != "runtime_stamp"},
            {k: v for k, v in plan.items() if k != "expected_semantic_tests"},
            dict(plan, runtime_stamp={"parent": "skylyn-native-front-continuity", "contract": 1}),
        ):
            with self.assertRaisesRegex(ValueError, "G07 requires"):
                gate.semantic_tests(bad)
        missing = dict(plan, expected_semantic_tests=dict(plan["expected_semantic_tests"]))
        missing["expected_semantic_tests"].pop("skylyn_integration_")
        with self.assertRaisesRegex(ValueError, "semantic test group"):
            gate.semantic_tests(missing)
        # Preserve the previous G06 plan's shape and 100 definitions.
        old = dict(missing, candidate=gate.G07_PARENT,
                   runtime_stamp={"parent": "skylyn-native-front-continuity", "contract": 1})
        self.assertEqual(sum(map(len, gate.semantic_tests(old).values())), 100)

    def test_semantic_gate_requires_discovery_and_real_ok_per_pinned_test(self):
        groups = {"l0_": {"l0_01_example"}}
        name = "m::l0_01_example"
        for listing, outcome in [("", "ok"), (name + ": test\n", "ignored"),
                                 ((name + ": test\n") * 2, "ok"),
                                 (name + ": test\n", "ok")]:
            with self.subTest(listing=listing, outcome=outcome), patch.object(
                    gate, "run_step", side_effect=[listing, f"test {name} ... {outcome}\n"]) as step:
                receipt = {}
                if listing == name + ": test\n" and outcome == "ok":
                    gate.run_semantic_tests(Path("."), Path("."), receipt, groups, jobs=2)
                    self.assertEqual(receipt["passed_semantic_tests"], {"l0_": 1})
                    command = step.call_args_list[0].args[-1]
                    self.assertIn("tools.cargo_run", command)
                    self.assertIn("tests-sim-c-g", command[command.index("--features")+1])
                    self.assertEqual(command[-3:], ["l0_", "--", "--list"])
                else:
                    with self.assertRaises(RuntimeError):
                        gate.run_semantic_tests(Path("."), Path("."), receipt, groups)
                    self.assertEqual(receipt.get("passed_semantic_tests"), {})

    def test_policy_capture_records_actor_continuity(self):
        with patch.dict(gate.os.environ, {"AUTOPLAY_ACTOR_CONTINUITY": "0"}, clear=True):
            self.assertEqual(gate.policy_environment()["AUTOPLAY_ACTOR_CONTINUITY"], "0")

    def test_client_test_plan_pins_split_owners(self):
        plan = json.loads(gate.PLAN.read_text(encoding="utf-8"))
        self.assertEqual(gate.client_tests(plan), gate.REQUIRED_CLIENT)
        for names in ([], ["bad"], ["autoplay_v4_a", "autoplay_v4_a"],
                      sorted(gate.REQUIRED_CLIENT)[:-1]):
            with self.assertRaises(ValueError):
                gate.client_tests({"candidate": "AP-020", "required_client_tests": names})
        self.assertIn("vera20k-app-presentation", gate.CLIENT_FOCUSED)
        self.assertIn("vera20k", gate.CLIENT_FOCUSED)

    def test_client_gate_requires_list_and_successful_result(self):
        name = "m::autoplay_v4_a"
        for listed, result, success in (("", "", False),
                (name + ": test\n", "test " + name + " ... ignored\n", False),
                (name + ": test\n", "test " + name + " ... ok\n", True)):
            with self.subTest(success=success, listed=listed), tempfile.TemporaryDirectory() as tmp, \
                    patch.object(gate, "source_snapshot", return_value={"clean": True}), \
                    patch.object(gate.shutil, "which", return_value="mock"), \
                    patch.object(gate, "run_step", side_effect=["", "", "", "m::ap010_a: test\n",
                        "test m::ap010_a ... ok\n", listed, result]), \
                    contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                out = Path(tmp) / "report"
                code = gate.validate(Path(tmp), out, {"candidate": "fixture",
                    "expected_test_names": ["ap010_a"], "required_client_tests": ["autoplay_v4_a"]},
                    release=False, require_clean=True)
                receipt = json.loads((out / "receipt.json").read_text())
                self.assertEqual(code, 0 if success else 1)
                self.assertEqual(receipt["client_integration_verified"], success)
                self.assertFalse(receipt["gameplay_verified"])

    def test_frame_driver_and_strip_are_wired_to_the_client_owners(self):
        # Source-level wiring guard, not a Rust execution or gameplay test.
        # The pure session tests alone would still pass if the caller vanished.
        app = gate.ROOT / "src/app"
        driver = (app / "match_runtime/sim_tick_driver.rs").read_text(encoding="utf-8")
        self.assertEqual(driver.count("session.step("), 1)
        parts = driver.index("let parts = if threaded && !autoplay_may_write")
        write_guard = driver.index("let autoplay_may_write = run_autoplay")
        self.assertLess(write_guard, parts)
        self.assertIn("session.may_write_world()", driver[write_guard:parts])
        step = driver.index("session.step(", parts)
        drain = driver.index("let due_commands =", step)
        lend = driver.index(".lend_prepared(", drain)
        self.assertLess(parts, step)
        self.assertLess(step, drain)
        self.assertLess(drain, lend)
        self.assertIn("if run_autoplay && let Some(session)", driver[parts:step])
        self.assertIn(".auto_play_orders_pending()", driver)
        render = (app / "presentation/sidebar_render.rs").read_text(encoding="utf-8")
        self.assertIn("model.reconcile_frame_factory_requests(sim, rules, owner);", render)
        reset = (app / "state.rs").read_text(encoding="utf-8")
        self.assertIn("match_state.auto_play = None;", reset[reset.index("fn reset_scenario_exit_runtime"):])

    def test_gui_combined_entry_retains_pending_input_and_headless_boundary(self):
        # Source wiring only; actual queue equivalence is a required Rust case.
        app = gate.ROOT / "src/app/match_runtime/autoplay_session.rs"
        host = gate.ROOT / "src/sim/autoplay/host.rs"
        board = gate.ROOT / "src/sim/control/board.rs"
        self.assertIn("self.host.step_with_pending_input(sim, rules)", app.read_text(encoding="utf-8"))
        self.assertIn("self.board.step_with_pending_input(sim, rules)", host.read_text(encoding="utf-8"))
        text = board.read_text(encoding="utf-8")
        start = text.index("pub(crate) fn step_with_pending_input(")
        end = text.index("fn step_with_current_authority(", start)
        self.assertIn("self.respect_pending_input(sim);", text[start:end])
        self.assertIn("self.step_with_current_authority(sim, rules)", text[start:end])
        self.assertNotIn("self.refresh_player_authority(sim);", text[start:end])

    def test_discovery_rejects_zero_missing_and_ambiguous_tests(self):
        expected = {"ap010_a", "ap010_b"}
        for text in ("0 tests, 0 benchmarks\n", "m::ap010_a: test\n",
                     "m::ap010_a: test\nn::ap010_a: test\nm::ap010_b: test\n"):
            with self.assertRaises(RuntimeError):
                gate.discover(text, expected)
        self.assertEqual(gate.discover("m::ap010_a: test\nn::ap010_b: test\n", expected),
                         {"m::ap010_a", "n::ap010_b"})

    def test_results_reject_skip_ignored_missing_and_duplicate_receipts(self):
        names = {"m::ap010_a", "n::ap010_b"}
        ok = "test m::ap010_a ... ok\ntest n::ap010_b ... ok\n"
        gate.check_results(ok, names)
        for text in (ok + "SKIPPED: fixture absent\n", ok.replace("... ok", "... ignored"),
                     "test m::ap010_a ... ok\n", ok + "test m::ap010_a ... ok\n",
                     ok.replace("... ok", "... FAILED")):
            with self.assertRaises(RuntimeError):
                gate.check_results(text, names)

    def test_source_snapshot_detects_dirty_content_not_only_file_names(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run(["git", "init", "-q"], cwd=root, check=True)
            (root / "tracked.rs").write_text("old\n")
            subprocess.run(["git", "add", "tracked.rs"], cwd=root, check=True)
            subprocess.run(["git", "-c", "user.name=test", "-c", "user.email=test@example.invalid",
                            "commit", "-qm", "fixture"], cwd=root, check=True)
            clean = gate.source_snapshot(root)
            self.assertTrue(clean["clean"])
            (root / "new.rs").write_text("one\n")
            first = gate.source_snapshot(root)
            (root / "new.rs").write_text("two\n")
            second = gate.source_snapshot(root)
            self.assertFalse(first["clean"])
            self.assertNotEqual(first, second)
            (root / "tracked.rs").write_text("changed\n")
            self.assertNotEqual(second["diff_sha256"], gate.source_snapshot(root)["diff_sha256"])

    def test_missing_toolchain_is_failure_with_receipt(self):
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(gate, "source_snapshot", return_value={"clean": True}), \
                patch.object(gate.shutil, "which", return_value=None), \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            out = Path(tmp) / "report"
            code = gate.validate(Path(tmp), out, {"candidate": "AP-010", "expected_test_names": ["ap010_a"]},
                                 release=False, require_clean=True)
            self.assertEqual(code, 1)
            receipt = json.loads((out / "receipt.json").read_text())
            self.assertEqual(receipt["status"], "failed")
            self.assertFalse(receipt["gameplay_verified"])
            self.assertIn("toolchain", receipt["error"])

    def test_source_mutation_blocks_even_a_successful_mock_build(self):
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(gate, "source_snapshot", side_effect=[{"clean": True, "head": "a"}, {"clean": True, "head": "b"}]), \
                patch.object(gate.shutil, "which", return_value="mock"), \
                patch.object(gate, "run_step", side_effect=["", "", "", "m::ap010_a: test\n", "test m::ap010_a ... ok\n"]), \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            out = Path(tmp) / "report"
            code = gate.validate(Path(tmp), out, {"candidate": "AP-010", "expected_test_names": ["ap010_a"]},
                                 release=False, require_clean=True)
            self.assertEqual(code, 1)
            self.assertIn("source changed", json.loads((out / "receipt.json").read_text())["error"])

    def test_ap019_architecture_plan_is_mandatory_and_unique(self):
        for candidate in ("AP-019", "AP-020", "AP-021"):
            with self.assertRaises(ValueError):
                gate.architecture_tests({"candidate": candidate})
        with self.assertRaises(ValueError):
            gate.architecture_tests({"required_architecture_tests": ["x", "x"]})
        required = sorted(gate.REQUIRED_ARCHITECTURE)
        self.assertEqual(gate.architecture_tests({"candidate": "AP-019", "required_architecture_tests": required}),
                         {"architecture_guards::" + n for n in required})
        self.assertIn("tests-rules-a-n", gate.FOCUSED[gate.FOCUSED.index("--features") + 1])
        self.assertIn("tests-sim-a-b", gate.FOCUSED[gate.FOCUSED.index("--features") + 1])

    def test_architecture_discovery_does_not_accept_unrelated_or_duplicate(self):
        name = "architecture_guards::sim_ai_layers_depend_one_way"
        self.assertEqual(gate.discover_architecture(name + ": test\n", {name}), {name})
        for text in ("other::sim_ai_layers_depend_one_way: test\n", (name + ": test\n") * 2):
            with self.assertRaises(RuntimeError):
                gate.discover_architecture(text, {name})

    def test_architecture_failed_result_blocks_native_release(self):
        name = "architecture_guards::sim_ai_layers_depend_one_way"
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(gate, "source_snapshot", return_value={"clean": True}), \
                patch.object(gate.shutil, "which", return_value="mock"), \
                patch.object(gate, "run_step", side_effect=["", "", "", "m::ap010_a: test\n", "test m::ap010_a ... ok\n",
                                                             name + ": test\n", "test " + name + " ... ignored\n"]) as steps, \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            out = Path(tmp) / "report"
            code = gate.validate(Path(tmp), out, {"candidate": "fixture", "expected_test_names": ["ap010_a"],
                          "required_architecture_tests": ["sim_ai_layers_depend_one_way"]}, release=True, require_clean=True)
            self.assertEqual(code, 1)
            receipt = json.loads((out / "receipt.json").read_text())
            self.assertFalse(receipt["architecture_verified"])
            self.assertEqual(receipt["binaries"], {})
            self.assertEqual(steps.call_count, 7)

    def test_fast_build_receipt_hashes_only_actual_fast_binaries(self):
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(gate, "source_snapshot", return_value={"clean": True}), \
                patch.object(gate.shutil, "which", return_value="mock"), \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            out = Path(tmp) / "report"
            calls = []
            def fake_step(root, report, receipt, name, argv):
                calls.append((name, argv))
                if name == "focused-list":
                    return "m::ap010_a: test\n"
                if name == "focused-tests":
                    return "test m::ap010_a ... ok\n"
                if name == "fast-build":
                    native = report / "native-target" / "fast"
                    native.mkdir(parents=True)
                    suffix = ".exe" if gate.os.name == "nt" else ""
                    for binary in ("vera20k", "autoplay-match"):
                        (native / (binary + suffix)).write_bytes(binary.encode())
                return ""
            with patch.object(gate, "run_step", side_effect=fake_step):
                self.assertEqual(gate.validate(Path(tmp), out, {"candidate": "fixture",
                    "expected_test_names": ["ap010_a"]}, release=False, fast=True,
                    require_clean=True), 0)
            receipt = json.loads((out / "receipt.json").read_text())
            self.assertEqual(receipt["build_profile"], "fast")
            self.assertEqual(receipt["status"], "passed_build_and_focused_tests")
            self.assertEqual(calls[-1][0], "fast-build")
            self.assertIn("--profile", calls[-1][1])
            self.assertNotIn("--release", calls[-1][1])
            self.assertEqual(receipt["binaries"]["autoplay-match"]["sha256"],
                             gate.digest(b"autoplay-match"))
            self.assertFalse(receipt["gameplay_verified"])

    def test_architecture_success_is_recorded_without_gameplay_claim(self):
        name = "architecture_guards::sim_ai_layers_depend_one_way"
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(gate, "source_snapshot", return_value={"clean": True}), \
                patch.object(gate.shutil, "which", return_value="mock"), \
                patch.object(gate, "run_step", side_effect=["", "", "", "m::ap010_a: test\n", "test m::ap010_a ... ok\n",
                                                             name + ": test\n", "test " + name + " ... ok\n"]), \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            out = Path(tmp) / "report"
            self.assertEqual(gate.validate(Path(tmp), out, {"candidate": "fixture", "expected_test_names": ["ap010_a"],
                      "required_architecture_tests": ["sim_ai_layers_depend_one_way"]}, release=False, require_clean=True), 0)
            receipt = json.loads((out / "receipt.json").read_text())
            self.assertTrue(receipt["architecture_verified"])
            self.assertEqual(receipt["passed_architecture_tests"], [name])
            self.assertFalse(receipt["gameplay_verified"])
            self.assertFalse(receipt["performance_verified"])


    def test_policy_receipt_records_all_four_cache_flags_and_task_traces(self):
        flags = ("AUTOPLAY_P1_SHOT_CACHE", "AUTOPLAY_P1_PERIMETER_CACHE",
                 "AUTOPLAY_P1_SPATIAL_RANGE", "AUTOPLAY_P1_ROUTE_MEMO",
                 "AUTOPLAY_P1_PRODUCTION_TRACE", "AUTOPLAY_P1_TASK_RECEIPT",
                 "AUTOPLAY_P1_ORDER_INDEX", "AUTOPLAY_P1_CAPABILITY_RECEIPT", "AUTOPLAY_P1_SUPPLY_CREDIT",
                             "AUTOPLAY_P1_RESUME_INDEX", "AUTOPLAY_P1_MISSION_CONTINUITY", "AUTOPLAY_P2_KNOWN_ENEMY_RANGE", "AUTOPLAY_P2_TASK_TARGET_INDEX", "AUTOPLAY_P2_SQUAD_SELECTION", "AUTOPLAY_P2_FRONT_DISTANCE")
        with patch.dict(gate.os.environ, {**dict.fromkeys(flags, "1"),
                                         "UNRELATED_SECRET": "do-not-export"}, clear=True):
            receipt = gate.policy_environment()
        for flag in flags:
            self.assertEqual(receipt[flag], "1")
        self.assertNotIn("UNRELATED_SECRET", receipt)

    def test_unset_policy_flags_are_distinct_from_explicit_zero(self):
        with patch.dict(gate.os.environ, {"AUTOPLAY_P1_ROUTE_MEMO": "0"}, clear=True):
            receipt = gate.policy_environment()
        self.assertEqual(receipt["AUTOPLAY_P1_ROUTE_MEMO"], "0")
        self.assertIsNone(receipt["AUTOPLAY_P1_SPATIAL_RANGE"])

    def test_mod_knowledge_records_content_not_path(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "hints.json"
            path.write_bytes(b"first")
            with patch.dict(gate.os.environ, {"AUTOPLAY_MOD_KNOWLEDGE": str(path)}, clear=True):
                first = gate.policy_environment()
                path.write_bytes(b"second")
                second = gate.policy_environment()
            self.assertNotEqual(first["mod_knowledge"], second["mod_knowledge"])
            self.assertEqual(first["mod_knowledge"], {"present": True, "sha256": gate.digest(b"first")})
            self.assertNotIn(str(path), json.dumps(first))

    def test_changed_policy_blocks_successful_mock_native_gate(self):
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(gate, "source_snapshot", return_value={"clean": True}), \
                patch.object(gate.shutil, "which", return_value="mock"), \
                patch.object(gate, "run_step", side_effect=["", "", "", "m::ap010_a: test\n", "test m::ap010_a ... ok\n"]), \
                patch.object(gate, "policy_environment", side_effect=[{"x": "0"}, {"x": "1"}]), \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            out = Path(tmp) / "report"
            code = gate.validate(Path(tmp), out, {"candidate": "fixture",
                "expected_test_names": ["ap010_a"]}, release=False, require_clean=True)
            self.assertEqual(code, 1)
            receipt = json.loads((out / "receipt.json").read_text())
            self.assertEqual(receipt["status"], "failed")
            self.assertIn("policy inputs changed", receipt["error"])
            self.assertEqual(receipt["policy_environment_after"], {"x": "1"})


if __name__ == "__main__":
    unittest.main()
