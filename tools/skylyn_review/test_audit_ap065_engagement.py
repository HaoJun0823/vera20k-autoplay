import json
import unittest
from audit_ap065_engagement import analyze


def row(label, **fields):
    return label + " " + json.dumps(dict(house=0, tick=60, **fields))


class EngagementAudit(unittest.TestCase):
    def test_unknown_and_veto_are_not_effect(self):
        q = dict(method="Probe", selected=True, unknown=True,
                 outgoing_unknown=False, effect=None, volley=0, hp=100)
        self.assertEqual(analyze([row("ap065_local_choice", **q)])["issues"], [])
        q["effect"] = 10
        self.assertEqual(analyze([row("ap065_local_choice", **q)])["issues"][0]["issue"],
                         "unknown_fire_credited")

    def test_repair_checks_only_selected_nearby_weapons(self):
        a = dict(actor=1, target=9, cell=[1, 1], effect=60, protective=False, recovery90=90)
        b = dict(a, actor=2, cell=[2, 2])
        self.assertEqual(analyze([row("ap065_fire_allocation", choices=[a, b])])["issues"], [])
        b["cell"] = [20, 1]
        self.assertEqual(analyze([row("ap065_fire_allocation", choices=[a, b])])["issues"][0]["issue"],
                         "selected_local_pressure_not_above_recovery")

    def test_protective_suppression_is_not_claimed_as_net_damage(self):
        a = dict(actor=1, target=9, cell=[1, 1], effect=None, protective=True, recovery90=90)
        self.assertEqual(analyze([row("ap065_fire_allocation", choices=[a])])["issues"], [])

    def test_defense_requires_favorable_actual_quote(self):
        bad = row("ap065_defense_stage", verdict="Unknown", eligible=True)
        self.assertEqual(analyze([bad])["issues"][0]["issue"], "defense_stage_without_current_favorable_quote")
        self.assertFalse(analyze([bad], house=1)["evidence_present"])

    def test_missing_is_not_success(self):
        result = analyze(["ap065_local_choice {bad"])
        self.assertFalse(result["evidence_present"])
        self.assertEqual(result["counts"]["malformed"], 1)

    def test_exact_veto(self):
        bad = row("ap065_local_veto", task=None, method="Withdraw", collective_unselected=False)
        self.assertEqual(analyze([bad])["issues"][0]["issue"], "veto_without_task_identity")
