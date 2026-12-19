import json
import unittest
from audit_ap042_portfolio import analyze


def line(mark, obj):
    return mark + " " + json.dumps(obj)


def review(**updates):
    a = dict(goal="Refinery", root="Refinery", line="Building", product=1,
             intent="RestoreIncome", first_cost=500, chain_cost=700, reject=None)
    b = dict(goal="Survey", root="Survey", line="Infantry", product=2,
             intent="Information", first_cost=200, chain_cost=200, reject=None)
    return dict(dict(house=0, tick=10, free=1000, working_income=False,
                     tail_hold=100, forecast=0, aggregate_first_cost=700,
                     aggregate_chain_cost=900, options=[a, b], selected_indices=[0, 1]), **updates)


class TestAP042(unittest.TestCase):
    def run_review(self, **updates):
        return analyze([line("ap042_portfolio", review(**updates))])

    def test_two_independent_exact_quotes(self):
        r = analyze([line("ap042_portfolio", review()),
                     line("ap032_native_quote", dict(house=0, tick=11, goal="Refinery",
                                                      type_id=1, line="Building", cost=500)),
                     line("ap032_native_quote", dict(house=0, tick=12, goal="Survey",
                                                      type_id=2, line="Infantry", cost=200))])
        self.assertTrue(r["evidence_complete"])
        self.assertEqual(r["matching_quotes"], 2)
        self.assertEqual(r["issues"], [])

    def test_hold_and_one_income_stream(self):
        r = self.run_review(free=750)
        self.assertEqual({x["issue"] for x in r["issues"]},
                         {"overspent_current_cash", "overspent_chain_cash"})
        self.assertIn("phantom_income", [i["issue"] for i in self.run_review(forecast=50)["issues"]])

    def test_duplicate_line_or_root(self):
        r = review()
        r["options"][1].update(line="Building", root="Refinery")
        self.assertEqual({i["issue"] for i in analyze([line("ap042_portfolio", r)])["issues"]},
                         {"duplicate_line", "duplicate_root"})

    def test_native_quote_wrong_authority_or_price(self):
        a = dict(house=0, tick=11, goal="Other", type_id=1, line="Building", cost=500)
        b = dict(a, goal="Refinery", cost=501)
        r = analyze([line("ap042_portfolio", review()), line("ap032_native_quote", a),
                     line("ap032_native_quote", b)])
        self.assertEqual([i["issue"] for i in r["issues"]],
                         ["quote_not_selected", "quote_exceeds_selection"])

    def test_missing_review_and_no_quotes(self):
        self.assertFalse(analyze([])["evidence_complete"])
        self.assertFalse(self.run_review()["observed_purchases"])
        self.assertFalse(analyze([line("ap032_native_quote",
                                      dict(house=1, tick=2))])["evidence_complete"])

    def test_bad_selected_index(self):
        self.assertEqual(self.run_review(selected_indices=[4])["issues"][0]["issue"],
                         "invalid_selected_indices")
