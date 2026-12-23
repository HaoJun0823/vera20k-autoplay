import json
import unittest

from tools import autoplay_benchmark as b
from tools import skylyn_regression_gate as g


class GateTests(unittest.TestCase):
    candidate = "skylyn-native-capital-acquisition"

    def setUp(self):
        self.reference = json.loads(g.REFERENCE.read_text(encoding="utf-8"))
        self.rows = {int(s): dict(v, opening_matches=True, profile_verified=True,
                                 tick_source="terminal", tick=2000, seconds=20.0,
                                 skylyn_candidate=self.candidate)
                     for s, v in self.reference["smoke"].items()}
        for row in self.rows.values():
            if row["outcome"] == "timeout":
                row["tick"] = b.CONFIG["ticks"]

    def evaluate(self):
        return g.evaluate(self.rows, self.reference, self.candidate)

    def test_frozen_baseline_and_relaxed_floor(self):
        self.assertEqual(b.sha(b.DEFAULT_MANIFEST), self.reference["manifest_sha256"])
        self.assertEqual(self.evaluate()["reference_outcomes"], {"won": 18, "lost": 5, "timeout": 1})
        wins = [s for s, r in self.rows.items() if r["outcome"] == "won"]
        for s in wins[:2]:
            self.rows[s]["outcome"] = "lost"
        self.assertTrue(self.evaluate()["gate_pass"])
        self.rows[wins[2]]["outcome"] = "lost"
        self.assertFalse(self.evaluate()["gate_pass"])

    def test_missing_wrong_profile_candidate_and_wallclock_fail(self):
        seed, row = next(iter(self.rows.items()))
        original = row.copy()
        for key, value in (("outcome", "wallclock"), ("profile_verified", False),
                           ("skylyn_candidate", "AP-022"), ("opening_matches", False)):
            self.rows[seed] = dict(original, **{key: value})
            self.assertFalse(self.evaluate()["gate_pass"])
        del self.rows[seed]
        self.assertFalse(self.evaluate()["gate_pass"])

    def test_semantic_and_legacy_stamps_and_mixed_rejection(self):
        new = f"auto play: skylyn_revision tick=0 candidate={self.candidate} parent=skylyn-native-organization contract=1\n"
        old = "auto play: skylyn_revision tick=0 candidate=AP-022 parent=AP-021 contract=1\n"
        self.assertEqual(b.skylyn_diagnostics(new)["skylyn_candidate"], self.candidate)
        self.assertEqual(b.skylyn_diagnostics(old)["skylyn_candidate"], "AP-022")
        self.assertIsNone(b.skylyn_diagnostics(new + old)["skylyn_candidate"])
