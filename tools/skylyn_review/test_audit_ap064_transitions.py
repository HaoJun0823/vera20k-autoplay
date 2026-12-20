import json
import unittest
from audit_ap064_transitions import analyze


def row(label, **values):
    return "auto play: ap064_" + label + " " + json.dumps({"house": 1, **values})


def notice(**overrides):
    data = dict(tick=15, actor=1, task=4, lease=2, decision=[1, 1, 0],
                goal="Attack(9)", reason="SafetyBlocked", scope="Actor",
                observed_at=12, other_live=True, acknowledged=True,
                disposition="ReleaseActor")
    return row("duty_review", **(data | overrides))


class TransitionAudit(unittest.TestCase):
    def test_retry_requires_original_reason_and_exact_ack(self):
        first = notice(tick=12, acknowledged=False, disposition=None)
        second = notice(tick=15)
        result = analyze([first, second])
        self.assertFalse(result["issues"])
        self.assertEqual(result["acknowledged_dispositions"], {"ReleaseActor": 1})
        self.assertEqual(result["notices_without_visible_ack"], 0)
        self.assertTrue(analyze([first, notice(reason="Unconfirmed")])["issues"])
        self.assertTrue(analyze([second, second])["issues"])

    def test_local_failure_does_not_veto_live_cohort(self):
        self.assertTrue(analyze([notice(disposition="ReconsiderObjective")])["issues"])
        self.assertFalse(analyze([notice(other_live=False,
                                         disposition="ReconsiderObjective")])["issues"])
        self.assertFalse(analyze([notice(reason="TargetChanged", scope="Objective",
                                         disposition="ReconsiderObjective")])["issues"])

    def test_exact_stock_release_and_missing_log(self):
        release = row("stock_release", tick=20, actor=1, lease=2,
                      reason="l1_actor_release")
        self.assertFalse(analyze([notice(), release])["issues"])
        result = analyze([release])
        self.assertFalse(result["issues"])
        self.assertEqual(result["counts"]["release_without_visible_ack"], 1)
        self.assertTrue(analyze([notice(other_live=False,
                         disposition="ReconsiderObjective"), release])["issues"])

    def test_functional_report_includes_transition_evidence(self):
        from review_functional import review
        log = "Match seed: 0x5\n" + notice()
        result = review(log, {"header":{"seed":5,"map_name":"fixture"},"ticks":[]}, house=1)["duty_transitions"]
        self.assertEqual(result["acknowledged_dispositions"], {"ReleaseActor": 1})
        self.assertFalse(result["issues"])

    def test_settling_stock_is_not_actual_stock(self):
        good = row("handoff_purchase_hold", tick=20, actor=1, old_task=4,
                   goal="Capture(9)", actual_stock=False)
        self.assertFalse(analyze([good])["issues"])
        self.assertTrue(analyze([good.replace("false", "true")])["issues"])
        self.assertFalse(analyze([notice()], house=0)["evidence_present"])


if __name__ == "__main__":
    unittest.main()
