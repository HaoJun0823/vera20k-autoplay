import json
import unittest

from audit_ap029_commitments import PREFIX, audit


def line(seq, event, before=None, after=None, **extra):
    return PREFIX + json.dumps({"schema":1,"house_id":1,"event":event,"sequence":seq,
                                "previous":before,"next":after,**extra})


def task(i):
    return {"id":i,"actor":7}


class CommitmentAudit(unittest.TestCase):
    def test_rejected_proposal_does_not_replace_committed_task(self):
        a,b,c=map(task,[1,2,3])
        result=audit([line(1,"assigned",after=a),line(2,"proposal_rejected",a,b),
                      line(3,"replaced",a,c),line(4,"retired",c,reason="ScopeReleased")])["1"]
        self.assertTrue(result["complete_prefix"])
        self.assertEqual(result["known_live_assignments"],0)
        self.assertEqual(result["violations"],[])
        self.assertEqual(result["events"]["end:ScopeReleased"],1)

    def test_wrong_predecessor_and_duplicate_assignment(self):
        a,b,c=map(task,[1,2,3])
        result=audit([line(1,"assigned",after=a),line(2,"assigned",after=b),
                      line(3,"retired",c,reason="Released")])["1"]
        self.assertEqual([v[1] for v in result["violations"]],
                         ["duplicate_active_actor","wrong_predecessor"])

    def test_explicit_history_gap_is_not_a_false_failure(self):
        gap=line(0,"history_gap",discarded_through=10)
        result=audit([line(1,"assigned",after=task(1)),gap,
                      line(11,"retired",task(3),reason="Unconfirmed")])["1"]
        self.assertFalse(result["complete_prefix"])
        self.assertEqual(result["gaps"],1)
        self.assertEqual(result["violations"],[])


if __name__ == "__main__":
    unittest.main()
