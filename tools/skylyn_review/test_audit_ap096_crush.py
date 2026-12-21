import json
import unittest
from audit_ap096_crush import summarize


def row(event, **fields):
    return "auto play: ap096_crush " + json.dumps({"actor": 3, "house": 1, "event": event, **fields})


class CrushAudit(unittest.TestCase):
    def test_none_is_not_success(self):
        self.assertEqual(summarize([])["status"], "not_recorded")

    def test_observed_separate_from_proposed(self):
        data = summarize([
            row("escape_proposed", cell=[10, 10], post=[12, 10], hazards=1, remaining=0),
            row("native_escape_observed", cell=[11, 10], post=[12, 10], hazards=1),
            row("reload_step_proposed", cell=[12, 10], post=[12, 11], hazards=1, remaining=20),
            row("soft_order_veto"),
        ])
        self.assertEqual(data["status"], "recorded")
        self.assertEqual(data["actors"], 1)
        self.assertEqual(data["events"]["native_escape_observed"], 1)
        self.assertEqual(data["events"]["escape_proposed"], 1)
        self.assertEqual(data["crush_deaths_prevented"], "not_inferred")

    def test_bad_reload_and_route(self):
        result = summarize([
            row("reload_step_proposed", cell=[10, 10], post=[12, 10], hazards=1, remaining=20),
            row("reload_step_proposed", cell=[10, 10], post=[11, 10], hazards=1, remaining=0),
            row("escape_proposed", cell=[10, 10], post=[11, 10], hazards=33),
        ])
        self.assertEqual(result["status"], "invalid")
        self.assertEqual(result["invalid_rows"], 3)

    def test_no_escape_is_not_death(self):
        result = summarize([row("no_legal_escape", cell=[10, 10], hazards=2)])
        self.assertEqual(result["events"]["no_legal_escape"], 1)
        self.assertEqual(result["crush_deaths_prevented"], "not_inferred")
