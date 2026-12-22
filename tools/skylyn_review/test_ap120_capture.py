import json
import unittest
from tools.skylyn_review.ap120_capture import summarize


def row(marker, **fields):
    return "auto play: ap120_capture_"+marker+" "+json.dumps({"tick": 10, "house": 1, **fields})


def plan(actors):
    return row("plan", opening=True, assignments=[
        {"site": i, "actor": actor, "authored": True, "qualified": True}
        for i, actor in enumerate(actors)], incoming=[], projects=[
        {"site": i, "stock_hint": 1, "max_new": 0} for i in range(len(actors))])


class CaptureEvidence(unittest.TestCase):
    def test_distinct_advisory_stock(self):
        report = summarize([plan([100, 101])])
        self.assertEqual(report["status"], "RECORDED")
        self.assertEqual(report["houses"][1]["max_simultaneous_distinct_assignments"], 2)
        self.assertEqual(summarize([plan([100, 100])])["status"], "INVALID")

    def test_stage_is_not_ownership(self):
        report = summarize([row("approach", actor=10, site=2, event="coordinate_move", post=[5, 6]),
                            row("approach", actor=10, site=2, event="stage_reached", post=[5, 6], authored=True)])
        self.assertEqual(report["houses"][1]["owned_sites"], [])
        self.assertEqual(report["houses"][1]["events"]["stage_reached"], 1)

    def test_legal_proposal_and_native_receipt_separate(self):
        proposal = dict(actor=10, site=2, event="native_capture_proposed",
                        visible=True, native_legal=True, site_safe=True, approach_safe=True)
        self.assertEqual(summarize([row("approach", **dict(proposal, visible=False))])["status"], "INVALID")
        report = summarize([row("approach", **proposal),
                            row("ownership", tick=100, site=2, owned=True, engineer_claim=True)])
        self.assertEqual(report["houses"][1]["proposal_to_owned_ticks"], {2: 90})
        self.assertEqual(report["houses"][1]["engineer_claim_sites"], [2])

    def test_missing_is_not_pass(self):
        self.assertEqual(summarize([])["status"], "NOT_RECORDED")
