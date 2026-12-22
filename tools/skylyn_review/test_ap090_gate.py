import sys
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

import ap090_gate


class GateTests(unittest.TestCase):
    def test_blocked_and_unrun_not_pass(self):
        self.assertEqual(ap090_gate.verdict({"a": {"status": "PASS"},
                                            "b": {"status": "BLOCKED"}}), "BLOCKED")
        self.assertEqual(ap090_gate.verdict({"a": {"status": "NOT_RUN"}}), "NOT_RUN")
        self.assertEqual(ap090_gate.verdict({"a": {"status": "FAIL"},
                                            "b": {"status": "BLOCKED"}}), "FAIL")
        self.assertEqual(ap090_gate.verdict({"a": {"status": "PASS"}}), "PASS")

    def test_empty_native_selection_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            result = ap090_gate.command(root, [sys.executable, "-c",
                "print('test result: ok. 0 passed; 0 failed;')"], rust_tests=True)
            self.assertEqual(result["status"], "FAIL")
            result = ap090_gate.command(root, [sys.executable, "-c",
                "print('test result: ok. 1 passed; 0 failed;')"], rust_tests=True)
            self.assertEqual(result["status"], "PASS")

    def test_host_gate_uses_real_runtime_package_and_group(self):
        with patch.object(ap090_gate, "source_digest", return_value="same"), \
             patch.object(ap090_gate, "current_revision", return_value="AP-107"), \
             patch.object(ap090_gate.shutil, "which", return_value="available"), \
             patch.object(ap090_gate, "command", return_value={"status": "PASS"}) as command:
            gate = ap090_gate.run_gate(Path("."))
        args = command.call_args.args[1]
        self.assertEqual(args[args.index("-p") + 1], "vera20k-sim-runtime")
        self.assertEqual(args[args.index("--features") + 1], "tests-sim-p-s")
        self.assertEqual(args[-1], "sim::strategy::assist::")
        self.assertTrue(command.call_args.kwargs["rust_tests"])
        self.assertEqual(gate["engineering"], "PASS")

    def test_source_hash_normalizes_checkout_line_endings_and_detects_edits(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
                         "src/Cargo.toml", "crates/skylyn-core/Cargo.toml",
                         "src/sim/runtime_crate/Cargo.toml"):
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"x\n")
            first = ap090_gate.source_digest(root)
            (root / "Cargo.toml").write_bytes(b"x\r\n")
            self.assertEqual(first, ap090_gate.source_digest(root))
            (root / "Cargo.toml").write_bytes(b"y\n")
            self.assertNotEqual(first, ap090_gate.source_digest(root))
