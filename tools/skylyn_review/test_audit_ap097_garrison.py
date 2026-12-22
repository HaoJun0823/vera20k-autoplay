import json
import unittest
from audit_ap097_garrison import summarize


def line(marker, **fields):
    return "auto play: " + marker + " " + json.dumps({"house": 1, "site": 10, **fields})


class GarrisonAudit(unittest.TestCase):
    def test_empty(self):
        self.assertEqual(summarize([])["status"], "not_recorded")

    def test_quiet_single_and_native_installation(self):
        rows = [
            line("ap097_garrison_choice", mode="QuietSingle", required=1, installed=0, contacts=0, traffic=2),
            line("ap097_garrison_entry", mode="QuietSingle", members=1, installed=0, contacts=0,
                 proposed=1, standing=0, mobile_after=3),
            line("ap081_garrison_installed", native_occupant=True, actor=20),
            line("ap097_garrison_release", event="unload_proposed", occupants=1, age=1800, recent_contact=False),
        ]
        r = summarize(rows)
        self.assertEqual(r["status"], "recorded")
        self.assertEqual(r["observed_installed_members"], 1)
        self.assertEqual(r["counts"]["capture_proposals"], 1)
        self.assertEqual(r["counts"]["traffic_choices"], 1)
        self.assertEqual(r["unload_success"], "not_inferred")

    def test_exposed_and_standing(self):
        r = summarize([line("ap097_garrison_entry", mode="Cohort", members=2, installed=1, contacts=1,
                            proposed=1, standing=1, mobile_after=2)])
        self.assertEqual(r["status"], "recorded")
        self.assertEqual(r["counts"]["native_standing_members"], 1)

    def test_ap118_native_capacity_and_quiet_batch(self):
        rows = [
            line("ap097_garrison_choice", mode="QuietBatch", capacity=10, room=10,
                 required=10, installed=0, contacts=0, traffic=0),
            line("ap097_garrison_entry", mode="QuietBatch", capacity=10, room=10,
                 members=5, installed=0, contacts=0, proposed=5, standing=0, mobile_after=4),
            line("ap097_garrison_entry", mode="Cohort", capacity=1, room=1,
                 members=1, installed=0, contacts=1, proposed=1, standing=0, mobile_after=2),
        ]
        self.assertEqual(summarize(rows)["status"], "recorded")
        bad = line("ap097_garrison_choice", mode="QuietBatch", capacity=5, room=4,
                   required=5, installed=1, contacts=0, traffic=0)
        self.assertEqual(summarize([bad])["status"], "invalid")

    def test_invalid_single_cohort_release(self):
        r = summarize([
            line("ap097_garrison_choice", mode="QuietSingle", required=1, installed=0, contacts=1, traffic=0),
            line("ap097_garrison_entry", mode="Cohort", members=1, installed=1, contacts=1,
                 proposed=1, standing=0, mobile_after=3),
            line("ap097_garrison_release", event="unload_proposed", occupants=2, age=1200, recent_contact=True),
        ])
        self.assertEqual(r["invalid_rows"], 3)
