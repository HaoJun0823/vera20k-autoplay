"""Receipt validation only; native lifecycle needs a compiled Rust run."""
import tempfile
import unittest
from pathlib import Path
from tools.federation_bench import collect_native_probe
from tools.test_federation_bench import write

HEADER = ("scope,region,peer,tangent,depth,u,v,x,y,candidates,native_owner,"
          "native_id,tick,initial_health,after_health,retired,active_after_frame")


def receipts():
    # n=250, pitch=500. Same local native ID is legal in independent worlds.
    return [
        ["disposable",0,1,250,8,491,250,371,130,480,"HouseA",123,1,400,0,"true","false"],
        ["disposable",1,0,250,5,505,250,128,373,480,"HouseB",123,1,400,400,"false","true"],
    ]


class NativeProbeReceiptTests(unittest.TestCase):
    def read(self, rows, grid=(2,2,250)):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            write(path/"native-probe.csv", HEADER, rows)
            return collect_native_probe(path,grid)

    def test_pass_does_not_claim_live_handoff(self):
        result=self.read(receipts())
        self.assertTrue(result["source_retired"])
        self.assertTrue(result["destination_active"])
        self.assertFalse(result["gameplay_transfer"])
        self.assertFalse(result["performance_comparison"])

    def test_reject_incomplete_duplicate_and_lifecycle_failure(self):
        rows=receipts()
        for bad in (rows[:1], rows+[rows[0]], [rows[0],rows[0]]):
            with self.assertRaises(ValueError):
                self.read(bad)
        for row,col,value in ((0,15,"false"),(1,16,"false"),(1,14,0),(0,14,400)):
            bad=receipts()
            bad[row][col]=value
            with self.assertRaises(ValueError):
                self.read(bad)

    def test_reject_wrong_projection_or_type_health(self):
        for col,value in ((4,32),(5,506),(7,129),(9,501),(13,401)):
            bad=receipts()
            bad[1][col]=value
            with self.assertRaises(ValueError):
                self.read(bad)
