"""Synthetic no-asset regressions for the evidence verifier, not engine runs."""
import tempfile
import unittest
from pathlib import Path

from tools import federation_12e2 as ns
from tools.test_federation_12d import write_csv


def fixture(root):
    names=["GLOBAL0","MTNK","LATE"]
    write_csv(root/"manifest.csv","key,value",[
        ("schema","12E2-namespace-v1"),("backend","NamespaceProbe"),("match_partitioned","false"),
        ("client","false"),("mode_id",1),("difficulty","Hard"),("lanes",2),("block",256),
        ("frames",4),("tick_ms",15),("native_numeric_namespace_shared","false"),("names",len(names)),
        ("map_hash","0"*16),("rules_hash","1"*16),("rules_inputs_hash","2"*16),
        ("x0",1),("y0",1),("x1",17),("y1",17)])
    write_csv(root/"dictionary.csv","index,name",enumerate(names))
    for label,lane in [("control",None),("lane-0",0),("lane-1",1)]:
        objects=[]; actors=[]; rng=[]; summary=[]; houses=[]; dictionary=[]
        for f in (0,4):
            id_at=lambda n:n if lane is None else ns.lane_id(lane,2,n)
            objects.extend([(f,id_at(1),1,"EntityStore"),(f,id_at(257),257,"TerrainObjectStore")])
            actors.append((f,1,100,"GLOBAL0","MTNK","Unit",8,5,0,0,0,"",2048,1280,0,100,"false","true",0))
            summary.append((f,f,258,2,1,101))
            houses.append((f,0,"GLOBAL0"))
            dictionary.extend((f,i,n) for i,n in enumerate(names[:2] if lane is None and f==0 else names))
            rng.extend((f,stream,0,1,2,"00000001"*250) for stream in sorted(ns.STREAMS))
        for name,header,rows in (
            ("objects","frame,stable_id,ordinal,registry",objects),
            ("actors","frame,ordinal,native_numeric_id,house,type,category,rx,ry,level,sub_x,sub_y,exact_z,world_x,world_y,world_z,health,limbo,live_on_map,anchor_owner",actors),
            ("summary","frame,tick,next_ordinal,objects,actors,native_numeric_cursor",summary),
            ("houses","frame,index,name",houses),("dictionary","frame,index,name",dictionary),
            ("rng","frame,stream,disabled,index_a,index_b,words",rng)):
            write_csv(root/f"{label}-{name}.csv",header,rows)
    write_csv(root/"comparison.csv","frame,unique_stable_ids,duplicate_native_numeric_values",[(0,4,1),(4,4,1)])
    (root/"COMPLETE").write_text("namespace probe only")


class NamespaceTest(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root=Path(tmp.name)
        fixture(self.root)

    def change(self,name,old,new):
        path=self.root/name
        contents=path.read_text()
        self.assertIn(old,contents)
        path.write_text(contents.replace(old,new,1))

    def test_lane_blocks(self):
        ids=[ns.lane_id(i,32,n) for n in range(1,801) for i in range(32)]
        self.assertEqual(len(ids),len(set(ids)))
        self.assertLess(ns.lane_id(1023,1024,ns.MAX_ORDINAL-1),1<<53)
        with self.assertRaises(ValueError):
            ns.lane_id(0,2,ns.MAX_ORDINAL)

    def test_full_evidence(self):
        result=ns.verify(self.root)
        self.assertEqual(result["checkpoints"][4]["unique_stable_ids"],4)
        self.assertEqual(result["checkpoints"][4]["duplicate_native_numeric_values"],1)
        self.assertFalse(result["cross_owner_activation_ready"])

    def test_id_collision(self):
        self.change("lane-1-objects.csv","0,257,1,","0,1,1,")
        with self.assertRaisesRegex(ValueError,"outside creation lane"): ns.verify(self.root)

    def test_registry_missing(self):
        self.change("lane-1-objects.csv","0,769,257,TerrainObjectStore\n","")
        with self.assertRaisesRegex(ValueError,"incomplete object"): ns.verify(self.root)

    def test_dictionary_divergence(self):
        self.change("lane-1-dictionary.csv","0,2,LATE","0,2,WRONG")
        with self.assertRaisesRegex(ValueError,"actual dictionary"): ns.verify(self.root)

    def test_native_id_drift(self):
        self.change("lane-0-actors.csv","0,1,100,","0,1,101,")
        with self.assertRaisesRegex(ValueError,"projection differs"): ns.verify(self.root)

    def test_anchor_owner(self):
        self.change("lane-0-actors.csv","false,true,0","false,true,1")
        with self.assertRaisesRegex(ValueError,"incorrect world anchor"): ns.verify(self.root)

    def test_rng_drift(self):
        self.change("lane-0-rng.csv","00000001"*250,"00000002"*250)
        with self.assertRaisesRegex(ValueError,"RNG differs"): ns.verify(self.root)

    def test_numeric_collisions_recomputed(self):
        self.change("comparison.csv","4,4,1","4,4,0")
        with self.assertRaisesRegex(ValueError,"summary differs"): ns.verify(self.root)

    def test_reject_performance_label(self):
        self.change("manifest.csv","match_partitioned,false","match_partitioned,true")
        with self.assertRaisesRegex(ValueError,"not an isolated"): ns.verify(self.root)

    def test_missing_complete(self):
        (self.root/"COMPLETE").unlink()
        with self.assertRaisesRegex(ValueError,"incomplete"): ns.verify(self.root)


if __name__=="__main__":
    unittest.main()
