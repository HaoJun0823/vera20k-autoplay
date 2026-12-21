import json
import unittest
from audit_ap099_investment import summarize


def line(marker, **fields):
    return "auto play: " + marker + " " + json.dumps({"tick": 600, "house": 1, **fields})


class InvestmentAudit(unittest.TestCase):
    def capacity(self, owned=1, work=(600, 570, 8), income=1000):
        return line("ap099_capacity", infantry_owned=1, vehicle_owned=owned,
                    infantry_work=[600, 0, 0], vehicle_work=list(work),
                    infantry_offer=False, vehicle_offer=True, income=income)

    def test_empty(self):
        self.assertEqual(summarize([])["status"], "not_recorded")

    def test_capacity_offer(self):
        self.assertEqual(summarize([self.capacity()])["counts"]["vehicle_offers"], 1)

    def test_invalid_capacity(self):
        rows = [self.capacity(owned=2), self.capacity(work=(600, 300, 8)),
                self.capacity(income=None)]
        self.assertEqual(summarize(rows)["invalid_rows"], 3)

    def test_branch_proposal_not_installation(self):
        r = summarize([line("ap099_branch_offer", asset=8, air=False, threat=True, free=3000, quotes=[4]),
                       line("ap099_branch_queue", asset=8, air=False, type=4, price=500, purchase=2),
                       line("ap099_branch_fallback", asset=8, air=False, type=4, attempt=4)])
        self.assertEqual(r["counts"]["queue_proposals"], 1)
        self.assertEqual(r["counts"]["paid_fallbacks"], 1)
        self.assertEqual(r["installed_coverage"], "not_inferred")

    def test_invalid_branch_offer(self):
        self.assertEqual(summarize([line("ap099_branch_offer", asset=8, air=True, threat=True,
                                         free=1200, quotes=[4])])["invalid_rows"], 1)
