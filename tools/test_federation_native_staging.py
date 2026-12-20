"""Cross-check synthetic receipts; does not run native simulation."""
import tempfile
import unittest
from pathlib import Path

from tools.federation_bench import collect_native_probe, collect_native_staging
from tools.test_federation_bench import write
from tools.test_federation_native_probe import HEADER, receipts

STAGING = ("scope,source_id,source_restored_id,source_frozen_tick,source_retired_tick,"
           "destination_discarded_id,destination_staged_id,destination_staged_tick,"
           "destination_active_tick,health,facing,rank,source_thaw,discard,staged_hidden")


def row():
    return ["disposable",123,123,1,2,122,123,1,2,400,64,0,"true","true","true"]


class StagingTests(unittest.TestCase):
    def read(self, rows):
        with tempfile.TemporaryDirectory() as tmp:
            p=Path(tmp)
            native=receipts()
            for r in native:
                r[12]=2
            write(p/"native-probe.csv",HEADER,native)
            lifecycle=collect_native_probe(p,(2,2,250))
            write(p/"native-staging.csv",STAGING,rows)
            return collect_native_staging(p,lifecycle)

    def test_same_native_id_thaw_and_new_stage(self):
        r=self.read([row()])
        self.assertEqual(r["source_id"],r["source_restored_id"])
        self.assertNotEqual(r["destination_discarded_id"],r["destination_staged_id"])

    def test_reject_incomplete_and_bad_flags(self):
        for rows in ([],[row(),row()]):
            with self.assertRaises(ValueError):
                self.read(rows)
        for i in (12,13,14):
            r=row();r[i]="false"
            with self.assertRaises(ValueError):
                self.read([r])

    def test_reject_wrong_identity_or_snapshot(self):
        for i,value in ((2,124),(5,123),(6,124),(7,2),(3,0),(9,399),(10,0),(11,1)):
            r=row();r[i]=value
            with self.assertRaises(ValueError):
                self.read([r])
