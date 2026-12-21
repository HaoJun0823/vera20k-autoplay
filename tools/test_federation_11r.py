import csv
import tempfile
import unittest
from pathlib import Path

from tools.federation_11r import analyze, assessment, read_sync, render


def rows(path, name, header, data):
    with (path/name).open("w",newline="",encoding="utf-8") as f:
        w=csv.writer(f);w.writerow(header.split(","));w.writerows(data)


def fixture(path, playable=True, ticks=4, workers=3):
    n=4 if playable else 1
    rows(path,"run.csv","mode,instances,shared_workers,seats,computers,ticks,elapsed_ms,total_frames,all_completed,scope,passive_local,diplomacy",
         [["Playable" if playable else "Parallel",n,workers,120,119,ticks,100 if playable else 220,ticks*n,"true",
           "strict_roster_identity" if playable else "ordinary","false","fixed_ffa"]])
    seats=[(i,i//30 if playable else 0,(i%30+int(i>=30)) if playable else i,"Local" if i==0 else "Computer") for i in range(120)]
    rows(path,"seats.csv","global_id,region,local_slot,kind",seats)
    rows(path,"regions.csv","region,reason,frames,world_tick,objects,hash,elapsed_ms",
         [(r,"Limit",ticks,ticks,100//n,"0000000000000001",100) for r in range(n)])
    for r in range(n):
        rows(path,f"region-{r}.csv","tick,ms,host_ms,world_tick,objects",
             [(i,3+r,10+r,i,100//n) for i in range(1,ticks+1)])
        if playable:
            rows(path,f"strict-sync-{r}.csv","tick,wait_ms,pre_ms,phase_ms,post_ms,commit_ms,interval_ms",
                 [(i,3,2,1,1,1 if r==3 else 0,0 if i==1 else 15) for i in range(1,ticks+1)])
    if playable:
        rows(path,"strict-commit.csv","global_committed,owners",[(ticks,n)])
        rows(path,"playable-audit.csv","global_committed,actors",[(ticks,100)])
        rows(path,"global-player-audit.csv","frame,alive,eliminated,income_queued,income_applied,income_pending",[(ticks,120,0,5,4,1)])
        rows(path,"global-players.csv","player,home,frame,eliminated",[(i,i//30,ticks,"false") for i in range(120)])


class BenchmarkTests(unittest.TestCase):
    def test_global_throughput_and_critical_owner(self):
        with tempfile.TemporaryDirectory() as root:
            path=Path(root);fixture(path)
            data=analyze(path,True,4,1,3)
            self.assertEqual(data["global_ticks_per_sec"],40)
            self.assertEqual(data["critical_owner_frames"],[0,0,0,2])
            self.assertEqual(data["late_commit"]["mean_ms"],1)
            self.assertEqual(data["late_global_commit_interval"]["p95_ms"],15)
            self.assertEqual(data["late_max_owner_host"]["p99_ms"],13)
            self.assertEqual(data["late_objects_mean"],100)

    def test_incomplete_or_wrong_roster_fails_closed(self):
        with tempfile.TemporaryDirectory() as root:
            path=Path(root);fixture(path)
            p=path/"seats.csv";p.write_text(p.read_text().replace("119,3,30,Computer","119,3,29,Computer"))
            with self.assertRaisesRegex(ValueError,"roster"):
                analyze(path,True,4,1,3)
            fixture(path)
            p=path/"run.csv";p.write_text(p.read_text().replace("true","false"))
            with self.assertRaisesRegex(ValueError,"manifest"):
                analyze(path,True,4,1,3)

    def test_diplomacy_mismatch_rejects_unmatched_native_battle(self):
        with tempfile.TemporaryDirectory() as root:
            path=Path(root)
            for playable,workers in ((True,3),(False,7)):
                fixture(path,playable,workers=workers)
                p=path/"run.csv"
                p.write_text(p.read_text().replace("fixed_ffa","native"))
                with self.assertRaisesRegex(ValueError,"manifest"):
                    analyze(path,playable,4,1,workers)

    def test_bad_global_watermark_or_income_fails(self):
        with tempfile.TemporaryDirectory() as root:
            path=Path(root);fixture(path)
            rows(path,"strict-commit.csv","global_committed,owners",[(3,4)])
            with self.assertRaisesRegex(ValueError,"watermark"):
                analyze(path,True,4,1,3)
            fixture(path)
            rows(path,"global-player-audit.csv","frame,alive,eliminated,income_queued,income_applied,income_pending",[(4,120,0,7,4,1)])
            with self.assertRaisesRegex(ValueError,"conservation"):
                analyze(path,True,4,1,3)

    def test_phase_double_counting_and_invalid_samples(self):
        with tempfile.TemporaryDirectory() as root:
            path=Path(root);fixture(path)
            rows(path,"sync.csv","tick,wait_ms,pre_ms,phase_ms,post_ms,commit_ms,interval_ms",[(1,3,1,2,1,1,0)])
            with self.assertRaisesRegex(ValueError,"inconsistent"):
                read_sync(path/"sync.csv",1)
            rows(path,"sync.csv","tick,wait_ms,pre_ms,phase_ms,post_ms,commit_ms,interval_ms",[(1,"nan",1,0,1,1,0)])
            with self.assertRaisesRegex(ValueError,"invalid"):
                read_sync(path/"sync.csv",1)

    def test_inconsistent_intercommit_intervals_fail(self):
        with tempfile.TemporaryDirectory() as root:
            path=Path(root);fixture(path)
            p=path/"strict-sync-1.csv"
            p.write_text(p.read_text().replace("3,3,2,1,1,0,15","3,3,2,1,1,0,16"))
            with self.assertRaisesRegex(ValueError,"interval differs"):
                analyze(path,True,4,1,3)

    def test_same_pool_control_requires_final_hash_and_ledger(self):
        with tempfile.TemporaryDirectory() as root:
            path=Path(root);fixture(path,False,workers=7)
            mono=analyze(path,False,4,1,7)
            fixture(path)
            play=analyze(path,True,4,1,3)
            data=assessment({"monolithic":mono,"playable":play,"playable_alt":dict(play)},4)
            self.assertEqual(data["monolithic_over_playable_elapsed"],2.2)
            self.assertFalse(data["exploratory_target_met"])
            self.assertTrue(data["pool_control_final_state_matches"])
            alt=dict(play,final_hashes=["different"])
            data=assessment({"playable":play,"playable_alt":alt},4)
            self.assertFalse(data["pool_control_final_state_matches"])
            self.assertIsNone(data["pool_control_elapsed_ratio"])
            self.assertIn("Not equivalent gameplay",render({"results":{"playable":play},"assessment":data,"stages":{}}))


if __name__=="__main__":
    unittest.main()
