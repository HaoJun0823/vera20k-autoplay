"""Receipt validation only, not native routing or Rust execution."""
import tempfile
import unittest
from pathlib import Path
from tools.federation_bench import collect_identity_smoke, IDENTITY_CASES
from tools.test_federation_bench import write


class IdentityReceiptTests(unittest.TestCase):
    def read(self, rows):
        with tempfile.TemporaryDirectory() as tmp:
            p=Path(tmp)
            write(p/"identity-smoke.csv","scenario,pass",rows)
            return collect_identity_smoke(p)

    def test_scope(self):
        r=self.read([(case,"true") for case in IDENTITY_CASES])
        self.assertEqual(r["scope"],"identity_contract_only")
        self.assertFalse(r["native_proxy_creation"])
        self.assertFalse(r["gameplay_routing"])

    def test_complete_ordered_receipts_required(self):
        rows=[(case,"true") for case in IDENTITY_CASES]
        for bad in (rows[:-1],rows+[rows[0]],rows[::-1],rows[:-1]+[(rows[-1][0],"false")]):
            with self.assertRaisesRegex(ValueError,"identity case"):
                self.read(bad)
