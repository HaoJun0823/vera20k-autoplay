import json
import unittest
from audit_ap033_tasks import audit


def line(marker, **row):
    return marker + " " + json.dumps({"house": 1, "tick": 10, **row})


def stock(lease=8):
    return line("ap032_l2_ledger", seq=1, event={"kind": "stock_reserved",
                "actor": 7, "lease": lease, "demand": [2, 1, 0]})


def duty(event="assigned", lease=8, task=9):
    return line("ap033_duty", actor=7, task=task, lease=lease,
                decision=[2, 1, 0], event=event)


def step(event="proposed", task=9, serial=1):
    return line("ap033_step", actor=7, task=task, lease=8,
                serial=serial, event=event, result="Queued")


class Audit(unittest.TestCase):
    def test_valid_receipt_does_not_close_task(self):
        result = audit([stock(), duty(), step(), step("receipt")])["1"]
        self.assertFalse(result["violations"])
        self.assertFalse(result["unknown"])
        self.assertEqual(result["open_duties"], 1)
        self.assertEqual(result["counts"]["receipt_Queued"], 1)

    def test_wrong_stock(self):
        result = audit([stock(4), duty()])["1"]
        self.assertEqual(result["violations"][0]["kind"], "assignment_lease_mismatch")

    def test_overlapping_duties(self):
        result = audit([stock(), duty(), duty(task=12)])["1"]
        self.assertEqual(result["violations"][0]["kind"], "overlapping_duties")

    def test_retired_receipt(self):
        result = audit([stock(), duty(), step(), duty("retired"), step("receipt")])["1"]
        self.assertEqual(result["violations"][0]["kind"], "late_or_duplicate_receipt")

    def test_partial_log_unknown(self):
        result = audit([duty(), step("receipt")])["1"]
        self.assertFalse(result["violations"])
        self.assertEqual(len(result["unknown"]), 2)

    def test_ap117_rebound_refreshes_exact_lease_without_task_replacement(self):
        released = line("ap032_l2_ledger", seq=2, event={"kind":"stock_released","actor":7,"lease":8})
        reserved = line("ap032_l2_ledger", seq=3, event={"kind":"stock_reserved","actor":7,"lease":12,"demand":[2,2,0]})
        rebound = line("ap033_duty", actor=7,task=9,lease=12,decision=[2,2,0],
                       previous_lease=8,previous_decision=[2,1,0],previous_threshold=5,threshold=6,event="rebound")
        new = line("ap033_step",actor=7,task=9,lease=12,serial=2,event="proposed")
        result = audit([stock(),duty(),step(),step("receipt"),released,reserved,rebound,new])["1"]
        self.assertFalse(result["violations"])
        self.assertFalse(result["unknown"])
        self.assertEqual(result["counts"]["rebound"],1)
        result = audit([stock(),duty(),released,reserved,rebound,step()])["1"]
        self.assertEqual(result["violations"][0]["kind"],"step_wrong_duty")
