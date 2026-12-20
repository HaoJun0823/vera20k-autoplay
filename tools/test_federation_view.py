"""Trusted live viewport checks, independent region stamps and scan caps."""
import tempfile
import unittest
from pathlib import Path
from tools.federation_bench import collect_view_smoke
from tools.test_federation_bench import write

REGIONS = "region,generation,frame,tick,total_slots,scanned,matched,rows,partial,lattice_positions,cell_queries,cell_members,air_members,cell_cap,air_cap"
QUERY = "generation,scope,u,v,width,height"
NO_INDEX = (0,0,0,0,"false","false")
ENTITIES = "region,generation,local_id,x,y,u,v,type_index,local_slot,global_player"
STATS = "region,captures,skipped_reads,skipped_publishes,scanned,published_rows,total_capture_ms,max_capture_ms,indexed_captures,lattice_positions,cell_queries,cell_members,air_members,partial_captures"


class ViewTests(unittest.TestCase):
    def fixture(self,path):
        write(path/"view-query.csv",QUERY,[(2,"Stored",0,0,128,64)])
        for phase,frame in (("live",6),("final",12)):
            rows = [(0,2,frame,frame+10,16385,16384,1,1,"true")]
            entities = [(0,2,1,32,32,32,31,11,0,0)]
            if phase == "final":
                rows.append((1,2,frame,frame+11,2,2,1,1,"false"))
                # Same native ID, distinct region namespace.
                entities.append((1,2,1,32,32,96,31,12,"",""))
            write(path/f"view-{phase}-regions.csv",REGIONS,[row+NO_INDEX for row in rows])
            write(path/f"view-{phase}-entities.csv",ENTITIES,entities)
        write(path/"view-stats.csv",STATS,[(0,2,0,0,32768,2,.2,.1,0,0,0,0,0,2),(1,2,0,1,4,1,.1,.05,0,0,0,0,0,0)])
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
            write(path/"view-live-regions.csv",REGIONS,[(0,1,6,16,1,1,1,1,"false")+NO_INDEX])
            with self.assertRaisesRegex(ValueError,"invalid live viewport sample"):
                collect_view_smoke(path,(2,1,32),1,12,reports)

    def test_holes_cannot_be_reported_complete(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            reports=self.fixture(path)
            write(path/"view-live-regions.csv",REGIONS,[(0,2,6,16,16385,16384,1,1,"false")+NO_INDEX])
            with self.assertRaisesRegex(ValueError,"invalid live viewport sample"):
                collect_view_smoke(path,(2,1,32),1,12,reports)

    def test_misprojected_entity(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            reports=self.fixture(path)
            write(path/"view-final-entities.csv",ENTITIES,[(0,2,1,32,32,96,31,0,0,0)])
            with self.assertRaisesRegex(ValueError,"invalid final viewport entity"):
                collect_view_smoke(path,(2,1,32),1,12,reports)

    def indexed_fixture(self,path):
        write(path/"view-query.csv",QUERY,[(2,"Indexed",30,30,4,4)])
        for phase,frame in (("live",6),("final",12)):
            write(path/f"view-{phase}-regions.csv",REGIONS,[(0,2,frame,frame+10,100000,5,1,1,"false",16,8,3,2,"false","false")])
            write(path/f"view-{phase}-entities.csv",ENTITIES,[(0,2,1,32,32,32,31,11,0,0)])
        write(path/"view-stats.csv",STATS,[(0,2,0,0,10,2,.2,.1,2,32,16,6,4,0),(1,0,0,0,0,0,0,0,0,0,0,0,0,0)])
        return [{"tick":"22"},{"tick":"23"}]

    def test_indexed_complete_with_many_stored_slots_and_inactive_worker(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            result=collect_view_smoke(path,(2,1,32),1,12,self.indexed_fixture(path),"Indexed")
            self.assertEqual(result["final"]["partial_regions"],0)
            self.assertEqual(result["selected_regions"],[0])
            self.assertEqual(result["timing"][1]["captures"],0)

    def test_indexed_cap_and_omissions_not_silently_complete(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            reports=self.indexed_fixture(path)
            write(path/"view-live-regions.csv",REGIONS,[(0,2,6,16,100000,8194,1,1,"false",2,1,8192,2,"true","false")])
            with self.assertRaisesRegex(ValueError,"invalid live viewport sample"):
                collect_view_smoke(path,(2,1,32),1,12,reports)

    def test_indexed_actor_outside_query(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            reports=self.indexed_fixture(path)
            write(path/"view-final-entities.csv",ENTITIES,[(0,2,1,33,29,36,29,11,0,0)])
            with self.assertRaisesRegex(ValueError,"invalid final viewport entity"):
                collect_view_smoke(path,(2,1,32),1,12,reports)

    def test_indexed_outside_region_capture_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            reports=self.indexed_fixture(path)
            write(path/"view-stats.csv",STATS,[(0,2,0,0,10,2,.2,.1,2,32,16,6,4,0),(1,2,0,0,0,0,0,0,2,0,0,0,0,0)])
            with self.assertRaisesRegex(ValueError,"invalid viewport capture statistics"):
                collect_view_smoke(path,(2,1,32),1,12,reports)

    def test_region_local_seat_must_map_to_global_player(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            reports=self.fixture(path)
            write(path/"view-final-entities.csv",ENTITIES,[(0,2,1,32,32,32,31,11,0,0),(1,2,1,32,32,96,31,12,0,0)])
            with self.assertRaisesRegex(ValueError,"invalid final viewport entity"):
                collect_view_smoke(path,(2,1,32),1,12,reports)

    def test_four_region_view_preserves_distinct_players_and_native_ids(self):
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)
            write(path/"view-query.csv",QUERY,[(2,"Stored",0,0,128,128)])
            for phase,frame in (("live",6),("final",12)):
                write(path/f"view-{phase}-regions.csv",REGIONS,[(r,2,frame,frame+r,1,1,1,1,"false")+NO_INDEX for r in range(4)])
                write(path/f"view-{phase}-entities.csv",ENTITIES,[(r,2,7,32,32,32+64*(r%2),31+64*(r//2),11,0,30*r) for r in range(4)])
            write(path/"view-stats.csv",STATS,[(r,2,0,0,2,2,.2,.1,0,0,0,0,0,0) for r in range(4)])
            result=collect_view_smoke(path,(2,2,32),29,12,[{"tick":str(12+r)} for r in range(4)])
            self.assertEqual(result["final"]["regions"],4)
            self.assertEqual(result["final"]["entities"],4)
