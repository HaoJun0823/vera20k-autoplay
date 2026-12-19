import json
import unittest
from audit_ap045_mining import analyze


def line(label, row):
    return "auto play: " + label + " " + json.dumps(row)


def fleet(**kw):
    return dict({"tick": 600, "house": 1, "workers": 1, "observed": 1, "unknown": 0,
                 "delivery_recent": 1, "healthy_receipts": 1, "blocked": 0, "queued": 0,
                 "docking": 0, "more_workers": True, "spare_route": 600, "bay_pressure": False}, **kw)


def proposal(**kw):
    return dict({"tick": 600, "house": 1, "actor": 5, "state": "StalledOutbound",
                 "phase": 0, "cargo": 0, "native": True, "cell": [8, 8], "projected_bay": 3,
                 "failed_field": [1, 1], "method": "Harvest", "native_scan": False}, **kw)


class MiningAudit(unittest.TestCase):
    def test_healthy_worker_then_l1(self):
        data = analyze([line("ap045_mining_fleet", fleet()),
                        line("ap035_opening_review", {"tick": 600, "house": 1, "miners": 1,
                             "refineries": 1, "stalled": False, "miner_growth_ready": True,
                             "refinery_pressure": False, "foundations": [
                                 {"goal": "Foundation(Harvester)", "max_new": 1}]})])
        self.assertTrue(data["evidence_complete"])
        self.assertFalse(data["issues"])

    def test_unknown_and_blocked_growth(self):
        data = analyze([line("ap045_mining_fleet", fleet(delivery_recent=0, healthy_receipts=0,
                                                        unknown=1, observed=0, spare_route=None))])
        self.assertEqual(data["issues"][0]["issue"], "worker_growth_without_spare_capacity_witness")

    def test_congested_growth_prefers_bay(self):
        data = analyze([line("ap045_mining_fleet", fleet(workers=2, observed=2, queued=1,
                             more_workers=False, spare_route=None, bay_pressure=True))])
        self.assertFalse(data["issues"])
        data = analyze([line("ap045_mining_fleet", fleet(bay_pressure=True))])
        self.assertEqual(data["issues"][0]["issue"], "bay_growth_without_healthy_queue")

    def test_native_dock_protected_and_failed_field_not_reused(self):
        data = analyze([line("ap045_miner_recovery", proposal(state="StalledDock", phase=3,
                                                              cell=[1, 2]))])
        self.assertEqual({i["issue"] for i in data["issues"]},
                         {"interrupted_native_dock_or_active_work", "recovery_reuses_observed_failed_field"})

    def test_refusal_is_not_admission_and_partial_load_enter_is_valid(self):
        data = analyze([line("ap045_miner_recovery", proposal(state="StalledReturn", phase=2,
                             cargo=5, method="Enter", failed_field=None)),
                        line("ap045_miner_receipt", {"tick": 600, "actor": 5,
                             "receipt": "Refused", "goal": "Enter { target: 3 }"})])
        self.assertFalse(data["issues"])
        self.assertEqual(data["receipt_counts"], {"Refused": 1})
        self.assertNotIn("admitted_recovery_requests", data["counts"])
        self.assertEqual(data["counts"]["proposal_without_visible_receipt"], 0)

    def test_bad_optional_allowance(self):
        data = analyze([line("ap035_opening_review", {"tick": 600, "house": 1, "miners": 1,
                        "refineries": 1, "stalled": False, "miner_growth_ready": False,
                        "refinery_pressure": False, "foundations": [
                            {"goal": "Foundation(Harvester)", "max_new": 1},
                            {"goal": "Foundation(Refinery)", "max_new": 1}]})])
        self.assertEqual(len(data["issues"]), 2)

    def test_truncated_and_missing_evidence_are_not_success(self):
        data = analyze(["ap045_miner_state {broken", line("ap045_miner_recovery", proposal())])
        self.assertFalse(data["evidence_complete"])
        self.assertEqual(data["counts"]["malformed_rows"], 1)
        self.assertEqual(data["counts"]["proposal_without_visible_receipt"], 1)


if __name__ == "__main__":
    unittest.main()
