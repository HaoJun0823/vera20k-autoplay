"""Small independent VDS2 wire witness for the existing private smoke tools.

Not a game client. Bounded page caches and decompression, exact manifest
reconstruction, no local simulation. The Rust viewer is the production path.
"""
from collections import OrderedDict
import hashlib
import json
import struct
import zlib

HEADER = struct.Struct("!4sQQQQHHI")
PAYLOAD = 1200 - HEADER.size
LANES = {m: cap for version in (b"2",b"3") for m,cap in [(b"VDS"+version,1024*1024),(b"VDM"+version,64*1024),(b"VDA"+version,64*1024)]}
ARRAYS = {
    "ground": (b"VDM2", ("observer","projection","ground","rows"),4096),
    "overlays": (b"VDM2", ("observer","projection","overlays","rows"),4096),
    "scenery": (b"VDM2", ("observer","projection","scenery","rows"),2048),
    "actors": (b"VDA2", ("observer","objects"),20000),
    "effects": (b"VDA2", ("observer","projection","effects","rows"),1024),
}


def inflate(data, cap):
    decoder = zlib.decompressobj()
    raw = decoder.decompress(data, cap+1)
    if not decoder.eof or len(raw)>cap or decoder.unused_data:
        raise ValueError("invalid/bounded compressed message")
    return raw


class PagedIngress:
    def __init__(self):
        self.epoch = None
        self.partial = OrderedDict()
        self.cache = {lane: OrderedDict() for lane in (b"VDM2", b"VDA2")}
        self.cache_bytes = {lane: 0 for lane in self.cache}
        self.pending = None
        self.newest = 0
        self.committed_tick = 0

    def ingest(self, data):
        if not HEADER.size < len(data) <= 1200:
            return None
        lane, instance, generation, seq, tick, index, count, total = HEADER.unpack_from(data)
        if (lane not in LANES or not instance or not generation or not seq or
            not 1 <= total <= LANES[lane] or count != (total+PAYLOAD-1)//PAYLOAD or
            not 0<=index<count):
            return None
        stride=(total+count-1)//count if lane.endswith(b"3") else PAYLOAD
        if index*stride>=total or len(data)!=HEADER.size+min(stride,total-index*stride):
            return None
        lane=lane[:3]+b"2"
        epoch=(instance,generation)
        if self.epoch is not None and (instance != self.epoch[0] or generation < self.epoch[1]):
            return None
        if self.epoch != epoch:
            self.__init__()
            self.epoch=epoch
        if lane == b"VDS2" and (seq<=self.newest or tick<self.committed_tick):
            return None
        key=(lane,seq)
        identity=(tick,count,total,stride)
        if key not in self.partial:
            if len(self.partial)>=16:
                self.partial.popitem(last=False)
            self.partial[key]=(identity,{})
        old, parts=self.partial[key]
        chunk=data[HEADER.size:]
        if old!=identity or (index in parts and parts[index]!=chunk):
            del self.partial[key]
            return None
        parts[index]=chunk
        if len(parts)!=count:
            return None
        del self.partial[key]
        try:
            raw=inflate(b"".join(parts[i] for i in range(count)),LANES[lane])
            if lane==b"VDS2":
                manifest=json.loads(raw)
                body=manifest["body"]
                if (body["instance"],body["generation"],body["tick"])!=(instance,generation,tick):
                    return None
                used=set()
                refs=0
                for item in manifest["arrays"]:
                    name=item["array"]
                    if name in used or name not in ARRAYS:
                        return None
                    used.add(name)
                    _,path,cap=ARRAYS[name]
                    target=body
                    for field in path:
                        target=target[field]
                    if target is not None or not 0<=item["count"]<=cap or len(item["pages"])>item["count"]:
                        return None
                    refs+=len(item["pages"])
                    if refs>8192 or any(not isinstance(d,str) or len(d)!=64 or any(c not in "0123456789abcdef" for c in d) for d in item["pages"]):
                        return None
                self.newest=seq
                self.pending=manifest
            else:
                digest=hashlib.sha256(raw).hexdigest()
                cache=self.cache[lane]
                if digest not in cache:
                    while self.cache_bytes[lane]+len(raw)>16*1024*1024 or len(cache)>=16384:
                        _,old=cache.popitem(last=False)
                        self.cache_bytes[lane]-=len(old)
                    cache[digest]=raw
                    self.cache_bytes[lane]+=len(raw)
            return self.finish()
        except (ValueError,KeyError,TypeError,IndexError,zlib.error):
            return None

    def finish(self):
        if self.pending is None:
            return None
        manifest=self.pending
        if any(d not in self.cache[ARRAYS[a["array"]][0]] for a in manifest["arrays"] for d in a["pages"]):
            return None
        self.pending=None
        body=manifest["body"]
        total=0
        for a in manifest["arrays"]:
            lane,path,_=ARRAYS[a["array"]]
            rows=[]
            for digest in a["pages"]:
                raw=self.cache[lane][digest]
                total+=len(raw)
                if total>8*1024*1024:
                    return None
                page=json.loads(raw)
                if not isinstance(page,list) or not 1<=len(page)<=64 or len(rows)+len(page)>a["count"]:
                    return None
                rows.extend(page)
            if len(rows)!=a["count"]:
                return None
            if a["array"]=="ground":
                rows.sort(key=lambda r:(r[1],r[0]))
            elif a["array"]=="overlays":
                rows.sort(key=lambda r:(r["c"][1],r["c"][0]))
            target=body
            for field in path[:-1]:
                target=target[field]
            target[path[-1]]=rows
        self.committed_tick=body["tick"]
        return body
