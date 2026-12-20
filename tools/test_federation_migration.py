"""Validate receipt of the real Rust mock smoke (not a Python replica)."""
import tempfile
import unittest
from pathlib import Path
from tools.federation_bench import collect_migration_smoke, MIGRATION_CASES
from tools.test_federation_bench import write


class MigrationReceiptTests(unittest.TestCase):
    def test_complete_receipt(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            write(path/"migration-smoke.csv","scenario,pass",[(c,"true") for c in MIGRATION_CASES])
            result=collect_migration_smoke(path)
            self.assertEqual(result["scope"],"mock_only")
            self.assertEqual(len(result["cases"]),7)

    def test_reject_missing_duplicate_or_failed_case(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            rows=[(c,"true") for c in MIGRATION_CASES]
            for bad in (rows[:-1],rows+[rows[0]],[*rows[:-1],(rows[-1][0],"false")]):
                write(path/"migration-smoke.csv","scenario,pass",bad)
                with self.assertRaisesRegex(ValueError,"mock migration case"):
                    collect_migration_smoke(path)
