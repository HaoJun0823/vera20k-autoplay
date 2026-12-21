import json
import unittest
from audit_ap094_counterintel import summarize


def event(name, **row):
    return "auto play: " + name + " " + json.dumps(row)


class CounterIntelAudit(unittest.TestCase):
    def test_missing_evidence(self):
        self.assertEqual(summarize(["unrelated"])["status"], "not_recorded")

    def test_proposals_observations_and_detectors_are_separate(self):
        r = summarize([
            event("ap094_guard_post", house=0, actor=1, event="move_proposed"),
            event("ap094_guard_post", house=0, actor=1, event="guard_proposed"),
            event("ap094_guard_post", house=0, actor=1, event="area_guard_observed"),
            event("ap094_detector_hold", house=0, actor=1),
            event("ap094_detector_hold", house=1, actor=1),
            event("ap094_visible_infiltration", house=1, risks=[[2, 3, 5]]),
        ])
        self.assertEqual(r["guard_move_proposals"], 1)
        self.assertEqual(r["guard_order_proposals"], 1)
        self.assertEqual(r["native_area_guard_samples"], 1)
        self.assertEqual(r["watch_actors"], 1)
        self.assertEqual(r["detector_hold_actors"], 2)
        self.assertEqual(r["visible_infiltrators"], 1)
        self.assertEqual(r["spy_kills"], "not_inferred")

    def test_invalid_evidence(self):
        r = summarize([event("ap094_guard_post", house=0, actor=1, event="kill"),
                       event("ap094_visible_infiltration", house=0, risks=[[1, 2, 7]])])
        self.assertEqual(r["invalid_rows"], 2)
        self.assertEqual(r["visible_infiltrators"], 0)
