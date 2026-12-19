import json
import unittest
from audit_ap034_integrated import snapshots


def row(tick, ids, earned=300, house=1):
    return "auto play: ap034_snapshot " + json.dumps({
        "tick": tick, "house": house, "income_asset_ids": ids, "earned": earned,
        "spent": 100, "cash": 1000, "miners": 2, "idle_miners": 0})


class SnapshotTest(unittest.TestCase):
    def test_missing_version_is_unknown(self):
        self.assertFalse(snapshots([row(300, [3])])["evidence_complete"])

    def test_first_seen_and_absence_do_not_claim_capture_or_death(self):
        result = snapshots(["skylyn_revision candidate=AP-034 parent=AP-033",
                            row(300, [8]), row(600, [8, 9]), row(900, [9])])
        h = result["houses"]["1"]
        self.assertEqual(h["first_observed_assets"], {"8": 300, "9": 600})
        self.assertEqual(h["asset_absences"], [{"tick": 900, "ids": [8]}])
        self.assertTrue(result["evidence_complete"])

    def test_gap_and_reset_are_uncertainty(self):
        h = snapshots([row(300, [], 500), row(900, [], 100), row(600, [])])["houses"]["1"]
        self.assertEqual([r["kind"] for r in h["unknown"]],
                         ["snapshot_gap", "counter_decrease", "nonmonotonic_tick"])

    def test_houses_are_independent(self):
        result = snapshots([row(300, [3]), row(300, [4], house=2)])
        self.assertEqual(set(result["houses"]), {"1", "2"})

    def test_malformed_observation_not_compliant(self):
        result = snapshots(["ap034_snapshot {bad"])
        self.assertEqual(result["malformed_snapshots"], 1)
        self.assertFalse(result["evidence_complete"])


if __name__ == "__main__":
    unittest.main()
