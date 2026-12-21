"""12D source inventory, oracle evidence and isolated handoff contract tests.
All fixtures are synthetic file/contract tests, not retail game results.
"""
from dataclasses import replace
from pathlib import Path
import csv
import json
import tempfile
import unittest

from tools import federation_12d_inventory as inventory
from tools import federation_12d_oracle as oracle
from tools.federation_12d_transfer_contract import Actor, Handoff, Reference, validate_handoff


def write_csv(path, header, rows):
    with path.open("w", newline="", encoding="utf-8") as file:
        writer = csv.writer(file)
        writer.writerow(header.split(","))
        writer.writerows(rows)


def fixture(root: Path, workers=1, probe=True):
    root.mkdir()
    manifest = dict.fromkeys(oracle.MANIFEST, "0")
    manifest.update(schema=oracle.SCHEMA, backend="NativeStock", mode="Battle", mode_id="1",
                    compatibility="Retail", map="fixture", map_hash="a"*16,
                    rules_hash="b"*16, rules_inputs_hash="c"*16, final_hash="d"*16,
                    allies_allowed="true", rule_policy="fixture", difficulty="Hard",
                    seed="24301", computers="1", requested_frames="3", tick_ms="22",
                    interval="2", paced="false", committed_frames="3", final_tick="3",
                    stop_reason="Limit", workers=str(workers), probe_actor="1" if probe else "none",
                    terminal_scope="committed_boundary", terminal_tick="3", terminal_objects="2")
    write_csv(root/"manifest.csv", "key,value", sorted(manifest.items()))
    tables = {
        "catalog.csv": [(kind, 0, name, "Vehicle" if kind=="object" else "",
                         "Drive" if kind=="object" else "", "unverified")
                        for kind, name in zip(("object","weapon","warhead","projectile","superweapon"),
                                              ("MTNK","105mm","AP","Projectile","Nuke"))],
        "houses.csv": [(0, "Player", "true", "true", "Original", 1),
                       (1, "Computer1", "false", "false", "Original", 0)],
        "objects-start.csv": [(1, "Player", "MTNK", 8, 9, 0)],
        "objects-end.csv": [(1, "Player", "MTNK", 8, 9, 0),
                            (2, "Computer1", "MTNK", 12, 13, 0)],
        "hash-owners.csv": [(frame, frame, objects, owner, f"{i+frame:016x}")
                            for frame, objects in [(0,1),(2,2),(3,2)]
                            for i, owner in enumerate(oracle.NATIVE_OWNERS)],
        "identity-deltas.csv": [(0,0,1,0,1),(2,1,1,0,2),(3,2,0,0,2)],
        "terminal-hash-owners.csv": [(3,3,2,owner,f"{i+3:016x}")
                                     for i,owner in enumerate(oracle.NATIVE_OWNERS)],
        "receipts.csv": [(1,2,"NativeQueued")] if probe else [],
    }
    for name, rows in tables.items():
        write_csv(root/name, oracle.FILES[name], rows)
    (root/"COMPLETE").write_text(oracle.SCHEMA + "\n", encoding="utf-8")


class InventoryTest(unittest.TestCase):
    def test_current_declaration_baseline(self):
        doc = inventory.generate()
        self.assertEqual(doc, json.loads(inventory.BASELINE.read_text(encoding="utf-8")))
        self.assertGreater(len(doc["owners"]), 25)
        self.assertTrue(any(m["policy"]=="unclassified" for o in doc["owners"] for m in o["members"]))
        self.assertTrue(all(m["transfer"]=="unverified" for o in doc["owners"] for m in o["members"]))

    def test_nested_rust_members_and_cfg(self):
        kind, fields = inventory.declaration("""
        struct Example {
            #[cfg(test)] a: Vec<(u64, Option<Result<u32, String>>)>,
            #[cfg(not(test))] a: [Option<u64>; 2],
            /* comment, } */ pub(crate) b: fn(u32, u32) -> bool,
        }
        """, "Example")
        self.assertEqual(kind, "struct")
        self.assertEqual([f["name"] for f in fields], ["a","a","b"])
        self.assertIn("->", fields[-1]["signature"])
        with self.assertRaises(ValueError):
            inventory.declaration("struct Example { a: u32, a: bool }", "Example")


class OracleTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.a = Path(self.temp.name)/"a"
        self.b = Path(self.temp.name)/"b"
        fixture(self.a, 1)
        fixture(self.b, 7)

    def edit(self, file, old, new):
        p = self.b/file
        value = p.read_text()
        self.assertIn(old, value)
        p.write_text(value.replace(old, new, 1))

    def test_match_distinct_worker_budget(self):
        oracle.compare(oracle.read_evidence(self.a), oracle.read_evidence(self.b))

    def test_first_owner_difference(self):
        self.edit("hash-owners.csv", "0,0,1,clocks,0000000000000000", "0,0,1,clocks,ffffffffffffffff")
        with self.assertRaisesRegex(ValueError, "hash-owners.csv"):
            oracle.compare(oracle.read_evidence(self.a), oracle.read_evidence(self.b))

    def test_fail_missing_complete(self):
        (self.b/"COMPLETE").unlink()
        with self.assertRaises(OSError):
            oracle.read_evidence(self.b)

    def test_fail_state_owner_omission(self):
        p = self.b/"hash-owners.csv"
        p.write_text("\n".join(line for line in p.read_text().splitlines() if ",houses," not in line)+"\n")
        with self.assertRaisesRegex(ValueError, "owner schema"):
            oracle.read_evidence(self.b)

    def test_fail_bad_deltas(self):
        self.edit("identity-deltas.csv", "2,1,1,0,2", "2,1,2,0,2")
        with self.assertRaisesRegex(ValueError, "identity conservation"):
            oracle.read_evidence(self.b)

    def test_fail_wrong_ai(self):
        self.edit("houses.csv", "Computer1,false,false,Original,0", "Computer1,false,false,Vera,0")
        with self.assertRaisesRegex(ValueError, "AI controller"):
            oracle.read_evidence(self.b)

    def test_fail_probe_not_committed(self):
        self.edit("receipts.csv", "1,2,NativeQueued", "1,2,NotCommitted")
        with self.assertRaisesRegex(ValueError, "frontier"):
            oracle.read_evidence(self.b)

    def test_fail_receipt_refused(self):
        self.edit("receipts.csv", "1,2,NativeQueued", "1,2,NativeRefused")
        with self.assertRaisesRegex(ValueError, "probe was refused"):
            oracle.read_evidence(self.b)

    def test_early_native_end_not_labeled_a_commit(self):
        self.edit("manifest.csv", "requested_frames,3", "requested_frames,4")
        self.edit("manifest.csv", "stop_reason,Limit", "stop_reason,MatchEnded")
        self.edit("manifest.csv", "terminal_scope,committed_boundary", "terminal_scope,post_native_no_commit")
        self.edit("manifest.csv", "terminal_tick,3", "terminal_tick,4")
        p = self.b/"hash-owners.csv"
        p.write_text("\n".join(x for x in p.read_text().splitlines() if not x.startswith("3,"))+"\n")
        p = self.b/"identity-deltas.csv"
        p.write_text("\n".join(x for x in p.read_text().splitlines() if not x.startswith("3,"))+"\n")
        p = self.b/"terminal-hash-owners.csv"
        p.write_text(p.read_text().replace("3,3,2,", "3,4,2,"))
        with self.assertRaisesRegex(ValueError, "incomplete frame budget"):
            oracle.read_evidence(self.b)
        oracle.read_evidence(self.b, allow_early_end=True)

    def test_fail_content_drift(self):
        self.edit("manifest.csv", "map_hash,"+"a"*16, "map_hash,"+"b"*16)
        with self.assertRaisesRegex(ValueError, "map_hash"):
            oracle.compare(oracle.read_evidence(self.a), oracle.read_evidence(self.b))

    def test_fail_duplicate_actor(self):
        p = self.b/"objects-end.csv"
        p.write_text(p.read_text() + "2,Computer1,MTNK,12,13,0\n")
        with self.assertRaisesRegex(ValueError, "duplicate"):
            oracle.read_evidence(self.b)


class HandoffTest(unittest.TestCase):
    def setUp(self):
        # A cargo actor and its carrier refer to one another; a third actor
        # remains in the old owner with a live reference to the carrier.
        self.before = [
            Actor(1,0,0,"a"*64,"b"*64,(Reference("passenger",0,2),)),
            Actor(2,0,0,"c"*64,"d"*64,(Reference("transport",0,1),)),
            Actor(3,0,0,"e"*64,"f"*64,(Reference("target",0,1),)),
        ]
        self.after = [replace(self.before[0], owner_region=1, epoch=1),
                      replace(self.before[1], owner_region=1, epoch=1), self.before[2]]
        self.events = [Handoff(1,1,0,1,0), Handoff(2,2,0,1,0)]

    def test_group_and_foreign_reference(self):
        validate_handoff(self.before, self.after, self.events)

    def test_lost_actor(self):
        with self.assertRaises(ValueError):
            validate_handoff(self.before, self.after[:1]+self.after[2:], self.events)

    def test_extra_owner(self):
        with self.assertRaisesRegex(ValueError, "duplicate actor"):
            validate_handoff(self.before, self.after+[self.before[0]], self.events)

    def test_lost_manager_state(self):
        with self.assertRaisesRegex(ValueError, "manager/reference"):
            validate_handoff(self.before, [replace(self.after[0], manager_digest="0"*64), *self.after[1:]], self.events)

    def test_lost_reference(self):
        with self.assertRaisesRegex(ValueError, "manager/reference"):
            validate_handoff(self.before, [replace(self.after[0], references=()), *self.after[1:]], self.events)

    def test_missing_event(self):
        with self.assertRaisesRegex(ValueError, "unrecorded ownership"):
            validate_handoff(self.before, self.after, self.events[:1])


if __name__ == "__main__":
    unittest.main()
