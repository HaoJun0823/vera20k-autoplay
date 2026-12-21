import sys
import tempfile
import unittest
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

    def test_source_hash_normalizes_checkout_line_endings_and_detects_edits(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
                         "src/Cargo.toml", "crates/skylyn-core/Cargo.toml"):
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"x\n")
            first = ap090_gate.source_digest(root)
            (root / "Cargo.toml").write_bytes(b"x\r\n")
            self.assertEqual(first, ap090_gate.source_digest(root))
            (root / "Cargo.toml").write_bytes(b"y\n")
            self.assertNotEqual(first, ap090_gate.source_digest(root))
