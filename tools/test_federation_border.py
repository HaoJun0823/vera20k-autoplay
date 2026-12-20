"""Validate asynchronous edge reports, source-side geometry and payload identity."""
import tempfile
import unittest
from pathlib import Path
from tools.federation_bench import border_strip, collect_border_smoke
from tools.test_federation_bench import write

LINKS = "owner,peer,captures,skipped_publishes,polls,busy_reads,updates,capture_ms,poll_ms,tx_frame,tx_tick,tx_lattice,tx_members,tx_rows,tx_partial,rx_frame,rx_tick,rx_lattice,rx_members,rx_rows,rx_partial"
ROWS = "owner,peer,direction,source,destination,frame,tick,local_id,x,y,u,v,local_slot,type_index"


class BorderTests(unittest.TestCase):
    def fixture(self,path):
        links=[
            (0,1,3,0,3,0,2,.1,.01,12,112,256,1,1,"false",6,207,256,1,1,"false"),
            (1,0,3,1,3,0,2,.1,.01,12,213,256,1,1,"false",12,112,256,1,1,"false")]
        rows=[
            (0,1,"capture",0,1,12,112,4,47,17,62,31,0,4),
            (1,0,"received",0,1,12,112,4,47,17,62,31,0,4),
            (1,0,"capture",1,0,12,213,4,17,47,66,31,1,5),
            (0,1,"received",1,0,6,207,4,17,47,66,31,1,5)]
        write(path/"border-links.csv",LINKS,links)
        write(path/"border-entities.csv",ROWS,rows)
        return links,rows,[{"tick":"112"},{"tick":"213"}]

    def test_independent_source_frames_and_identical_final_payload(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            _,_,reports=self.fixture(path)
            res=collect_border_smoke(path,(2,1,32),1,12,reports)
            self.assertTrue(res["all_received"])
            self.assertEqual(res["nonempty_received_links"],2)

    def test_wrong_edge_and_conflicting_final_payload(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            _,rows,reports=self.fixture(path)
            rows[1]=(*rows[1][:-1],5)
            write(path/"border-entities.csv",ROWS,rows)
            with self.assertRaisesRegex(ValueError,"differs from source"):
                collect_border_smoke(path,(2,1,32),1,12,reports)
            rows[1]=(1,0,"received",0,1,12,112,4,32,32,32,31,0,4)
            write(path/"border-entities.csv",ROWS,rows)
            with self.assertRaisesRegex(ValueError,"projection"):
                collect_border_smoke(path,(2,1,32),1,12,reports)

    def test_busy_reads_can_miss_every_sample_but_not_silently_claim_delivery(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            links,rows,reports=self.fixture(path)
            links[0]=(*links[0][:5],3,0,*links[0][7:15],"","","","","","")
            rows.pop(3)
            write(path/"border-links.csv",LINKS,links)
            write(path/"border-entities.csv",ROWS,rows)
            res=collect_border_smoke(path,(2,1,32),1,12,reports)
            self.assertFalse(res["all_received"])

    def test_cardinal_no_wrap(self):
        grid=(3,2,500)
        self.assertIsNone(border_strip(grid,2,3))
        self.assertIsNone(border_strip(grid,0,4))
        self.assertEqual(border_strip(grid,0,1),(996,0,4,1000))
