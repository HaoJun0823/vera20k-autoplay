import json
import unittest
from audit_ap066_advantage import analyze


def row(label, **fields):
    return label + " " + json.dumps(dict(house=0, tick=120, **fields))


def offer(key, lane, actors, **overrides):
    p = dict(key=key, lane=lane, actors=actors, score=10, target=100+key,
             committed=False, new_investment=False)
    p.update(overrides)
    return p


def strategy(offers, selected, protected=(), working_income=True):
    return row("ap066_strategy_choice", offers=offers, selected=selected,
               protected=protected, working_income=working_income)


class AdvantageAudit(unittest.TestCase):
    def test_disjoint_real_stock(self):
        a = offer(0, "Front", [1, 2])
        b = offer(1, "Raid", [3])
        self.assertEqual(analyze([strategy([a, b], [0, 1], [4])])["issues"], [])
        b["actors"] = [2]
        self.assertEqual(analyze([strategy([a, b], [0, 1])])["issues"][0]["issue"],
                         "duplicated_physical_actor")

    def test_guard_cannot_be_counted_twice(self):
        a = offer(0, "Front", [1])
        self.assertEqual(analyze([strategy([a], [0], [1])])["issues"][0]["issue"],
                         "duplicated_physical_actor")

    def test_new_raid_requires_working_income(self):
        p = offer(0, "Raid", [], new_investment=True)
        self.assertEqual(analyze([strategy([p], [0], working_income=False)])["issues"][0]["issue"],
                         "raid_purchase_without_working_income")

    def test_paid_or_held_commitment_not_phantom_ready_stock(self):
        p = dict(actor=None, stock=0, qualified=False, cost=0)
        self.assertFalse(analyze([row("ap066_pressure_options", intercept=False, options=[p])])["issues"])
        p["stock"] = 1
        self.assertEqual(analyze([row("ap066_pressure_options", intercept=False, options=[p])])["issues"][0]["issue"],
                         "phantom_pressure_stock")

    def test_new_plan_cannot_duplicate_target(self):
        a = offer(0, "Front", [1], target=8)
        b = offer(1, "Raid", [2], target=8)
        self.assertEqual(analyze([strategy([a,b], [0,1])])["issues"][0]["issue"], "fresh_duplicate_target")

    def test_contingency_is_for_aggregate_chain(self):
        data = dict(worker_risk=True, bay_risk=False, quote=500, free=1000, existing_tail=100,
                    chain_cost=500, selected=[dict(intent="Force", cost=250),dict(intent="Force", cost=250)])
        self.assertEqual(analyze([row("ap066_income_contingency", **data)])["issues"][0]["issue"],
                         "discretionary_batch_consumed_contingency")
        data["selected"] = [dict(intent="Protect", cost=500)]
        self.assertFalse(analyze([row("ap066_income_contingency", **data)])["issues"])

    def test_exact_l2_receipt(self):
        self.assertFalse(analyze([row("ap066_pressure_lease", actor=8, planned=8, arrival=False)])["issues"])
        self.assertFalse(analyze([row("ap066_pressure_lease", actor=9, planned=None, arrival=True)])["issues"])
        bad = analyze([row("ap066_pressure_lease", actor=8, planned=9, arrival=False)])
        self.assertEqual(bad["issues"][0]["issue"], "pressure_lease_without_exact_witness")

    def test_no_evidence_is_not_validation(self):
        self.assertFalse(analyze(["ap066_strategy_choice {bad"])["evidence_present"])
        self.assertFalse(analyze([strategy([offer(0,"Front",[1])],[0])],house=1)["evidence_present"])
