import json
import unittest
from tools.skylyn_review.ap117_operation import assess


def event(name, **row):
    return "auto play: " + name + " " + json.dumps({"house": 1, "tick": 20, **row})


class Operation(unittest.TestCase):
    def test_exact_origin_even_if_beneficiary_transferred(self):
        rows = [event("ap032_native_quote", tick=10, purchase=4, goal="Muster", type_id=8,
                      cost=700, decision=[2,1], slot=0),
                event("ap117_production_purpose", purchase=4, actor=30, goal="Muster", type_id=8,
                      quoted_cost=700, proposed_at=10, origin=[2,1,0], beneficiary=[2,2,0]),
                event("ap082_delivery", purchase=4, actor=30, type_id=8, present=True),
                event("ap033_duty", event="rebound", actor=30, previous_threshold=5, threshold=6,
                      previous_lease=7, lease=8),
                event("ap072_duty_replace", previous_goal="Muster", next_goal="Muster",
                      previous_threshold=5, next_threshold=6)]
        result = assess(rows)
        self.assertEqual(result["verdict"],"OBSERVED")
        self.assertEqual(result["houses"]["1"]["delta_fraction"],0.5)
        self.assertFalse(result["houses"]["1"]["issues"])
        self.assertEqual(assess(rows[1:])["verdict"],"REVIEW")
        self.assertEqual(assess([rows[2]])["verdict"],"REVIEW")
        self.assertEqual(assess([])["verdict"],"INCOMPLETE")
