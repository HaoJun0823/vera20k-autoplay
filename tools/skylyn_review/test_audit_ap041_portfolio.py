import json
import unittest
from audit_ap041_portfolio import analyze

def line(mark,row):
    return mark+" "+json.dumps(row)

class PortfolioAudit(unittest.TestCase):
    def review(self,reject=None,cost=2000):
        op=dict(goal="Foundation(Refinery)",product=42,first_cost=cost,reject=reject)
        return line("ap041_portfolio",dict(house=0,tick=0,free=2000,selected_index=0,
            selected=dict(goal=op["goal"],product=42),options=[op],working_income=False))

    def test_exact_first_action(self):
        result=analyze([self.review(),line("ap032_native_quote",dict(house=0,tick=5,type_id=42))])
        self.assertTrue(result["evidence_complete"])
        self.assertEqual(result["matching_quotes"],1)
        self.assertEqual(result["problems"],[])

    def test_rejected_or_unaffordable_project_not_valid(self):
        for review in [self.review("IncomeDeadlock"),self.review(cost=2001)]:
            self.assertEqual(analyze([review])["problems"][0]["issue"],"invalid_selection")

    def test_native_quote_cannot_use_other_product(self):
        result=analyze([self.review(), line("ap032_native_quote",dict(house=0,tick=10,type_id=98))])
        self.assertEqual(result["problems"][0]["issue"],"quote_not_selected")

    def test_no_review_not_a_pass(self):
        result=analyze([line("ap032_native_quote",dict(house=0,tick=5,type_id=42))])
        self.assertFalse(result["evidence_complete"])
        self.assertEqual(result["missing_review_quotes"],1)
