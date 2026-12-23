#!/usr/bin/env python3
"""Short real native loopback command+view witness; no GPU or UDP dependency."""
import argparse
import json
import secrets
import socket
import struct
import time
from pathlib import Path
from smoke import Probe

MAX_RESPONSE=10*1024*1024


def exact(sock,n):
    out=bytearray()
    while len(out)<n:
        b=sock.recv(n-len(out))
        if not b:
            raise EOFError("local endpoint closed")
        out.extend(b)
    return bytes(out)


def request(sock,token,instance,command):
    raw=json.dumps({"token":token,"instance":instance,"command":command},separators=(",",":")).encode()
    assert 0<len(raw)<=16*1024
    sock.sendall(struct.pack("!I",len(raw))+raw)
    size=struct.unpack("!I",exact(sock,4))[0]
    assert 0<size<=MAX_RESPONSE
    return json.loads(exact(sock,size))


def wait_snapshot(sock,token,instance,predicate,timeout=40):
    deadline=time.monotonic()+timeout
    while time.monotonic()<deadline:
        r=request(sock,token,instance,{"kind":"snapshot"})
        if r.get("kind")=="snapshot" and predicate(r):
            return r
        if r.get("kind")=="error" and r.get("message")!="starting":
            raise AssertionError(r)
        time.sleep(.1)
    raise TimeoutError("no matching reliable authoritative view")


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--server",type=Path,required=True)
    p.add_argument("--ra2-dir",type=Path,required=True)
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--map",default="Dustbowl.mmx")
    a=p.parse_args()
    out=a.output.resolve()
    out.mkdir(parents=True,exist_ok=False)
    with socket.socket() as temp:
        temp.bind(("127.0.0.1",0))
        port=temp.getsockname()[1]
    token=secrets.token_urlsafe(32)
    host=Probe([str(a.server.resolve()),"--state-dir",str(out/"instance"),
        "--ra2-dir",str(a.ra2_dir.resolve()),"--map",a.map,"--opponents","1",
        "--batch-ticks","3","--local-view-listen",f"127.0.0.1:{port}","--local-token",token],
        out/"host.stderr.log")
    try:
        status=host.status(lambda v:v["phase"]=="running")
        instance=status["instance"]
        with socket.create_connection(("127.0.0.1",port),timeout=5) as sock:
            first=wait_snapshot(sock,token,instance,lambda r:r["body"]["phase"]=="running" and r["body"]["tick"]>=30 and r["seat"] is not None)
            scene=first["body"]["observer"]
            assert scene["projection"]["ground"]["omitted"]==0, "incomplete ground"
            owned=set(first["seat"]["owned"])
            mcv=next((a for a in scene["objects"] if a["id"] in owned and a["type_name"].upper() in ("AMCV","SMCV","PCV")),None)
            assert mcv is not None,"no native starting MCV"
            rival=next((a for a in scene["objects"] if a["id"] not in owned),None)
            assert rival is not None,"no AI actor"
            gen=first["body"]["generation"]
            stale=request(sock,token,instance,{"kind":"order","generation":gen+1,"order":{"action":"deploy","unit":mcv["id"]}})
            assert stale["kind"]=="error",stale
            denied=request(sock,token,instance,{"kind":"order","generation":gen,"order":{"action":"stop","unit":rival["id"]}})
            assert denied["kind"]=="error" and "not an active local actor" in denied["message"],denied
            # Native admission is not execution: separately witness the yard.
            deploy=request(sock,token,instance,{"kind":"order","generation":gen,"order":{"action":"deploy","unit":mcv["id"]}})
            assert deploy["kind"]=="admitted",deploy
            def yard(r):
                if r["body"]["generation"]!=gen or r["seat"] is None:return False
                ids=set(r["seat"]["owned"])
                return any(o["id"] in ids and o["type_name"].upper() in ("GACNST","NACNST","YACNST")
                    for o in r["body"]["observer"]["objects"])
            later=wait_snapshot(sock,token,instance,yard)
            assert later["body"]["tick"]>=deploy["tick"]
            (out/"first.json").write_text(json.dumps(first,indent=2))
            (out/"later.json").write_text(json.dumps(later,indent=2))
        after=host.status(lambda v:v["phase"]=="running" and v["tick"]>later["body"]["tick"])
        result={"before":status,"stale_generation":stale,"nonowner":denied,"deploy":deploy,
            "later_tick":later["body"]["tick"],"after_disconnect":after,"native_yard_observed":True}
        (out/"result.json").write_text(json.dumps(result,indent=2))
        print("PASS: reliable full-view snapshot, native seat/ownership admission, MCV -> yard, continued host after disconnect")
    finally:
        host.close()


if __name__=="__main__":
    main()
