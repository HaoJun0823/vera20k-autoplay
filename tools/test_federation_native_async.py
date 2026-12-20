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


def row():
    return ["disposable",123,123,123,122,0,7,9,10,8,12,14,12,15,4,3,2,0,400,64,0,"true","true"]


class NativeAsyncTests(unittest.TestCase):
    def read(self, rows, limit=256):
        with tempfile.TemporaryDirectory() as tmp:
            p=Path(tmp)
            native=receipts()
            native[0][12]=10
            native[1][12]=12
            write(p/"native-probe.csv",HEADER,native)
            write(p/"native-async.csv",ASYNC,rows)
            return collect_native_async(p,(2,2,250),limit)

    def test_valid_cancel_commit_and_progress(self):
        result=self.read([row()])
        self.assertFalse(result["gameplay_transfer"])
        self.assertFalse(result["performance_comparison"])
        self.assertEqual(result["transfer"]["first_wait_frames"],4)

    def test_bad_identity_terminal_or_snapshot(self):
        for idx,val in ((2,122),(3,124),(4,123),(18,399),(19,0),(20,1),(21,"false"),(22,"false")):
            r=row();r[idx]=val
            with self.assertRaises(ValueError):
                self.read([r])

    def test_bad_frame_progress_or_saturation(self):
        for idx,val in ((6,0),(7,10),(8,9),(9,12),(11,11),(12,257),(14,2),(15,0),(16,0),(17,-1)):
            r=row();r[idx]=val
            with self.assertRaises(ValueError):
                self.read([r])
        with self.assertRaises(ValueError):
            self.read([row()],limit=10)
        with self.assertRaises(ValueError):
            self.read([row(),row()])
