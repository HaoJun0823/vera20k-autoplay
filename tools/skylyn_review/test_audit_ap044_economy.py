import json
import unittest
from audit_ap044_economy import analyze


def line(label, row):
    return label + " " + json.dumps(row)


def protection(**changes):
    return dict(dict(site=5, count=1, qualified=1, threats=2, score=100), **changes)


def sample(**changes):
    return dict(dict(house=0, tick=120, baseline=True, owned=[5], gained=[], lost=[],
                     capture_goal_owned=[], miners=2, refineries=1, cash=800, spent=900), **changes)


class AP044Audit(unittest.TestCase):
    def test_protection_and_ownership(self):
        out = analyze([line("ap044_protection_review", dict(selected=5, options=[protection()])),
                       line("ap044_income_snapshot", sample()),
                       line("ap044_income_snapshot", sample(baseline=False, owned=[8], gained=[8], lost=[5],
                                                           capture_goal_owned=[8]))])
        self.assertTrue(out["evidence_complete"])
        self.assertEqual(out["counts"]["gained_observations"], 1)
        self.assertEqual(out["issues"], [])

    def test_no_guard_without_threat_or_stock(self):
        out = analyze([line("ap044_protection_review", dict(selected=5, options=[protection(qualified=0)]))])
        self.assertEqual(out["issues"][0]["issue"], "protection_without_real_stock_or_threat")

    def test_pressure_requires_witness_or_actual_commitment(self):
        p = dict(target=4, qualified=False, committed=False, cost=0)
        out = analyze([line("ap044_pressure_review", dict(intercept=False, selected=4, options=[p]))])
        self.assertEqual(out["issues"][0]["issue"], "unqualified_new_pressure_target")
        p["committed"] = True
        out = analyze([line("ap044_pressure_review", dict(intercept=False, selected=4, options=[p]))])
        self.assertEqual(out["issues"], [])

    def test_guard_post_must_stay_in_owned_region(self):
        p = dict(house=0, task=4, owned=False, distance=12)
        out = analyze([line("ap044_guard_step", p)])
        self.assertEqual(out["issues"][0]["issue"], "guard_outside_owned_subject_region")

    def test_no_purchase_for_protection_or_contest(self):
        rows = [line("ap031_l1_decision", dict(goal=g, current=[1, 0], detail={"allowance": {"quantity": 1}}))
                for g in ("ProtectIncome(4)", "Contest(5)", "Intercept(6)")]
        self.assertEqual(len(analyze(rows)["issues"]), 3)

    def test_memory_and_initial_baseline(self):
        out = analyze([line("ap044_income_snapshot", sample(gained=[5])),
                       line("ap035_asset_review", {"options": [{"remembered": True, "control_stock": 2}]})])
        self.assertEqual(len(out["issues"]), 2)
        self.assertFalse(out["evidence_complete"])

    def test_no_evidence_not_pass(self):
        self.assertFalse(analyze([])["evidence_complete"])
