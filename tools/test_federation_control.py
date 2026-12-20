"""Validation of the 11C.1 controlled runtime smoke report."""
import tempfile
import unittest
from pathlib import Path

from tools.federation_bench import collect_control_smoke
from tools.test_federation_bench import write


class ControlTests(unittest.TestCase):
    def fixture(self, path):
        write(path/"control-roster.csv", "player,region,slot,kind,native_house",
              [(0,0,0,"Local","Player"),(1,0,1,"Computer","AI1"),
               (2,1,0,"Local","Player"),(3,1,1,"Computer","AI1")])
        write(path/"control-smoke.csv", "region,reason,frames,tick,owner_admitted,owner_rejected,pass",
              [(0,"Limit",60,60,1,0,"true"),(1,"Limit",60,60,0,1,"true")])

    def test_verified_distinct_region_admission(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            self.fixture(path)
            self.assertEqual(len(collect_control_smoke(path,2,1,60)),2)

    def test_reject_foreign_admission(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            self.fixture(path)
            write(path/"control-smoke.csv","region,reason,frames,tick,owner_admitted,owner_rejected,pass",
                  [(0,"Limit",60,60,1,0,"true"),(1,"Limit",60,60,1,0,"true")])
            with self.assertRaisesRegex(ValueError,"admission"):
                collect_control_smoke(path,2,1,60)

    def test_reject_unprogressed_region(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            self.fixture(path)
            write(path/"control-smoke.csv","region,reason,frames,tick,owner_admitted,owner_rejected,pass",
                  [(0,"Limit",60,60,1,0,"true"),(1,"Limit",59,59,0,1,"true")])
            with self.assertRaisesRegex(ValueError,"progression"):
                collect_control_smoke(path,2,1,60)
