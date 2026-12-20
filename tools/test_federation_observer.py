"""Observer feed contracts; no native execution is simulated as evidence."""
import copy
import json
from pathlib import Path
import tempfile
import unittest

from tools.federation_observer import Feed, validate_frame


class ObserverTests(unittest.TestCase):
    def setUp(self):
        self.world=dict(cols=2,rows=2,size=32,pitch=64,seats=120,starts_per_region=30,terrain=[])
        self.frame=dict(sequence=1,stopped=[False]*4,pending=[0,2,3],
                        regions=[dict(region=1,frame=6,tick=7,scanned=2,matched=2,partial=False,
                                      rows=[["9007199254740993",96,31,30,"Unit",50,100,5],
                                            ["2",96,31,None,"Infantry",25,50,6]])])

    def test_real_id_precision_and_pending(self):
        seq, stamps=validate_frame(self.frame,self.world,0,{})
        self.assertEqual((seq,stamps),(1,{1:6}))

    def test_reject_stale_region(self):
        with self.assertRaisesRegex(ValueError,"regressing"):
            validate_frame(self.frame,self.world,0,{1:7})

    def test_reject_duplicated_region(self):
        self.frame["pending"].append(1)
        with self.assertRaises(ValueError):
            validate_frame(self.frame,self.world,0,{})

    def test_reject_duplicate_native_id(self):
        self.frame["regions"][0]["rows"][1][0]=self.frame["regions"][0]["rows"][0][0]
        with self.assertRaises(ValueError):
            validate_frame(self.frame,self.world,0,{})

    def test_reject_wrong_player(self):
        self.frame["regions"][0]["rows"][0][3]=0
        with self.assertRaises(ValueError):
            validate_frame(self.frame,self.world,0,{})

    def test_reject_wrong_region_or_padding(self):
        for x in (64,95,128):
            with self.subTest(x=x):
                frame=copy.deepcopy(self.frame)
                frame["regions"][0]["rows"][0][1]=x
                with self.assertRaises(ValueError):
                    validate_frame(frame,self.world,0,{})

    def test_partial_evidence_mandatory(self):
        self.frame["regions"][0].update(matched=3,scanned=3)
        with self.assertRaisesRegex(ValueError,"scan bounds"):
            validate_frame(self.frame,self.world,0,{})
        self.frame["regions"][0]["partial"]=True
        validate_frame(self.frame,self.world,0,{})

    def test_late_region_stop_not_match_failure(self):
        self.frame["stopped"][1]=True
        validate_frame(self.frame,self.world,0,{1:6})

    def test_tailer_retains_final_sample(self):
        class Finished:
            def poll(self): return 0
            def wait(self): return 0
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)/"observer.jsonl"
            raw=json.dumps(self.frame).encode()+b"\n"
            path.write_bytes(raw)
            feed=Feed(self.world)
            feed.follow(path,Finished())
            self.assertEqual(feed.latest,raw)
            self.assertEqual(feed.status["phase"],"finished")

    def test_tailer_reports_partial_record(self):
        class Finished:
            def poll(self): return 1
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)/"observer.jsonl"
            path.write_bytes(b'{"sequence":')
            feed=Feed(self.world)
            feed.follow(path,Finished())
            self.assertEqual(feed.status["phase"],"failed")
            self.assertIn("incomplete",feed.status["message"])

if __name__=="__main__":
    unittest.main()
