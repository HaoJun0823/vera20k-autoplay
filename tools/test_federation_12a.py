import csv
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

from tools.federation_12a import (COUNTERS, GAUGES, AUDIT_KEYS, activity_rows,
                                  compare, commands, describe, is_active, fixture_attempts, parse_fixture, FIXTURE_COUNTERS)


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

    def test_fixture_receipts_require_real_crossing_watermark(self):
        with tempfile.TemporaryDirectory() as d:
            path=Path(d)/"strict-fixture.csv"
            rows=[]
            for gate,src in enumerate((0,2)):
                rows.append(dict(frame=2,source=src,destination=src+1,gate=gate,
                    source_x=100,source_y=100,dest_x=100,dest_y=100,
                    source_arrived="true",source_status="ready",dest_status="ready",
                    source_id=11,target_id="",global_origin=src,global_serial=1,
                    target_origin="",target_serial="",queued="true",crossed_frame=3,
                    dest_id=21,attack_accepted=0,attack_latched=0,
                    first_accepted_frame="",first_latched_frame=""))
            def save():
                with path.open("w",newline="") as stream:
                    w=csv.DictWriter(stream,fieldnames=list(rows[0]))
                    w.writeheader();w.writerows(rows)
            history=[dict.fromkeys(FIXTURE_COUNTERS,0) for _ in range(5)]
            history[1].update(fixture_attempted=2,fixture_spawned=2,fixture_eligible=2,fixture_queued=2)
            history[2]["fixture_crossed"]=2
            save()
            self.assertEqual(len(fixture_attempts(path,"handoff:x:2:2:1:1",5,1,4,history)),2)
            # New diagnostic columns must agree with the existing receipts.
            for row in rows:
                row.update(source_diagnostics="reject=;rule_ammo=-1;initial_ammo=-1;current=-1;max=-1;pristine=true;dock=false;reload_start=-1;reload_duration=0",handoff_status="committed")
            save()
            self.assertEqual(len(fixture_attempts(path,"handoff:x:2:2:1:1",5,1,4,history)),2)
            rows[0]["handoff_status"]="destination_blocked"
            save()
            with self.assertRaisesRegex(ValueError,"stage/receipt mismatch"):
                fixture_attempts(path,"handoff:x:2:2:1:1",5,1,4,history)
            rows[0]["handoff_status"]="committed"
            rows[0]["source_diagnostics"]="reject=ineligible_ammo_state"
            save()
            with self.assertRaisesRegex(ValueError,"ready fixture has eligibility rejection"):
                fixture_attempts(path,"handoff:x:2:2:1:1",5,1,4,history)
            rows[0]["source_diagnostics"]=rows[1]["source_diagnostics"]
            rows[0]["crossed_frame"]=4
            save()
            with self.assertRaisesRegex(ValueError,"receipt/frame mismatch"):
                fixture_attempts(path,"handoff:x:2:2:1:1",5,1,4,history)
            rows.pop()
            save()
            with self.assertRaisesRegex(ValueError,"missing fixture slots"):
                fixture_attempts(path,"handoff:x:2:2:1:1",5,1,4,history)

    def test_fixture_plan_limits_and_axis(self):
        self.assertEqual(parse_fixture("march:y:80:80:1:16",600,60,4)[-1],2)
        for value in ("handoff:z:80:80:1:1","march:x:60:80:1:1","pursuit:x:80:90:0:1","handoff:x:1:99999:1:16"):
            with self.assertRaises(ValueError):
                parse_fixture(value,100000,60,4)

    def test_same_pool_and_native_inputs(self):
        a=SimpleNamespace(exe=Path("exe"),ra2_dir=Path("retail"),ticks=30,difficulty="hard",
                          cases=["serial","parallel"],workers=3,pressure="2:20:4:8")
        info=dict(region_maps=["r0","r1","r2","r3"],seats=40,grid="2x2",size=100)
        cmds=commands(a,info,42,Path("out"))
        serial=cmds["serial"].copy()
        serial.remove("--serial-native-steps")
        serial[serial.index("--out")+1]=str(Path("out")/"parallel")
        self.assertEqual(serial,cmds["parallel"])
        self.assertEqual(serial[serial.index("--computers")+1],"9")


if __name__=="__main__":
    unittest.main()
