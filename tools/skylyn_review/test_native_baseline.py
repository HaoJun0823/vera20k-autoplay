import json
import tempfile
from pathlib import Path
import unittest
from unittest.mock import patch

import native_baseline as nb
import ap090_gate

DATA=nb.load()
CASE=DATA["cases"]["hillbtwn-engineer"]
V=DATA["versions"]
PREFIX=f"""autoplay-match: Libya on {CASE['map']}, seed {CASE['seed']}, 10059 ticks, 512 per frame
autoplay-match: profile_rules rules_hash=1234567890abcdef vera_enabled=true game_speed=0
autoplay-match: ai_profile house=enemy human=false profile=Original difficulty=Hard
"""
PERF="""auto play: stable_u13_profile tick=600 samples=600 own=8 known=2 mean_us=110 peak_us=800 orders=4 intents=3 phase_mean_us observation=10
auto play: stable_u19_latency tick=600 samples=600 p95_upper_us=250 buckets=[500,100,0,0,0,0,0,0,0,0,0]
"""
END="autoplay-match: timeout at tick 10059\n"

def log(candidate, host=None):
    return (PREFIX+f"auto play: skylyn_revision tick=600 candidate={candidate} parent=AP-072 contract=5\n"
            +(f'auto play: ap072_host_profile {{"baseline":"{host}","decision_profile":true}}\n' if host else "")
            +PERF+END)

