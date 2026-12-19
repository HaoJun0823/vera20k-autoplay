import json
import unittest

from audit_ap050_joint import analyze, income, support


def income_row():
    return {"tick": 10, "house": 0, "plans": {"1": [7], "2": [8]}, "choices": [
        {"site": 1, "actor": 7, "target": 20, "score": 100, "travel": 5, "horizon": 90},
        {"site": 2, "actor": 8, "target": 21, "score": 99, "travel": 0, "horizon": 30}]}


def support_row():
    return {"tick": 10, "house": 0, "reserved": [7, 8, 10, 11], "cap": 12, "used": 2,
            "choices": [
                {"site": 40, "actor": 12, "target": 90, "pressure": 35, "score": 5, "travel": 0, "horizon": 90},
                {"site": 41, "actor": 13, "target": 90, "pressure": 20, "score": 5, "travel": 10, "horizon": 90}],
            "contacts": [{"site": site, "target": 90, "hp": 100, "responding90": rate,
                          "exposed": 50, "horizon": 90, "residual": 25}
                         for site, rate in [(40, 20), (41, 10)]],
            "plans": [{"site": site, "parent": parent, "primary": [primary], "protected": [primary],
                       "stock": [actor], "required": 1, "paid": False, "purchase": False,
                       "started": 0, "until": 100}
                      for site, parent, primary, actor in [(40, "Capture(40)", 10, 12), (41, "Attack(41)", 11, 13)]]}


class JointTests(unittest.TestCase):
    def test_valid_shared_contact(self):
        self.assertEqual(support(support_row())[0], [])
        self.assertEqual(income(income_row())[0], [])

    def test_no_duplicate_guard_or_enemy(self):
        r = income_row()
        r["choices"][1]["actor"] = 7
        r["choices"][1]["target"] = 20
        self.assertIn("duplicate_income_assignment", income(r)[0])

    def test_reject_late_arrival(self):
        r = support_row()
        r["choices"][0]["travel"] = 90
        self.assertIn("late_or_unwitnessed_support_choice", support(r)[0])
        r = income_row()
        r["choices"][0]["travel"] = 90
        self.assertIn("late_or_valueless_income_offer", income(r)[0])

    def test_reject_double_counted_hp(self):
        r = support_row()
        r["choices"][0]["pressure"] = 70
        self.assertIn("double_counted_contact_damage", support(r)[0])

    def test_reject_spending_for_capture(self):
        r = support_row()
        r["plans"][0].update(purchase=True, required=2)
        self.assertIn("unauthorized_specialist_purchase", support(r)[0])

    def test_reject_primary_escort_overlap(self):
        r = support_row()
        r["plans"][1]["stock"] = [10]
        self.assertIn("shared_or_reserved_support_actor", support(r)[0])

    def test_missing_is_inconclusive_and_cross_epoch(self):
        i, s = income_row(), support_row()
        self.assertFalse(analyze(["ap050_income_joint " + json.dumps(i)])["evidence_complete"])
        s["plans"][0]["stock"] = [7]
        s["choices"][0]["actor"] = 7
        report = analyze(["ap050_income_joint " + json.dumps(i), "ap050_support_joint " + json.dumps(s)])
        self.assertTrue(report["evidence_complete"])
        self.assertIn("income_support_overlap", {v["issue"] for v in report["issues"]})
        s["tick"] = 11
        report = analyze(["ap050_income_joint " + json.dumps(i), "ap050_support_joint " + json.dumps(s)])
        self.assertNotIn("income_support_overlap", {v["issue"] for v in report["issues"]})


if __name__ == "__main__":
    unittest.main()
