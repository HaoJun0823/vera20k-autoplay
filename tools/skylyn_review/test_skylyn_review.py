import unittest
from skylyn_review import command, assess

CASE = dict(seed=20568, map="Barrel.mmx", local="cuba", opponent="russia")
CONFIG = dict(credits=10000, difficulty="hard", opponents=1, per_frame=512, units=0)
PLAN = dict(case=CASE, ticks=12000, config=CONFIG, profile="original", candidate="AP-025",
            environment={"AUTOPLAY_SKYLYN_AP023":"1", "AUTOPLAY_SKYLYN_AP024":"1",
                         "AUTOPLAY_SKYLYN_AP025":"1", "AUTOPLAY_BARRACKS_FIRST":"0"})
LOG = """autoplay-match: Cuba on Barrel.mmx, seed 0x5058, 12000 ticks, 512 per frame
autoplay-match: profile_rules rules_hash=1234567890abcdef vera_enabled=true game_speed=0
autoplay-match: ai_profile house=enemy human=false profile=Original difficulty=Hard
     0     10000     50000       1      1      1      0      0      0
auto play: skylyn_revision tick=600 candidate=AP-025 parent=AP-024 contract=1
auto play: skylyn_policy tick=600 strategic_projects=true
auto play: skylyn_advantage_policy tick=600 enabled=true
auto play: skylyn_opportunity_policy tick=600 enabled=true
auto play: ap020_revision tick=600 revision=AP-020 parent=AP-019 batch=R5f uca=true sbe=true barracks_first=false
autoplay-match: economy_sample {"tick":0}
autoplay-match: economy_sample {"tick":12000}
autoplay-match: timeout at tick 12000
"""

