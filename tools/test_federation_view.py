"""Trusted live viewport checks, independent region stamps and scan caps."""
import tempfile
import unittest
from pathlib import Path
from tools.federation_bench import collect_view_smoke
from tools.test_federation_bench import write

REGIONS = "region,generation,frame,tick,total_slots,scanned,matched,rows,partial"
ENTITIES = "region,generation,local_id,x,y,u,v,type_index,local_slot"
STATS = "region,captures,skipped_reads,skipped_publishes,scanned,published_rows,total_capture_ms,max_capture_ms"


class ViewTests(unittest.TestCase):
    def fixture(self,path):
        for phase,frame in (("live",6),("final",12)):
            rows = [(0,2,frame,frame+10,16385,16384,1,1,"true")]
            entities = [(0,2,1,32,32,32,31,11,0)]
            if phase == "final":
                rows.append((1,2,frame,frame+11,2,2,1,1,"false"))
                # Same native ID, distinct region namespace.
                entities.append((1,2,1,32,32,96,31,12,""))
            write(path/f"view-{phase}-regions.csv",REGIONS,rows)
            write(path/f"view-{phase}-entities.csv",ENTITIES,entities)
        write(path/"view-stats.csv",STATS,[(0,2,0,0,32768,2,.2,.1),(1,2,0,1,4,1,.1,.05)])
        return [{"tick":"22"},{"tick":"23"}]

    def test_independent_stamps_and_partial(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            result=collect_view_smoke(path,(2,1,32),1,12,self.fixture(path))
            self.assertEqual(result["final"]["entities"],2)
            self.assertEqual(result["live"]["partial_regions"],1)

    def test_stale_generation(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            reports=self.fixture(path)
            write(path/"view-live-regions.csv",REGIONS,[(0,1,6,16,1,1,1,1,"false")])
            with self.assertRaisesRegex(ValueError,"invalid live viewport sample"):
                collect_view_smoke(path,(2,1,32),1,12,reports)

    def test_holes_cannot_be_reported_complete(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            reports=self.fixture(path)
            write(path/"view-live-regions.csv",REGIONS,[(0,2,6,16,16385,16384,1,1,"false")])
            with self.assertRaisesRegex(ValueError,"invalid live viewport sample"):
                collect_view_smoke(path,(2,1,32),1,12,reports)

    def test_misprojected_entity(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            reports=self.fixture(path)
            write(path/"view-final-entities.csv",ENTITIES,[(0,2,1,32,32,96,31,0,0)])
            with self.assertRaisesRegex(ValueError,"invalid final viewport entity"):
                collect_view_smoke(path,(2,1,32),1,12,reports)
