import json
import unittest
from audit_ap073_continuity import analyze


def event(marker, **kw):
    return "auto play: " + marker + " " + json.dumps(dict(house=0, actor=10, tick=20) | kw)


def rows(**mission_overrides):
    return [
        event("ap073_stock_continuity", lease=4, decision=8, revision=2),
        event("ap073_mission_continuity", **(dict(mission=1, previous_task=2, next_task=3,
              previous_lease=3, next_lease=4, previous_phase="Recovering",
              next_phase="Recovering", previous_retry_at=80, next_retry_at=80) | mission_overrides)),
        event("ap072_duty_replace", previous_task=2, next_task=3, previous_lease=3, next_lease=4,
              previous_decision=[8, 1, 0], next_decision=[8, 2, 0], previous_goal="Muster",
              next_goal="Muster", previous_deadline=None, next_deadline=None, continuation_candidate=True),
    ]


class AP073Continuity(unittest.TestCase):
    def test_valid_exact_lineage(self):
        a = analyze(rows())
        self.assertEqual(a["counts"], {"matched_lineage": 1, "recovery_preserved": 1})
        self.assertFalse(a["issues"])
        self.assertFalse(a["unknown"])

    def test_ap074_defense_continuation(self):
        a = analyze([line.replace("Muster", "Defense") for line in rows(goal="Defense")])
        self.assertEqual(a["counts"]["matched_lineage"], 1)
        self.assertFalse(a["issues"])

    def test_ap074_exact_raid_cannot_inherit(self):
        a = analyze([line.replace("Muster", "Raid(91)") for line in rows(goal="Raid(91)")])
        self.assertEqual(a["issues"][0]["kind"], "incompatible_duty_rebind")

    def test_lost_wait_is_an_issue(self):
        a = analyze(rows(next_retry_at=20))
        self.assertIn("invalid_mission_rebind", [v["kind"] for v in a["issues"]])

    def test_old_lease_is_not_a_rebind(self):
        a = analyze(rows(next_lease=3))
        self.assertIn("invalid_mission_rebind", [v["kind"] for v in a["issues"]])

    def test_truncated_log_is_unknown(self):
        a = analyze(rows()[1:])
        self.assertEqual(a["unknown"][0]["kind"], "missing_stock_witness")
        self.assertFalse(a["counts"])

    def test_legacy_does_not_claim_instrumentation(self):
        a = analyze(rows()[2:])
        self.assertFalse(a["instrumented"])


if __name__ == "__main__":
    unittest.main()
