import json
import unittest
from audit_ap049_specialists import analyze


def row(label, **values):
    return "auto play: ap049_" + label + " " + json.dumps(dict(tick=100, house=1, **values))


class SpecialistAudit(unittest.TestCase):
    def test_stock_driven_tranche(self):
        self.assertFalse(analyze([row("siege_review", threshold=3, stock=3, max_new=0)])["issues"])
        self.assertEqual(len(analyze([row("siege_review", threshold=3, stock=1, max_new=2)])["issues"]), 1)

    def test_fire_needs_current_readiness_and_safety(self):
        inputs = dict(actor=1, target=2, method="Fire", safe_here=True, ready=True, compatible=True, post=None, no_effect=False)
        self.assertFalse(analyze([row("siege_step", **inputs)])["issues"])
        for field in ("safe_here", "ready", "compatible"):
            self.assertTrue(analyze([row("siege_step", **(inputs | {field:False}))])["issues"])
        self.assertTrue(analyze([row("siege_step", **(inputs | {"no_effect":True}))])["issues"])

    def test_stage_requires_real_post(self):
        data = dict(method="Stage", safe_here=True, ready=False, compatible=True, no_effect=False, post=[2,3])
        self.assertFalse(analyze([row("siege_step", **data)])["issues"])
        self.assertTrue(analyze([row("siege_step", **(data | {"post":None}))])["issues"])

    def test_ap063_hold_and_effect_receipts(self):
        data = dict(method="Hold", safe_here=True, ready=False, compatible=True,
                    no_effect=False, post=None, waiting_at_post=True, assessment="Waiting")
        self.assertFalse(analyze([row("siege_step", **data)])["issues"])
        for changed in ({"waiting_at_post": False}, {"safe_here": False}, {"ready": True}):
            self.assertTrue(analyze([row("siege_step", **(data | changed))])["issues"])
        review = data | {"method": "Review", "assessment": "NoNetEffect",
                         "no_effect": True, "window_cycles": 2}
        self.assertFalse(analyze([row("siege_step", **review)])["issues"])
        self.assertTrue(analyze([row("siege_step", **(review | {"window_cycles": 1}))])["issues"])
        unknown = review | {"assessment": "Unconfirmed", "no_effect": False, "window_cycles": 0}
        self.assertFalse(analyze([row("siege_step", **unknown)])["issues"])
        self.assertTrue(analyze([row("siege_step", **(unknown | {"no_effect": True}))])["issues"])

    def test_escort_never_paid_or_double_counted(self):
        data = dict(primary=[1], protected=[1], stock=[2], threats=[9], purchase=False, until=200)
        self.assertFalse(analyze([row("specialist_support", **data)])["issues"])
        self.assertTrue(analyze([row("specialist_support", **(data | {"stock":[1]}))])["issues"])
        self.assertTrue(analyze([row("specialist_support", **(data | {"purchase":True}))])["issues"])

    def test_garrison_reserve_and_utility(self):
        data = dict(installed=0, required=4, cohort=4, contacts=2, mobile_after=3)
        self.assertFalse(analyze([row("garrison", **data)])["issues"])
        self.assertTrue(analyze([row("garrison", **(data | {"contacts":1}))])["issues"])
        self.assertTrue(analyze([row("garrison", **(data | {"mobile_after":1}))])["issues"])

    def test_ap070_quiet_mineral_cover_needs_real_value_and_reserve(self):
        row_data = dict(installed=0, required=3, cohort=3, contacts=0, mobile_after=2,
                        quiet_control=True, quiet_cells=8, quiet_value=400)
        self.assertFalse(analyze([row("garrison", **row_data)])["issues"])
        self.assertTrue(analyze([row("garrison", **(row_data | {"quiet_cells": 1}))])["issues"])
        self.assertTrue(analyze([row("garrison", **(row_data | {"mobile_after": 1}))])["issues"])

    def test_transport_and_missing_evidence(self):
        self.assertFalse(analyze([row("transport_recovery", cargo=2, offensive=False, post=[3,4])])["issues"])
        self.assertTrue(analyze([row("transport_recovery", cargo=2, offensive=True, post=[3,4])])["issues"])
        self.assertFalse(analyze([])["evidence_complete"])


if __name__ == "__main__":
    unittest.main()
