import json
import unittest
from audit_ap075_coordination import analyze


def line(marker, **kw):
    return "auto play: " + marker + " " + json.dumps(dict(tick=30, house=0) | kw)


def plan(**kw):
    return line("ap075_stock_plan", **(dict(rows=2, predicted_free=2, matched_leases=1,
        planned=[[10,[1,2,0]], [11,[2,1,0]]], matched=[[10,7,[1,2,0]]],
        edge_checks=9, candidate_edges=3, relocated=1, incomplete=False) | kw))


class AP075Coordination(unittest.TestCase):
    def test_exact_lease_confirmed(self):
        report = analyze([plan(), line("ap032_l2_ledger", event=dict(
            kind="stock_reserved", actor=10, lease=7, demand=[1,2,0]))])
        self.assertFalse(report["issues"])
        self.assertFalse(report["unknown"])
        self.assertEqual(report["counts"]["ledger_confirmed_matches"], 1)

    def test_missing_ledger_is_unknown_not_success(self):
        report = analyze([plan()])
        self.assertEqual(report["counts"]["ledger_confirmed_matches"], 0)
        self.assertEqual(report["unknown"][0]["kind"], "missing_exact_ledger_event")

    def test_duplicate_advisory_actor_and_budget(self):
        report = analyze([plan(planned=[[10,[1,2,0]], [10,[2,1,0]]], edge_checks=8193)])
        self.assertIn("duplicate_planned_actor", [i["kind"] for i in report["issues"]])
        self.assertIn("invalid_plan_counts_or_budget", [i["kind"] for i in report["issues"]])

    def test_parent_revision_only_direct_compatible(self):
        report = analyze([line("ap075_support_dependency", status="CompatibleCurrent",
            previous=[1,2,0], next=[1,4,0])])
        self.assertEqual(report["issues"][0]["kind"], "invalid_parent_lineage")

    def test_continuing_waypoint_requires_actual_destination(self):
        report = analyze([line("ap075_support_continue", actor=5, protected=[1,2],
            target=3, post=[4,4], native_destination=[4,5])])
        self.assertEqual(report["issues"][0]["kind"], "invalid_continuing_waypoint")


if __name__ == "__main__":
    unittest.main()
