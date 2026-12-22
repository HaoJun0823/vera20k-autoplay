import unittest
from tools.skylyn_review.ap116_break13 import SEEDS, assess_rows


class Break13Tests(unittest.TestCase):
    def rows(self):
        return {s: dict(outcome="lost", skylyn_candidate="AP-116",
                        profile_verified=True, ai_profile_observed="original",
                        opening_matches=True, profile_rules_hash="fixture",
                        seconds=5, tick=1000, tick_source="terminal") for s in SEEDS}

    def test_no_strength_gate_even_if_all_losses(self):
        outcome = assess_rows(self.rows(), "AP-116")
        self.assertEqual(outcome["status"], "READY_FOR_MANUAL_REVIEW")
        self.assertEqual(outcome["verified_cases"], 13)
        self.assertEqual(outcome["observed_ticks_per_second_median"], 200)
        self.assertEqual(outcome["strength_gate"], "NOT_APPLICABLE")
        self.assertEqual(outcome["performance_gate"], "NOT_ASSESSED")

    def test_missing_wrong_candidate_and_crash(self):
        rows = self.rows()
        del rows[SEEDS[0]]
        self.assertEqual(assess_rows(rows, "AP-116")["status"], "INCOMPLETE")
        rows[SEEDS[1]]["skylyn_candidate"] = "AP-115"
        rows[SEEDS[2]]["outcome"] = "crash"
        result = assess_rows(rows, "AP-116")
        self.assertEqual(result["status"], "RECEIPT_OR_EXECUTION_ERRORS")
        self.assertEqual(result["missing_seeds"], [SEEDS[0]])
        self.assertEqual(result["invalid_evidence_seeds"], [SEEDS[1]])
        self.assertEqual(result["execution_error_seeds"], [SEEDS[2]])
