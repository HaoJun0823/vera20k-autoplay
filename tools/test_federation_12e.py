"""No-asset verifier/contract regressions, not native execution evidence."""
from pathlib import Path
import tempfile
import unittest

from tools import federation_12d_inventory as inventory
from tools import federation_12e as e
from tools.test_federation_12d import fixture, write_csv


def make_audit(root):
    fixture(root)
    write_csv(root/"residency-summary.csv",
              "tick,actors,staged,rolled_back,hash_before,hash_after,owners_equal,rng_equal,lifecycle_count",
              [(2,2,2,2,"a"*16,"a"*16,"true","true",0)])
    write_csv(root/"residency-actors.csv",
              "id,house,type,category,miner,bomb,spawn,slave,capture,cloak,reaches_all_expiries,reference_count",
              [(1,"Player","MTNK","Unit","false","true","false","false","false","false","false",1),
               (2,"Computer1","MTNK","Unit","false","false","false","false","false","false","false",1)])
    write_csv(root/"residency-refs.csv","source,role,slot,target,target_kind",
              [(1,"bomb_planter",0,2,"Entity"),(2,"native_expiry",0,42,"unresolved")])


class ResidencyTest(unittest.TestCase):
    def setUp(self):
        temp=tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root=Path(temp.name)/"audit"
        self.control=Path(temp.name)/"control"
        make_audit(self.root)
        fixture(self.control)

    def change(self,file,old,new):
        p=self.root/file
        text=p.read_text()
        self.assertIn(old,text)
        p.write_text(text.replace(old,new,1))

    def test_scope_and_blocked_semantics(self):
        doc=inventory.generate()
        counts,unknown,unverified=e.scope_review(doc)
        self.assertEqual(sum(counts.values()),853)
        self.assertEqual(unknown,436)
        self.assertEqual(unverified,853)
        doc["owners"].pop()
        with self.assertRaisesRegex(ValueError,"scope drift"):
            e.scope_review(doc)

    def test_same_owner_state_and_control(self):
        r=e.verify_residency(self.root,self.control,2)
        self.assertEqual(r["actors"],2)
        self.assertEqual(r["unresolved_references"],1)
        self.assertEqual(r["managers"]["bomb"],1)
        self.assertTrue(r["control_matched"])

    def test_fail_wrong_frame(self):
        with self.assertRaisesRegex(ValueError,"frontier"):
            e.verify_residency(self.root,expected_frame=1)

    def test_fail_missing_actor(self):
        self.change("residency-summary.csv","2,2,2,2,","2,2,1,2,")
        with self.assertRaisesRegex(ValueError,"incomplete"):
            e.verify_residency(self.root)

    def test_fail_rng(self):
        self.change("residency-summary.csv","true,true,0","true,false,0")
        with self.assertRaisesRegex(ValueError,"RNG"):
            e.verify_residency(self.root)

    def test_fail_lost_reference(self):
        self.change("residency-refs.csv","2,native_expiry,0,42,unresolved","")
        with self.assertRaises(ValueError):
            e.verify_residency(self.root)

    def test_fail_dangling_resolved_target(self):
        self.change("residency-refs.csv","1,bomb_planter,0,2,Entity","1,bomb_planter,0,4,Entity")
        with self.assertRaisesRegex(ValueError,"absent"):
            e.verify_residency(self.root)

    def test_no_false_control_match(self):
        self.change("hash-owners.csv","0,0,1,clocks,0000000000000000",
                    "0,0,1,clocks,ffffffffffffffff")
        with self.assertRaisesRegex(ValueError,"hash-owners"):
            e.verify_residency(self.root,self.control)


if __name__=="__main__":
    unittest.main()
