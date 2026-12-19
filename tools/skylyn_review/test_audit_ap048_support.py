import json
import unittest
from audit_ap048_support import analyze


def row(label, **values):
    return f"auto play: {label} " + json.dumps(dict(tick=100, house=1, front=9, **values))


def review(**changes):
    r = dict(started=0, until=1600, anchor=[10, 10], primary=[1, 2], protected=[1,2],
             stock=[3,4], transit=[4], paid=False, purchase=False, required=2,
             threats=[dict(target=10, hp=100, responding90=0, residual=60, exposed=800)],
             choices=[dict(actor=3, target=10, pressure=40, score=3)], product=None,
             price=None, arrival=None, utility=0, purchase_target=None)
    r.update(changes)
    return row("ap048_support_review", **r)


class SupportAudit(unittest.TestCase):
    def test_good_physical_and_transit_separation(self):
        data = analyze([review(), row("ap048_support_step", actor=3, protected=[1,2],
                                      anchor=[10,10], **{"from":[4,10]}, method="Follow",
                                      target=10,post=[8,10],ready=False)])
        self.assertEqual(data["issues"], [])
        self.assertTrue(data["evidence_complete"])

    def test_overlap_and_fake_damage(self):
        data = analyze([review(stock=[1,4], choices=[dict(actor=1,target=10,pressure=80,score=1)])])
        self.assertIn("primary_support_overlap_or_invalid_anchor", [i["issue"] for i in data["issues"]])
        self.assertIn("duplicate_or_fake_coverage_credit", [i["issue"] for i in data["issues"]])

    def test_remote_fire_and_chase(self):
        values = dict(actor=3, protected=[1,2], anchor=[10,10], **{"from":[11,10]}, target=9)
        data = analyze([row("ap048_support_step", **values, method="Fire",post=None,ready=False),
                        row("ap048_support_step", **values, method="Follow",post=[22,10],ready=False)])
        self.assertEqual(len(data["issues"]), 2)

    def test_bounded_purchase_and_duplicate_authority(self):
        auth = row("ap048_support_authority", started=0, until=1600, product=6, cost=300, arrival=400, target=10, quantity=1)
        data = analyze([review(required=3,purchase=True,product=6,price=300,arrival=400,utility=800,purchase_target=10),auth,auth])
        self.assertEqual([i["issue"] for i in data["issues"]], ["repeated_support_authority_in_primary_window"])

    def test_late_buy_and_wrong_queue(self):
        auth = row("ap048_support_authority", started=0, until=1600, product=6, cost=300, arrival=400, target=10, quantity=1)
        queue = row("ap048_support_queue",started=0,product=7,cost=320,purchase=12)
        data = analyze([review(required=3,purchase=True,product=6,price=300,arrival=1500,utility=800,purchase_target=10),auth,queue])
        self.assertEqual(len(data["issues"]), 2)

    def test_missing_evidence_inconclusive(self):
        data = analyze(["no relevant rows"])
        self.assertFalse(data["evidence_complete"])
        self.assertEqual(data["issues"], [])


if __name__ == "__main__":
    unittest.main()
