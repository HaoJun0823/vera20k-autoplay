"""Real loopback framing with a synthetic authority, not retail gameplay."""
import socket
import threading
import time
import unittest

from tools.federation_playable_smoke import receive, send, run_smoke, validate_manifest

READY=dict(version=2,session=42,map_hash=9,rules_hash=2,cols=2,rows=2,tile_size=32,
           focus_u=31,focus_v=32,host="127.0.0.1")
MANIFEST=dict(version=2,session=42,cols=2,rows=2,tile_size=32,world_content=[9,2],
              home_focus={"u":31,"v":32},content=[[1,2],[3,2],[4,2],[5,2]])


class WireTests(unittest.TestCase):
    def test_mismatch(self):
        with self.assertRaisesRegex(ValueError,"session"):
            validate_manifest(READY,{**MANIFEST,"session":43})
        with self.assertRaisesRegex(ValueError,"regional"):
            validate_manifest(READY,{**MANIFEST,"content":[[1,2],[3,2],[4,7],[5,2]]})

    def test_packet_size_and_eof(self):
        a,b=socket.socketpair()
        with a,b:
            a.sendall(b"\x00\x00\x00\x00")
            with self.assertRaises(ValueError):
                receive(b)
            a.sendall(b"\x05\x00\x00\x00{}")
            a.shutdown(socket.SHUT_WR)
            with self.assertRaisesRegex(ValueError,"closed"):
                receive(b)

    def test_smoke_chain_against_synthetic_loopback(self):
        errors=[]
        listener=socket.socket()
        with listener:
            listener.bind(("127.0.0.1",0))
            listener.listen()
            ready={**READY,"port":listener.getsockname()[1]}
            def serve():
                try:
                    with listener.accept()[0] as s:
                        hello=receive(s)["Hello"]
                        self.assertEqual(hello["token"],"test")
                        send(s,{"Hello":MANIFEST})
                        start=None;generation=0;old_rect=None;sequence=0;pending=[]
                        actor={"id":{"session":42,"origin":0,"serial":1},"epoch":0,"player":0,
                               "type_name":"MTNK","cell":{"u":31,"v":32}}
                        while True:
                            try:
                                request=receive(s)["Poll"]
                            except ValueError:
                                return
                            rect=request["rect"]
                            if start is None:
                                start=time.monotonic()
                                send(s,{"Poll":dict(committed=0,patch=None,admissions=[],receipts=[])})
                                continue
                            frame=max(1,int((time.monotonic()-start)*60))
                            changed=rect!=old_rect
                            if changed:
                                generation+=1;old_rect=rect
                            stamp={"generation":generation,"frame":frame}
                            baseline=None if changed else request["baseline"]
                            admissions=[]
                            receipts=[r for r in pending if r["frame"]<=frame];pending=[r for r in pending if r["frame"]>frame]
                            for order in request["commands"]:
                                sequence+=1
                                admissions.append(dict(request=order["request"],sequence=sequence,frame=frame+1))
                                pending.append(dict(sequence=sequence,frame=frame+1,admitted=True))
                            # First and subsequent requested snapshots follow
                            # the same external shape; game state is synthetic.
                            inside=(rect["u"]<=31<rect["u"]+64 and rect["v"]<=32<rect["v"]+64)
                            production=dict(options=[dict(name="GAPOW",enabled=True,limited=False)],queue=[],ready=[],power=[0,0])
                            p=dict(stamp=stamp,baseline=baseline,rect=rect,remove=[],
                                   upsert=[actor] if inside else [], player=dict(frame=frame),
                                   fog=[dict(cell={"u":32,"v":33},visible=True)],production=production)
                            send(s,{"Poll":dict(committed=frame,patch=p,admissions=admissions,receipts=receipts)})
                except BaseException as exc:
                    errors.append(exc)
            thread=threading.Thread(target=serve,daemon=True);thread.start()
            result=run_smoke(ready,"test",8)
            thread.join(2)
            self.assertFalse(errors,errors)
            self.assertFalse(thread.is_alive())
            self.assertGreater(result["deltas"],0)
            self.assertGreaterEqual(result["keyframes"],2)
            self.assertTrue(result["slow_reader_advanced"])
            self.assertTrue(result["production_receipt"])
            self.assertEqual([o["command"] for o in result["orders"]],["Stop","Move","QueueProduction"])
