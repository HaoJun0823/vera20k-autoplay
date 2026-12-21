import json
import unittest
from audit_ap092_activity import summarize

def event(name,**row):
    return "auto play: "+name+" "+json.dumps(row)

class Activity(unittest.TestCase):
    def test_separate_watch_and_idle_and_manual(self):
        a={"role":"Combat","controllable":True,"idle_sample":True}
        r=summarize([event("ap068_snapshot",tick=120,actors=[
            dict(a,idle_context="AtWatchPost",task=1),dict(a,idle_context="NoDutyObserved"),
            dict(a,manual=True),dict(a,idle_sample=False,rotating=True,task=2)])])
        self.assertEqual(r["idle_actor_samples"],{"AtWatchPost":1,"NoDutyObserved":1})
        self.assertEqual(r["snapshots"][0]["rotating"],1)
        self.assertEqual(r["profile_status"],"not_recorded")
    def test_repeated_rotations_and_proposal_receipt(self):
        r=summarize([event("ap067_rotation",event="Begin",actor=1,house=0),
                     event("ap067_rotation",event="Begin",actor=1,house=1),
                     event("ap067_rotation",event="Begin",actor=1,house=0),
                     event("ap033_step",event="proposed",local="Shelter",action="Move"),
                     event("ap033_step",event="receipt"),
                     event("ap092_watch_transfer",tick=15)])
        self.assertEqual(r["rotation_begins"],3)
        self.assertEqual(r["actors_with_repeated_rotation"],1)
        self.assertEqual(r["proposals"],{"Shelter/Move":1})
        self.assertEqual(r["watch_transfers"],1)
    def test_profile_and_compatible_revision(self):
        r=summarize(["auto play: stable_u13_profile tick=600 samples=600 own=1 known=2 mean_us=120 peak_us=500",
            "auto play: stable_u19_latency tick=600 samples=600 p95_upper_us=250 buckets=[]",
            event("ap072_duty_replace",previous_goal="Defense",next_goal="Defense",previous_decision=[1,1,0],next_decision=[1,2,0])])
        self.assertEqual(r["profile"][0]["mean_us"],120)
        self.assertEqual(r["latency"][0]["p95_upper_us"],250)
        self.assertEqual(r["same_goal_decision"],1)