class NativeBaselineTests(unittest.TestCase):
    def test_replay_config_and_cli(self):
        cmd=nb.make_command(Path("binary"),Path("retail"),CASE)
        for flag,value in (("--seed","579584406"),("--country","libya"),("--opponent","libya"),
                           ("--original-ai","1"),("--team","3"),("--tech","10"),("--ticks","10059")):
            self.assertEqual(cmd[cmd.index(flag)+1],value)
        self.assertNotIn("--replay-out",cmd)

    def test_legacy_identity_is_not_relabelled(self):
        a=nb.assess(log("AP-073","AP-073"),CASE,V["AP-077"],0)
        self.assertTrue(a["eligible"])
        self.assertEqual(a["native_stamps"],["AP-073"])
        self.assertFalse(nb.assess(log("AP-073","AP-073"),CASE,V["AP-099"],0)["eligible"])
        self.assertTrue(nb.assess(log("AP-073","AP-099"),CASE,V["AP-099"],0)["eligible"])
        self.assertTrue(nb.assess(log("AP-022"),CASE,V["AP-022"],0)["eligible"])

    def test_ap100_rejects_legacy_missing_mixed_or_malformed(self):
        self.assertTrue(nb.assess(log("AP-100","AP-100"),CASE,V["AP-100"],0)["eligible"])
        for bad in (log("AP-073","AP-100"),log("AP-100"),
                    log("AP-100","AP-099"),log("AP-100","AP-100")+
                    'auto play: ap072_host_profile {"baseline":"AP-099"}\n',
                    log("AP-100","AP-100")+'auto play: ap072_host_profile {\n'):
            self.assertEqual(nb.assess(bad,CASE,V["AP-100"],0)["status"],"protocol_error")

    def test_ap101_identity_and_access_wait_receipts(self):
        self.assertTrue(nb.assess(log("AP-101","AP-101"),CASE,V["AP-101"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-100","AP-100"),CASE,V["AP-101"],0)["eligible"])
        events=nb.event_summary(
            'auto play: ap072_capture_veto {"native_check":"PerimeterUnknown","disposition":"AccessWait"}\n'
            'auto play: ap072_capture_veto {"native_check":"RouteUnsafe","disposition":"NativeOrExposure"}\n'
            'auto play: ap101_capture_access_wait tick=60 actor=7 target=8\n')
        self.assertEqual(events["capture_veto_dispositions"],{"AccessWait":1,"NativeOrExposure":1})
        self.assertEqual(events["ap101_capture_access_wait"],1)
        self.assertIsNone(nb.event_summary("")["ap101_capture_access_wait"])

    def test_ap102_quota_and_veto_diagnostics_distinguish_real_revision(self):
        self.assertTrue(nb.assess(log("AP-102","AP-102"),CASE,V["AP-102"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-101","AP-101"),CASE,V["AP-102"],0)["eligible"])
        rows=[]
        for before,after in [(10,8),(8,10),(10,10)]:
            rows.append("auto play: ap072_duty_replace "+json.dumps({
                "previous_decision":[39,1,0],"next_decision":[39,2,0],
                "previous_goal":"Defense","next_goal":"Defense",
                "previous_threshold":before,"next_threshold":after}))
        rows.append('auto play: ap102_quota_hold {"raw":8,"held":10,"new_purchase":false}')
        rows.append('auto play: ap102_veto_transfer {"count":1}')
        summary=nb.event_summary("\n".join(rows))
        self.assertEqual(summary["same_goal_replacements_by_goal"],{"Defense":3})
        self.assertEqual(summary["same_goal_threshold_changes"],{"increased":1,"decreased":1,"unchanged":1})
        self.assertEqual(summary["ap102_quota_hold"],1)
        self.assertEqual(summary["ap102_veto_transfer"],1)
        self.assertIsNone(nb.event_summary("")["same_goal_threshold_changes"])

    def test_nonterminal_and_failures_preserved(self):
        correct=log("AP-100","AP-100")
        self.assertEqual(nb.assess(correct,CASE,V["AP-100"],0)["status"],"probe_limit")
        self.assertEqual(nb.assess(correct,CASE,V["AP-100"],1)["status"],"process_error")
        self.assertEqual(nb.assess(correct,CASE,V["AP-100"],None,wall_limit=True)["status"],"wall_limit")
        self.assertEqual(nb.assess(correct.replace(END,""),CASE,V["AP-100"],0)["status"],"protocol_error")
        self.assertEqual(nb.assess(correct.replace(END,"autoplay-match: timeout at tick 1\n"),CASE,V["AP-100"],0)["status"],"protocol_error")
        self.assertEqual(nb.assess(correct.replace("profile=Original","profile=Vera"),CASE,V["AP-100"],0)["status"],"protocol_error")

    def test_profile_weighting_and_p95_bound(self):
        prof=nb.profile_windows(PERF)
        self.assertEqual(prof["status"],"observed")
        self.assertEqual(nb.aggregate(prof["windows"])["p95_bucket_upper_us"],250)
        self.assertEqual(nb.profile_windows(PERF+PERF)["status"],"invalid")
        self.assertEqual(nb.profile_windows(PERF.replace("500,100","500,1"))["status"],"invalid")
        self.assertEqual(nb.profile_windows("")["status"],"not_recorded")
        self.assertIsNone(nb.aggregate([]))
        self.assertIsNone(nb.aggregate(nb.profile_windows(PERF.splitlines()[0])["windows"])["p95_bucket_upper_us"])

    def test_missing_evidence_is_null(self):
        d=nb.event_summary("")
        self.assertIsNone(d["ap072_duty_replace"])
        self.assertIsNone(d["same_goal_decision_replacements"])
        self.assertIsNone(d["observed_engineer_ids"])

    def test_replacements_and_veto(self):
        d=nb.event_summary('auto play: ap072_duty_replace {"previous_decision":[50,1,0],"next_decision":[50,2,0],"previous_goal":"Muster","next_goal":"Muster"}\n'
                           'auto play: ap072_capture_veto {"native_check":"PerimeterUnreachable"}\n'
                           'auto play: rc12_r11_capture_queued tick=1 actor=2 role=engineer target=3\n')
        self.assertEqual(d["same_goal_decision_replacements"],1)
        self.assertEqual(d["capture_queued_engineer"],1)
        self.assertEqual(d["veto_native_checks"],{"PerimeterUnreachable":1})

    def test_compare_requires_eligible_same_inputs_rules_and_windows(self):
        plan=dict(case=CASE,manifest_sha256="abc",retail_inputs={"a":"b"},environment={"x":"1"},machine={"cpu":"x"})
        a={"plan":dict(plan,candidate="AP-022"),"result":nb.assess(log("AP-022"),CASE,V["AP-022"],0)}
        b={"plan":dict(plan,candidate="AP-100"),"result":nb.assess(log("AP-100","AP-100"),CASE,V["AP-100"],0)}
        self.assertEqual(nb.compare(a,b)["status"],"COMPARABLE_PREFIX")
        self.assertEqual(nb.compare(a,b)["performance"]["baseline"]["mean_us"],110.0)
        for key in ("case","retail_inputs","environment","machine"):
            bad={"plan":dict(b["plan"],**{key:None}),"result":b["result"]}
            self.assertEqual(nb.compare(a,bad)["status"],"NOT_COMPARABLE")
        b["result"]["rules_hash"]="different"
        self.assertEqual(nb.compare(a,b)["status"],"NOT_COMPARABLE")

    def test_reject_inherited_uncontrolled_behavior_flags(self):
        with patch.dict(nb.os.environ,{"AUTOPLAY_SKYLYN_AP023":"0"},clear=True):
            with self.assertRaises(ValueError):
                nb.environment()
        with patch.dict(nb.os.environ,{},clear=True):
            self.assertEqual(nb.environment()["AUTOPLAY_U13_PROFILE"],"1")

    def test_read_run_revalidates_raw_log_and_receipt(self):
        with tempfile.TemporaryDirectory() as d:
            folder=Path(d)
            plan={"candidate":"AP-077","case":CASE,"manifest_sha256":nb.sha(nb.MANIFEST),
                  "source_head":V["AP-077"]["source_heads"][0]}
            (folder/"run.json").write_text(json.dumps(plan))
            (folder/"match.log").write_text(log("AP-073","AP-073"))
            result=nb.assess((folder/"match.log").read_text(),CASE,V["AP-077"],0)
            result.update(log_sha256=nb.sha(folder/"match.log"),plan_sha256=nb.sha(folder/"run.json"),binary_stable=True)
            (folder/"result.json").write_text(json.dumps(result))
            self.assertTrue(nb.read_run(folder)["result"]["eligible"])
            result["rules_hash"]="0000000000000000"
            (folder/"result.json").write_text(json.dumps(result))
            with self.assertRaisesRegex(ValueError,"inconsistent result"):
                nb.read_run(folder)
            (folder/"match.log").write_text("changed")
            with self.assertRaisesRegex(ValueError,"changed raw evidence"):
                nb.read_run(folder)

    def test_current_runtime_and_gate_use_same_revision(self):
        root=Path(__file__).resolve().parents[2]
        module=(root/"src/sim/strategy/assist/mod.rs").read_text()
        integration=(root/"src/sim/strategy/assist/integration_review.rs").read_text()
        self.assertIn('const SKYLYN_REVISION: &str = "AP-120";',module)
        self.assertIn('const SKYLYN_PARENT: &str = "AP-119";',module)
        self.assertIn('"baseline":SKYLYN_REVISION',module)
        self.assertIn('"version":super::SKYLYN_REVISION',integration)
        self.assertEqual(ap090_gate.current_revision(root),"AP-120")
        self.assertNotIn("candidate=AP-073 parent=AP-072",module)

    def test_ap103_forecast_identity_and_receipts(self):
        self.assertTrue(nb.assess(log("AP-103","AP-103"),CASE,V["AP-103"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-102","AP-102"),CASE,V["AP-103"],0)["eligible"])
        rows='auto play: ap103_opponent_forecast {"observed_air_quota":3,"conditional_only":true}\n'
        rows+='auto play: ap103_forecast_plan {"forecast_air":3,"actual_air":0,"emergency":false}\n'
        summary=nb.event_summary(rows)
        self.assertEqual(summary["ap103_opponent_forecast"],1)
        self.assertEqual(summary["ap103_forecast_plan"],1)
        self.assertIsNone(nb.event_summary("")["ap103_forecast_plan"])

    def test_ap103_lead_is_seat_level_and_does_not_invent_attack_or_purchase(self):
        rows = [
            {"tick":100,"house":3,"visible_air_target":9,"observed_air_quota":3},
            {"tick":105,"house":3,"forecast_air":3,"observed_air":3,"actual_air":0,
             "defensive":[{"goal":"AirDefense","selected":1}]},
            {"tick":200,"house":4,"forecast_air":3,"observed_air":3,"actual_air":0,"defensive":[]},
            {"tick":220,"house":3,"forecast_air":3,"observed_air":3,"actual_air":1,"defensive":[]},
        ]
        log_rows=["auto play: "+("ap103_opponent_forecast" if i==0 else "ap103_forecast_plan")+" "+json.dumps(r)
                  for i,r in enumerate(rows)]
        timing=nb.event_summary("\n".join(log_rows))["ap103_air_timing_by_seat"]
        self.assertEqual(timing["3"]["seat_preparation_lead_ticks"],115)
        self.assertEqual(timing["3"]["seat_selection_lead_ticks"],115)
        self.assertIsNone(timing["4"]["seat_selection_lead_ticks"])
        self.assertIsNone(timing["4"]["seat_preparation_lead_ticks"])

    def test_ap104_identity_and_incremental_quote_receipt(self):
        self.assertTrue(nb.assess(log("AP-104","AP-104"),CASE,V["AP-104"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-103","AP-103"),CASE,V["AP-104"],0)["eligible"])
        summary=nb.event_summary('auto play: ap104_incremental_quote {"products":[{"selected":true}]}')
        self.assertEqual(summary["ap104_incremental_quote"],1)
        self.assertIsNone(nb.event_summary("")["ap104_incremental_quote"])

    def test_ap105_identity_and_local_target_review(self):
        self.assertTrue(nb.assess(log("AP-105","AP-105"),CASE,V["AP-105"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-104","AP-104"),CASE,V["AP-105"],0)["eligible"])
        summary=nb.event_summary('auto play: ap105_target_review {"local_replacements":2,"selected":null}')
        self.assertEqual(summary["ap105_target_review"],1)
        self.assertIsNone(nb.event_summary("")["ap105_target_review"])

    def test_ap118_identity(self):
        self.assertTrue(nb.assess(log("AP-118","AP-118"),CASE,V["AP-118"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-117","AP-117"),CASE,V["AP-118"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-118","AP-117"),CASE,V["AP-118"],0)["eligible"])

    def test_ap117_identity(self):
        self.assertTrue(nb.assess(log("AP-117","AP-117"),CASE,V["AP-117"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-116","AP-116"),CASE,V["AP-117"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-117","AP-116"),CASE,V["AP-117"],0)["eligible"])

    def test_ap116_identity(self):
        self.assertTrue(nb.assess(log("AP-116","AP-116"),CASE,V["AP-116"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-115","AP-115"),CASE,V["AP-116"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-116","AP-115"),CASE,V["AP-116"],0)["eligible"])

    def test_ap115_identity_and_exact_work_accounting(self):
        self.assertTrue(nb.assess(log("AP-115","AP-115"),CASE,V["AP-115"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-114","AP-114"),CASE,V["AP-115"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-115","AP-114"),CASE,V["AP-115"],0)["eligible"])
        a={"kind":"DutySync","tick":600,"house":0,"frames":600,"unchanged_frames":570,
           "rebuild_frames":30,"unchanged_specs":12000,"rebuild_specs":600}
        b={"kind":"LedgerSuffix","tick":600,"house":0,"flushes":30,"previous_scan_rows":30000,
           "suffix_rows":48,"gap_flushes":1}
        c=dict(b,tick=1200,previous_scan_rows=0,suffix_rows=0,flushes=0,gap_flushes=0)
        invalid=dict(b,tick=1800,suffix_rows=30001)
        no_frames=dict(a,tick=1200,frames=0)
        repeated=dict(a)
        rows=[a,b,c,invalid,no_frames,repeated]
        result=nb.event_summary("\n".join("auto play: ap115_organization_work "+json.dumps(row) for row in rows))
        self.assertEqual(result["ap115_work"],{
            "duty_sync":{"windows":1,"frames":600,"unchanged_frames":570,"rebuild_frames":30,
                         "unchanged_specs":12000,"rebuild_specs":600},
            "ledger_suffix":{"windows":2,"flushes":30,"previous_scan_rows":30000,
                "suffix_rows":48,"gap_flushes":1,"prefix_rows_avoided":29952},
            "invalid_samples":3})
        self.assertIsNone(nb.event_summary("")["ap115_work"])
        self.assertIsNone(nb.event_summary("auto play: ap115_organization_work "+json.dumps(a))["ap115_work"]["ledger_suffix"])
        # Malformed type cannot crash or become a valid zero.
        wrong=dict(a,kind=[])
        self.assertEqual(nb.event_summary("auto play: ap115_organization_work "+json.dumps(wrong))["ap115_work"]["invalid_samples"],1)

    def test_ap114_identity_admission_and_filter_accounting(self):
        self.assertTrue(nb.assess(log("AP-114","AP-114"),CASE,V["AP-114"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-113","AP-113"),CASE,V["AP-114"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-114","AP-113"),CASE,V["AP-114"],0)["eligible"])
        prefix='auto play: ap114_cohort_admission '
        first={"tick":15,"house":0,"target":91,"component":1,"members":[1,2],"explicit":[1],
            "status":"Blocked","blocker":"MissingFinalRequest","blocking_actor":2,"receipt":"Deferred",
            "new_required":None,"new_queued":0,"standing_members":0,"budget_max":2}
        second=dict(first,component=3,members=[3,4],explicit=[3,4],status="Admitted",
            blocker=None,blocking_actor=None,receipt=None,new_required=2,new_queued=2,standing_members=0)
        standing=dict(second,explicit=[3],new_required=1,new_queued=1,standing_members=1)
        invalid=dict(first,new_queued=1)
        trace='auto play: ap114_cohort_filter '+json.dumps({
            "stage":"Safety","lost":[{"actor":2,"target":91,"replacement":None}]})
        bad_trace='auto play: ap114_cohort_filter '+json.dumps({"stage":"DutyGate","lost":[{"actor":2,"target":91},{"actor":2,"target":91}]})
        result=nb.event_summary("\n".join([prefix+json.dumps(row) for row in (first,second,standing,invalid)]+[trace,bad_trace]))
        self.assertEqual(result["ap114_admission"],{"attempts":3,"explicit_requests":4,"admitted":2,"blocked":1,
            "new_queued":3,"standing_members":1,"blockers":{"MissingFinalRequest":1},"invalid_samples":1})
        self.assertEqual(result["ap114_filter"],{"lost_requests_by_stage":{"Safety":1},"invalid_samples":1})
        self.assertIsNone(nb.event_summary("")["ap114_admission"])
        self.assertIsNone(nb.event_summary("")["ap114_filter"])

    def test_ap113_execution_identity_and_sample_accounting(self):
        self.assertTrue(nb.assess(log("AP-113","AP-113"),CASE,V["AP-113"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-112","AP-112"),CASE,V["AP-113"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-113","AP-112"),CASE,V["AP-113"],0)["eligible"])
        prefix = 'auto play: ap113_front_execution '
        base = {"base_method":"Advance","native_approaching":0,"native_ready":0,"closing":0,
                "target_progress":False,"idle_ticks":450,"idle_limit":450,"warning":True,"execution_review":True}
        progressed = dict(base,native_approaching=1,closing=1,idle_ticks=0,warning=False,execution_review=False)
        native_idle = dict(base,native_ready=1,idle_ticks=300,idle_limit=600,execution_review=False)
        invalid = dict(base,closing=2)
        rows = "\n".join(prefix+json.dumps(row) for row in (base,progressed,native_idle,invalid))
        result = nb.event_summary(rows)
        self.assertEqual(result["ap113_front_execution"],4)
        self.assertEqual(result["ap113_execution"],{"samples":3,"advance_samples":3,"progress_samples":1,
            "without_native_attack":1,"native_without_progress":1,"warning_samples":2,"execution_reviews":1,
            "max_idle_ticks":450,"invalid_samples":1})
        self.assertIsNone(nb.event_summary("")["ap113_execution"])

    def test_ap112_launch_identity_and_receipt(self):
        self.assertTrue(nb.assess(log("AP-112","AP-112"),CASE,V["AP-112"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-111","AP-111"),CASE,V["AP-112"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-112","AP-111"),CASE,V["AP-112"],0)["eligible"])
        summary=nb.event_summary('auto play: ap112_cohort_launch {"intents":[1,2],"batch":[],"waiting":[1,2]}')
        self.assertEqual(summary["ap112_cohort_launch"],1)
        self.assertIsNone(nb.event_summary("")["ap112_cohort_launch"])

    def test_ap111_ready_stock_and_screen_audit(self):
        self.assertTrue(nb.assess(log("AP-111","AP-111"),CASE,V["AP-111"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-110","AP-110"),CASE,V["AP-111"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-111","AP-110"),CASE,V["AP-111"],0)["eligible"])
        first = 'auto play: ap043_offensive_review {"options":[{"fighters_checked":5,"route_qualified":2}],"ap111_screen":{"rejections":{"TargetRoute":1,"UnsupportedTrade":2},"ready_stock":1,"approach_stock":1}}'
        malformed = first.replace('"TargetRoute":1','"TargetRoute":2')
        rows = first + "\n" + malformed + '\nauto play: ap111_ready_stock_access {"stock_qualified":true}'
        summary = nb.event_summary(rows)
        self.assertEqual(summary["ap111_ready_stock_access"],1)
        self.assertEqual(summary["ap111_attack_screen"],{
            "reviews":1,"rejections":{"TargetRoute":1,"UnsupportedTrade":2},
            "stock_access":{"ready_stock":1,"approach_stock":1},"invalid_reviews":1})
        self.assertIsNone(nb.event_summary('auto play: ap043_offensive_review {"options":[]}')["ap111_attack_screen"])
        self.assertIsNone(nb.event_summary("")["ap111_ready_stock_access"])

    def test_ap110_native_capture_continuation_identity_and_event(self):
        self.assertTrue(nb.assess(log("AP-110","AP-110"),CASE,V["AP-110"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-109","AP-109"),CASE,V["AP-110"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-110","AP-109"),CASE,V["AP-110"],0)["eligible"])
        summary=nb.event_summary('auto play: ap110_capture_native_continue {"progress_age":15,"new_order":false}')
        self.assertEqual(summary["ap110_capture_native_continue"],1)
        self.assertIsNone(nb.event_summary("")["ap110_capture_native_continue"])

    def test_ap109_requires_independent_native_and_host_stamp(self):
        self.assertTrue(nb.assess(log("AP-109","AP-109"),CASE,V["AP-109"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-108","AP-108"),CASE,V["AP-109"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-109","AP-108"),CASE,V["AP-109"],0)["eligible"])

    def test_ap108_requires_independent_native_and_host_stamp(self):
        self.assertTrue(nb.assess(log("AP-108","AP-108"),CASE,V["AP-108"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-107","AP-107"),CASE,V["AP-108"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-108","AP-107"),CASE,V["AP-108"],0)["eligible"])

    def test_ap107_requires_independent_native_and_host_stamp(self):
        self.assertTrue(nb.assess(log("AP-107","AP-107"),CASE,V["AP-107"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-106","AP-106"),CASE,V["AP-107"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-107","AP-106"),CASE,V["AP-107"],0)["eligible"])

    def test_ap106_identity_and_field_cache_receipts(self):
        self.assertTrue(nb.assess(log("AP-106","AP-106"),CASE,V["AP-106"],0)["eligible"])
        self.assertFalse(nb.assess(log("AP-105","AP-105"),CASE,V["AP-106"],0)["eligible"])
        summary=nb.event_summary('auto play: ap106_field_cache {"field_builds":10,"field_reuses":15}')
        self.assertEqual(summary["ap106_field_cache"],1)
        self.assertIsNone(nb.event_summary("")["ap106_field_cache"])
