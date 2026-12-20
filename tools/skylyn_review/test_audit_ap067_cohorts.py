import json
import unittest
from audit_ap067_cohorts import analyze


def event(mark, **data):
    return "auto play: ap067_" + mark + " " + json.dumps({"house": 1, **data})


class CohortAudit(unittest.TestCase):
    def test_real_body_not_rotating(self):
        rows = [event("cohort", released=[1, 2], pod=[1, 2], eligible=[1], rotating=[3])]
        self.assertEqual(analyze(rows)["issues"], [])
        rows.append(event("cohort", released=[1, 3], pod=[1, 3], eligible=[3], rotating=[3]))
        self.assertEqual(analyze(rows)["issues"][0]["issue"], "rotation_counted_in_front")

    def test_rotation_return_requires_observed_health(self):
        start = event("rotation", actor=1, task=5, tick=0, event="Begin", cause="Wounded")
        end = event("rotation", actor=1, task=5, tick=90, event="Ready", safe=True, service=False, hp=680)
        self.assertEqual(analyze([start, end])["issues"][0]["issue"], "unqualified_rotation_return")
        self.assertEqual(analyze([start, end], 2)["issues"], [])

    def test_revisions_do_not_infer_recovery(self):
        rows = [event("rotation", actor=3, task=1, tick=0, event="Begin", cause="Wounded"),
                event("rotation", actor=3, task=2, tick=90, event="Ready", safe=True, service=False, hp=650)]
        self.assertEqual(analyze(rows)["issues"], [])

    def test_standing_witness_and_blocked_solo(self):
        rows = [event("entry", batch=[1], standing=[2], required=[1, 2], authorized=True),
                event("entry", batch=[1], standing=[], required=[1], authorized=False)]
        self.assertEqual(analyze(rows)["issues"], [])
        rows.append(event("entry", batch=[1], standing=[], required=[1], authorized=True))
        self.assertEqual(analyze(rows)["issues"][0]["issue"], "invalid_batch_proof")

    def test_bounded_regroup(self):
        rows = [event("regroup", actor=3, members=[1, 2], **{"from": [0, 0]}, post=[10, 0], anchor=[16, 0])]
        self.assertEqual(analyze(rows)["issues"], [])
        rows.append(event("regroup", actor=3, members=[1, 2], **{"from": [0, 0]}, post=[15, 0], anchor=[16, 0]))
        self.assertEqual(analyze(rows)["issues"][0]["issue"], "unbounded_regroup_leg")

    def test_cover_is_a_local_ready_quote(self):
        rows = [event("cover", actor=1, peer=2, target=99, distance=10, ready=True)]
        self.assertEqual(analyze(rows)["issues"], [])
        rows.append(event("cover", actor=1, peer=2, target=99, distance=11, ready=True))
        self.assertEqual(analyze(rows)["issues"][0]["issue"], "unqualified_local_cover")
