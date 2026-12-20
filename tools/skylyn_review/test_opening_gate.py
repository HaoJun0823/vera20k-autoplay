import json
import unittest
from opening_gate import observe


def trace(label, tick, **fields):
    return f"auto play: {label} " + json.dumps(dict(tick=tick, house=0, **fields))


def base():
    return [
        "auto play: skylyn_revision tick=0 candidate=AP-043 parent=AP-042 contract=5",
        "auto play: p3_yard_deploy_observed tick=27 maker=12 yard=13",
        trace("ap035_opening_review", 27, foundations=[{"goal": "Foundation(Refinery)", "max_new": 1}]),
        trace("ap042_portfolio", 27, options=[], selected_indices=[], working_income=False),
        trace("ap044_income_snapshot", 27, miners=0, refineries=0, spent=0),
        trace("ap034_snapshot", 27, miners=0, refineries=0, spent=0, earned=10000),
        trace("ap042_portfolio", 4000, options=[], selected_indices=[], working_income=False),
    ]


class OpeningGate(unittest.TestCase):
    def test_no_quote_is_not_combat_failure(self):
        g = observe(base(), "20000", outcome="lost", candidate="AP-043")
        self.assertEqual(g.phase, "FAIL_QUOTE")
        self.assertEqual(g.max_spent, 0)
        self.assertEqual(g.yard_tick, 27)

    def test_candidate_mismatch_is_inconclusive(self):
        self.assertEqual(observe(base(), "s", candidate="AP-051").phase, "INCONCLUSIVE")

    def test_truncated_match_not_pass(self):
        self.assertEqual(observe(base()[:-1], "s").phase, "INCONCLUSIVE")

    def test_late_income_does_not_pass(self):
        later = [trace("ap044_income_snapshot", 5000, miners=1, refineries=1, spent=2000),
                 trace("ap042_portfolio", 5100, options=[{}], selected_indices=[0], working_income=True)]
        self.assertEqual(observe(base() + later, "s").phase, "FAIL_QUOTE")

    def test_foundation_stock_then_working(self):
        good = [trace("ap042_portfolio", 50, options=[{}], selected_indices=[0], working_income=False),
                trace("ap031_l1_decision", 50, detail={"allowance": {}}),
                trace("ap044_income_snapshot", 400, miners=1, refineries=1, spent=2000),
                trace("ap042_portfolio", 550, options=[], selected_indices=[], working_income=True)]
        self.assertEqual(observe(base() + good, "s").phase, "PASS")

    def test_stock_not_income(self):
        good = [trace("ap042_portfolio", 50, options=[{}], selected_indices=[0], working_income=False),
                trace("ap031_l1_decision", 50, detail={"allowance": {}}),
                trace("ap044_income_snapshot", 400, miners=1, refineries=1, spent=2000)]
        self.assertEqual(observe(base() + good, "s").phase, "FAIL_WORKING_INCOME")

    def test_no_spend_after_authority(self):
        good = [trace("ap042_portfolio", 50, options=[{}], selected_indices=[0], working_income=False),
                trace("ap031_l1_decision", 50, detail={"allowance": {}})]
        self.assertEqual(observe(base() + good, "s").phase, "FAIL_EXECUTION")

    def test_invalid_selection_not_authority(self):
        bad = [trace("ap042_portfolio", 50, options=[{}], selected_indices=[2], working_income=False)]
        self.assertEqual(observe(base() + bad, "s").phase, "FAIL_SELECTION")

    def test_alternate_income(self):
        good = [trace("ap034_snapshot", 300, miners=0, refineries=0, spent=0, earned=11000),
                trace("ap042_portfolio", 310, options=[], selected_indices=[], working_income=True)]
        self.assertEqual(observe(base() + good, "s").phase, "PASS")

    def test_mixed_candidate_is_inconclusive(self):
        other = "auto play: skylyn_revision tick=30 candidate=AP-051 parent=AP-050 contract=5"
        self.assertEqual(observe(base() + [other], "s").phase, "INCONCLUSIVE")

    def test_quote_reason_aggregation(self):
        native = trace("ap051_bootstrap_quote", 27, stage="GraphQuote", reason="Prerequisites;eligibility=No")
        g = observe(base() + [native], "s")
        self.assertEqual(g.bootstrap_quotes, {"GraphQuote:Prerequisites": 1})
        self.assertEqual(g.phase, "FAIL_QUOTE")

    def test_malformed_not_pass(self):
        self.assertEqual(observe(base() + ['ap044_income_snapshot {"tick":30,"house":0}'], "s").phase, "INCONCLUSIVE")


if __name__ == "__main__":
    unittest.main()
