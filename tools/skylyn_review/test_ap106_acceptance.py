import unittest

from tools.skylyn_review.ap106_acceptance import assess_rows


class AcceptanceTests(unittest.TestCase):
    def setUp(self):
        self.cases = [{"seed": s} for s in range(120)]

    def rows(self, wins=61):
        return {s: dict(outcome="won" if s < wins else "lost",
                        skylyn_candidate="AP-106", profile_verified=True,
                        ai_profile_observed="original", opening_matches=True,
                        profile_rules_hash="fixture") for s in range(120)}

    def test_61_is_first_passing_score(self):
        result = assess_rows(self.cases, self.rows())
        self.assertTrue(result["strength_threshold_met"])
        self.assertEqual(result["verified_wins"], 61)
        self.assertEqual(result["performance"], "NOT_ASSESSED")
        self.assertFalse(assess_rows(self.cases, self.rows(60))["strength_threshold_met"])

    def test_incomplete_even_with_61_wins(self):
        rows = self.rows()
        del rows[119]
        result = assess_rows(self.cases, rows)
        self.assertEqual(result["status"], "INCOMPLETE")
        self.assertFalse(result["strength_threshold_met"])

    def test_wrong_candidate_and_missing_opening_discount_wins(self):
        rows = self.rows()
        rows[0]["skylyn_candidate"] = "AP-105"
        rows[1]["opening_matches"] = False
        result = assess_rows(self.cases, rows)
        self.assertEqual(result["verified_wins"], 59)
        self.assertEqual(result["invalid_evidence_seeds"], [0, 1])

    def test_execution_error_keeps_review_blocked(self):
        rows = self.rows()
        rows[119]["outcome"] = "crash"
        result = assess_rows(self.cases, rows)
        self.assertEqual(result["status"], "RECEIPT_OR_EXECUTION_ERRORS")
        self.assertTrue(result["strength_threshold_met"])

    def test_explicit_candidate_is_required_and_verified_for_new_run(self):
        rows=self.rows()
        for row in rows.values():
            row["skylyn_candidate"]="AP-115"
        self.assertEqual(assess_rows(self.cases,rows)["verified_wins"],0)
        self.assertEqual(assess_rows(self.cases,rows,"AP-115")["verified_wins"],61)
        rows[0]["skylyn_candidate"]="AP-114"
        self.assertEqual(assess_rows(self.cases,rows,"AP-115")["verified_wins"],60)
        with self.assertRaises(ValueError):
            assess_rows(self.cases,rows,"latest")

    def test_timeout_and_wallclock_not_wins(self):
        rows = self.rows()
        rows[0]["outcome"] = "timeout"
        rows[1]["outcome"] = "wallclock"
        self.assertEqual(assess_rows(self.cases, rows)["verified_wins"], 59)


if __name__ == "__main__":
    unittest.main()
