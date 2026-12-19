import unittest
import json
from audit_ap035_regression import analyze

class RegressionAuditTest(unittest.TestCase):
    def test_queue_matches_exact_execute_tick_and_not_placement_effect(self):
        lines=[
            "auto play: ap032_queue_proposed tick=10 goal=Foundation(InfantryFactory) decision=1:1 purchase=9 product=NAHAND line=Building producer=7 price=500",
            "auto play: ap032_native_quote "+json.dumps({"tick":10,"purchase":9,"house":0,"type_id":4,"cost":500}),
        ]
        replay={"header":{"map_name":"test","seed":1,"tick_hz":45},"ending":{},
                "ticks":[{"tick":11,"commands":[{"execute_tick":10,"owner":0,
                          "payload":{"QueueProduction":{"type_id":4}}}]}]}
        result=analyze(lines,replay)
        self.assertTrue(result["purchases"][0]["replay_queue_matched"])
        self.assertEqual(result["purchases"][0]["product"],"NAHAND")
        self.assertEqual(result["replay"]["placements"],[])
        self.assertFalse(result["replay"]["terminal_score_present"])

    def test_duty_revisions_are_not_unique_actors(self):
        row={"event":"assigned","actor":1,"house":0,"goal":"EngineerStandby"}
        lines=["auto play: ap033_duty "+json.dumps(row)]*3
        result=analyze(lines)
        self.assertEqual(result["assigned_actors"],1)
        self.assertEqual(result["duty_events"]["assigned"],3)
        self.assertEqual(result["assignments_by_goal"]["EngineerStandby"],3)

    def test_missing_snapshot_is_not_fabricated(self):
        result=analyze([])
        self.assertEqual(result["snapshots"],0)
        self.assertIsNone(result["latest_observation"])
