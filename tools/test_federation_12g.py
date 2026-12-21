"""Synthetic evidence tamper tests; no retail runtime or performance claim."""
import csv
from pathlib import Path
import tempfile
import unittest

from tools import federation_12g as proof


def write_csv(path,header,rows):
    with path.open("w",newline="",encoding="utf-8") as f:
        writer=csv.writer(f,lineterminator="\n")
        writer.writerow(header.split(","))
        writer.writerows(rows)


def fixture(root):
    manifest={
        "schema":"12G-native-foot-v1","backend":"NativeFootProbe","stock_bootstraps":1,
        "partitioned_match":"false","native_region_turns":0,"world_membership_published":"false",
        "client":"false","performance_evidence":"false","difficulty":"Hard","digest":"fnv1a64-debug-v1",
        "mode_id":1,"seed":7,"map_hash":"a"*16,"rules_hash":"b"*16,"rules_inputs_hash":"c"*16,
        "frames":3,"tick_ms":15,"width":4,"height":4,"stride":512,"cols":2,"rows":2,"halo":1,
        "x0":0,"y0":0,"x1":4,"y1":4,"orders":2,"order_source":"file","local_house":0,
        "min_crossings":1,"min_command_crossings":1,
    }
    write_csv(root/"manifest.csv","key,value",manifest.items())
    cells={(x,y):(y//2)*2+x//2 for y in range(4) for x in range(4) if (x,y)!=(0,0)}
    write_csv(root/"cells.csv","index,x,y,owner",[(y*4+x,x,y,o) for (x,y),o in cells.items()])
    write_csv(root/"catalog.csv","type_name,category,configured_locomotor",
        [("WALKER","Infantry","Walk"),("FLIER","Aircraft","Fly"),("SHIP","Unit","Ship"),("UNSEEN","Unit","Hover")])
    tables={name:[] for name in proof.COLUMNS}
    def foot(t,id,name,cat,loco,x,y,place,rev,epoch,member=True,air=False,layer="Ground",live=True,limbo=False):
        d=dict.fromkeys(proof.COLUMNS["feet"].split(","),"")
        d.update(frame=t,id=id,numeric_id=id+100,house=0 if id==1 else 1,type_ref=id,type_name=name,category=cat,
                 locomotor=loco,rx=x,ry=y,world_x=x*256+1,world_y=y*256,world_z=400 if air else 0,level=0,
                 exact_z=400 if air else "",sub_x_bits=65536,sub_y_bits=0,live=str(live).lower(),limbo=str(limbo).lower(),
                 on_bridge="false",layer=layer,logic="true",display_entries=1,occupation_enabled="true",pending_delete="false",
                 nav_kind="none",residence=place,revision=rev,route_epoch=epoch,digest=f"{id*100+rev:016x}",
                 memberships=int(member),air_slots=int(air))
        tables["feet"].append(tuple(d.values()))
        tables["actors"].append((t,id,cat))
        if member:
            tables["memberships"].append((t,id,x,y,cells.get((x,y),""),0,layer,2 if cat=="Infantry" else "","false"))
        if air:
            tables["air-slots"].append((t,id,x,y,cells.get((x,y),"")))
    for t in range(4):
        tables["actors"].append((t,99,"Structure"))
        if t==0:
            foot(t,1,"WALKER","Infantry","Walk",1,1,0,0,0)
            foot(t,2,"FLIER","Aircraft","Fly",0,0,"suspended",0,0,member=False,live=False,limbo=True,layer="Air")
            foot(t,3,"SHIP","Unit","Ship",3,3,3,0,0)
        elif t==1:
            foot(t,1,"WALKER","Infantry","Walk",2,2,3,1,1)
            foot(t,2,"FLIER","Aircraft","Fly",5,5,"outside",1,1,member=False,air=True,layer="Air")
            foot(t,3,"SHIP","Unit","Ship",1,2,2,1,1)
        elif t==2:
            foot(t,1,"WALKER","Infantry","Walk",3,2,3,2,1)
            foot(t,2,"FLIER","Aircraft","Fly",1,3,2,2,2,member=False,air=True,layer="Air")
        else:
            foot(t,1,"WALKER","Infantry","Walk",3,2,3,2,1)
            # Native category conversion, not a false crossing.
            tables["actors"].append((t,2,"Structure"))
    tables["orders"]=[(1,1,2,2,0,3,"true","file",0,0,"Halo",0),(1,3,1,2,3,2,"false","file",0,0,"Halo",0)]
    tables["routes"]=[
        (1,1,0,3,0,1,"true","true"),(1,2,"suspended","outside",0,1,"false","false"),
        (1,3,3,2,0,1,"true","false"),(2,2,"outside",2,1,2,"false","false"),
        (2,3,2,"",1,"","false","false"),(3,2,2,"",2,"","false","false")]
    tables["staged"]=[(1,1,0,3,101,"d"*16,"d"*16),(1,3,3,2,103,"d"*16,"d"*16)]
    # Compute fixture halo counts from the explicit 2x2 extent. Include
    # every real Cell whose Foot subset changed (fringe is global).
    rev={}
    halo_totals={}
    changed={1:[5,9,10,15],2:[9,10,11,13],3:[13]}
    for t,indices in changed.items():
        halo_totals[t]=0
        for index in indices:
            x,y=index%4,index//4
            auth=cells[x,y]
            subscribers={cells.get((xx,yy),(yy//2)*2+xx//2) for xx in range(max(0,x-1),min(3,x+1)+1)
                         for yy in range(max(0,y-1),min(3,y+1)+1)}-{auth}
            v=rev.get(index,0)
            tables["map-deltas"].append((t,index,auth,v,v+1,len(subscribers)))
            rev[index]=v+1
            halo_totals[t]+=len(subscribers)
    tables["frontiers"]=[
        (0,"d"*16,3,2,1,0,0,0,0,0,0,0),
        (1,"d"*16,3,2,0,1,2,1,3,len(changed[1]),halo_totals[1],2),
        (2,"e"*16,2,2,0,0,0,0,2,len(changed[2]),halo_totals[2],0),
        (3,"f"*16,1,1,0,0,0,0,1,len(changed[3]),halo_totals[3],0)]
    for name,header in proof.COLUMNS.items():
        write_csv(root/(name+".csv"),header,tables[name])
    write_csv(root/"coverage.csv","crossings,command_crossings",[(2,1)])
    (root/"COMPLETE").write_text("strict native Foot custody and map/route projection only\n")


class FootProof(unittest.TestCase):
    def setUp(self):
        temp=tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root=Path(temp.name)
        fixture(self.root)

    def mutate(self,name,predicate,changes,remove=False):
        path=self.root/(name+".csv")
        with path.open(newline="") as f:
            reader=csv.DictReader(f)
            header=",".join(reader.fieldnames)
            rows=list(reader)
        indices=[i for i,r in enumerate(rows) if predicate(r)]
        self.assertEqual(len(indices),1)
        if remove:
            rows.pop(indices[0])
        else:
            rows[indices[0]].update(changes)
        write_csv(path,header,[r.values() for r in rows])

    def test_complete(self):
        result=proof.verify(self.root)
        self.assertEqual(result["crossings"],2)
        self.assertEqual(result["command_crossings"],1)
        self.assertEqual(result["locomotors"],{"Ship":1,"Walk":1})
        self.assertEqual(result["uncrossed_catalog_types"],["FLIER","UNSEEN"])
        self.assertFalse(result["cross_owner_activation_ready"])

    def test_missing_marker(self):
        (self.root/"COMPLETE").unlink()
        with self.assertRaisesRegex(ValueError,"incomplete"):proof.verify(self.root)

    def test_wrong_owner(self):
        self.mutate("feet",lambda r:r["frame"]=="1" and r["id"]=="1",{"residence":"0"})
        with self.assertRaisesRegex(ValueError,"physical Foot owner"):proof.verify(self.root)

    def test_physical_position_not_retained_cell_selects_owner(self):
        # Cross the actual seam while retaining the old native Cell token.
        self.mutate("feet",lambda r:r["frame"]=="1" and r["id"]=="1",
                    {"rx":"1","ry":"1","sub_x_bits":str(257*65536),"sub_y_bits":str(256*65536)})
        self.assertEqual(proof.verify(self.root)["crossings"],2)

    def test_native_actor_census_no_filtered_foot(self):
        self.mutate("feet",lambda r:r["frame"]=="0" and r["id"]=="2",{},remove=True)
        with self.assertRaisesRegex(ValueError,"census and rows differ"):proof.verify(self.root)

    def test_outside_not_alias(self):
        self.mutate("feet",lambda r:r["frame"]=="1" and r["id"]=="2",{"residence":"1"})
        with self.assertRaisesRegex(ValueError,"physical Foot owner"):proof.verify(self.root)

    def test_stale_epoch(self):
        self.mutate("feet",lambda r:r["frame"]=="1" and r["id"]=="1",{"route_epoch":"0"})
        with self.assertRaisesRegex(ValueError,"route epoch"):proof.verify(self.root)

    def test_wrong_numeric(self):
        self.mutate("feet",lambda r:r["frame"]=="1" and r["id"]=="1",{"numeric_id":"400"})
        with self.assertRaisesRegex(ValueError,"numeric identity"):proof.verify(self.root)

    def test_missing_custody(self):
        self.mutate("staged",lambda r:r["id"]=="1",{},remove=True)
        with self.assertRaisesRegex(ValueError,"custody receipt"):proof.verify(self.root)

    def test_custody_no_mutation(self):
        self.mutate("staged",lambda r:r["id"]=="3",{"source_hash_after":"0"*16})
        with self.assertRaisesRegex(ValueError,"custody modified"):proof.verify(self.root)

    def test_stale_order_read(self):
        self.mutate("orders",lambda r:r["id"]=="1",{"cell_revision":"1"})
        with self.assertRaisesRegex(ValueError,"stale command Cell read"):proof.verify(self.root)

    def test_false_command_crossing(self):
        self.mutate("routes",lambda r:r["frame"]=="1" and r["id"]=="3",{"command_target_entered":"true"})
        with self.assertRaisesRegex(ValueError,"incorrect Foot route"):proof.verify(self.root)

    def test_wrong_member_owner(self):
        self.mutate("memberships",lambda r:r["frame"]=="1" and r["id"]=="1",{"cell_owner":"0"})
        with self.assertRaisesRegex(ValueError,"membership owner"):proof.verify(self.root)

    def test_missing_member(self):
        self.mutate("memberships",lambda r:r["frame"]=="1" and r["id"]=="1",{},remove=True)
        with self.assertRaisesRegex(ValueError,"lost Foot occupancy"):proof.verify(self.root)

    def test_foot_sub_cell(self):
        self.mutate("feet",lambda r:r["frame"]=="1" and r["id"]=="1",{"world_x":"512"})
        with self.assertRaisesRegex(ValueError,"world/sub-cell"):proof.verify(self.root)

    def test_gate_false_pass(self):
        self.mutate("manifest",lambda r:r["key"]=="min_crossings",{"value":"3"})
        with self.assertRaisesRegex(ValueError,"coverage gate CLOSED"):proof.verify(self.root)

    def test_missing_frame(self):
        self.mutate("frontiers",lambda r:r["frame"]=="2",{},remove=True)
        with self.assertRaisesRegex(ValueError,"committed frontier"):proof.verify(self.root)

    def test_membership_requires_same_frame_map_delta(self):
        self.mutate("map-deltas",lambda r:r["frame"]=="1" and r["index"]=="5",{},remove=True)
        with self.assertRaisesRegex(ValueError,"without same-frontier Cell"):proof.verify(self.root)

    def test_wrong_cell_halo(self):
        self.mutate("map-deltas",lambda r:r["frame"]=="1" and r["index"]=="10",{"halo_writes":"0"})
        with self.assertRaisesRegex(ValueError,"wrong native Cell halo"):proof.verify(self.root)

    def test_no_fake_performance(self):
        self.mutate("manifest",lambda r:r["key"]=="performance_evidence",{"value":"true"})
        with self.assertRaisesRegex(ValueError,"not a native Foot correctness"):proof.verify(self.root)


if __name__=="__main__":
    unittest.main()
