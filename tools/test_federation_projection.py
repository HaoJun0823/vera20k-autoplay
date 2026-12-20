"""Tests for 11B diagnostic projection validator."""
import tempfile
import unittest
from pathlib import Path

from tools.federation_bench import collect_projection
from tools.test_federation_bench import write


class ProjectionTests(unittest.TestCase):
    def fixture(self, path):
        write(path / "topology.csv", "region,origin_u,origin_v,width,height,native_size",
              [(0, 0, 0, 64, 64, 32), (1, 64, 0, 64, 64, 32)])
        write(path / "viewport-bounds.csv", "u,v,width,height", [(0, 0, 128, 64)])
        write(path / "regions.csv", "world_tick", [(12,), (12,)])
        write(path / "projection-audit.csv",
              "region,world_tick,total_records,projectable,unprojectable,in_viewport",
              [(0, 12, 1, 1, 0, 1), (1, 12, 1, 1, 0, 1)])
        write(path / "viewport.csv", "region,local_id,world_tick,local_x,local_y,global_u,global_v",
              [(0, 1, 12, 32, 32, 32, 31), (1, 1, 12, 32, 32, 96, 31)])

    def test_same_native_id_allowed_across_regions(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory)
            self.fixture(path)
            _, _, entities = collect_projection(path, 2, 1, 32, (0, 0, 128, 64),
                                                  [{"objects": 1}, {"objects": 1}])
            self.assertEqual(len(entities), 2)

    def test_aliased_coordinate_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory)
            self.fixture(path)
            write(path / "viewport.csv", "region,local_id,world_tick,local_x,local_y,global_u,global_v",
                  [(0, 1, 12, 32, 32, 96, 31)])
            with self.assertRaisesRegex(ValueError, "invalid projected coordinate"):
                collect_projection(path, 2, 1, 32, (0, 0, 128, 64), [{"objects": 1}, {"objects": 1}])

    def test_missing_rows_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory)
            self.fixture(path)
            write(path / "viewport.csv", "region,local_id,world_tick,local_x,local_y,global_u,global_v", [])
            with self.assertRaisesRegex(ValueError, "audit mismatch"):
                collect_projection(path, 2, 1, 32, (0, 0, 128, 64), [{"objects": 1}, {"objects": 1}])
