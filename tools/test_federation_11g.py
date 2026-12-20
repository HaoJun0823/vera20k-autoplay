"""Synthetic tests of the 11G evidence collector, not native measurements."""
import csv
from pathlib import Path
import tempfile
import unittest

from tools.federation_11g import analyze, assess, render


class Round11G(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path = Path(self.tmp.name)

    def write(self,name,header,rows):
        with (self.path/name).open("w",newline="") as f:
            w=csv.writer(f)
            w.writerow(header.split(","))
            w.writerows(rows)

    def joint_fixture(self,scope="joint_idle",passive="false",capture=2):
        self.write("run.csv","mode,instances,shared_workers,seats,computers,ticks,elapsed_ms,total_frames,all_completed,scope,passive_local",
                   [("Parallel",4,3,120,116,4,100,16,"true",scope,passive)])
        self.write("seats.csv","global_id,region,local_slot,kind",[
            (i,i//30,i%30,"Local" if i%30==0 else "Computer") for i in range(120)])
        self.write("regions.csv","region,reason,frames,world_tick,objects,hash,elapsed_ms",
                   [(r,"Limit",4,4,22,"0123456789abcdef",95) for r in range(4)])
        for r in range(4):
            self.write(f"region-{r}.csv","tick,ms,host_ms,world_tick,objects",
                       [(i,2,3+r,i,18+i) for i in range(1,5)])
        self.write("joint-benchmark-audit.csv","region,economy_captures,economy_last_frame,economy_skips,economy_work_us,view_captures,queued,rejected",
                   [(r,capture,4,0,2,0,0,0) for r in range(4)])

    def test_not_aggregate_fps(self):
        self.joint_fixture()
        d,_=analyze(self.path,"joint_idle",4,1,3,7)
        self.assertEqual(d["effective_fixed_work_ticks_per_sec"],40)
        self.assertEqual(d["aggregate_frames_per_second"],160)
        self.assertEqual(d["late_worst_p95_ms"],6)
        self.assertEqual(d["late_aggregate_objects_mean"],86)
        self.assertEqual(d["ai"],116)

    def test_refuse_plain_disguised_as_joint(self):
        self.joint_fixture(scope="ordinary")
        with self.assertRaisesRegex(ValueError,"scope"):
            analyze(self.path,"joint_idle",4,1,3,7)

    def test_refuse_wrong_seat_policy(self):
        self.joint_fixture(passive="true")
        with self.assertRaisesRegex(ValueError,"policy"):
            analyze(self.path,"joint_idle",4,1,3,7)

    def test_refuse_missing_publisher(self):
        self.joint_fixture(capture=1)
        with self.assertRaisesRegex(ValueError,"telemetry"):
            analyze(self.path,"joint_idle",4,1,3,7)

    def test_candidate_requires_length_tail_and_object_population(self):
        mono=dict(elapsed_ms=150,late_worst_p95_ms=20,late_worst_p99_ms=30,late_aggregate_objects_mean=100)
        joint=dict(elapsed_ms=100,late_worst_p95_ms=15,late_worst_p99_ms=25,late_aggregate_objects_mean=100)
        for ticks,objects,passed in [(4,100,False),(9000,40,False),(9000,100,True)]:
            d=assess(dict(monolithic=mono,joint_idle=dict(joint,late_aggregate_objects_mean=objects)),{},ticks)
            self.assertEqual(d["exploratory_scaling_candidate"],passed)
            self.assertFalse(d["equivalent_gameplay"])
        d=assess(dict(monolithic=mono,joint_idle=dict(joint,late_worst_p99_ms=31)),{},9000)
        self.assertFalse(d["exploratory_scaling_candidate"])

    def test_no_identical_speedup_for_mismatched_signatures(self):
        d=assess(dict(partition_serial={"elapsed_ms":2},partition_plain={"elapsed_ms":1}),
                 dict(partition_serial=[0],partition_plain=[1]),9000)
        self.assertFalse(d["serial_parallel_identical_trajectories"])
        self.assertNotIn("identical_partition_parallel_speedup",d)

    def test_failed_stages_reported_without_speed_claim(self):
        s=dict(results={},ticks=9000,warmup=300,cpus=list(range(8)),profile="release",
               executable_sha256="abc",assessment=assess({}, {},9000),
               stages={"monolithic":{"status":"failed","error":"native failed"}})
        report=render(s)
        self.assertIn("monolithic: failed",report)
        self.assertIn("Non-equivalent gameplay",report)
        self.assertNotIn("monolithic_over_joint_elapsed_ratio",report)
