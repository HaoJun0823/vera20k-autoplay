import json
import unittest
from audit_ap069_liveness import analyze


def sample(tick, **overrides):
    row = dict(tick=tick, house=0, goal="Attack(943)", decision=[24, 1, 0],
               threshold=4, usable=1, pending=0, external=0, unallocated=0,
               uncovered=3, policy_max_new=1, free=15000,
               allowance=None, status="PortfolioDeferred")
    row.update(overrides)
    return "auto play: ap069_supply " + json.dumps(row)


class Liveness(unittest.TestCase):
    def test_persistent_actual_gap_across_revisions(self):
        a = analyze([sample(6555), sample(7155, decision=[24, 2, 0]),
                     sample(7755), sample(8355, status="Proposed", allowance=[1, 100])])
        self.assertEqual(a["issues"], [])
        episode = a["prolonged_gap_candidates"][0]
        self.assertEqual((episode["first"], episode["last"]), (6555, 7755))
        self.assertEqual(len(episode["revisions"]), 2)

    def test_lack_of_instrumentation_is_not_success(self):
        self.assertFalse(analyze(["auto play: ap068_snapshot {}"])["instrumented"])

    def test_pending_stock_and_distinct_houses_are_not_stoppage(self):
        a = analyze([sample(100), sample(700, pending=3, uncovered=0, status="PendingOrRecovery"),
                     sample(1300, house=1), sample(1900, house=1)], 0)
        self.assertEqual(a["prolonged_gap_candidates"], [])
        self.assertEqual(a["issues"], [])
        self.assertEqual(a["counts"]["supply_samples"], 2)

    def test_gap_discontinuity(self):
        a = analyze([sample(100), sample(1300), sample(1900)])
        self.assertEqual(a["prolonged_gap_candidates"], [])

    def test_stock_only_is_not_purchase_failure(self):
        a = analyze([sample(t, policy_max_new=0, status="PolicyStockOnly") for t in (100, 700, 1300)])
        self.assertEqual(a["prolonged_gap_candidates"], [])

    def test_inconsistent_coverage_and_unauthorized_proposal(self):
        a = analyze([sample(100, uncovered=2), sample(200, policy_max_new=0, status="Proposed")])
        self.assertEqual({r["issue"] for r in a["issues"]},
                         {"coverage_mismatch", "proposal_without_reported_gap_or_permission"})


if __name__ == "__main__":
    unittest.main()
