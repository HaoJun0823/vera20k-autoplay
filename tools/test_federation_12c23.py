"""Padded geometry, ownership and committed crossing evidence (no retail assets)."""
import csv
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path

from tools.federation_12a import read_crossing_audit, read_travel_metrics, TRAVEL_METRICS
from tools.federation_playable_layout import validate
from tools.federation_split import (
    FlatMap, cells, compile_map, local, padded_route, playable, project,
    split_padded, write_map,
)


def fixture():
    # Both seams and their intersection have real source content. The old
    # compiler correctly refuses this fixture (artificial guard strips).
    size=64
    starts=[local(size,u,v) for u,v in (
        (25,26),(35,36),(89,26),(99,36),(25,90),(35,100),(89,90),(99,100))]
    ore={local(size,64,31):(102,3),local(size,31,64):(102,7)}
    trees={local(size,64,63):"TREE03",local(size,63,64):"TREE03"}
    return FlatMap(size,starts,ore,trees)


class PaddedTests(unittest.TestCase):
    def test_exact_owned_playable_set_and_seam_features(self):
        scene=fixture()
        regions,routes,terrain=split_padded(scene,2)
        expected={project(64,*xy) for xy in cells(64) if playable(64,xy)}
        seen=set()
        overlaps=0
        for i,r in enumerate(regions):
            self.assertEqual(r.size,48)
            left,top,width,height=r.local_size
            for xy in cells(r.size):
                u,v=project(r.size,*xy)
                if not(2*left<u<2*(left+width) and 2*top<=v<=2*(top+height)+1):
                    continue
                u-=16;v-=16
                if not(0<=u<64 and 0<=v<64):
                    self.assertEqual(u,-1)
                    overlaps+=1
                    continue
                world=(u+(i%2)*64,v+(i//2)*64)
                self.assertNotIn(world,seen)
                seen.add(world)
        self.assertEqual(seen,expected)
        self.assertEqual(terrain["source_playable"],len(expected))
        self.assertEqual(terrain["source"],terrain["copied"])
        self.assertEqual(terrain["omitted_clear_seam"],0)
        self.assertGreater(overlaps,0)
        for field in ("ore","trees"):
            for xy,data in getattr(scene,field).items():
                owner,point=padded_route(32,2,xy)
                self.assertEqual(getattr(regions[owner],field)[point],data)
        for row in routes:
            self.assertEqual(padded_route(32,2,tuple(row["source_cell"])),
                             (row["region"],tuple(row["local_cell"])))

    def test_compile_validate_opt_in_and_hash(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp);source=root/"source.map"
            write_map(source,fixture(),"Padded test")
            out=root/"padded";m=compile_map(source,out,2,8)
            self.assertEqual((m["version"],m["padding"],m["native_size"]),(2,8,48))
            with self.assertRaisesRegex(ValueError,"padded"):
                validate(source,out/"layout.json")
            info=validate(source,out/"layout.json",allow_padded=True)
            self.assertEqual((info["seats"],info["padding"]),(8,8))
            (out/"region-0.map").write_text("changed")
            with self.assertRaisesRegex(ValueError,"hash"):
                validate(source,out/"layout.json",allow_padded=True)
        with self.assertRaisesRegex(ValueError,"outside playable"):
            scene=fixture()
            split_padded(replace(scene,ore={**scene.ore,local(64,4,31):(102,2)}),2)

    def test_crossing_receipt_projection_parity_and_continuity(self):
        fields=("frame","global_origin","global_serial","source","destination","source_id","destination_id",
                "source_x","source_y","destination_x","destination_y","source_u","source_v",
                "destination_u","destination_v")
        def receipt(frame,src,dst,source_id,dest_id,s,d):
            native=lambda i,w:local(48,w[0]-i%2*64+16,w[1]-i//2*64+16)
            return dict(zip(fields,(frame,0,1,src,dst,source_id,dest_id,*native(src,s),*native(dst,d),*s,*d)))
        rows=[receipt(1,0,1,10,20,(63,32),(64,33)),receipt(3,1,3,20,30,(80,63),(81,64))]
        activity=[dict(crossed=1),dict(crossed=0),dict(crossed=1)]
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            def write():
                with (path/"crossing-audit.csv").open("w",newline="") as f:
                    w=csv.DictWriter(f,fields);w.writeheader();w.writerows(rows)
            write()
            self.assertEqual(len(read_crossing_audit(path,activity,4,48,8)),2)
            rows[1]=receipt(3,1,3,99,30,(80,63),(81,64));write()
            with self.assertRaisesRegex(ValueError,"continuity"):
                read_crossing_audit(path,activity,4,48,8)
            rows[1]=receipt(3,1,3,20,30,(80,61),(81,64));write()
            with self.assertRaisesRegex(ValueError,"nonadjacent"):
                read_crossing_audit(path,activity,4,48,8)
            rows.pop();write()
            with self.assertRaisesRegex(ValueError,"count mismatch"):
                read_crossing_audit(path,activity,4,48,8)

    def test_padded_atlas_and_crossing_counter_required(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            metrics=dict.fromkeys(TRAVEL_METRICS,0)
            metrics.update(crossed=2,adjacent_crossed=2)
            audit=dict(crossed=2,travel_rejected=0,travel_retried=0,travel_projectile_wait_frames=0)
            def write():
                with (path/"travel-audit.csv").open("w",newline="") as f:
                    w=csv.writer(f);w.writerow(["metric","value"]);w.writerows(metrics.items())
            write()
            with (path/"seam-atlas.csv").open("w",newline="") as f:
                w=csv.writer(f);w.writerow(["source","destination","paired_tangents","sampled_tangents","min_gap_lattice","max_gap_lattice","adjacent_pairs"])
                for a in range(4):
                    for b in range(4):
                        if abs(a%2-b%2)+abs(a//2-b//2)==1:
                            w.writerow([a,b,32,16,2,2,32])
            self.assertEqual(read_travel_metrics(path,audit,0,4,8)["travel_metrics"]["adjacent_crossed"],2)
            metrics["adjacent_crossed"]=1;write()
            with self.assertRaisesRegex(ValueError,"not proven adjacent"):
                read_travel_metrics(path,audit,0,4,8)


if __name__=="__main__":
    unittest.main()
