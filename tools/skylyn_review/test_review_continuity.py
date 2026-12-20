import json
import unittest
from review_continuity import parse

class ContinuityTests(unittest.TestCase):
    def replay(self):
        return {"header":{"seed":3,"map_name":"fixture"},"ticks":[{"tick":1,"commands":[
            {"owner":0,"payload":{"QueueProduction":{"type_id":4}}}]}]}
    def row(self, name, data):
        return "auto play: " + name + " " + json.dumps(data)
    def test_lifecycle_and_decision_are_separate(self):
        log="\n".join([
            "Match seed: 0x3",
            "auto play: skylyn_revision tick=1 candidate=AP-051",
            self.row("ap042_portfolio", {"tick":1,"house":0,"working_income":True,"free":6000,
                                       "options":[],"selected_indices":[]}),
            self.row("ap042_portfolio", {"tick":100,"house":0,"working_income":True,"free":7000,
                                       "options":[],"selected_indices":[]}),
            "auto play: ap032_queue_proposed tick=1 purchase=1 product=DOG",
            "auto play: ap032_purchase_terminal tick=40 purchase=1 actor=9 effect=Present",
            "auto play: ap032_queue_proposed tick=41 purchase=2 product=E2",
            "auto play: stable_u5_observe_begin tick=50 actor=9 borrowed=false",
            self.row("ap033_step", {"house":0,"actor":9,"task":1,"serial":1,"event":"proposed","local":"Shelter","action":"Move"}),
            self.row("ap033_step", {"house":0,"actor":9,"task":1,"serial":1,"event":"receipt","result":"Queued"}),
            self.row("ap046_initiative", {"tick":101,"house":0,"existing_line":2,
                                         "mandates":[{"goal":"Muster","max_new":0,"threshold":16}]})
        ])
        r=parse(log,self.replay())
        self.assertTrue(r["match_seed_verified"])
        self.assertEqual(r["purchase_proposed"],2)
        self.assertEqual(r["purchase_present"],1)
        self.assertEqual(r["accepted_step_counts"],{"scout_Shelter_Move":1})
        self.assertEqual(r["longest_sampled_empty_portfolio_with_income_and_cash"],[1,100])
        self.assertEqual(r["stock_only_muster_threshold_above_physical_stock_epochs"],1)
    def test_ap053_patrol_and_capture_counts_are_observed_and_house_scoped(self):
        log="\n".join([
            "Match seed: 0x3",
            self.row("ap053_patrol_begin",{"house":0,"members":[1,2]}),
            self.row("ap053_patrol_end",{"house":0,"status":"Arrived"}),
            self.row("ap053_patrol_end",{"house":0,"status":"Replan"}),
            self.row("ap053_patrol_end",{"house":1,"status":"Arrived"}),
            self.row("ap053_survey_wait",{"house":0,"reason":"no_safe_waypoint"}),
            self.row("ap035_asset_review",{"house":0,"selected":["Capture(1)","Capture(2)","Survey"]})
        ])
        r=parse(log,self.replay())
        self.assertEqual((r["patrol_started"],r["patrol_arrived"],r["patrol_replanned"]),(1,1,1))
        self.assertEqual(r["survey_wait_reasons"],{"no_safe_waypoint":1})
        self.assertEqual(r["peak_independent_capture_goals"],2)
    def test_wrong_seed_is_distinguished(self):
        r=parse("Match seed: 0x4",self.replay())
        self.assertFalse(r["match_seed_verified"])
        self.assertIsNone(r["purchase_present"])
    def test_multiple_houses_do_not_mix_legacy_receipts(self):
        rows=[self.row("ap042_portfolio",{"tick":1,"house":h,"working_income":True,
               "free":7000,"options":[],"selected_indices":[]}) for h in (0,1)]
        r=parse("\n".join(["Match seed: 0x3",*rows]),self.replay())
        self.assertFalse(r["single_house_purchase_rows"])
        self.assertIsNone(r["purchase_ledger"])

if __name__=="__main__":
    unittest.main()
