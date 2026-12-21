import csv
import tempfile
import unittest
from pathlib import Path

from tools.federation_12a import read_travel_metrics,TRAVEL_METRICS
from tools.federation_seam_geometry import padded_local, native_playable, prove


class SeamTests(unittest.TestCase):
    def test_padded_allocations_cover_original_playable_cells(self):
        r=prove(64,2)
        self.assertEqual(r["padded_covered"],r["source_playable_cells"])
        self.assertEqual(r["source_playable_cells"]-r["legacy_covered"],
                         r["legacy_missing_allocation"]+r["legacy_missing_playable_guard"])
        self.assertGreater(r["legacy_missing_playable_guard"],0)
        self.assertEqual(r["extra_native_left_column_cells_per_tile"],32)
        self.assertFalse(r["runtime_enabled"])
        self.assertTrue(native_playable(32,padded_local(32,0,1)))
        self.assertTrue(native_playable(32,padded_local(32,63,62)))
        self.assertIsNone(padded_local(32,64,1))
        self.assertIsNone(padded_local(32,0,0))
        with self.assertRaises(ValueError):
            prove(64,2,4)

    def test_audit_conservation_and_real_gap(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d)
            metrics=dict.fromkeys(TRAVEL_METRICS,0)
            metrics.update(queued=9,finished=3,active=1,cancelled=1,pruned=1,rejected=3,
                           crossed=4,retried=1,timeout_move=1,freeze_rejected=1,destination_rejected=1,
                           destination_blocked_attempts=2,freeze_reason_ineligible_target=1)
            audit=dict(crossed=4,travel_rejected=3,travel_retried=1,travel_projectile_wait_frames=0)
            self.assertEqual(read_travel_metrics(p,audit,1,4),{})
            def write():
                with (p/"travel-audit.csv").open("w",newline="") as f:
                    w=csv.writer(f);w.writerow(["metric","value"]);w.writerows(metrics.items())
            write()
            with self.assertRaisesRegex(ValueError,"incomplete"):
                read_travel_metrics(p,audit,1,4)
            links=[(a,b) for a in range(4) for b in range(4)
                   if abs(a%2-b%2)+abs(a//2-b//2)==1]
            with (p/"seam-atlas.csv").open("w",newline="") as f:
                w=csv.writer(f)
                w.writerow(["source","destination","paired_tangents","sampled_tangents","min_gap_lattice","max_gap_lattice","adjacent_pairs"])
                for a,b in links:
                    w.writerow([a,b,240,16,10,12,0])
            r=read_travel_metrics(p,audit,1,4)
            self.assertEqual(r["travel_metrics"]["crossed"],4)
            self.assertEqual(len(r["seam_atlas"]),8)
            metrics["queued"]+=1;write()
            with self.assertRaisesRegex(ValueError,"conservation"):
                read_travel_metrics(p,audit,1,4)
            metrics["queued"]-=1;metrics["timeout_move"]=0;write()
            with self.assertRaisesRegex(ValueError,"rejection"):
                read_travel_metrics(p,audit,1,4)


if __name__=="__main__":
    unittest.main()
