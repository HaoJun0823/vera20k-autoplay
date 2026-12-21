import json
import unittest
from audit_ap098_mix import summarize


def line(marker, **fields):
    return "auto play: " + marker + " " + json.dumps({"tick": 100, "house": 1, **fields})


class MixAudit(unittest.TestCase):
    def test_empty(self):
        self.assertEqual(summarize([])["status"], "not_recorded")

    def test_valid_reserve(self):
        r = summarize([line("ap098_reserve_mix", stock=3, soft=500, hard=200, foot=2, mobile=1,
                            infantry_pressure=0, armor_pressure=3,
                            quotes=[dict(type=2, soft=0, hard=350, bonus=450, score=1350)])])
        self.assertEqual(r["counts"]["complement_quotes"], 1)
        self.assertEqual(r["native_delivery"], "not_inferred")

    def test_invalid_coverage(self):
        r = summarize([line("ap098_reserve_mix", stock=1, soft=401, hard=0, foot=1, mobile=1,
                            infantry_pressure=0, armor_pressure=4, quotes=[])])
        self.assertEqual(r["invalid_rows"], 1)

    def test_cohort_accept_and_reject(self):
        common = dict(members=2, ordinary_balance=30, mixed_balance=200)
        r = summarize([line("ap098_cohort_mix", **common, accepted_quote=True, candidate_score=10, retained_score=10),
                       line("ap098_cohort_mix", **common, accepted_quote=False, candidate_score=5, retained_score=10)])
        self.assertEqual(r["counts"]["accepted_cohort_quotes"], 1)
        self.assertEqual(r["counts"]["cohort_comparisons"], 2)

    def test_invalid_accepted_quote(self):
        r = summarize([line("ap098_cohort_mix", members=2, ordinary_balance=30, mixed_balance=200,
                            accepted_quote=True, candidate_score=10, retained_score=20)])
        self.assertEqual(r["status"], "invalid")
