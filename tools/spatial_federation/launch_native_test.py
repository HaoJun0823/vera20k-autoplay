"""Pure launch-contract tests. These are not native gameplay evidence."""
import unittest
from pathlib import Path
from launch_native import child_environment, native_log_summary, native_storage_summary, native_transfer_summary, native_world_summary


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

    def test_regional_storage_is_explicit_and_not_ordinary(self):
        env=child_environment({"VERA20K_SPATIAL_STORAGE":"regional"},
                              Path("retail"),"parallel",64)
        self.assertEqual(env["VERA20K_SPATIAL_STORAGE"],"dense")
        env=child_environment({},Path("retail"),"parallel",64,storage="regional")
        self.assertEqual(env["VERA20K_SPATIAL_STORAGE"],"regional")
        with self.assertRaises(ValueError):
            child_environment({},Path("retail"),"ordinary",64,storage="regional")

    def test_native_storage_evidence_requires_physical_records(self):
        old="spatial_compute phase=Movement mode=parallel regions=9 threads=8 authority=single_world"
        self.assertEqual(native_storage_summary(old)["installed_modes"],[])
        text=old+"\n"+"\n".join([
            "spatial_storage_installed mode=parallel tile=64 regions=4 actors=40 authoritative_cold_and_hot=true global_slot_abi=true",
            "spatial_regional_pose mode=parallel phases=1 writes=12 regions=2 threads=2 cross_region_overlap=false physical_columns=true",
            "spatial_regional_motion mode=parallel phases=120 writes=400 regions=3 threads=3 cross_region_overlap=true physical_columns=true",
            "spatial_regional_motion mode=parallel phases=120 writes=99999 regions=99 threads=99 physical_columns=false",
        ])
        evidence=native_storage_summary(text)
        self.assertEqual(evidence["installed_modes"],["parallel"])
        self.assertEqual(evidence["pose"]["parallel"]["max_cumulative_writes"],12)
        self.assertEqual(evidence["motion"]["parallel"]["max_regions"],3)
        self.assertEqual(evidence["motion"]["parallel"]["overlap_samples"],1)

    def test_migrating_storage_requires_explicit_opt_in(self):
        env=child_environment({},Path("retail"),"parallel",64,storage="migrating")
        self.assertEqual(env["VERA20K_SPATIAL_STORAGE"],"migrating")
        with self.assertRaises(ValueError):
            child_environment({},Path("retail"),"ordinary",64,storage="migrating")

    def test_transfer_and_receiver_evidence_not_planner_counts(self):
        text="\n".join([
            "spatial_compute phase=Movement mode=parallel candidates=100 regions=9 threads=8",
            "spatial_regional_transfer epoch=11 batches=1 moved=2 frame_boundary=true actual_rows=true",
            "spatial_regional_transfer epoch=12 batches=2 moved=5 frame_boundary=false actual_rows=true",
            "spatial_regional_receiver cross_owner_commits=4 hp_losses=3 projectile_hp_losses=2 native_object_health=true",
            "spatial_regional_receiver cross_owner_commits=1 hp_losses=2 projectile_hp_losses=3 native_object_health=true",
        ])
        result=native_transfer_summary(text)
        self.assertEqual(result["transfer_samples"],1)
        self.assertEqual(result["max_cumulative_moved"],2)
        self.assertEqual(result["receiver_samples"],1)
        self.assertEqual(result["max_cross_owner_hp_losses"],3)
        self.assertEqual(result["max_cross_owner_projectile_hp_losses"],2)
        self.assertEqual(native_transfer_summary("spatial_compute phase=Movement")["transfer_samples"],0)

    def test_regional_world_mode_and_actual_bullet_evidence(self):
        env=child_environment({},Path("retail"),"parallel",64,storage="regional-world")
        self.assertEqual(env["VERA20K_SPATIAL_STORAGE"],"regional-world")
        with self.assertRaises(ValueError):
            child_environment({},Path("retail"),"ordinary",64,storage="regional-world")
        text="\n".join([
            "spatial_world_columns_installed tile=64 mode=parallel cells=Some((2, 8)) raw=Some((2, 8)) hidden=Some((0, 0)) air=Some((0, 0)) bullets=true actual_rows=true",
            "spatial_bullet_transfer moved=1 cumulative=2 actual_rows=true frame_boundary=true",
            "spatial_bullet_transfer moved=99 cumulative=99 actual_rows=false frame_boundary=true",
            "spatial_owned_bullet_flight writes=4 regions=2 threads=2 overlap=true actual_rows=true",
            "spatial_native_dependency_observation tick=120 edges=1 closure_complete=false",
        ])
        report=native_world_summary(text)
        self.assertEqual(report["installed_modes"],["parallel"])
        self.assertEqual(report["max_bullet_transfers"],2)
        self.assertEqual(report["max_pure_writes"],4)
        self.assertEqual(report["pure_overlap_samples"],1)
        self.assertEqual(report["dependency_samples"],1)
        self.assertEqual(native_world_summary("spatial_compute phase=Combat")["installed_modes"],[])


    def test_native_side_columns_and_incomplete_scope(self):
        text="\n".join([
            "spatial_native_side_columns_installed managers=[Some((0, 0, 0, 0)), Some((0, 0, 0, 0)), Some((0, 0, 0, 0))] reservations=Some((0, 0)) actual_rows=true authority=ordered_coordinator",
            "spatial_native_side_columns_installed managers=[None, None, None] reservations=None actual_rows=true authority=ordered_coordinator",
            "spatial_native_dependency_observation tick=120 edges=0 closure_complete=false independent_frame_eligible=false authority=ordered_coordinator",
            "spatial_native_dependency_observation tick=240 edges=0 closure_complete=false independent_frame_eligible=true authority=ordered_coordinator",
        ])
        report=native_world_summary(text)
        self.assertEqual(report["side_columns_install_samples"],1)
        self.assertEqual(report["ordered_scope_samples"],1)


if __name__ == "__main__":
    unittest.main()
