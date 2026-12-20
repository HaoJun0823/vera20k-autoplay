import json
import unittest
from review_functional import review

class FunctionalReview(unittest.TestCase):
    def test_prior_is_separate_from_income_and_order_receipts(self):
        def row(name,**r): return "auto play: "+name+" "+json.dumps({"house":0,**r})
        log="\n".join([
            "Match seed: 0x5",
            row("ap035_asset_review",tick=2,options=[{"id":17,"authored":True,"access":"conditional_ground"}],selected=["Capture(17)"]),
            row("ap044_income_snapshot",tick=50,gained=[17],owned=[17]),
            row("ap044_income_snapshot",tick=80,gained=[17],owned=[17]),
            row("ap045_miner_recovery",tick=51,method="Harvest",native_scan=True),
            row("ap046_initiative",tick=1,mobile_control=2,existing_scouts=0,existing_line=0,mandates=[]),
            row("ap033_step",actor=4,task=1,serial=9,event="proposed",local="Survey",action="Attack"),
            row("ap033_step",actor=4,task=1,serial=9,event="receipt",result="Queued"),
            row("ap033_step",actor=4,task=1,serial=10,event="proposed",local="Survey",action="Attack"),
        ])
        result=review(log,{"header":{"seed":5,"map_name":"fixture"},"ticks":[]})
        self.assertTrue(result["match_seed_verified"])
        self.assertEqual(result["first_authored_opportunity_ticks"],{"17":2})
        self.assertEqual(result["first_observed_income_gains"],{"17":50})
        self.assertEqual(result["accepted_actions_by_duty"],{"Survey:Attack":1})
        self.assertEqual(result["native_scan_requests"],1)
        self.assertEqual(result["peak_mobile_demand"],2)


class FerryReviewTests(unittest.TestCase):
    def test_ferry_delivery_does_not_imply_capture(self):
        from review_functional import ferry_review
        common = dict(started=10, target=7, passenger=8, carrier=9)
        rows = [
            dict(common, tick=10, event="approved"),
            dict(common, tick=20, event="transition", stage="Board"),
            dict(common, tick=40, event="transition", stage="Transit", aboard=True, manifest_exact=True),
            dict(common, tick=60, event="transition", stage="Unload", aboard=True, manifest_exact=True),
            dict(common, tick=70, event="transition", stage="Landed", aboard=False, landed_route=True),
            dict(common, tick=71, event="retired", result="Landed"),
        ]
        trip = ferry_review(rows, {})[0]
        self.assertEqual(trip["boarded_tick"], 40)
        self.assertEqual(trip["landed_tick"], 70)
        self.assertIsNone(trip["income_gain_after_landing_tick"])
        self.assertEqual(ferry_review(rows, {"7": 80})[0]["income_gain_after_landing_tick"], 80)
        self.assertIsNone(ferry_review(rows, {"7": 50})[0]["income_gain_after_landing_tick"])

    def test_false_landing_without_manifest_is_not_delivery(self):
        from review_functional import ferry_review
        common = dict(started=10, target=7, passenger=8, carrier=9)
        rows = [dict(common, tick=10, event="approved"),
                dict(common, tick=40, event="transition", stage="Landed", aboard=False, landed_route=True)]
        self.assertIsNone(ferry_review(rows, {"7": 80})[0]["landed_tick"])

class RegionalReviewTests(unittest.TestCase):
    def test_layout_and_focus_are_not_actual_opponents_or_capture(self):
        from review_functional import regional_review
        rows = [
            dict(tick=5, focus=7, sites=[dict(id=7, method="AmphibiousCandidate", priority_value=800)]),
            dict(tick=10, focus=7, sites=[dict(id=7, method="Direct", priority_value=800)]),
            dict(tick=15, focus=None, sites=[]),
        ]
        result=regional_review(rows,[dict(tick=1,direct_possible_slots=1,actual_opponents_inferred=False)])
        self.assertEqual(result["last_authored_site_hypotheses"]["7"]["method"],"Direct")
        self.assertEqual(result["regional_focus_changes"],[dict(tick=5,focus=7),dict(tick=15,focus=None)])
        self.assertTrue(result["regional_advice_is_not_actual_access_or_enemy_ownership"])
        self.assertFalse(result["opening_layout"]["actual_opponents_inferred"])

if __name__=="__main__":
    unittest.main()
