import json
import unittest
from audit_ap047_formation import analyze


def row(label, **fields):
    return label + " " + json.dumps(dict(tick=200, house=1, **fields))


class FormationAudit(unittest.TestCase):
    def test_valid_mixed_gap_and_pod(self):
        result = analyze([
            row("ap047_composition", required=4, physical=2, types={"a": 1, "b": 1},
                paid=1, missing=1, purchase=True, provider=9, until=1000),
            row("ap047_pod", members=[1, 2], diverted=[3], released=3, eligible=2),
            row("ap043_advance_step", actor=1, pod=[1, 2], diverted=[3], eligible=True,
                verdict="Favorable", peer=True, threshold=3),
        ])
        self.assertTrue(result["evidence_complete"])
        self.assertEqual(result["mixed_composition_samples"], 1)
        self.assertEqual(result["issues"], [])

    def test_wrong_gap_and_expiry(self):
        r = analyze([row("ap047_composition", required=4, physical=2, types={"a": 3},
                         paid=1, missing=2, purchase=True, provider=None, until=200)])
        self.assertEqual({x["issue"] for x in r["issues"]},
                         {"mixed_gap_not_exact", "duplicate_physical_type_count", "expired_purchase"})

    def test_diverted_and_detached_actors_do_not_count(self):
        r = analyze([row("ap047_pod", members=[1, 2], diverted=[2], released=1, eligible=3),
                     row("ap043_advance_step", actor=3, pod=[1, 2], diverted=[3], eligible=True,
                         verdict="Favorable", peer=True, threshold=3)])
        self.assertEqual({x["issue"] for x in r["issues"]},
                         {"diverted_actor_counted_in_primary", "invalid_pod_membership",
                          "nonphysical_pod_eligibility", "remote_advance_without_local_cohesion"})

    def test_duplicate_fire_and_contact_timeout(self):
        r = analyze([row("ap047_local_fire", options=3, choices=[dict(actor=1, target=2, effect=None),
            dict(actor=1, target=3, effect=40)]),
            row("ap047_front_release", reason="ContactUnconfirmed", last_seen=100)])
        self.assertEqual({x["issue"] for x in r["issues"]},
                         {"duplicate_local_fire_assignment", "early_contact_timeout"})

    def test_unknown_effect_and_absent_evidence(self):
        r = analyze([row("ap047_local_fire", options=1, choices=[dict(actor=1, target=2, effect=None)]),
                     row("ap047_front_release", reason="ContactUnconfirmed", last_seen=80)])
        self.assertFalse(r["evidence_complete"])
        self.assertEqual(r["issues"], [])


if __name__ == "__main__":
    unittest.main()
