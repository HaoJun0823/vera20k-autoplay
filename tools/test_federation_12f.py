"""Synthetic no-asset verifier regressions. Not a retailer map or benchmark."""
import tempfile
import unittest
from pathlib import Path

from tools import federation_12f as proof
from tools.test_federation_12d import write_csv


def fixture(root):
    manifest = {
        "schema":"12F-native-map-v1","backend":"NativeMapProbe","stock_bootstraps":1,
        "partitioned_match":"false","client":"false","performance_evidence":"false","difficulty":"Hard",
        "mode_id":1,"seed":1,"map_hash":"0"*16,"rules_hash":"1"*16,"rules_inputs_hash":"2"*16,
        "frames":2,"interval":2,"tick_ms":15,"cols":2,"rows":2,"halo":1,
        "width":4,"height":4,"stride":512,"x0":0,"y0":0,"x1":4,"y1":4,"digest":"fnv1a64-debug-v1",
    }
    write_csv(root/"manifest.csv","key,value",manifest.items())
    cells=[(x,y) for y in range(4) for x in range(4) if (x,y)!=(0,0)]
    tables={k:[] for k in proof.COLUMNS}
    owner=lambda x,y:int(x>=2)+2*int(y>=2)
    contains=lambda p,x,y:(2*(p%2)-1<=x<2*(p%2)+3 and 2*(p//2)-1<=y<2*(p//2)+3)
    for tick in (0,2):
        halo_count=0
        for x,y in cells:
            index=y*4+x
            auth=owner(x,y)
            changed=(x,y)==(2,2) and tick==2
            revision=int(changed)
            digest=("b" if changed else "a")*16
            booleans=["false","true"]
            tables["source-cells"].append((tick,index,x,y,digest,0,0,1+revision,0,0,0,"false",0,"","",-1,
                "",0,"",0,16 if changed else 0,int((x,y) in [(1,2),(2,2)]),booleans[revision],"true","false",":".join(["2"]*13),0,"",0))
            tables["owner-cells"].append((tick,auth,index,revision,digest))
            for p in range(4):
                if p!=auth and contains(p,x,y):
                    halo_count+=1
                    tables["halo-cells"].append((tick,p,auth,index,revision,digest))
            if (x,y) in [(1,2),(2,2)]:
                tables["occupants"].append((tick,index,0,1,"Ground","","true"))
            if changed: tables["publications"].append((tick,auth,index,0,1,3))
        # Explicit queries for all actors and aliases, including holes.
        for p in range(4):
            for x,y in cells:
                auth=owner(x,y)
                revision=int((x,y)==(2,2) and tick==2)
                route="owned" if auth==p else "halo" if contains(p,x,y) else "remote"
                tables["queries"].append((tick,p,x,y,y*4+x,route,auth,revision if route!="remote" else ""))
                if route=="owned":
                    tables["queries"].append((tick,p,x-512,y+1,y*4+x,route,auth,revision))
            tables["queries"].append((tick,p,0,0,"","global_dummy","",""))
        tables["anchors"].append((tick,1,1,2,"true","false",2))
        tables["anchors"].append((tick,2,0,0,"false","true",""))
        tables["tubes"].append((tick,0,100,1,1,2,2,2,"2:3","3"*16))
        tables["bridges"].append((tick,0,1,1,2,2,"true","true"))
        tables["waypoints"].append((tick,1,1,2))
        if tick: tables["waypoints"].append((tick,2,2,2))
        tables["dictionary"].append((tick,0,"AMERICANS"))
        if tick: tables["dictionary"].append((tick,1,"LATE"))
        tables["tile-animations"].append((tick,0,1,1,"WATER",384,384,0,0))
        gd=("5" if tick else "4")*16
        tables["fringe"].append((tick,0,0,"8"*16,0,0,0,1,"",0))
        tables["frontiers"].append((tick,"6"*16,len(cells),len(cells),halo_count,int(bool(tick)),
            3 if tick else 0,int(bool(tick)),"true" if tick else "false",gd,gd,1,1,
            2 if tick else 1,1,4,2,"7"*16,2 if tick else 1,1))
    for name, header in proof.COLUMNS.items(): write_csv(root/(name+".csv"),header,tables[name])
    (root/"COMPLETE").write_text("stock map projection and checked halo publication only\n")


class NativeMapEvidence(unittest.TestCase):
    def setUp(self):
        temp=tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root=Path(temp.name)
        fixture(self.root)

    def change(self,name,old,new):
        p=self.root/name
        text=p.read_text()
        self.assertIn(old,text)
        p.write_text(text.replace(old,new,1))

    def test_full(self):
        result=proof.verify(self.root)
        self.assertEqual(result["checkpoints"][2]["changed_cells"],1)
        self.assertEqual(result["checkpoints"][2]["halo_writes"],3)
        self.assertEqual(result["checkpoints"][2]["multi_owner_occupants"],1)
        self.assertFalse(result["cross_owner_activation_ready"])

    def test_duplicate_owner(self):
        self.change("owner-cells.csv","0,0,1,0,","0,1,1,0,")
        with self.assertRaisesRegex(ValueError,"owner value differs"): proof.verify(self.root)

    def test_stale_halo(self):
        self.change("halo-cells.csv","2,0,3,10,1,","2,0,3,10,0,")
        with self.assertRaisesRegex(ValueError,"stale or incorrect halo"): proof.verify(self.root)

    def test_missing_halo(self):
        p=self.root/"halo-cells.csv"
        rows=p.read_text().splitlines()
        p.write_text("\n".join(rows[:-1])+"\n")
        with self.assertRaisesRegex(ValueError,"missing or surplus halo"): proof.verify(self.root)

    def test_wrong_index(self):
        self.change("source-cells.csv","0,1,1,0,","0,1,1,1,")
        with self.assertRaisesRegex(ValueError,"storage index"): proof.verify(self.root)

    def test_stale_publication(self):
        self.change("publications.csv","2,3,10,0,1,3","2,3,10,1,2,3")
        with self.assertRaisesRegex(ValueError,"publication receipt"): proof.verify(self.root)

    def test_bad_alias(self):
        self.change("queries.csv","0,0,-511,1,1,owned,","0,0,-510,1,1,owned,")
        with self.assertRaisesRegex(ValueError,"alias mismatch"): proof.verify(self.root)

    def test_global_dummy_not_remote(self):
        self.change("queries.csv","0,0,0,0,,global_dummy,,","0,0,0,0,,remote,1,")
        with self.assertRaisesRegex(ValueError,"query route"): proof.verify(self.root)

    def test_dictionary_remap(self):
        self.change("dictionary.csv","2,0,AMERICANS","2,0,SOVIETS")
        with self.assertRaisesRegex(ValueError,"dictionary prefix"): proof.verify(self.root)

    def test_occupant_order(self):
        self.change("occupants.csv","0,9,0,1,Ground","0,9,2,1,Ground")
        with self.assertRaisesRegex(ValueError,"occupant order"): proof.verify(self.root)

    def test_anchor_owner(self):
        self.change("anchors.csv","0,1,1,2,true,false,2","0,1,1,2,true,false,3")
        with self.assertRaisesRegex(ValueError,"anchor owner"): proof.verify(self.root)

    def test_missing_tube(self):
        p=self.root/"tubes.csv"
        p.write_text("\n".join(p.read_text().splitlines()[:-1])+"\n")
        with self.assertRaisesRegex(ValueError,"registry count"): proof.verify(self.root)

    def test_fringe_never_becomes_real_cell(self):
        self.change("fringe.csv","0,0,0,","0,1,0,")
        with self.assertRaisesRegex(ValueError,"fringe overlaps real Cell"): proof.verify(self.root)

    def test_false_performance_claim(self):
        self.change("manifest.csv","performance_evidence,false","performance_evidence,true")
        with self.assertRaisesRegex(ValueError,"not a stock projection"): proof.verify(self.root)

    def test_incomplete(self):
        (self.root/"COMPLETE").unlink()
        with self.assertRaisesRegex(ValueError,"incomplete"): proof.verify(self.root)


if __name__=="__main__":
    unittest.main()
