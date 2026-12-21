import unittest
from pathlib import Path
from types import SimpleNamespace

from tools.federation_12b import check_scaling, cpu_ids, metric_window, plans, signature


class LongHardTests(unittest.TestCase):
    def args(self, **overrides):
        base = dict(cpu8="24,25,26,27,28,29,30,31",cpu16=",".join(map(str,range(16,32))),
                    ticks=18000,warmup=300,late_after=9000,window=300,repeat=1,timeout=7200,
                    seed=None,reverse_budgets=False,exe=Path("federation.exe"),
                    ra2_dir=Path("retail"),source_map=Path("source.map"),layout=Path("layout.json"),
                    out=Path("out"))
        return SimpleNamespace(**(base|overrides))

    def test_budgets_and_hard(self):
        p = plans(self.args(),dict(grid="2x2",seats=120))
        self.assertEqual(list(p),["8t","16t"])
        for name,owners,mono in (("8t","3","7"),("16t","11","15")):
            c=p[name]
            for flag,value in [("--workers",owners),("--mono-workers",mono),("--difficulty","hard"),("--ticks","18000")]:
                self.assertEqual(c[c.index(flag)+1],value)
            self.assertNotIn("--pressure",c)
            self.assertIn("--no-archive",c)
        self.assertEqual(list(plans(self.args(reverse_budgets=True),dict(grid="2x2",seats=120))),["16t","8t"])

    def test_invalid_budget_or_short_run_rejected(self):
        with self.assertRaises(ValueError):
            cpu_ids("1,1,2,3,4,5,6,7",8)
        for override in (dict(ticks=9000),dict(cpu16=",".join(map(str,range(16)))),
                         dict(late_after=300),dict(ticks=9001,late_after=9001)):
            with self.assertRaises(ValueError):
                plans(self.args(**override),dict(grid="2x2",seats=120))

    def test_ranges_and_overlapping_diagnostics(self):
        samples = [[dict(ms=2,host_ms=4,objects=f+2) for f in range(5)],
                   [dict(ms=3,host_ms=6,objects=10) for f in range(5)]]
        sync = [[dict(interval_ms=10+f,wait_ms=1,pre_ms=.5,phase_ms=.1,post_ms=.3,commit_ms=.2,serial_wait_ms=0)
                 for f in range(5)] for _ in range(2)]
        r=metric_window(samples,sync,2,5,2)
        self.assertEqual((r["first_frame"],r["last_frame"]),(3,5))
        self.assertEqual(r["sum_ms"],39)
        self.assertEqual(r["native_owner_wall_sum_ms"],15)
        self.assertEqual(r["objects_mean"],15)
        self.assertEqual(r["critical_nonfence_owner_frames"],[0,3])
        self.assertEqual([(w["first_frame"],w["last_frame"]) for w in r["windows"]],[(3,4),(5,5)])
        self.assertEqual(metric_window(samples[:1],[],2,5,2)["sum_ms"],12)

    def test_scaling_requires_exact_sampled_parity(self):
        d=dict(elapsed_ms=10,post_warmup=dict(sum_ms=8),early=dict(sum_ms=5),late=dict(sum_ms=3),
               object_trace_sha256="a")
        a=dict(cases={"parallel":d},signatures={"parallel":signature(dict(final_hashes=["01"]),d)})
        b=dict(cases={"parallel":dict(d,elapsed_ms=5)},signatures=a["signatures"].copy())
        self.assertEqual(check_scaling(a,b)["parallel"]["elapsed_8t_over_16t"],2)
        self.assertFalse(check_scaling(a,b)["monolith"]["sampled_parity"])
        b["signatures"]["parallel"]=signature(dict(final_hashes=["02"]),d)
        self.assertNotIn("elapsed_8t_over_16t",check_scaling(a,b)["parallel"])

if __name__ == "__main__":
    unittest.main()
