import unittest
import json
from audit_ap046_initiative import analyze


def log(label, row):
    return label + " " + json.dumps(row)


def review(tick=100, **changes):
    front = dict(target=8, phase="Assemble", required=4, physical=1, actors=[11],
                 paid=1, provider=5, purchase=True, new_cost=1000, missing=2,
                 ticks_low=250, ticks_high=450, started=100, until=1000)
    front.update(changes)
    return dict(tick=tick, house=1, front=front, readiness_size=None, existing_line=1,
                mandates=[dict(goal="Attack(8)", max_new=1, threshold=4)])


def portfolio(**changes):
    opt = dict(root="Attack(8)", product=5, phased=False, chain_cost=1000,
               full_chain_cost=1000, ticks_high=450)
    opt.update(changes)
    return dict(tick=100, house=1, options=[opt])


class InitiativeAudit(unittest.TestCase):
    def run_rows(self, *rows):
        return analyze(log(label, row) for label, row in rows)

    def test_complete_matching_quote(self):
        out = self.run_rows(("ap046_initiative", review()), ("ap042_portfolio", portfolio()))
        self.assertTrue(out["evidence_complete"])
        self.assertEqual(out["issues"], [])

    def test_bad_gap_and_phased_chain(self):
        out = self.run_rows(("ap046_initiative", review(missing=3)),
                            ("ap042_portfolio", portfolio(phased=True, chain_cost=500)))
        self.assertEqual({i["issue"] for i in out["issues"]},
                         {"incorrect_physical_deficit", "front_deficit_phased_away", "portfolio_quote_mismatch"})

    def test_window_cannot_renew(self):
        out = self.run_rows(("ap046_initiative", review()),
                            ("ap046_initiative", review(200, started=200, until=1200)))
        self.assertIn("renewed_live_exact_window", [i["issue"] for i in out["issues"]])

    def test_stock_and_readiness_must_have_authority(self):
        r = review(phase="Exploit", purchase=False, physical=1, provider=None)
        r["mandates"].append(dict(goal="Muster", max_new=1))
        out = self.run_rows(("ap046_initiative", r))
        self.assertEqual({i["issue"] for i in out["issues"]},
                         {"exploit_without_physical_cohort", "attack_purchase_without_quote", "unapproved_readiness_purchase"})
        self.assertFalse(out["evidence_complete"])

    def test_assembly_and_missing_evidence(self):
        r = dict(tick=200, house=1, target=8, until=1000, members=2,
                 assembled=1, required=4, preparing=True, outcome="Ready")
        out = self.run_rows(("ap046_initiative", review()), ("ap046_assembly", r))
        self.assertIn("premature_assembly_release", [i["issue"] for i in out["issues"]])
        self.assertFalse(analyze([])["evidence_complete"])


if __name__ == "__main__":
    unittest.main()
