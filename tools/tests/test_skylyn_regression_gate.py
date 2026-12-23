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

    def test_capital_continuity_trace_preserves_deadline_and_missing_schema(self):
        marker = "auto play: skylyn_capital_opportunity_continuity_metrics tick=0 schema=1\n"
        open_event = "auto play: skylyn_capital_opportunity_opened tick=20 target=7 until=100\n"
        paused = "auto play: skylyn_capital_opportunity_paused tick=30 target=7 reason=local_combat_unavailable until=100\n"
        resumed = "auto play: skylyn_capital_opportunity_resumed tick=40 target=7 until=100\n"
        ended = "auto play: skylyn_capital_opportunity_closed tick=100 target=7 reason=expired\n"
        self.assertIsNone(b.capital_continuity_diagnostics(open_event)["capital_opportunities_paused"])
        self.assertEqual(b.capital_continuity_diagnostics(marker)["capital_opportunities_paused"], 0)
        row = b.capital_continuity_diagnostics(marker + open_event + paused + paused + resumed + ended)
        self.assertEqual(row, {"capital_opportunities_paused": 1, "capital_opportunities_resumed": 1,
                               "capital_opportunity_continuity_trace_errors": 0})
        for invalid in (resumed, paused.replace("until=100", "until=101"),
                        ended.replace("tick=100", "tick=99")):
            with self.subTest(invalid=invalid):
                self.assertEqual(b.capital_continuity_diagnostics(marker + open_event + invalid)
                                 ["capital_opportunity_continuity_trace_errors"], 1)
        self.assertEqual(b.capital_continuity_diagnostics(marker + open_event + paused + ended +
                         resumed)["capital_opportunity_continuity_trace_errors"], 1)

    def test_continuity_candidate_requires_new_trace_without_changing_strength_gate(self):
        self.candidate = g.CONTINUITY_CANDIDATE
        old = "auto play: skylyn_capital_opportunity_metrics tick=0 schema=1\n"
        new = "auto play: skylyn_capital_opportunity_continuity_metrics tick=0 schema=1\n"
        for row in self.rows.values():
            row.update(skylyn_candidate=self.candidate, ferry_trace_errors=0)
            row.update(b.acquisition_diagnostics(old))
        result = self.evaluate()
        self.assertTrue(result["gate_pass"])
        self.assertTrue(result["capital_opportunity_evidence"]["required"])
        self.assertFalse(result["capital_opportunity_evidence"]["complete"])
        self.assertTrue(result["ferry_service_evidence"]["required"])
        for row in self.rows.values():
            row.update(b.acquisition_diagnostics(old + new))
        self.assertTrue(self.evaluate()["capital_opportunity_evidence"]["complete"])
        seed = next(iter(self.rows))
        self.rows[seed]["capital_opportunity_continuity_trace_errors"] = 1
        result = self.evaluate()
        self.assertTrue(result["gate_pass"])
        self.assertFalse(result["capital_opportunity_evidence"]["complete"])
        self.assertEqual(result["capital_opportunity_evidence"]["invalid_metrics"], [seed])

    @staticmethod
    def engineer_event(tick, event, *, proposed=10, house=1, ty=17, target=71,
                       mode="prepare", capital="true", attempt=None, product=None,
                       task=None, task_target=None, reason="none"):
        def fmt(v):
            return "None" if v is None else f"Some({v})"
        return (f"auto play: skylyn_engineer_delivery tick={tick} house={house} proposal={proposed} "
                f"type={ty} target={target} mode={mode} capital={capital} event={event} "
                f"attempt={fmt(attempt)} product={fmt(product)} task={fmt(task)} "
                f"task_target={fmt(task_target)} reason={reason}\n")

    @staticmethod
    def engineer_marker():
        return "auto play: skylyn_engineer_delivery_metrics tick=0 house=1 schema=1\n"

    def test_engineer_delivery_exact_lineage_separates_field_task_ferry_and_ownership(self):
        ev = self.engineer_event
        text = self.engineer_marker() + ev(10, "proposed") + ev(10, "admitted", attempt=2)
        text += ev(11, "bound", attempt=2, product=42)
        text += ev(15, "target_owned", attempt=2, product=42)
        # Target owned before delivery is still just a world fact, not causal.
        row = b.engineer_delivery_diagnostics(text)
        self.assertEqual(row["engineer_target_owned_observed"], 1)
        self.assertEqual(row["engineer_field_delivered"], 0)
        text += ev(20, "delivered", attempt=2, product=42)
        text += ev(21, "task_observed", attempt=2, product=42, task=8, task_target=72)
        text += ev(30, "task_observed", attempt=2, product=42, task=9, task_target=71)
        text += ev(80, "closed", attempt=2, product=42, reason="actor_unavailable")
        text += (
            "auto play: rc12_r11_capture_queued tick=9 actor=42 role=engineer target=71\n"
            "auto play: rc12_r11_capture_queued tick=32 actor=99 role=engineer target=71\n"
            "auto play: rc12_r11_capture_queued tick=32 actor=42 role=engineer target=72\n"
            "auto play: rc12_r11_capture_queued tick=85 actor=42 role=engineer target=71\n"
            "auto play: skylyn_ferry_service tick=35 house=2 trip=1 carrier=4 target=71 event=landed actor=Some(42) reason=connected\n"
        )
        row = b.engineer_delivery_diagnostics(text)
        self.assertEqual([row[k] for k in ("engineer_target_proposals", "engineer_native_admitted",
            "engineer_native_bound", "engineer_field_delivered", "engineer_same_target_task",
            "engineer_other_target_task", "engineer_target_owned_observed",
            "engineer_same_target_capture_queued", "engineer_same_target_ferry_landed",
            "engineer_delivery_trace_errors")], [1,1,1,1,1,1,1,0,0,0])
        text += (
            "auto play: rc12_r11_capture_queued tick=40 actor=42 role=engineer target=71\n"
            "auto play: skylyn_ferry_service tick=35 house=1 trip=1 carrier=4 target=71 event=landed actor=Some(42) reason=connected\n"
            "auto play: skylyn_ferry_service tick=38 house=1 trip=1 carrier=4 target=71 event=capture_handoff actor=Some(42) reason=native\n"
        )
        row = b.engineer_delivery_diagnostics(text)
        self.assertEqual([row[k] for k in ("capital_preparation_exact_bound",
            "capital_preparation_field_delivered", "capital_preparation_same_target_task",
            "engineer_same_target_ferry_landed", "capital_preparation_ferry_handoff",
            "capital_preparation_capture_queued", "capital_preparation_target_owned_observed")], [1]*7)
        case, = row["engineer_delivery_cases"]
        self.assertEqual([case[k] for k in ("proposal_tick","attempt","product","bound_tick",
            "delivered_tick","first_same_target_landing_tick","first_same_target_ferry_handoff_tick",
            "first_same_target_capture_queued_tick","target_owned_tick","closed_tick")],
            [10,2,42,11,20,35,38,40,15,80])
        self.assertEqual(case["tasks"], [{"task":8,"target":72,"tick":21},
                                          {"task":9,"target":71,"tick":30}])

    def test_engineer_delivery_unknown_refused_censored_and_missing(self):
        ev = self.engineer_event
        self.assertIsNone(b.engineer_delivery_diagnostics("")["engineer_native_bound"])
        self.assertEqual(b.engineer_delivery_diagnostics(self.engineer_marker())["engineer_native_bound"], 0)
        text = self.engineer_marker() + ev(10, "proposed") + ev(10, "closed", reason="admission_deferred")
        for t, a, reason in [(20,3,"dispatch_refused"),(30,4,"applied_unbound"),(40,5,"receipt_unobserved")]:
            text += ev(t,"proposed",proposed=t) + ev(t,"admitted",proposed=t,attempt=a)
            text += ev(t+1,"closed",proposed=t,attempt=a,reason=reason)
        text += ev(50,"proposed",proposed=50)
        row = b.engineer_delivery_diagnostics(text)
        self.assertEqual([row[k] for k in ("engineer_target_proposals","engineer_native_admitted",
            "engineer_native_bound","engineer_admission_not_queued","engineer_dispatch_refused",
            "engineer_applied_unbound","engineer_receipt_unobserved","engineer_closed_before_delivery",
            "engineer_open_before_delivery","engineer_delivery_trace_errors")],[5,3,0,1,1,1,1,4,1,0])

    def test_engineer_delivery_invalid_identity_and_transition_do_not_publish_zero(self):
        ev = self.engineer_event
        proposed = self.engineer_marker() + ev(10,"proposed")
        admitted = proposed + ev(10,"admitted",attempt=2)
        bound = admitted + ev(11,"bound",attempt=2,product=42)
        for text in (proposed + ev(11,"bound",attempt=2,product=42),
                     admitted + ev(11,"bound",attempt=3,product=42),
                     bound + ev(12,"delivered",attempt=2,product=43),
                     bound + ev(12,"task_observed",attempt=2,product=42,task=9,task_target=71),
                     bound + ev(12,"closed",attempt=2,product=42,reason="actor_scope")
                         + ev(13,"delivered",attempt=2,product=42),
                     bound + ev(20,"proposed",proposed=20) + ev(20,"admitted",proposed=20,attempt=2),
                     bound + self.engineer_marker(),
                     ev(10,"proposed")):
            with self.subTest(trace=text):
                row = b.engineer_delivery_diagnostics(text)
                self.assertGreater(row["engineer_delivery_trace_errors"], 0)
                self.assertIsNone(row["engineer_native_bound"])

    def test_delivery_candidate_requires_exact_trace_and_prior_protocols(self):
        self.candidate = g.DELIVERY_CANDIDATE
        old = ("auto play: skylyn_capital_preparation_metrics tick=0 schema=1\n"
               "auto play: skylyn_capital_opportunity_metrics tick=0 schema=1\n"
               "auto play: skylyn_capital_opportunity_continuity_metrics tick=0 schema=1\n")
        for row in self.rows.values():
            row.update(skylyn_candidate=self.candidate, ferry_trace_errors=0)
            row.update(b.acquisition_diagnostics(old))
        result = self.evaluate()
        self.assertTrue(result["gate_pass"])
        self.assertTrue(result["capital_delivery_evidence"]["required"])
        self.assertFalse(result["capital_delivery_evidence"]["complete"])
        self.assertTrue(result["capital_opportunity_evidence"]["complete"])
        self.assertTrue(result["ferry_service_evidence"]["required"])
        for row in self.rows.values():
            row.update(b.acquisition_diagnostics(old + self.engineer_marker()))
        self.assertTrue(self.evaluate()["capital_delivery_evidence"]["complete"])
        seed = next(iter(self.rows))
        self.rows[seed]["capital_preparation_proposed"] = 1
        result = self.evaluate()
        self.assertTrue(result["gate_pass"])
        self.assertFalse(result["capital_delivery_evidence"]["complete"])
        self.assertEqual(result["capital_delivery_evidence"]["invalid_metrics"], [seed])
        self.rows[seed]["capital_preparation_proposed"] = 0
        self.rows[seed]["capital_opportunities_resumed"] = None
        self.assertFalse(self.evaluate()["capital_opportunity_evidence"]["complete"])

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
