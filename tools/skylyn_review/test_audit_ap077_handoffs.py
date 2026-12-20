import json
import unittest
from audit_ap077_handoffs import analyze


def line(mark, **kw):
    return "auto play: " + mark + " " + json.dumps(dict(tick=30, house=0) | kw)


def revoked():
    return line("ap077_member_revoked", actor=10, lease=7, decision=[1,2,0])


def handoff(status, **kw):
    return line("ap077_attack_handoff", **(dict(actor=10, old_task=3, target=80, status=status) | kw))


class AP077Handoffs(unittest.TestCase):
    def test_exact_release_and_duty_retirement(self):
        result = analyze([revoked(), line("ap032_l2_ledger", event=dict(
            kind="stock_released", actor=10, lease=7, demand=[1,2,0])),
            line("ap033_duty", event="retired", actor=10, lease=7, decision=[1,2,0])])
        self.assertFalse(result["issues"])
        self.assertEqual(result["counts"]["ledger_confirmed_revocations"], 1)
        self.assertEqual(result["counts"]["retired_duties"], 1)

    def test_old_token_rejected_new_token_not_confused(self):
        result = analyze([revoked(),
            line("ap033_step", actor=10, lease=8, event="proposed"),
            line("ap033_step", actor=10, lease=7, event="receipt", result="Refused"),
            line("ap033_step", actor=10, lease=7, event="receipt", result="Queued")])
        self.assertEqual(len(result["issues"]), 1)
        self.assertEqual(result["issues"][0]["kind"], "step_after_roster_revocation")

    def test_native_change_and_reauthorization_are_distinct(self):
        result = analyze([handoff("Pending"), handoff("NativeChanged", tick=45),
            handoff("Pending", old_task=5), handoff("Reauthorized", old_task=5)])
        self.assertFalse(result["unknown"])
        self.assertEqual(result["counts"]["NativeChanged"], 1)
        self.assertEqual(result["counts"]["Reauthorized"], 1)

    def test_truncated_log_is_unknown(self):
        result = analyze([revoked(), handoff("Pending")])
        self.assertEqual({r["kind"] for r in result["unknown"]},
                         {"missing_exact_release", "handoff_unresolved_in_log"})

    def test_scope_release_not_native_success(self):
        result = analyze([handoff("Pending"), handoff("ScopeReleased")])
        self.assertFalse(result["unknown"])
        self.assertNotIn("NativeChanged", result["counts"])
