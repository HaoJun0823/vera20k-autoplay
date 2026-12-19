import json
import unittest

from audit_ap032_procurement import audit


def row(marker, **kw):
    return marker + " " + json.dumps(dict(house=1, tick=10, **kw))


D = [1, 0]
ORIGIN = D + [0]
DETAIL = dict(allowance=dict(quantity=1, total_cost=500), deadline=20,
              substitutes=[dict(type_id=7, category="Vehicle", max_price=500)])


def decision():
    return row("ap031_l1_decision", previous=None, current=D, detail=DETAIL)


def quote(purchase=1, category="Vehicle"):
    return row("ap032_native_quote", purchase=purchase, decision=D, slot=0,
               type_id=7, category=category, cost=500)


def event(seq, kind, state, **kw):
    payload = dict(kind=kind, purchase=1, origin=ORIGIN, beneficiary=ORIGIN,
                   need="test", cost=500, state=state, detail=None)
    payload.update(kw)
    return row("ap032_l2_ledger", seq=seq, event=payload)


class Audit(unittest.TestCase):
    def test_valid_delivery_and_open_ticket(self):
        prefix = [decision(), quote(), event(1, "proposed", "Proposed"),
                  event(2, "admitted", "Admitted(1)"),
                  event(3, "executing", "Executing(1)")]
        open_result = audit(prefix)["1"]
        self.assertEqual(open_result["known_open_tickets"], 1)
        result = audit(prefix + [event(4, "ended", "Executing(1)",
                                      detail={"outcome": "Delivered(99)"})])["1"]
        self.assertEqual(result["violations"], [])
        self.assertEqual(result["known_open_tickets"], 0)
        self.assertTrue(result["complete_observed_lineage"])

    def test_wrong_category_and_cumulative_allowance(self):
        result = audit([decision(), quote(), quote(2, "Infantry")])["1"]
        self.assertEqual([x[1] for x in result["violations"]],
                         ["unauthorized_exact_product_or_price", "allowance_exceeded"])

    def test_gap_unknown_not_invented_predecessor(self):
        r = audit([event(7, "executing", "Executing(1)")])["1"]
        self.assertEqual(r["violations"], [])
        self.assertEqual(r["gaps"], 1)
        self.assertFalse(r["complete_observed_lineage"])

    def test_duplicates_and_missing_delivery_execution(self):
        lease = dict(kind="stock_reserved", actor=99, lease=1, demand=ORIGIN)
        events = [row("ap032_l2_ledger", seq=1, event=lease),
                  row("ap032_l2_ledger", seq=2, event={**lease, "lease": 2}),
                  decision(), quote(), event(3, "proposed", "Proposed"),
                  event(4, "ended", "Proposed", detail={"outcome": "Delivered(8)"})]
        errors = [x[1] for x in audit(events)["1"]["violations"]]
        self.assertEqual(errors, ["duplicate_stock_owner", "delivery_without_execution"])

    def test_transfer_preserves_origin_and_never_recharges(self):
        prefix = [decision(), quote(), event(1, "proposed", "Proposed"),
                  event(2, "admitted", "Admitted(1)"),
                  event(3, "executing", "Executing(1)")]
        r = audit(prefix + [event(4, "transferred", "Executing(1)",
                                  beneficiary=[2, 0, 0], detail={"from": ORIGIN})])["1"]
        self.assertEqual(r["violations"], [])
        self.assertEqual(r["quotes"], 1)
        r = audit(prefix + [event(4, "transferred", "Executing(1)",
                                  origin=[2, 0, 0], detail={"from": ORIGIN})])["1"]
        self.assertIn("immutable_origin_changed", [x[1] for x in r["violations"]])


if __name__ == "__main__":
    unittest.main()
