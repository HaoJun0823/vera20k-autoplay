import json
import unittest
from audit_ap043_regions import analyze


def line(mark, row):
    return mark + " " + json.dumps(row)


def front(**updates):
    return dict(dict(house=0, decision=1, revision=0, target=7, tick=60,
                     evidence="Viable", method="Advance", eligible=2, released=3,
                     stage=None), **updates)


def attack(**updates):
    return dict(dict(house=0, actor=10, decision=1, revision=0, target=7,
                     method="Advance", verdict="Favorable", eligible=True,
                     threshold=3, peer=True), **updates)


class AP043RegionAudit(unittest.TestCase):
    def test_viable_and_staged(self):
        result = analyze([line("ap043_front", front()),
                          line("ap043_advance_step", attack()),
                          line("ap043_front", front(evidence="Uncertain", method="Stage",
                                                    stage=[12, 14]))])
        self.assertTrue(result["evidence_complete"])
        self.assertEqual(result["remote_proposals"], 1)
        self.assertEqual(result["issues"], [])

    def test_risky_and_ineligible(self):
        result = analyze([line("ap043_front", front(evidence="Risky")),
                          line("ap043_advance_step", attack(eligible=False, peer=False))])
        self.assertEqual([i["issue"] for i in result["issues"]],
                         ["advance_without_viable_region", "unqualified_remote_proposal",
                          "unsupported_remote_proposal"])

    def test_unknown_target_never_stage(self):
        result = analyze([line("ap043_front", front(evidence="TargetLost", method="Stage"))])
        self.assertEqual({i["issue"] for i in result["issues"]},
                         {"stage_without_bounded_method", "uncorroborated_target"})

    def test_no_unreleased_strength(self):
        result = analyze([line("ap043_front", front(eligible=4, released=3))])
        self.assertEqual(result["issues"][0]["issue"], "unreleased_or_duplicate_participant")

    def test_stale_l2_review_and_absent_evidence(self):
        result = analyze(["ap043_task_review tick=90 actor=8 current=false forwarded=true"])
        self.assertFalse(result["evidence_complete"])
        self.assertEqual(result["issues"][0]["issue"], "stale_task_forwarded")
