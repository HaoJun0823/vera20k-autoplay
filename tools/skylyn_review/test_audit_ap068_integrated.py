import json
import unittest
from audit_ap068_integrated import analyze


def actor(**kw):
    return dict(actor=7, role="Engineer", task=10, lease=4, task_lease=4,
                goal="Capture(21)", idle_sample=True, **kw)


def row(tick, units=None, house=1, ready=None, suspended=False):
    return "auto play: ap068_snapshot " + json.dumps(dict(
        tick=tick, house=house, forces=True, production=True,
        actors=[actor()] if units is None else units, ready=[] if ready is None else ready,
        income=[], lines=[dict(line="Building", suspended=suspended)]))


class IntegratedReview(unittest.TestCase):
    def test_same_exact_task_over_four_samples(self):
        result = analyze([row(t) for t in (0, 120, 240, 360)])
        self.assertEqual(result["long_sampled_idle_candidates"][0]["span"], 360)
        self.assertEqual(result["issues"], [])

    def test_other_house_gap_revision_or_missing_actor_does_not_extend(self):
        changed = dict(actor(), task=11)
        for rows in ([row(0), row(120), row(240), row(360, house=2)],
                     [row(0), row(120), row(480), row(600)],
                     [row(0), row(120), row(240, units=[changed]), row(360, units=[changed])],
                     [row(0), row(120), row(240, units=[]), row(360)]):
            self.assertEqual(analyze(rows)["long_sampled_idle_candidates"], [])

    def test_exact_ready_entity_and_current_scope(self):
        b = dict(line="Building", type=6, entity=100)
        result = analyze([row(t, ready=[b]) for t in (0, 120, 240, 360)])
        self.assertEqual(result["long_sampled_paid_ready_candidates"][0]["entity"], 100)
        self.assertEqual(analyze([row(t, ready=[dict(b,entity=t)]) for t in (0,120,240,360)])
                         ["long_sampled_paid_ready_candidates"], [])
        self.assertEqual(analyze([row(t, ready=[b], suspended=True) for t in (0,120,240,360)])
                         ["long_sampled_paid_ready_candidates"], [])

    def test_invalid_authority_or_rotation(self):
        a = dict(actor(), task_lease=5, rotating=True, final_proposal="Attack { target: 8 }")
        result = analyze([row(0, units=[a])])
        self.assertEqual({i["issue"] for i in result["issues"]},
                         {"task_lease_mismatch", "rotating_attack_proposal"})

    def test_missing_samples_not_success(self):
        self.assertFalse(analyze(["unrelated"])["evidence_present"])

    def test_duplicate_native_frame_not_counted(self):
        result = analyze([row(0)]*5+[row(120)])
        self.assertEqual(result["counts"]["snapshots"], 2)
        self.assertEqual(result["long_sampled_idle_candidates"], [])
