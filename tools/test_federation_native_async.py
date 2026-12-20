"""Synthetic receipt checks, not execution of native Rust actors."""
import tempfile
import unittest
from pathlib import Path
from tools.federation_bench import collect_native_async
from tools.test_federation_bench import write
from tools.test_federation_native_probe import HEADER, receipts

ASYNC = ("scope,source_id,restored_id,destination_id,discarded_id,source_frozen_tick,"
         "source_restored_tick,source_activation_ack_tick,source_retired_tick,destination_staged_tick,destination_active_tick,destination_finalized_tick,"
         "source_frames,destination_frames,first_wait_frames,destination_before_poll_frames,"
         "source_full,destination_full,health,facing,rank,cancelled,committed")


ROUTE = "scope,match_id,origin,serial,player,source_id,destination_region,destination_id,final_epoch"

def route_row():
    return ["disposable",1,0,1,0,123,1,123,2]

PROXY = ("scope,player,source_region,destination_region,source_home,destination_home,proxy_house,country,houses_before,houses_after,wallet_zero,passive,owner_verified,sole_actor")

def proxy_row():
    return ["disposable_parking",0,0,1,"HouseA","HouseB","VERA_FED_PROXY_0","Americans",32,33,"true","true","true","true"]

MOVEMENT = "scope,region,source_id,start_x,start_y,gate_x,gate_y,movement_frames,facing"

def movement_row():
    return ["disposable",0,123,370,130,371,130,3,64]

def row():
    return ["disposable",123,123,123,122,3,10,12,13,8,12,14,15,15,4,3,2,0,400,64,0,"true","true"]


class NativeAsyncTests(unittest.TestCase):
    def read(self, rows, limit=256, proxies=None, routes=None, movements=None, foreign=False, combat=None):
        with tempfile.TemporaryDirectory() as tmp:
            p=Path(tmp)
            native=receipts()
            native[0][12]=13
            native[1][12]=12
            native[1][10]="VERA_FED_PROXY_0"
            write(p/"native-probe.csv",HEADER,native)
            write(p/"native-async.csv",ASYNC,rows)
            write(p/"native-proxy-house.csv",PROXY,[proxy_row()] if proxies is None else proxies)
            write(p/"native-route.csv",ROUTE,[route_row()] if routes is None else routes)
            write(p/"native-movement.csv",MOVEMENT,[movement_row()] if movements is None else movements)
            if combat is not None:
                write(p/"native-combat.csv","scope,region,attacker,target,before,after,frames",combat)
            return collect_native_async(p,(2,2,250),limit,foreign)

    def test_valid_cancel_commit_and_progress(self):
        result=self.read([row()])
        self.assertFalse(result["gameplay_transfer"])
        self.assertFalse(result["performance_comparison"])
        self.assertFalse(result["combat_proxy"])
        self.assertEqual(result["parking_proxy"]["proxy_house"],"VERA_FED_PROXY_0")
        self.assertEqual(result["transfer"]["first_wait_frames"],4)

    def test_bad_identity_terminal_or_snapshot(self):
        for idx,val in ((2,122),(3,124),(4,123),(18,399),(19,256),(20,1),(21,"false"),(22,"false")):
            r=row();r[idx]=val
            with self.assertRaises(ValueError):
                self.read([r])

    def test_bad_frame_progress_or_saturation(self):
        for idx,val in ((6,0),(7,13),(8,12),(9,12),(11,11),(12,257),(14,2),(15,0),(16,0),(17,-1)):
            r=row();r[idx]=val
            with self.assertRaises(ValueError):
                self.read([r])
        with self.assertRaises(ValueError):
            self.read([row()],limit=10)
        with self.assertRaises(ValueError):
            self.read([row(),row()])

    def test_proxy_must_be_distinct_verified_and_zero_wallet(self):
        for idx,val in ((0,"live"),(1,1),(2,1),(3,0),(4,"Other"),(5,"vera_fed_proxy_0"),(6,"HouseB"),(7,""),(9,32),(10,"false"),(11,"false"),(12,"false"),(13,"false")):
            p=proxy_row();p[idx]=val
            with self.assertRaises(ValueError):
                self.read([row()],proxies=[p])
        for rows in ([], [proxy_row(),proxy_row()]):
            with self.assertRaises(ValueError):
                self.read([row()],proxies=rows)

    def test_route_receipt_must_match_native_commit(self):
        for i,val in ((0,"live"),(1,2),(2,1),(3,0),(4,1),(5,124),(6,2),(7,124),(8,1)):
            route=route_row();route[i]=val
            with self.assertRaises(ValueError):
                self.read([row()],routes=[route])

    def test_movement_receipt_requires_real_distinct_start(self):
        for i,val in ((1,1),(2,124),(3,371),(4,132),(5,370),(7,0),(8,63)):
            m=movement_row();m[i]=val
            with self.assertRaises(ValueError):
                self.read([row()],movements=[m])

    def test_foreign_role_requires_damage_not_just_nonpassive(self):
        p=proxy_row();p[0]="disposable_foreign";p[11]="false"
        attack=["disposable_foreign",1,124,123,400,350,3]
        result=self.read([row()],proxies=[p],foreign=True,combat=[attack])
        self.assertTrue(result["combat_proxy"])
        self.assertFalse(result["gameplay_transfer"])
        for i,val in ((2,123),(3,124),(4,399),(5,400),(6,0)):
            bad=attack.copy();bad[i]=val
            with self.assertRaises(ValueError):
                self.read([row()],proxies=[p],foreign=True,combat=[bad])
