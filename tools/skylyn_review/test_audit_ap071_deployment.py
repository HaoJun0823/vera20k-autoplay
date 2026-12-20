import json
import unittest
from audit_ap071_deployment import analyze


def leg(status, tick, distance, **kw):
    r = dict(house=0, actor=11, task=1, pos=[6, 10], post=[6, 10],
             tick=tick, started=10, status=status, distance=distance,
             initial_distance=6, observed=status != "Proposed")
    return "auto play: ap071_field " + json.dumps(r | kw)


class AP071Deployment(unittest.TestCase):
    def test_only_actual_progress_counts(self):
        a = analyze([leg("Proposed", 10, 6), leg("Travel", 60, 6)])
        self.assertEqual(a["legs_proposed"], 1)
        self.assertEqual(a["legs_with_physical_progress"], 0)
        self.assertEqual(a["legs_arrived"], 0)

    def test_single_actor_progress_and_arrival_across_revisions(self):
        a = analyze([leg("Proposed", 10, 6), leg("Travel", 60, 3, task=2),
                     leg("Hold", 120, 1, task=2), leg("Complete", 300, 1, task=2)])
        self.assertEqual(a["observed_individual_progress_actors"], 1)
        self.assertEqual(a["legs_with_physical_progress"], 1)
        self.assertEqual(a["legs_completed"], 1)
        self.assertFalse(a["issues"])

    def test_dont_count_a_blocked_or_false_arrival(self):
        a = analyze([leg("Proposed", 10, 6), leg("Blocked", 250, 6),
                     leg("Complete", 300, 4)])
        self.assertEqual(a["legs_completed"], 0)
        self.assertEqual(a["legs_blocked"], 1)
        self.assertIn("false_arrival", a["issues"])

    def test_other_house_is_excluded(self):
        a = analyze([leg("Travel", 60, 3, house=1)])
        self.assertFalse(a["instrumented"])

    def test_ready_witness_is_not_a_purchase_receipt(self):
        r = "auto play: ap071_stock_ready " + json.dumps(dict(house=0, tick=0, actors=[11]))
        a = analyze([r, leg("Proposed", 10, 6), leg("Travel", 60, 3)])
        self.assertEqual(a["observed_ready_actors"], 1)
        self.assertEqual(a["first_ready_witness_to_field_progress_ticks"], [60])
