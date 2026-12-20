"""Validate mock transport smoke receipts, not the Rust runtime."""
import tempfile
import unittest
from pathlib import Path

from tools.federation_bench import collect_transport_smoke, TRANSPORT_CASES
from tools.test_federation_bench import write


class TransportReceiptTests(unittest.TestCase):
    def read(self, rows):
        with tempfile.TemporaryDirectory() as tmp:
            p=Path(tmp)
            write(p/"migration-transport-smoke.csv","scenario,pass",rows)
            return collect_transport_smoke(p)

    def test_complete_mock_only_receipt(self):
        result=self.read([(case,"true") for case in TRANSPORT_CASES])
        self.assertEqual(result["scope"],"threaded_mock")
        self.assertEqual(len(result["cases"]),6)
        self.assertFalse(result["native_gameplay"])
        self.assertFalse(result["performance_comparison"])

    def test_missing_duplicate_failed_and_reordered(self):
        rows=[(case,"true") for case in TRANSPORT_CASES]
        for bad in (rows[:-1],rows+[rows[0]],rows[::-1],rows[:-1]+[(rows[-1][0],"false")]):
            with self.assertRaisesRegex(ValueError,"migration transport case"):
                self.read(bad)
