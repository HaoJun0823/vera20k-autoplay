"""Verify source identity and exact per-region presentation alignment."""
import json
import tempfile
import unittest
from pathlib import Path

from tools.federation_split import compile_map, digest, read_map, write_map
from tools.federation_playable_layout import validate
from tools import test_federation_split


class PlayableLayoutTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        root = Path(self.tmp.name)
        self.source = root / "source.map"
        write_map(self.source, test_federation_split.SplitTests().fixture(), "Source")
        self.out = root / "regions"
        compile_map(self.source, self.out, 2)
        self.layout = self.out / "layout.json"

    def test_exact_source(self):
        result = validate(self.source, self.layout)
        self.assertEqual((result["size"], result["seats"], result["grid"]), (64, 8, "2x2"))
        self.assertEqual(len(result["region_maps"]), 4)

    def test_source_changed(self):
        self.source.write_text(self.source.read_text().replace("Name=Source", "Name=Other"))
        with self.assertRaisesRegex(ValueError, "source hash mismatch"):
            validate(self.source, self.layout)

    def test_region_digest_alone_not_enough(self):
        path = self.out / "region-0.map"
        scene = read_map(path)
        scene.ore.clear()
        write_map(path, scene, "Changed")
        manifest = json.loads(self.layout.read_text())
        manifest["regions"][0]["sha256"] = digest(path)
        manifest["regions"][0]["ore"] = 0
        self.layout.write_text(json.dumps(manifest))
        with self.assertRaises(ValueError):
            validate(self.source, self.layout)

    def test_tampered_start_routes(self):
        manifest = json.loads(self.layout.read_text())
        manifest["start_routes"][0]["source_cell"][0] += 1
        self.layout.write_text(json.dumps(manifest))
        with self.assertRaises(ValueError):
            validate(self.source, self.layout)