class TestReview(unittest.TestCase):
    def test_command_short_cap_and_profile(self):
        cmd=command("bin.exe","retail",CASE,CONFIG,12000,300,"original")
        self.assertIn("--original-ai",cmd)
        self.assertNotIn("--replay-out",cmd)
        self.assertEqual(cmd[cmd.index("--ticks")+1],"12000")
    def test_replay_guard(self):
        with self.assertRaises(ValueError):
            command("bin.exe","retail",CASE,CONFIG,12000,300,"original","r.json")
    def test_prefix(self):
        r=assess(LOG,PLAN,0)
        self.assertTrue(r["eligible_for_review"],r)
        self.assertEqual(r["status"],"probe_limit")
        self.assertEqual(r["opening_census"][1:3],[10000,50000])
    def test_wrong_identity(self):
        r=assess(LOG.replace("candidate=AP-025","candidate=AP-022"),PLAN,0)
        self.assertFalse(r["eligible_for_review"])
    def test_wall_limit(self):
        self.assertEqual(assess(LOG,PLAN,-1,wall_limit=True)["status"],"wall_limit")
    def test_missing_economy_sample(self):
        self.assertFalse(assess(LOG.replace('autoplay-match: economy_sample {"tick":12000}\n',''),PLAN,0)["eligible_for_review"])
    def test_early_loss(self):
        r=assess(LOG.replace("12000}\n","9000}\n").replace("timeout at tick 12000","lost at tick 9000"),PLAN,0)
        self.assertEqual(r["status"],"lost")
        self.assertTrue(r["eligible_for_review"])
    def test_opportunity_policy(self):
        bad=LOG.replace("skylyn_opportunity_policy tick=600 enabled=true","skylyn_opportunity_policy tick=600 enabled=false")
        self.assertFalse(assess(bad,PLAN,0)["eligible_for_review"])
        off=dict(PLAN,environment=dict(PLAN["environment"],AUTOPLAY_SKYLYN_AP025="0"))
        self.assertTrue(assess(bad,off,0)["eligible_for_review"])
        self.assertFalse(assess(LOG+"auto play: skylyn_opportunity_policy tick=1200 enabled=false\n",PLAN,0)["eligible_for_review"])
    def test_ap026_policy_is_required_and_independent(self):
        plan=dict(PLAN,candidate="AP-026",environment=dict(PLAN["environment"],AUTOPLAY_SKYLYN_AP026="1"))
        log=LOG.replace("candidate=AP-025 parent=AP-024 contract=1","candidate=AP-026 parent=AP-025 contract=2")
        flag="auto play: skylyn_commitment_policy tick=600 enabled=true\n"
        self.assertFalse(assess(log,plan,0)["eligible_for_review"])
        self.assertTrue(assess(log+flag,plan,0)["eligible_for_review"])
        self.assertFalse(assess(log+flag+flag.replace("true","false"),plan,0)["eligible_for_review"])
    def test_ap027_requires_own_receipt_and_respects_parent(self):
        plan=dict(PLAN,candidate="AP-027",environment=dict(PLAN["environment"],AUTOPLAY_SKYLYN_AP026="1",AUTOPLAY_SKYLYN_AP027="1"))
        log=LOG.replace("candidate=AP-025 parent=AP-024 contract=1","candidate=AP-027 parent=AP-026 contract=3")
        parent="auto play: skylyn_commitment_policy tick=600 enabled=true\n"
        flag="auto play: skylyn_combat_value_policy tick=600 enabled=true\n"
        self.assertFalse(assess(log+parent,plan,0)["eligible_for_review"])
        self.assertTrue(assess(log+parent+flag,plan,0)["eligible_for_review"])
        self.assertFalse(assess(log+parent+flag+flag.replace("true","false"),plan,0)["eligible_for_review"])
        control=dict(plan,environment=dict(plan["environment"],AUTOPLAY_SKYLYN_AP026="0"))
        self.assertTrue(assess(log+parent.replace("true","false")+flag.replace("true","false"),control,0)["eligible_for_review"])
    def test_ap028_control(self):
        plan=dict(PLAN,candidate="AP-028",environment=dict(PLAN["environment"],AUTOPLAY_SKYLYN_AP026="1",AUTOPLAY_SKYLYN_AP027="1",AUTOPLAY_SKYLYN_AP028="1"))
        log=LOG.replace("candidate=AP-025 parent=AP-024 contract=1","candidate=AP-028 parent=AP-027 contract=4")
        log+="auto play: skylyn_commitment_policy tick=600 enabled=true\n"
        log+="auto play: skylyn_combat_value_policy tick=600 enabled=true\n"
        flag="auto play: skylyn_tempo_policy tick=600 enabled=true\n"
        self.assertFalse(assess(log,plan,0)["eligible_for_review"])
        self.assertTrue(assess(log+flag,plan,0)["eligible_for_review"])
        off=dict(plan,environment=dict(plan["environment"],AUTOPLAY_SKYLYN_AP028="0"))
        self.assertTrue(assess(log+flag.replace("true","false"),off,0)["eligible_for_review"])
        self.assertFalse(assess(log+flag,off,0)["eligible_for_review"])
    def test_ap034_requires_full_legacy_policy_trace(self):
        plan=dict(PLAN,candidate="AP-034",environment=dict(PLAN["environment"],
            AUTOPLAY_SKYLYN_AP026="1",AUTOPLAY_SKYLYN_AP027="1",AUTOPLAY_SKYLYN_AP028="1"))
        log=LOG.replace("candidate=AP-025 parent=AP-024 contract=1",
                        "candidate=AP-034 parent=AP-033 contract=5")
        log+="auto play: skylyn_commitment_policy tick=600 enabled=true\n"
        log+="auto play: skylyn_combat_value_policy tick=600 enabled=true\n"
        self.assertFalse(assess(log,plan,0)["eligible_for_review"])
        self.assertTrue(assess(log+"auto play: skylyn_tempo_policy tick=600 enabled=true\n",
                               plan,0)["eligible_for_review"])

    def test_other_policy(self):
        self.assertFalse(assess(LOG.replace("barracks_first=false","barracks_first=true"),PLAN,0)["eligible_for_review"])

if __name__=="__main__":
    unittest.main()
