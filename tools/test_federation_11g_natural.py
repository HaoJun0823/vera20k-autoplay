"""Validated natural ends are not fabricated fixed-work successes."""
import csv
from pathlib import Path
import tempfile
import unittest

from tools.federation_11g import analyze_natural_end, common_prefix


class NaturalEndTests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root=Path(self.tmp.name)

    def fixture(self,name,reason="MatchEnded",frames=3,complete="false"):
        path=self.root/name
        path.mkdir(exist_ok=True)
        n,ai,workers=(1,119,7) if name=="monolithic" else (4,29,3)
        def write(file,header,rows):
            with (path/file).open("w",newline="") as f:
                w=csv.writer(f)
                w.writerow(header.split(","))
                w.writerows(rows)
        counts=[frames]+[4]*(n-1)
        reasons=[reason]+["Limit"]*(n-1)
        scope="joint_idle" if name=="joint_idle" else "ordinary"
        write("run.csv","mode,instances,shared_workers,seats,computers,ticks,elapsed_ms,total_frames,all_completed,scope,passive_local",
              [("Parallel",n,workers,120,n*ai,4,12,sum(counts),complete,scope,"false")])
        write("seats.csv","global_id,region,local_slot,kind",
              [(r*(ai+1)+i,r,i,"Local" if i==0 else "Computer") for r in range(n) for i in range(ai+1)])
        write("regions.csv","region,reason,frames,world_tick,objects,hash,elapsed_ms",
              [(r,reasons[r],c,c,10,"0123456789abcdef",10) for r,c in enumerate(counts)])
        for r,c in enumerate(counts):
            write(f"region-{r}.csv","tick,ms,host_ms,world_tick,objects",[(i,1,2,i,10) for i in range(1,c+1)])
        if scope=="joint_idle":
            write("joint-benchmark-audit.csv","region,economy_captures,economy_last_frame,economy_skips,economy_work_us,view_captures,queued,rejected",
                  [(r,2 if c==4 else 1,4 if c==4 else 0,0,1,0,0,0) for r,c in enumerate(counts)])
        return path

    def test_natural_end_retains_counts(self):
        path=self.fixture("monolithic")
        d=analyze_natural_end(path,"monolithic",4,0,3,7)
        self.assertEqual(d["owner_frames"],[3])
        self.assertFalse(d["fixed_work_comparison"])

    def test_fixed_ffa_early_completion_requires_manifest_profile(self):
        path=self.fixture("monolithic")
        with self.assertRaisesRegex(ValueError,"manifest"):
            analyze_natural_end(path,"monolithic",4,0,3,7,expected_diplomacy="fixed_ffa")
        f=path/"run.csv"
        head,row=f.read_text().splitlines()
        f.write_text(head+",diplomacy\n"+row+",fixed_ffa\n")
        result=analyze_natural_end(path,"monolithic",4,0,3,7,expected_diplomacy="fixed_ffa")
        self.assertEqual(result["owner_frames"],[3])

    def test_refuse_requested_or_false_limit(self):
        for reason in ("Requested","Limit"):
            path=self.fixture("monolithic",reason=reason)
            with self.assertRaisesRegex(ValueError,"natural completion"):
                analyze_natural_end(path,"monolithic",4,0,3,7)

    def test_common_prefix_no_wall_estimate(self):
        n={}
        for name in ("monolithic","joint_idle"):
            n[name]=analyze_natural_end(self.fixture(name),name,4,0,3,7)
        d=common_prefix(self.root,{},n,4,0)
        self.assertEqual(d["frames"],3)
        self.assertFalse(d["prefix_wall_completion_available"])
        self.assertFalse(d["equivalent_gameplay"])
        self.assertEqual(d["results"]["joint_idle"]["aggregate_objects_mean"],40)

    def test_refuse_missing_sample(self):
        path=self.fixture("joint_idle")
        f=path/"region-0.csv"
        f.write_text("\n".join(f.read_text().splitlines()[:-1])+"\n")
        with self.assertRaisesRegex(ValueError,"expected"):
            analyze_natural_end(path,"joint_idle",4,0,3,7)


if __name__=="__main__":
    unittest.main()
