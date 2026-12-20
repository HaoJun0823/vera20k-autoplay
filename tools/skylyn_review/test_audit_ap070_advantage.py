import json
import unittest
from audit_ap070_advantage import analyze


def record(label, **data):
    return "auto play: ap070_" + label + " " + json.dumps(data)


class AdvantageTests(unittest.TestCase):
    def test_wall_route_is_conditional(self):
        site = dict(id=9, live_admission=False, ground="WallClearCandidate",
                    route_steps=9, wall_cells=1, post=[1, 2], unpriced_ore=1, ore_cells=8)
        kwargs = dict(authored=True, actual_enemy_positions_inferred=False)
        self.assertFalse(analyze([record("map_value", sites=[site], **kwargs)])["issues"])
        self.assertIn("invalid_map_site", analyze([record("map_value",
            sites=[site | {"live_admission": True}], **kwargs)])["issues"])
        self.assertIn("invalid_route_quote", analyze([record("map_value",
            sites=[site | {"wall_cells": 0}], **kwargs)])["issues"])

    def test_quiet_garrison_has_explicit_value_and_shortage(self):
        data = dict(required=3, shortage=2, free_mobile=2, contacts=0,
                    quiet_control=True, quiet_cells=5, purchase_considered=True)
        self.assertFalse(analyze([record("garrison_choice", **data)])["issues"])
        self.assertIn("unjustified_quiet_garrison", analyze([record("garrison_choice",
            **(data | {"quiet_cells": 0}))])["issues"])
        self.assertIn("unqualified_shortage", analyze([record("garrison_choice",
            **(data | {"purchase_considered": False}))])["issues"])

    def test_capital_quote_is_not_a_new_wallet(self):
        data = dict(free=14000, protected_advisory=3000, deployable_advisory=11000,
                    working_income=True, selected_first_cost=900, unassigned_after_first=10100,
                    selected=1, options=2)
        self.assertFalse(analyze([record("capital_review", **data)])["issues"])
        self.assertIn("invalid_capital_quote", analyze([record("capital_review",
            **(data | {"protected_advisory": 4000}))])["issues"])
        self.assertIn("unprotected_recovery", analyze([record("capital_review",
            **(data | {"working_income": False}))])["issues"])

    def test_empty_is_not_passed_gameplay(self):
        self.assertFalse(analyze([])["evidence_complete"])


if __name__ == "__main__":
    unittest.main()
