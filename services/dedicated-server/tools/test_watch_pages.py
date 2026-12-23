"""Fast independent Python witness tests; Rust producer/receiver tests are separate."""
import hashlib
import json
import unittest
import zlib
from collections import defaultdict
from watch_pages import PagedIngress, HEADER, PAYLOAD, ARRAYS


def encode(value):
    return json.dumps(value,separators=(",",":"),sort_keys=True).encode()


def packets(lane, generation, seq, tick, compressed):
    count=(len(compressed)+PAYLOAD-1)//PAYLOAD
    stride=(len(compressed)+count-1)//count if lane.endswith(b"3") else PAYLOAD
    return [HEADER.pack(lane,7,generation,seq,tick,i,count,len(compressed))+compressed[i*stride:(i+1)*stride] for i in range(count)]


def fixture(tick, generation=1, n=20000):
    return {"instance":7,"generation":generation,"tick":tick,"phase":"running",
        "observer":{"tick":tick,"objects":[{"id":i+1,"type_name":"MTNK","owner":"AI",
        "category":"Unit","x":i%512,"y":i//512,"health":100,
        "visual":{"world_x":i*20,"world_y":i*10,"owner_key":"HouseA","facing":0}} for i in range(n)],
        "projection":{"ground":{"rows":[[0,0,1,0,0,0],[40,0,2,0,0,0],[0,1,2,0,0,0]]},
        "overlays":{"rows":[{"c":[1,0]},{"c":[45,0]},{"c":[1,1]}]},
        "scenery":{"rows":[]},"effects":{"rows":[]}}}}


def bundle(body):
    skeleton=json.loads(encode(body))
    refs=[]
    pages={}
    for name,(lane,path,_) in ARRAYS.items():
        target=skeleton
        for field in path[:-1]:
            target=target[field]
        rows=target[path[-1]]
        target[path[-1]]=None
        groups=defaultdict(list)
        for row in rows:
            cell=row if name=="ground" else row["c"] if name=="overlays" else [0,0]
            groups[cell[1]//32,cell[0]//32].append(row)
        digests=[]
        for region in sorted(groups):
            group=groups[region]
            for i in range(0,len(group),64):
                raw=encode(group[i:i+64])
                digest=hashlib.sha256(raw).hexdigest()
                pages[lane,digest]=zlib.compress(raw,1)
                digests.append(digest)
        refs.append({"array":name,"count":len(rows),"pages":digests})
    return zlib.compress(encode({"body":skeleton,"arrays":refs}),1),pages


def feed(ingress,lane,generation,seq,tick,data):
    result=None
    for packet in reversed(packets(lane,generation,seq,tick,data)):
        result=ingress.ingest(packet) or result
    return result


class TestPagedWitness(unittest.TestCase):
    def test_large_reorder(self):
        original=fixture(10)
        raw=len(encode(original))
        self.assertGreater(raw,512*1024)
        manifest,pages=bundle(original)
        ingress=PagedIngress()
        self.assertIsNone(feed(ingress,b"VDS2",1,1,10,manifest))
        actual=None
        for i,((lane,_),data) in enumerate(reversed(list(pages.items())),1):
            actual=feed(ingress,lane,1,i,10,data) or actual
        self.assertEqual(actual,original)
        wire=sum(len(d) for p in [packets(b"VDS2",1,1,10,manifest)]+[packets(l,1,i+1,10,d) for i,((l,_),d) in enumerate(pages.items())] for d in p)
        print(f"Python fixture only: actors=20000 original_json_bytes={raw} paged_wire_bytes={wire} pages={len(pages)}")

    def test_missing_map_reuse_and_generation(self):
        original=fixture(10,n=140)
        manifest,pages=bundle(original)
        ingress=PagedIngress()
        lost=next(k for k in pages if k[0]==b"VDM2")
        self.assertIsNone(feed(ingress,b"VDS2",1,1,10,manifest))
        for i,((lane,digest),data) in enumerate(pages.items(),1):
            if (lane,digest)!=lost:
                self.assertIsNone(feed(ingress,lane,1,i,10,data))
        later=fixture(11,n=140)
        manifest2,_=bundle(later)
        self.assertIsNone(feed(ingress,b"VDS2",1,2,11,manifest2))
        self.assertEqual(feed(ingress,lost[0],1,100,10,pages[lost]),later)
        next_manifest,_=bundle(fixture(1,2,140))
        self.assertIsNone(feed(ingress,b"VDS2",2,1,1,next_manifest))
        self.assertIsNone(feed(ingress,lost[0],1,101,10,pages[lost]))

    def test_vds3_balanced_fragment_and_reassembly(self):
        fake=packets(b"VDM3",1,1,1,bytes(1157))
        self.assertEqual([len(p) for p in fake],[44+579,44+578])
        original=fixture(10,n=140)
        manifest,pages=bundle(original)
        ingress=PagedIngress()
        self.assertIsNone(feed(ingress,b"VDS3",1,1,10,manifest))
        actual=None
        for i,((lane,_),data) in enumerate(pages.items(),1):
            actual=feed(ingress,lane[:3]+b"3",1,i,10,data) or actual
        self.assertEqual(actual,original)

    def test_bounded_inflate(self):
        ingress=PagedIngress()
        self.assertIsNone(feed(ingress,b"VDM2",1,1,1,zlib.compress(b"x"*(65536+1))))
        self.assertEqual(ingress.cache_bytes[b"VDM2"],0)


if __name__=="__main__":
    unittest.main()
