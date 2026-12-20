"""Strict static map compiler and manifest validation."""
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path

from tools.federation_split import (
    FlatMap, compile_map, generate_source, local, project, read_map,
    route, split, write_map,
)
from tools.federation_bench import compiled_layout


class SplitTests(unittest.TestCase):
    def fixture(self):
        # Small explicit lattice fixture: all features safely inside a tile.
        n, axis = 32, 2
        starts, ore, trees = [], {}, {}
        for r in range(4):
            ox,oy = r%2*64,r//2*64
            def global_cell(x,y):
                u,v = project(n,x,y)
                return local(n*axis,u+ox,v+oy)
            starts.extend([global_cell(30,30),global_cell(34,34)])
            ore[global_cell(30,32)] = (102, 7)
            trees[global_cell(32,30)] = "TREE03"
        return FlatMap(n*axis, starts, ore, trees)

    def test_round_trip_compile_and_manifest(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            scene=self.fixture()
            source=root/"source.map"
            write_map(source,scene,"Test source")
            self.assertEqual(read_map(source),scene)
            out=root/"regions"
            manifest=compile_map(source,out,2)
            self.assertEqual(manifest["source_starts"],8)
            self.assertEqual(sum(r["ore"] for r in manifest["regions"]),4)
            self.assertEqual(sum(r["trees"] for r in manifest["regions"]),4)
            self.assertEqual(manifest["terrain"],dict(source=8128,copied=8064,omitted_clear_seam=64))
            info,maps,starts=compiled_layout(out/"layout.json")
            self.assertEqual((len(maps),starts),(4,2))
            self.assertEqual(info,manifest)
            maps[0].write_text("modified")
            with self.assertRaisesRegex(ValueError,"hash mismatch"):
                compiled_layout(out/"layout.json")

    def test_guard_content_rejected(self):
        scene=self.fixture()
        # Source u=64 is a real authored cell but cannot be projected into
        # local diamond on the right side.
        xy=local(64,64,31)
        self.assertIsNone(route(32,2,xy))
        with self.assertRaisesRegex(ValueError,"seam/guard"):
            split(replace(scene,ore={**scene.ore,xy:(102,3)}),2)

    def test_unknown_section_and_invalid_codec_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)/"source.map"
            write_map(path,self.fixture(),"Test")
            original=path.read_text()
            path.write_text(original+"\n[Triggers]\nA=test\n")
            with self.assertRaisesRegex(ValueError,"unsupported sections"):
                read_map(path)
            path.write_text(original.replace("1=", "999=",1))
            with self.assertRaises(ValueError):
                read_map(path)

    def test_source_generation_rejects_too_small(self):
        with self.assertRaisesRegex(ValueError,"base spacing"):
            generate_source(250,2,30)

    def test_round_trip_feature_coordinates(self):
        scene=self.fixture()
        regions,routes,_=split(scene,2)
        for row in routes:
            self.assertEqual(route(32,2,tuple(row["source_cell"])),
                             (row["region"],tuple(row["local_cell"])))
        for xy,kind in scene.ore.items():
            r,p=route(32,2,xy)
            self.assertEqual(regions[r].ore[p],kind)
        for xy,kind in scene.trees.items():
            r,p=route(32,2,xy)
            self.assertEqual(regions[r].trees[p],kind)
