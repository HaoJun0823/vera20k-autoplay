import json
import unittest
from audit_ap095_specialists import summarize


def event(marker, **row):
    return "auto play: " + marker + " " + json.dumps(row)


class SpecialistAudit(unittest.TestCase):
    def test_empty_is_not_success(self):
        self.assertEqual(summarize([])["status"], "not_recorded")

    def test_proposal_and_hold_not_hit(self):
        data = summarize([
            event("ap095_launcher", house=1, actor=4, target=9, event="fixed_fire_proposed", value="Strategic"),
            event("ap095_launcher", house=1, actor=4, target=9, event="hold_cycle"),
            event("ap095_stock_breach", house=1, target=9, threshold=3, max_new=0),
        ])
        self.assertEqual(data["status"], "recorded")
        self.assertEqual(data["launcher_actors"], 1)
        self.assertEqual(data["events"]["stock_nomination"], 1)
        self.assertEqual(data["proposed_values"], {"Strategic": 1})
        self.assertEqual(data["missile_hits"], "not_inferred")

    def test_budget_and_unknown_event(self):
        data = summarize([
            event("ap095_stock_breach", house=1, target=9, threshold=3, max_new=1),
            event("ap095_launcher", house=1, actor=4, target=9, event="hit"),
        ])
        self.assertEqual(data["status"], "invalid")
        self.assertEqual(data["invalid_rows"], 2)

    def test_house_identity(self):
        data = summarize([event("ap095_launcher", house=i, actor=4, target=9, event="unqualified_veto") for i in (1, 2)])
        self.assertEqual(data["launcher_actors"], 2)
