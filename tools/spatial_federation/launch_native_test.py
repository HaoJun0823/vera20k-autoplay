"""Pure launch-contract tests. These are not native gameplay evidence."""
import unittest
from pathlib import Path
from launch_native import child_environment, native_log_summary


class LaunchContract(unittest.TestCase):
    def test_explicit_mode_and_no_remote_attachment(self):
        original = {
            "PATH": "bin", "RA2_DEBUG": "1", "RA2_DIR": "old",
            "VERA20K_SPATIAL_PREVIEW_ADDR": "localhost",
            "VERA20K_SPATIAL_PREVIEW_TOKEN": "do-not-inherit",
            "VERA20K_SPATIAL_TRACE_SESSION": "old",
        }
        env = child_environment(original, Path("retail"), "parallel", 64)
        self.assertEqual(env["PATH"], "bin")
        self.assertEqual(env["RA2_DIR"], "retail")
        self.assertEqual(env["VERA20K_GAME_DIR"], "retail")
        self.assertEqual(env["VERA20K_SPATIAL_COMPUTE"], "parallel")
        self.assertEqual(env["VERA20K_SPATIAL_TILE"], "64")
        self.assertNotIn("RA2_DEBUG", env)
        self.assertNotIn("VERA20K_SPATIAL_PREVIEW_ADDR", env)
        self.assertNotIn("VERA20K_SPATIAL_PREVIEW_TOKEN", env)
        self.assertEqual(original["RA2_DIR"], "old")

    def test_invalid_tile_and_mode_refused(self):
        for mode, tile in [("fake", 64), ("parallel", 0), ("serial", 513)]:
            with self.assertRaises(ValueError):
                child_environment({}, Path("retail"), mode, tile)

    def test_existing_profile_passed_as_launch_override(self):
        env = child_environment({}, Path("retail"), "ordinary", 64, Path("profile"))
        self.assertEqual(env["VERA20K_SETTINGS_DIR"], "profile")

    def test_actual_logged_fields_not_inferred_from_mode(self):
        summary = native_log_summary(
            "spatial_compute_configured mode=parallel tile=64 authority=single_world\n"
            "spatial_compute phase=Movement mode=parallel candidates=100 regions=2 jobs=2 "
            "threads=1 cross_region_overlap=false authority=single_world\n"
            "spatial_compute phase=Movement mode=parallel candidates=200 regions=3 jobs=3 "
            "threads=2 cross_region_overlap=true authority=single_world\n")
        self.assertEqual(summary["Movement"]["log_samples"], 2)
        self.assertEqual(summary["Movement"]["max_regions"], 3)
        self.assertEqual(summary["Movement"]["max_threads"], 2)
        self.assertEqual(summary["Movement"]["cross_region_wall_overlap_samples"], 1)
        self.assertNotIn("Combat", summary)

    def test_missing_or_invalid_native_phase_records_do_not_certify(self):
        self.assertEqual(native_log_summary(
            "spatial_compute_configured mode=parallel\n"
            "spatial_compute phase=Combat authority=single_world regions=2\n"
            "spatial_compute phase=Movement authority=other candidates=2 regions=2 threads=2\n"
        ), {})


if __name__ == "__main__":
    unittest.main()
