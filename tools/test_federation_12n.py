# SPDX-License-Identifier: GPL-3.0-only
"""Contract tests only: synthesized evidence, never real native results."""
import copy
import json
import hashlib
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from tools import federation_12n as n

D = [0]*32


def b(tick):
    native = dict(tick=tick, binary_frame=tick, state_hash=100+tick, next_ordinal=5,
                  session=71, grant_sequence=tick, grant_start=tick*10, grant_end=tick*10+10,
                  consumed=tick*10, high_water=tick*10+10, dummy=[0]*8, map_globals_revision=0,
                  global_evidence=D.copy(), identity_evidence=D.copy())
    return {"native": native, "book": D.copy(), "pending": 0}


def census(tick):
    return dict(owner_hashes={key:tick for key in n.NATIVE_OWNERS}, types={"fixture":2},
                categories={"Unit":2}, region_foot=[1,1], foot_crossings=0,
                factory_products=0, actors=2, associations={key:0 for key in n.ASSOCIATIONS})


def trace(regional=True, diagnostic=True, start=0, count=3, workers=4):
    identity = dict(source=dict(build=D.copy(),map_hash=42,seed=17,computers=1,mode_id=1),
                    tick_ms=33,numeric_demand=512,rules_hash=1,rules_inputs_hash=2,
                    region_rects=[[0,0,10,10],[10,0,20,10]],halo=2,seat_owners=[0],
                    initial=b(0)["native"])
    houses = [dict(owner=0,name="Player",human=True,passive=False,bot=False,profile="Original",difficulty=0),
              dict(owner=1,name="Computer1",human=False,passive=False,bot=False,profile="Original",difficulty=0)]
    rows = [dict(kind="start",schema=n.SCHEMA,identity=identity,workers=workers,regional=regional,
                 diagnostic=diagnostic,requested=count,schedule=list(hashlib.sha256(b"").digest()),houses=houses,
                 boundary=b(start),sample=census(start) if diagnostic else None)]
    for tick in range(start+1,start+count+1):
        activity = {key:0 for key in n.COMMON_ACTIVITY}
        activity.update(house=2,strategy=1,team=2,production=False,team_changed=False,regional=None)
        if regional:
            activity["regional"] = {key:0 for key in n.REGIONAL_ACTIVITY}
            activity["regional"].update(stages=21,impacts=2,receivers=2,cross_receivers=2,
                                        participants=[[0,1,10,11],[1,0,11,10]] if diagnostic else [],
                                        observed=[["weapon","fixture"]] if diagnostic else [])
        rows.append(dict(kind="commit",tick=tick,boundary=b(tick),
                         native=dict(after=b(tick)["native"],order_keys=[],native_admitted_count=0,
                                     native_admissions=D.copy(),map_receipt=D.copy()),
                         management=[],receipts=[],elapsed_ns=1_000_000*tick,
                         sample=census(tick) if diagnostic else None,activity=activity))
    rows.append(dict(kind="finish",tick=start+count,frames=count,reason="Limit",
                     terminal=None,management=[],boundary=b(start+count)))
    return rows


def write(root, rows, complete=True):
    root.mkdir()
    (root/"trace.jsonl").write_text("".join(json.dumps(r)+"\n" for r in rows),encoding="utf-8")
    (root/"catalog.csv").write_text("registry,index,name,category,locomotor,regional_support\n"+
        "".join(f"{r},0,fixture,,,unverified\n" for r in sorted(n.REGISTRIES))+
        "object,1,unused,,,unverified\n",encoding="utf-8")
    if complete:
        (root/"COMPLETE").write_text(n.SCHEMA+"\n",encoding="utf-8")
    return root


class AcceptanceTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.ref = write(self.root/"ordinary",trace(regional=False))

    def tearDown(self):
        self.tmp.cleanup()

    def compare(self, rows, **kw):
        return n.compare([self.ref],[write(self.root/"candidate",rows)],**kw)

    def test_exact_native_parity_but_coverage_not_registration(self):
        result = self.compare(trace())
        self.assertTrue(result["equivalent"])
        report = result["right"]
        self.assertEqual(report["coverage"]["object"]["unobserved"],["unused"])
        self.assertEqual(report["coverage"]["weapon"]["observed"],1)
        self.assertEqual(report["coverage"]["superweapon"]["observed"],0)
        self.assertEqual(report["advance_ms"]["p95"],3)
        n.check_activity(report,require_cross=6,require_balanced=1,activity=["owner_changed:fog_alliances"],rules=["weapon:fixture"])
        with self.assertRaisesRegex(ValueError,"unobserved associated"):
            n.check_activity(report,states=["passenger"])
        with self.assertRaisesRegex(ValueError,"unobserved catalog"):
            n.check_activity(report,rules=["superweapon:fixture"])
        with self.assertRaisesRegex(ValueError,"insufficient"):
            n.check_activity(report,require_cross=7)
        with self.assertRaisesRegex(ValueError,"insufficient"):
            n.check_activity(report,require_balanced=2)

    def test_mid_run_owner_difference_rejected_despite_same_final_hash(self):
        rows=trace()
        rows[2]["sample"]["owner_hashes"]["projectiles"] ^= 1
        with self.assertRaisesRegex(ValueError,"tick 2.*projectiles"):
            self.compare(rows)

    def test_missing_owner_fails_closed(self):
        rows=trace()
        del rows[1]["sample"]["owner_hashes"]["interner"]
        with self.assertRaisesRegex(ValueError,"all native hash owners"):
            self.compare(rows)

    def test_commit_evidence_mismatch_even_if_native_hash_matches(self):
        rows=trace()
        rows[2]["native"]["map_receipt"][0]=1
        with self.assertRaisesRegex(ValueError,"tick 2.*native"):
            self.compare(rows)

    def test_management_receipt_mismatch(self):
        rows=trace()
        rows[2]["native"]["order_keys"]=[dict(owner=0,sequence=1)]
        with self.assertRaisesRegex(ValueError,"reservation/commit"):
            self.compare(rows)

    def test_reject_missing_middle_frame(self):
        rows=trace()
        del rows[1]
        with self.assertRaisesRegex(ValueError,"frontier"):
            self.compare(rows)

    def test_incomplete_or_trailing_trace(self):
        with self.assertRaisesRegex(ValueError,"completion marker"):
            n.compare([self.ref],[write(self.root/"incomplete",trace(),complete=False)])
        rows=trace()
        rows.append(rows[-1])
        with self.assertRaisesRegex(ValueError,"trailing"):
            self.compare(rows)

    def test_startup_ai_and_build_mismatch(self):
        rows=trace()
        rows[0]["houses"][1]["difficulty"]=2
        with self.assertRaisesRegex(ValueError,"Original Hard"):
            n.compare([self.ref],[write(self.root/"bad-ai",rows)])
        rows=trace()
        rows[0]["identity"]["source"]["build"][0]=1
        with self.assertRaisesRegex(ValueError,"startup mismatch"):
            self.compare(rows)

    def test_restart_segments_with_changed_workers(self):
        a=write(self.root/"first",trace(start=0,count=1,workers=1))
        bdir=write(self.root/"second",trace(start=1,count=2,workers=8))
        report=n.compare([self.ref],[a,bdir])
        self.assertEqual(report["right"]["frames"],3)
        rows=trace(start=1,count=2)
        rows[0]["boundary"]["book"][0]=1
        with self.assertRaisesRegex(ValueError,"frontier/book"):
            n.compare([self.ref],[a,write(self.root/"second-bad",rows)])

    def test_match_end_requires_explicit_short_budget_acceptance(self):
        rows=trace()
        end=dict(kind="finish",tick=1,frames=1,reason="MatchEnded",management=[],boundary=b(1),
                 terminal=dict(frontier=1,native_terminal_hash=7,score_finalized=True,order_keys=[]))
        rows=rows[:2]+[end]
        reference=trace(regional=False)[:2]+[copy.deepcopy(end)]
        a=write(self.root/"short-a",reference); bdir=write(self.root/"short-b",rows)
        with self.assertRaisesRegex(ValueError,"ended early"):
            n.compare([a],[bdir])
        self.assertEqual(n.compare([a],[bdir],allow_early_end=True)["stop"],"MatchEnded")
        rows[-1]["terminal"]["frontier"]=2
        with self.assertRaisesRegex(ValueError,"phantom"):
            n.compare([a],[write(self.root/"bad-end",rows)],allow_early_end=True)

    def test_timing_requires_separate_scope_and_explicit_bridge(self):
        rows=trace(diagnostic=False)
        bdir=write(self.root/"timing",rows)
        with self.assertRaisesRegex(ValueError,"mixed"):
            n.compare([self.ref],[bdir])
        result=n.compare([self.ref],[bdir],allow_timing_pair=True)
        self.assertFalse(result["both_diagnostic"])
        self.assertEqual(result["right"]["coverage"]["object"]["observed"],0)

    def test_wrong_regional_stage_and_empty_activity_fail(self):
        rows=trace()
        rows[1]["activity"]["regional"]["stages"]=20
        with self.assertRaisesRegex(ValueError,"broken regional"):
            self.compare(rows)
        with self.assertRaisesRegex(ValueError,"AI strategy"):
            n.check_activity({"activity":{}})

    def test_duplicate_json_and_nonobject_rejected(self):
        import io
        for data in (b'{"a":1,"a":2}\n',b'[]\n',b'{"a":NaN}\n',b'{"a":1}'):
            with self.assertRaises(ValueError):
                n.read_row(io.BytesIO(data))

    def test_schedule_digest_and_every_management_boundary(self):
        data=b"0 order 0:1:queue:2\n"
        rows=trace()
        rows[0]["schedule"]=list(hashlib.sha256(data).digest())
        row=copy.deepcopy(rows)
        row[0]["regional"]=False
        for turn in row[1:-1]:
            turn["activity"]["regional"]=None
        # Two otherwise identical traces that both forgot to dispatch a
        # scheduled order must not pass by equality alone.
        ref=write(self.root/"scheduled-ref",row)
        candidate=write(self.root/"scheduled-bad",rows)
        with self.assertRaisesRegex(ValueError,"schedule digest"):
            n.compare([ref],[candidate])
        with self.assertRaisesRegex(ValueError,"management count"):
            n.compare([ref],[candidate],schedule_data=data)
        ticket={"key":{"owner":0,"sequence":1},"frame":2}
        for turns in (rows,row):
            turns[1]["management"]=[{"ticket":ticket,"status":"Reserved"}]
            turns[1]["boundary"]["pending"]=1
            turns[2]["native"]["order_keys"]=[ticket["key"]]
            turns[2]["receipts"]=[{"ticket":ticket,"status":"FrameCommitted"}]
        good=n.compare([write(self.root/"scheduled-ref-good",row)],
                       [write(self.root/"scheduled-good",rows)],schedule_data=data)
        self.assertTrue(good["equivalent"])

    def test_preflight_rejects_cancel_after_c2_even_at_commit_frontier(self):
        for frontier in (2, 3):
            with self.subTest(frontier=frontier):
                data = f"0 order 0:1:queue:2\n{frontier} cancel 0:1\n".encode()
                with self.assertRaisesRegex(ValueError, "cannot cancel non-pending"):
                    n.validate_schedule_plan(data, 5)
        valid = b"0 order 0:1:queue:2\n1 cancel 0:1\n2 order 0:2:queue:3\n"
        self.assertEqual(n.validate_schedule_plan(valid, 5),
                         {"operations": 3, "pending_at_limit": 0})
        self.assertEqual(n.validate_schedule_plan(valid, 3)["pending_at_limit"], 1)
        with self.assertRaisesRegex(ValueError, "out-of-order"):
            n.validate_schedule_plan(b"0 order 0:2:queue:2\n", 5)

    def test_pending_restart_boundary_is_committed_not_next_frame(self):
        data = b"0 order 0:1:queue:2\n"
        self.assertEqual(n.validate_schedule_plan(data, 3, 1)["pending_at_split"], 1)
        self.assertEqual(n.validate_schedule_plan(data, 3, 2)["pending_at_split"], 0)
        data_at_split = b"1 order 0:1:queue:2\n"
        self.assertEqual(n.validate_schedule_plan(data_at_split, 3, 1)["pending_at_split"], 0)
        a, bdir = trace(start=0,count=1), trace(start=1,count=2)
        digest = list(hashlib.sha256(data).digest())
        for rows in (a, bdir):
            rows[0]["schedule"] = digest
        ticket = {"key": {"owner": 0, "sequence": 1}, "frame": 2}
        a[1]["management"] = [{"ticket": ticket, "status": "Reserved"}]
        a[1]["boundary"]["pending"] = a[-1]["boundary"]["pending"] = bdir[0]["boundary"]["pending"] = 1
        bdir[1]["native"]["order_keys"] = [ticket["key"]]
        bdir[1]["receipts"] = [{"ticket": ticket, "status": "FrameCommitted"}]
        result = n.audit([write(self.root/"pending-before",a),write(self.root/"pending-after",bdir)],schedule_data=data)
        self.assertEqual(result["segments"][0]["finish_pending"],1)
        self.assertEqual(result["segments"][1]["start_pending"],1)
        self.assertEqual(result["pending_at_finish"],0)
        schedule = self.root/"schedule.txt"
        schedule.write_bytes(data)
        args=SimpleNamespace(server=Path("server"),ra2_dir=Path("assets"),out=self.root/"bad-split",
            map="fixture",computers=1,frames=3,seed=17,mode=1,session=71,
            cols=2,rows=1,halo=2,tick_ms=66,numeric_demand=4096,workers=2,timeout=600,
            split=2,audit_only=True,schedule=schedule,plan=True,require_restart_pending=True)
        with self.assertRaisesRegex(ValueError,"restart pending gate"):
            n.execute(args)
        self.assertFalse(args.out.exists())

    def test_both_runs_drop_due_receipt_despite_correct_reservation(self):
        data = b"0 order 0:1:queue:2\n"
        rows = trace()
        rows[0]["schedule"] = list(hashlib.sha256(data).digest())
        ticket = {"key": {"owner": 0, "sequence": 1}, "frame": 2}
        rows[1]["management"] = [{"ticket": ticket, "status": "Reserved"}]
        rows[1]["boundary"]["pending"] = 1
        left = write(self.root/"missing-due-left", rows)
        right = write(self.root/"missing-due-right", rows)
        with self.assertRaisesRegex(ValueError, "due reservation commit receipts"):
            n.compare([left], [right], schedule_data=data)
        rows[2]["native"]["order_keys"] = [ticket["key"]]
        rows[2]["receipts"] = [{"ticket": ticket, "status": "FrameCommitted"}]
        rows[1]["boundary"]["pending"] = 0
        with self.assertRaisesRegex(ValueError, "pending reservation census"):
            n.audit([write(self.root/"wrong-pending", rows)], schedule_data=data)

    def test_cancelled_ticket_cannot_commit_and_retry_status_is_verified(self):
        data = b"0 order 0:1:queue:2\n1 cancel 0:1\n2 order 0:1:queue:2\n"
        rows = trace()
        rows[0]["schedule"] = list(hashlib.sha256(data).digest())
        ticket = {"key": {"owner": 0, "sequence": 1}, "frame": 2}
        rows[1]["management"] = [{"ticket": ticket, "status": "Reserved"}]
        rows[1]["boundary"]["pending"] = 1
        rows[2]["management"] = [{"ticket": ticket, "status": "Cancelled"}]
        rows[3]["management"] = [{"ticket": ticket, "status": "Cancelled"}]
        good = n.audit([write(self.root/"cancelled-retry", rows)], schedule_data=data)
        self.assertTrue(good["validated"])
        self.assertFalse(good["equivalence_checked"])
        rows[3]["management"][0]["status"] = "Reserved"
        with self.assertRaisesRegex(ValueError, "receipt/status"):
            n.audit([write(self.root/"bad-retry", rows)], schedule_data=data)
        rows[2]["native"]["order_keys"] = [ticket["key"]]
        rows[2]["receipts"] = [{"ticket": ticket, "status": "FrameCommitted"}]
        with self.assertRaisesRegex(ValueError, "due reservation commit receipts"):
            n.audit([write(self.root/"cancelled-commit", rows)], schedule_data=data)

    def test_terminal_due_orders_are_not_committed_and_pending_clears(self):
        data = b"0 order 0:1:queue:2\n"
        rows = trace()[:2]
        rows[0]["schedule"] = list(hashlib.sha256(data).digest())
        ticket = {"key": {"owner": 0, "sequence": 1}, "frame": 2}
        rows[1]["management"] = [{"ticket": ticket, "status": "Reserved"}]
        rows[1]["boundary"]["pending"] = 1
        rows.append(dict(kind="finish", tick=1, frames=1, reason="MatchEnded",
                         management=[], boundary=b(1),
                         terminal=dict(frontier=1, native_terminal_hash=7,
                                       score_finalized=True, order_keys=[ticket["key"]])))
        result = n.audit([write(self.root/"terminal-due", rows)], schedule_data=data,
                         allow_early_end=True)
        self.assertEqual(result["pending_at_finish"], 0)
        rows[-1]["terminal"]["order_keys"] = []
        with self.assertRaisesRegex(ValueError, "terminal attempted orders"):
            n.audit([write(self.root/"terminal-drop", rows)], schedule_data=data, allow_early_end=True)

    def test_roster_rejects_passive_or_extra_ai(self):
        rows = trace()
        rows[0]["houses"][1]["passive"] = True
        with self.assertRaisesRegex(ValueError, "Original Hard"):
            n.audit([write(self.root/"passive-ai", rows)])
        rows = trace()
        rows[0]["houses"].append(dict(rows[0]["houses"][1], owner=2, name="Computer2"))
        with self.assertRaisesRegex(ValueError, "unexpected active"):
            n.audit([write(self.root/"extra-ai", rows)])

    def test_matrix_records_matched_audit_timing_and_restart_results(self):
        server=self.root/"server"
        server.write_bytes(b"synthetic test executable")
        assets=self.root/"assets"; assets.mkdir()
        args=SimpleNamespace(server=server,ra2_dir=assets,out=self.root/"matrix",
            map="fixture",computers=1,frames=3,seed=17,mode=1,session=71,
            cols=2,rows=1,halo=2,tick_ms=33,numeric_demand=512,workers=2,timeout=10,
            split=1,audit_only=False,schedule=None,plan=False,cpus="0,1",
            require_cross=2,require_balanced=1,require_state=[],require_activity=["strategy"],
            require_rule=["weapon:fixture"],max_p95_ms=4,max_p99_ms=4,coverage_first=True)
        digest=list(hashlib.sha256(server.read_bytes()).digest())
        def pretend(cmd,**kw):
            option=lambda key:cmd[len(cmd)-1-cmd[::-1].index(key)+1]
            start=1 if "--resume" in cmd else 0
            rows=trace(regional="--ordinary" not in cmd,diagnostic="--timing-only" not in cmd,
                       start=start,count=int(option("--frames")),workers=int(option("--workers")))
            rows[0]["identity"]["source"]["build"]=digest
            write(Path(option("--acceptance-dir")),rows)
            return SimpleNamespace(returncode=0)
        with patch.object(n,"pin",return_value=[0,1]),patch.object(n.platform,"platform",return_value="synthetic"),patch.object(n.subprocess,"run",side_effect=pretend):
            n.execute(args)
            self.assertEqual(next(iter(n.matrix(args))), "parallel-audit")
            args.out = self.root/"failed-coverage"
            args.require_cross = 999
            with self.assertRaisesRegex(ValueError, "insufficient actual cross-region"):
                n.execute(args)
            failed = json.loads((args.out/"report.json").read_text())
            self.assertFalse(failed["complete"])
            self.assertEqual(list(failed["runs"]), ["parallel-audit"])
            self.assertFalse(failed["parallel_preflight"]["equivalence_checked"])
            args.out = self.root/"matrix"
        receipt=json.loads((args.out/"report.json").read_text())
        self.assertTrue(receipt["complete"])
        self.assertEqual(len(receipt["runs"]),7)
        self.assertEqual(receipt["mean_speedup"]["serial"],1)
        self.assertTrue(receipt["checks"]["restart-audit"]["equivalent"])

    def test_matrix_plan_is_matched_and_process_separated(self):
        args=SimpleNamespace(server=Path("server"),ra2_dir=Path("assets"),out=self.root/"run",
            map="fixture",computers=119,frames=18000,seed=17,mode=1,session=71,
            cols=2,rows=1,halo=2,tick_ms=66,numeric_demand=4096,workers=8,timeout=600,
            split=100,audit_only=False,schedule=None)
        plan=n.matrix(args)
        self.assertEqual(len(plan),7)
        self.assertIn("--ordinary",plan["ordinary-audit"][0][1])
        self.assertIn("--timing-only",plan["parallel-timing"][0][1])
        self.assertNotIn("--timing-only",plan["parallel-audit"][0][1])
        self.assertEqual(plan["serial-audit"][0][1][plan["serial-audit"][0][1].index("--workers")+1],"1")
        self.assertIn("--resume",plan["restart-audit"][1][1])
        self.assertFalse(args.out.exists())


if __name__ == "__main__":
    unittest.main()
