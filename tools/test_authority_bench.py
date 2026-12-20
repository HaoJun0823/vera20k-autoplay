"""Focused no-assets tests for the Round 10B evidence collector."""
import tempfile
import unittest
from pathlib import Path
from tools import authority_bench as bench


class AuthorityBenchTest(unittest.TestCase):
    def test_percentile_and_budget(self):
        s = bench.stats([1, 2, 3, 22, 23])
        self.assertEqual(s["p95_ms"], 23)
        self.assertEqual(s["over_budget_pct"], 20)
        self.assertEqual(s["p50_ms"], 3)

    def test_csv_rejects_bad_frame_count_and_time(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "frames.csv"
            path.write_text("tick,ms,host_ms,world_tick,objects\n1,1,2,55,100\n2,2,3,56,101\n")
            rows = bench.read_samples(path, 2, bench.CASES[1])
            self.assertEqual(rows[-1]["objects"], 101)
            with self.assertRaises(ValueError):
                bench.read_samples(path, 3, bench.CASES[1])
            path.write_text("tick,ms\n1,nan\n")
            with self.assertRaises(ValueError):
                bench.read_samples(path, 1, bench.CASES[0])

    def test_log_checks_and_hash_gate(self):
        classic = ("loaded test seed 0x00005EED in 0.1s: 123 houses (119 computer), 0 spawned, 100 live objects\n"
                   "simulation_tick_ms=22\nworker_threads=6\nlive_objects start=100 end=101\n"
                   "final_hash=00000000000000aa\n")
        a = bench.inspect_log(classic, bench.CASES[0], 2, 6, [])
        flags = " ".join("region_" + n.replace("-", "_") + "=true" for n in bench.REGION)
        server = ("authority_start houses=123 objects=100\n"
                  "authority_ready requested_computers=119 workers=6 tick_ms=22 paced=false " + flags + "\n"
                  "authority_finished reason=Limit committed_frames=2 tick=56 objects=101 "
                  "queued=0 rejected=0 projection_skips=0 hash=00000000000000aa\n")
        rows = [{"objects":101, "world_tick":56}]
        c = bench.inspect_log(server, bench.CASES[2], 2, 6, rows)
        self.assertTrue(bench.matched(a, c))
        with self.assertRaises(ValueError):
            bench.inspect_log(server, bench.CASES[1], 2, 6, rows)
        c["final_hash"] = "bb"
        self.assertFalse(bench.matched(a, c))
        results = [dict(case=case, repeat=1, **state,
                        sim={"steady":{"mean_ms":2}, "late":{"mean_ms":3}})
                   for case,state in zip(bench.CASES,(a,a,c))]
        self.assertFalse(bench.compare(results)["all_matched"])


if __name__ == "__main__":
    unittest.main()
