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
        for seed,row in self.rows.items():
            reference = self.reference["smoke"][str(seed)]
            row["tick"] = min(reference["tick"], self.reference["screen_tick_limit"])
            if reference["tick"] > self.reference["screen_tick_limit"]:
                row["outcome"] = "timeout"

    def evaluate(self):
        return g.evaluate(self.rows, self.reference, self.candidate)

    def test_frozen_baseline_and_relaxed_floor(self):
        self.assertEqual(b.sha(b.DEFAULT_MANIFEST), self.reference["manifest_sha256"])
        self.assertEqual(self.evaluate()["reference_outcomes"], {"won": 18, "lost": 5, "timeout": 1})
        self.assertEqual(self.evaluate()["tick_limit"], 100000)
        self.assertEqual(self.evaluate()["reference_dev_win_median_ticks"], 59280)
        self.assertEqual(self.evaluate()["median_common_win_tick_delta"], 0)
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

    def test_shortened_runner_config_is_separate_from_full_dev(self):
        self.assertEqual(b.run_config(b.CONFIG, "smoke", 100000)["ticks"], 100000)
        self.assertEqual(b.run_config(b.CONFIG, "dev", None)["ticks"], 200000)
        with self.assertRaises(ValueError):
            b.run_config(b.CONFIG, "dev", 100000)
        with self.assertRaises(ValueError):
            b.run_config(b.CONFIG, "smoke", -1)

    def test_semantic_and_legacy_stamps_and_mixed_rejection(self):
        new = f"auto play: skylyn_revision tick=0 candidate={self.candidate} parent=skylyn-native-organization contract=1\n"
        old = "auto play: skylyn_revision tick=0 candidate=AP-022 parent=AP-021 contract=1\n"
        self.assertEqual(b.skylyn_diagnostics(new)["skylyn_candidate"], self.candidate)
        self.assertEqual(b.skylyn_diagnostics(old)["skylyn_candidate"], "AP-022")
        self.assertIsNone(b.skylyn_diagnostics(new + old)["skylyn_candidate"])
        self.assertIsNone(b.skylyn_diagnostics(new + new.replace(self.candidate, "broken"))["skylyn_candidate"])

    def test_reconciled_candidate_requires_both_observations_even_with_zero_events(self):
        self.candidate = g.RECONCILED_CANDIDATE
        marker = "auto play: skylyn_capital_opportunity_metrics tick=0 schema=1\n"
        zero_metrics = b.acquisition_diagnostics(marker)
        for row in self.rows.values():
            row.update(skylyn_candidate=self.candidate, ferry_trace_errors=0)
            row.update(zero_metrics)
        result = self.evaluate()
        self.assertTrue(result["complete_valid_smoke"])
        self.assertTrue(result["ferry_service_evidence"]["required"])
        self.assertTrue(result["capital_opportunity_evidence"]["required"])
        self.assertTrue(result["ferry_service_evidence"]["complete"])
        self.assertTrue(result["capital_opportunity_evidence"]["complete"])
        self.assertEqual(result["acquisition"]["capital_opportunities_opened"]["total"], 0)
        seed = next(iter(self.rows))
        self.rows[seed]["capital_opportunities_opened"] = None
        result = self.evaluate()
        self.assertTrue(result["gate_pass"])
        self.assertFalse(result["capital_opportunity_evidence"]["complete"])
        self.assertEqual(result["capital_opportunity_evidence"]["unmeasured"], [seed])
        self.rows[seed]["capital_opportunities_opened"] = -1
        self.rows[seed]["ferry_trace_errors"] = 1
        result = self.evaluate()
        self.assertFalse(result["capital_opportunity_evidence"]["complete"])
        self.assertEqual(result["capital_opportunity_evidence"]["invalid_metrics"], [seed])
        self.assertFalse(result["ferry_service_evidence"]["complete"])

    def test_opportunity_diagnostics_keep_open_and_effect_distinct(self):
        marker = "auto play: skylyn_capital_opportunity_metrics tick=0 schema=1\n"
        self.assertIsNone(b.acquisition_diagnostics("")["capital_opportunities_opened"])
        self.assertEqual(b.acquisition_diagnostics(marker)["capital_opportunities_opened"], 0)
        text = marker + (
            "auto play: skylyn_capital_opportunity_opened tick=20 target=7 until=100\n"
            "auto play: skylyn_capital_opportunity_opened tick=20 target=7 until=100\n"
            "auto play: skylyn_capital_opportunity_opened tick=30 target=8 until=110\n"
            "auto play: skylyn_capital_opportunity_closed tick=100 target=7 reason=expired\n"
            "auto play: skylyn_capital_opportunity_closed tick=90 target=8 reason=owned\n"
            "auto play: ap011_enemy_capital_owned tick=90 target=8 type=YARD\n"
            "auto play: skylyn_capital_breach_superseded tick=60 target=8\n"
            "auto play: skylyn_capital_ferry_progress tick=70 target=8 progress=68\n"
            "auto play: skylyn_capital_ferry_progress tick=71 target=8 progress=68\n")
        d=b.acquisition_diagnostics(text)
        self.assertEqual([d[k] for k in ("capital_opportunities_opened","capital_opportunities_closed",
            "capital_opportunities_expired","capital_opportunity_targets_later_owned",
            "capital_breach_superseded","capital_ferry_progress_events")],[2,2,1,1,1,1])

    def test_acquisition_effects_not_request_counts(self):
        self.assertIsNone(b.acquisition_diagnostics("")["asset_hostile_owned"])
        text = ("auto play: asset_control_metrics tick=1 schema=1\n"
                "auto play: skylyn_capital_preparation_metrics tick=1 schema=1\n"
                "auto play: skylyn_capital_preparation_proposed tick=20 target=7 type=ENGINEER window=900\n"
                "auto play: skylyn_capital_preparation_proposed tick=40 target=8 type=ENGINEER window=900\n"
                "auto play: stable_u19_engineer_receipt tick=45 type=#17 proposal=20 observed=true\n"
                "auto play: asset_control_confirmed tick=10 target=8 type=GATECH from_nonhostile=false income=false\n"
                "auto play: ap011_enemy_capital_owned tick=10 target=8 type=GATECH\n"
                "auto play: asset_control_confirmed tick=90 target=7 type=GAWEAP from_nonhostile=false income=false\n"
                "auto play: ap011_enemy_capital_owned tick=90 target=7 type=GAWEAP\n"
                "auto play: ap011_enemy_capital_owned tick=100 target=7 type=GAWEAP\n")
        row = b.acquisition_diagnostics(text)
        self.assertEqual(row["asset_hostile_owned"], 2)
        self.assertEqual(row["asset_hostile_capital_owned"], 2)
        self.assertEqual(row["capital_preparation_proposed"], 2)
        self.assertEqual(row["capital_preparation_production_observed"], 1)
        self.assertEqual(row["capital_preparation_production_unobserved"], 1)
        self.assertEqual(row["capital_preparation_targets_later_owned"], 1)
        self.assertEqual(b.acquisition_diagnostics("auto play: asset_control_metrics tick=1 schema=1")["asset_hostile_capital_owned"], 0)
        self.assertIsNone(b.acquisition_diagnostics("auto play: asset_control_metrics tick=1 schema=1")["capital_preparation_proposed"])


    def test_coordination_counts_require_schema_and_observed_effect(self):
        events = ("auto play: skylyn_capital_pair_proposed tick=20 actor=5 target=7\n"
                  "auto play: skylyn_capital_pair_proposed tick=20 actor=6 target=8\n"
                  "auto play: skylyn_capital_pair_proposed tick=20 actor=5 target=7\n"
                  "auto play: skylyn_capital_screen_handoff tick=30 from=7 to=8 front=2 rear=1 step=1\n"
                  "auto play: skylyn_capital_screen_handoff tick=90 from=8 to=9 front=1 rear=0 step=2\n"
                  "auto play: ap011_enemy_capital_owned tick=10 target=9 type=GATECH\n"
                  "auto play: ap011_enemy_capital_owned tick=25 target=7 type=GAWEAP\n"
                  "auto play: ap011_enemy_capital_owned tick=80 target=8 type=GAPILE\n")
        self.assertIsNone(b.acquisition_diagnostics(events)["capital_pair_proposals"])
        row = b.acquisition_diagnostics(
            "auto play: skylyn_capital_coordination_metrics tick=1 schema=1\n" + events)
        self.assertEqual(row["capital_pair_proposals"], 2)
        self.assertEqual(row["capital_pair_distinct_targets"], 2)
        self.assertEqual(row["capital_pair_targets_later_owned"], 2)
        self.assertEqual(row["capital_screen_handoffs"], 2)
        self.assertEqual(row["capital_screen_targets_later_owned"], 1)

    def test_capital_exploitation_distinguishes_candidates_holders_and_delivery(self):
        events = (
            "auto play: skylyn_capital_capability_candidate tick=20 type=3 lab=true foreign_factory=false\n"
            "auto play: skylyn_capital_capability_candidate tick=21 type=4 lab=false foreign_factory=true\n"
            "auto play: skylyn_capital_purchase_bound tick=30 proposed=20 type=3 product=76 attempt=1\n"
            "auto play: skylyn_capital_purchase_bound tick=30 proposed=20 type=3 product=76 attempt=1\n"
            "auto play: skylyn_capital_purchase_bound tick=31 proposed=21 type=5 product=77 attempt=2\n"
            "auto play: skylyn_capital_purchase_bound tick=32 proposed=22 type=4 product=78 attempt=3\n"
            "auto play: skylyn_capital_factory_release tick=80 actor=76 factory=7 link_since=60\n"
            "auto play: skylyn_capital_factory_release tick=81 actor=76 factory=7 link_since=60\n"
            "auto play: skylyn_capital_factory_release tick=90 actor=77 factory=7 link_since=70\n"
            "auto play: skylyn_capital_front_proposed tick=20 producer=7 target=9 type=3 switching=false\n"
            "auto play: skylyn_capital_front_proposed tick=22 producer=7 target=9 type=3 switching=true\n"
            "auto play: skylyn_capital_front_handoff tick=80 actor=76 producer=7 target=9\n"
        )
        self.assertIsNone(b.acquisition_diagnostics(events)["capital_factory_releases"])
        marker = "auto play: skylyn_capital_exploitation_metrics tick=1 schema=1\n"
        row = b.acquisition_diagnostics(marker + events)
        self.assertEqual(row["capital_capability_candidates"], 2)
        self.assertEqual(row["capital_capability_products_bound"], 1)
        self.assertEqual(row["capital_factory_releases"], 2)
        self.assertEqual(row["capital_factories_used"], 1)
        self.assertEqual(row["capital_front_proposals"], 2)
        self.assertEqual(row["capital_front_handoffs"], 1)
        self.assertEqual(b.acquisition_diagnostics(marker)["capital_front_handoffs"], 0)

    def test_daily_case_review_is_descriptive_not_an_extra_gate(self):
        seed = next(iter(self.rows))
        self.rows[seed].update(asset_hostile_capital_owned=1,
            capital_capability_products_bound=0, capital_factory_releases=0,
            capital_front_handoffs=0, capital_front_proposals=2)
        result = self.evaluate()
        self.assertTrue(result["gate_pass"])
        row = next(c for c in result["case_review"] if c["seed"] == seed)
        self.assertIn("capital_owned_no_measured_exploitation_events", row["review_tags"])
        self.assertIn("front_proposal_without_observed_handoff", row["review_tags"])
        self.assertEqual(row["acquisition"]["capital_front_proposals"], 2)
        self.rows[seed]["asset_hostile_capital_owned"] = None
        self.rows[seed]["capital_factory_releases"] = None
        row = next(c for c in self.evaluate()["case_review"] if c["seed"] == seed)
        self.assertIn("capital_ownership_unmeasured", row["review_tags"])
        self.assertNotIn("no_observed_hostile_capital_ownership", row["review_tags"])
        self.assertIsNone(row["acquisition"]["capital_factory_releases"])
        self.rows[seed]["outcome"] = "wallclock"
        result = self.evaluate()
        self.assertFalse(result["gate_pass"])
        self.assertEqual(result["invalid_case_review"][0]["outcome"], "wallclock")
