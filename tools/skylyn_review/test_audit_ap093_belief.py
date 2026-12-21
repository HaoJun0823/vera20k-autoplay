import json
import unittest
from audit_ap093_belief import summarize


def event(name, **row):
    return "auto play: " + name + " " + json.dumps(row)


class BeliefAudit(unittest.TestCase):
    def test_absence_is_not_zero_risk(self):
        result = summarize(["unrelated log"])
        self.assertEqual(result["status"], "not_recorded")
        self.assertIsNone(result["max_lost"])

    def test_separate_predictions_and_proposals(self):
        result = summarize([
            event("ap093_belief", tracks=6, lost=2, cap=128),
            event("ap093_scout_replan", house=0, actor=2),
            event("ap093_scout_withdraw", house=0, actor=2),
            event("ap053_survey_wait", house=1, actor=2, reason="fog_prediction"),
            event("ap053_survey_wait", house=1, actor=3, reason="no_safe_waypoint"),
        ])
        self.assertEqual(result["max_lost"], 2)
        self.assertEqual(result["prediction_replans"], 1)
        self.assertEqual(result["withdrawal_proposals"], 1)
        self.assertEqual(result["fog_wait_samples"], 1)
        self.assertEqual(result["affected_actors"], 2)
        self.assertEqual(result["survival_effect"], "not_inferred")

    def test_bad_rows_are_not_evidence(self):
        result = summarize([event("ap093_belief", tracks=129, lost=2, cap=128),
                            event("ap093_belief", tracks=1, lost=3, cap=128),
                            "auto play: ap093_belief broken"])
        self.assertEqual(result["invalid_rows"], 3)
        self.assertEqual(result["status"], "invalid")
