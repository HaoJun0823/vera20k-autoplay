import csv
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

from tools.federation_12a import (COUNTERS, GAUGES, AUDIT_KEYS, activity_rows,
                                  compare, commands, describe, is_active)


class BenchmarkTests(unittest.TestCase):
    def test_activity_frame_validation_and_burst(self):
        with tempfile.TemporaryDirectory() as d:
            path=Path(d)/"strict-activity.csv"
            rows=[]
            for f in range(1,5):
                row=dict.fromkeys(COUNTERS+GAUGES,0)
                row.update(frame=f,crossed=int(f>=2),travel_active=int(f==2))
                rows.append(row)
            audit={v:rows[-1][k] for k,v in AUDIT_KEYS.items()}
            ledger=dict(income_applied=0,eliminated=0)
            def write():
                with path.open("w",newline="") as stream:
                    writer=csv.DictWriter(stream,fieldnames=["frame",*COUNTERS,*GAUGES])
                    writer.writeheader()
                    writer.writerows(rows)
            write()
            trace=activity_rows(path,4,audit,ledger)
            self.assertEqual([is_active(r) for r in trace],[False,True,False,False])
            w=describe([1,2,3],[0,5,2,1],trace)
            self.assertEqual(w["active_frames"],1)
            self.assertEqual(w["counters"]["crossed"],1)
            self.assertEqual(w["sum_ms"],8)
            rows[-1]["crossed"]=0
            write()
            with self.assertRaisesRegex(ValueError,"regressed"):
                activity_rows(path,4,audit,ledger)
            rows[-1]["crossed"]=1
            rows[-1]["frame"]=5
            write()
            with self.assertRaisesRegex(ValueError,"watermark"):
                activity_rows(path,4,audit,ledger)

    def test_pair_refuses_parity_mismatch_and_empty_traffic(self):
        row=dict.fromkeys(COUNTERS+GAUGES,0)
        win=describe([0],[2], [row])
        b=dict(final_hashes=["x"],final_objects=2,playable_audit={},ledger={},
               final_players=[],world_objects_by_frame=[2],activity_trace=[row],
               elapsed_ms=2,post_warmup=win,active=None,inactive=win,combat_events=None)
        a=dict(b,elapsed_ms=4)
        res=compare({"serial":a,"parallel":b},{"crossed":1})
        self.assertEqual(res["serial_over_parallel_elapsed"],2)
        self.assertEqual(res["traffic_label"],"idle")
        self.assertFalse(res["minimum_traffic_met"])
        res=compare({"serial":dict(a,final_hashes=["y"]),"parallel":b},{})
        self.assertFalse(res["regional_samples_match"])
        self.assertNotIn("serial_over_parallel_elapsed",res)

    def test_same_pool_and_native_inputs(self):
        a=SimpleNamespace(exe=Path("exe"),ra2_dir=Path("retail"),ticks=30,difficulty="hard",
                          cases=["serial","parallel"],workers=3,pressure="2:20:4:8")
        info=dict(region_maps=["r0","r1","r2","r3"],seats=40,grid="2x2",size=100)
        cmds=commands(a,info,42,Path("out"))
        serial=cmds["serial"].copy()
        serial.remove("--serial-native-steps")
        serial[serial.index("--out")+1]="out/parallel"
        self.assertEqual(serial,cmds["parallel"])
        self.assertEqual(serial[serial.index("--computers")+1],"9")


if __name__=="__main__":
    unittest.main()
