"""Validate 11C.2.1 owner-wallet projection and capture instrumentation."""
import tempfile
import unittest
from pathlib import Path

from tools.federation_bench import collect_economy_smoke
from tools.test_federation_bench import write


FIELDS = "player,region,slot,presence,frame,tick,present,cash,available,spent,score,defeated"
STATS = "region,frame,tick,captures,skipped,total_capture_ms,max_capture_ms"


class EconomyTests(unittest.TestCase):
    def fixture(self, path):
        start, final = [], []
        for r in range(2):
            for slot in range(2):
                p = 2*r+slot
                start.append((p,r,slot,"Offline" if slot == 0 else "Computer",0,10+r,
                              "true",100,100,0,0,"false"))
                # Native signed balances can wrap; available != cash is also
                # possible when the native wallet has storage.
                final.append((p,r,slot,"RegionStopped",61,71+r,
                              "true",-5 if p == 0 else 80,105,20,-4,"false"))
        write(path/"economy-start.csv",FIELDS,start)
        write(path/"economy-final.csv",FIELDS,final)
        # 0,15,30,45,60,61
        write(path/"economy-regions.csv",STATS,[(0,61,71,6,1,.25,.08),(1,61,72,6,0,.3,.09)])
        return [{"tick":"71"},{"tick":"72"}], final

    def test_distinct_ticks_and_signed_values(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            reports,_=self.fixture(path)
            result=collect_economy_smoke(path,2,1,61,reports)
            self.assertEqual(result["players"],4)
            self.assertEqual(result["changed_cash"],4)
            self.assertEqual(result["regions"][0]["captures"],6)

    def test_missing_wallet_is_not_zero_credits(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            reports,final=self.fixture(path)
            final[0]=(*final[0][:6],"false","","","","","")
            write(path/"economy-final.csv",FIELDS,final)
            with self.assertRaisesRegex(ValueError,"invalid wallet"):
                collect_economy_smoke(path,2,1,61,reports)

    def test_stale_final_sample_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            reports,final=self.fixture(path)
            final[0]=(*final[0][:4],60,*final[0][5:])
            write(path/"economy-final.csv",FIELDS,final)
            with self.assertRaisesRegex(ValueError,"invalid wallet"):
                collect_economy_smoke(path,2,1,61,reports)

    def test_invalid_capture_count_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            reports,_=self.fixture(path)
            write(path/"economy-regions.csv",STATS,[(0,61,71,1,0,0,0),(1,61,72,6,0,.3,.09)])
            with self.assertRaisesRegex(ValueError,"sample count"):
                collect_economy_smoke(path,2,1,61,reports)
