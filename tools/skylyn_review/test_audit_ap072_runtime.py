import json
import unittest
from audit_ap072_runtime import analyze


def row(marker, **fields):
    return "auto play: " + marker + " " + json.dumps({"house": 0, "tick": 10} | fields)


def duty(event, task, decision, **kw):
    return row("ap033_duty", event=event, actor=8, task=task, lease=task,
               decision=decision, goal="Muster", **kw)


class RuntimeEvidence(unittest.TestCase):
    def test_revision_is_not_goal_change_or_success(self):
        a = analyze([duty("assigned", 1, [4, 1, 0]), duty("retired", 1, [4, 1, 0]),
                     duty("assigned", 2, [4, 2, 0])])
        self.assertEqual(a["adjacent_assignments"], {"same_goal_decision_revision": 1})
        self.assertEqual(a["unwitnessed_same_tick_replacements"], 1)
        self.assertFalse(a["issues"])

    def test_replacement_matches_real_pair(self):
        r = row("ap072_duty_replace", actor=8, previous_task=1, next_task=2,
                previous_decision=[4, 1, 0], next_decision=[4, 2, 0],
                previous_goal="Muster", next_goal="Muster", previous_lease=1, next_lease=2,
                previous_threshold=3, next_threshold=4, previous_deadline=None,
                next_deadline=None, continuation_candidate=True)
        a = analyze([duty("assigned", 1, [4, 1, 0]), duty("retired", 1, [4, 1, 0]),
                     r, duty("assigned", 2, [4, 2, 0])])
        self.assertEqual(a["counts"]["replacement_threshold_changed"], 1)
        self.assertEqual(a["unwitnessed_same_tick_replacements"], 0)
        self.assertFalse(a["issues"])

    def test_native_stale_is_evidence_not_permission(self):
        fields = dict(attempt=1, issued_at=10, authority=3, actor=8, command="Capture")
        a = analyze([row("ap072_native", event="admitted", status="Queued", **fields),
                     row("ap072_native", event="executed", status="Applied",
                         current_authority=4, stale=True, tick=11, **fields)])
        self.assertEqual(a["native_attempts"]["matched_execution"], 1)
        self.assertEqual(a["native_attempts"]["stale_execution"], 1)
        self.assertFalse(a["issues"])

    def test_truncated_native_trace_is_unknown(self):
        a = analyze([row("ap072_native", event="executed", attempt=7, status="Refused",
                         current_authority=2, authority=2, stale=False)])
        self.assertEqual(a["unknown"][0]["kind"], "execution_without_observed_admission")
        self.assertFalse(a["issues"])

    def test_unevaluated_preflight_is_not_negative(self):
        a = analyze([row("ap072_capture_preflight", actor=8, native_legal=False,
                         site_safe=None, approach_safe=None, leg_safe=None)])
        self.assertEqual(a["capture_checks"]["preflight:site_safe:None"], 1)
        self.assertFalse(a["issues"])

    def test_veto_repetition_is_not_native_stop_count(self):
        a = analyze([row("ap072_capture_veto", actor=8, task=2, native_check="SiteUnsafe",
                         proposed_check="NotCapture", replacement_candidate="Stop")] * 2)
        self.assertEqual(a["capture_vetoes_by_actor_task"][0]["vetoes"], 2)
        self.assertFalse(a["native_trace_observed"])
        self.assertEqual(a["counts"]["capture_stop_candidate"], 2)


if __name__ == "__main__":
    unittest.main()
