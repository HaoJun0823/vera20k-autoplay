"""Synthetic verifier regressions, not a retail run."""
import tempfile
import unittest
from pathlib import Path

from tools import federation_12e3 as probe
from tools.test_federation_12d import write_csv


def fixture(root):
    write_csv(root / "manifest.csv", "key,value", [
        ("schema", "12E3-handoff-v1"), ("backend", "NativeReceiverProbe"),
        ("stock_bootstraps", 1), ("receivers", 1), ("frames", 0),
        ("match_partitioned", "false"), ("published_migrations", 0), ("client", "false"),
        ("difficulty", "Hard"), ("mode_id", 1), ("seed", 5),
        ("map_hash", "0"*16), ("rules_hash", "1"*16), ("rules_inputs_hash", "2"*16),
        ("dictionary_names", 2), ("source_next_ordinal", 258), ("source_objects", 2),
        ("source_actors", 1), ("numeric_rows", 3), ("session", 1), ("lanes", 2),
        ("saved_prefix", 10), ("bootstrap_end", 1000), ("high_water", 1768),
        ("accepted", 1), ("rejected", 1), ("source_hash_before", "3"*16),
        ("source_hash_after", "3"*16), ("receiver_hash_before", "4"*16),
        ("receiver_hash_after", "4"*16), ("receiver_objects", 0),
        ("numeric_inventory_complete", "false"), ("world_membership_published", "false"),
    ])
    write_csv(root / "grants.csv", probe.GRANTS, [
        (0,64,0,1000,1000,1000,1,1000,1256,1000,1000),
        (1,512,0,1000,1000,1000,1,1256,1768,1256,1256),
    ])
    write_csv(root / "objects.csv", "id,kind", [(1,"EntityStore"),(513,"TerrainObjectStore")])
    write_csv(root / "actors.csv", probe.ACTORS, [
        (1,999,"true","false","true",1,"true","false","false","false","false","false",3),
    ])
    write_csv(root / "numeric.csv", "kind,numeric_id", [("actor",999),("house",998),("terrain",-2)])
    write_csv(root / "dictionary.csv", "index,source,receiver", [(0,"A","A"),(1,"MTNK","MTNK")])
    (root / "COMPLETE").write_text("one-bootstrap, zero-turn receiver rollback only\n")


class HandoffEvidence(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        fixture(self.root)

    def change(self, filename, old, new):
        p = self.root / filename
        text = p.read_text()
        self.assertIn(old, text)
        p.write_text(text.replace(old, new, 1))

    def test_recompute(self):
        result = probe.verify(self.root)
        self.assertEqual(result["high_water"], 1768)
        self.assertEqual(result["numeric_sentinels_by_kind"], {"terrain": 1})
        self.assertEqual(result["source_memberships"]["native_references"], 3)
        self.assertFalse(result["cross_owner_activation_ready"])
        self.assertFalse(result["performance_evidence"])

    def test_overlapping_grant(self):
        self.change("grants.csv", ",1,1256,1768,1256,1256", ",1,1200,1712,1200,1200")
        with self.assertRaisesRegex(ValueError, "noncanonical grant"):
            probe.verify(self.root)

    def test_id_spent_on_handoff(self):
        self.change("grants.csv", "1256,1000,1000", "1256,1000,1001")
        with self.assertRaisesRegex(ValueError, "spent numeric IDs"):
            probe.verify(self.root)

    def test_census_overlap(self):
        self.change("numeric.csv", "house,998", "house,999")
        with self.assertRaisesRegex(ValueError, "census collision"):
            probe.verify(self.root)

    def test_unseen_numeric_actor(self):
        self.change("numeric.csv", "actor,999", "actor,997")
        with self.assertRaisesRegex(ValueError, "census mismatch"):
            probe.verify(self.root)

    def test_wrong_stable_creation_lane(self):
        self.change("objects.csv", "513,Terrain", "257,Terrain")
        with self.assertRaisesRegex(ValueError, "outside creation lane"):
            probe.verify(self.root)

    def test_rollback_hash_drift(self):
        self.change("manifest.csv", "receiver_hash_after," + "4"*16, "receiver_hash_after," + "5"*16)
        with self.assertRaisesRegex(ValueError, "rollback hash differs"):
            probe.verify(self.root)

    def test_rejection_missing(self):
        self.change("manifest.csv", "rejected,1", "rejected,0")
        with self.assertRaisesRegex(ValueError, "acceptance/rejection"):
            probe.verify(self.root)

    def test_dictionary_mismatch(self):
        self.change("dictionary.csv", "1,MTNK,MTNK", "1,MTNK,HTNK")
        with self.assertRaisesRegex(ValueError, "dictionary mismatch"):
            probe.verify(self.root)

    def test_false_performance_claim(self):
        self.change("manifest.csv", "match_partitioned,false", "match_partitioned,true")
        with self.assertRaisesRegex(ValueError, "not a zero-turn"):
            probe.verify(self.root)

    def test_incomplete(self):
        (self.root / "COMPLETE").unlink()
        with self.assertRaisesRegex(ValueError, "incomplete"):
            probe.verify(self.root)


if __name__ == "__main__":
    unittest.main()
