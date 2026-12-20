"""Synthetic evidence checks; never a substitute for native smoke."""
import csv
from pathlib import Path
import tempfile
import unittest

from tools.federation_bench import collect_joint_live


class JointEvidence(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.path = Path(self.temp.name)
        self.roster = [dict(player=r*30+s, region=r, local_slot=s,
                            kind="Local" if s==0 else "Computer",native_house=f"house{s}")
                       for r in range(4) for s in range(30)]
        self.routes = [dict(leg=leg,match_id=1,origin=0,serial=1,player=0,epoch=(0,1,1,2)[i],
                            region=region,native_id=(1,2,2,3)[i],u=u,v=v,health=400,
                            stale_refused=str(i in (1,3)).lower())
                       for i,(leg,region,u,v) in enumerate(
                           [("seed",0,15,16),("outbound",1,47,16),("inside",1,48,17),("return",0,15,16)])]
        self.regions = [dict(region=r,reason="Requested",frames=20+r,tick=20+r,
                             objects=100,total_work_us=1000,max_frame_work_us=100)
                        for r in range(4)]

    def collect(self):
        for name, rows in [("roster",self.roster),("route",self.routes),("regions",self.regions)]:
            with (self.path/f"joint-{name}.csv").open("w",newline="") as f:
                w=csv.DictWriter(f,fieldnames=list(rows[0]))
                w.writeheader()
                w.writerows(rows)
        return collect_joint_live(self.path,(2,2,16),29)

    def test_full_roster(self):
        result=self.collect()
        self.assertEqual(result["home_seats"],120)
        self.assertTrue(result["roundtrip"])
        self.assertFalse(result["performance_comparison"])

    def test_reject_epoch(self):
        self.routes[3]["epoch"]=1
        with self.assertRaises(ValueError):
            self.collect()

    def test_reject_stopped_worker(self):
        self.regions[3]["frames"]=0
        with self.assertRaises(ValueError):
            self.collect()

    def test_reject_duplicate_seat_house(self):
        self.roster[1]["native_house"]=self.roster[0]["native_house"]
        with self.assertRaises(ValueError):
            self.collect()

    def test_reject_padding(self):
        self.routes[1]["u"]=32
        with self.assertRaises(ValueError):
            self.collect()

    def test_reject_missing_continuation(self):
        self.routes[2]["u"]=self.routes[1]["u"]
        self.routes[2]["v"]=self.routes[1]["v"]
        with self.assertRaises(ValueError):
            self.collect()

    def test_reject_stale_acceptance(self):
        self.routes[1]["stale_refused"]="false"
        with self.assertRaises(ValueError):
            self.collect()
