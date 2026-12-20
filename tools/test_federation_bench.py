"""Manifest, seat and frame validation for the independent-instance benchmark."""
import csv
from pathlib import Path
import tempfile
import unittest

from tools.federation_bench import collect


def write(path, fields, rows):
    with path.open("w", newline="", encoding="utf-8") as stream:
        out = csv.writer(stream)
        out.writerow(fields.split(","))
        out.writerows(rows)


class FederationBenchTests(unittest.TestCase):
    def fixture(self, path):
        write(path / "run.csv",
              "mode,instances,shared_workers,seats,computers,ticks,elapsed_ms,total_frames,all_completed",
              [("Parallel", 2, 4, 4, 2, 2, 20, 4, "true")])
        write(path / "seats.csv", "global_id,region,local_slot,kind",
              [(0, 0, 0, "Local"), (1, 0, 1, "Computer"),
               (2, 1, 0, "Local"), (3, 1, 1, "Computer")])
        write(path / "regions.csv", "region,reason,frames,world_tick,objects,hash,elapsed_ms",
              [(0, "Limit", 2, 12, 6, "0123456789abcdef", 10),
               (1, "Limit", 2, 12, 6, "fedcba9876543210", 20)])
        for i in range(2):
            write(path / f"region-{i}.csv", "tick,ms,host_ms,world_tick,objects",
                  [(1, 2, 3, 11, 5), (2, 4, 5, 12, 6)])

    def test_valid_workload(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            self.fixture(path)
            result, sig = collect(path, "parallel", 2, 1, 4, 2, 1)
            self.assertEqual(result["aggregate_frames_per_second"], 200)
            self.assertEqual(result["worst_region_p95_ms"], 5)
            self.assertEqual(sig[0], ("0123456789abcdef", [(11, 5), (12, 6)]))

    def test_reject_incomplete_manifest(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            self.fixture(path)
            with self.assertRaisesRegex(ValueError, "manifest mismatch"):
                collect(path, "serial", 2, 1, 4, 2, 1)

    def test_reject_wrong_seats(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            self.fixture(path)
            write(path / "seats.csv", "global_id,region,local_slot,kind",
                  [(0, 0, 0, "Local")])
            with self.assertRaisesRegex(ValueError, "seat directory"):
                collect(path, "parallel", 2, 1, 4, 2, 1)

    def test_reject_bad_final_objects(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            self.fixture(path)
            write(path / "region-1.csv", "tick,ms,host_ms,world_tick,objects",
                  [(1, 2, 3, 11, 5), (2, 4, 5, 12, 7)])
            with self.assertRaisesRegex(ValueError, "final sample mismatch"):
                collect(path, "parallel", 2, 1, 4, 2, 1)


if __name__ == "__main__":
    unittest.main()
