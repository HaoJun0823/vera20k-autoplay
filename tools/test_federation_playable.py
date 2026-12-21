"""11P launcher lifecycle and metadata tests; fake processes are not VERA builds."""
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile
import textwrap
import unittest
from unittest.mock import patch

from tools import federation_playable as launch
from tools.federation_split import FlatMap, compile_map, local, project, write_map


def fixture(root):
    points = []
    n = 32
    for r in range(4):
        for x in range(28, 34):
            for y in range(28, 33):
                u, v = project(n, x, y)
                points.append(local(2*n, u+(r%2)*2*n, v+(r//2)*2*n))
    source = root/"source.map"
    write_map(source, FlatMap(64, points, {}, {}), "Local smoke fixture")
    out = root/"regions"
    compile_map(source, out, 2)
    return source, out/"layout.json"


def executable(path, body):
    path.write_text("#!/usr/bin/env python3\n"+textwrap.dedent(body), encoding="utf-8")
    path.chmod(0o755)
    return path


FAKE_SERVER = '''
import os, sys, json, struct
from pathlib import Path
args=sys.argv[1:]
out=Path(args[args.index("--out")+1])
assert os.environ["VERA20K_FEDERATION_PLAY_MANAGED"]=="1"
assert os.environ["VERA20K_FEDERATION_PLAY_ADDR"]=="127.0.0.1:0"
assert "--mode" in args and args[args.index("--mode")+1]=="playable"
assert args.count("--map")==4 and Path(os.environ["VERA20K_FEDERATION_PLAY_WORLD_MAP"]).is_file()
assert "VERA20K_FEDERATION_VIEW_FILE" not in os.environ
out.mkdir()
events=[{"Order":{"baseline":None,"order":{"request":1,"command":{"Stop":{}}}}},
        {"Admission":{"request":1,"sequence":1,"frame":5}},
        {"Receipt":{"sequence":1,"frame":5,"admitted":True}}]
with (out/"commands.bin").open("wb") as stream:
    for event in events:
        data=json.dumps(event).encode()
        stream.write(struct.pack("<I",len(data))+data)
(out/"local-ready.tmp").write_text("version=2\\naddress=127.0.0.1:45678\\nsession=42\\nmap_hash=9\\nrules_hash=2\\ncols=2\\nrows=2\\ntile_size=32\\nfocus_u=31\\nfocus_v=32\\n")
(out/"local-ready.tmp").rename(out/"local-ready.txt")
assert sys.stdin.readline().strip()=="stop"
(out/"local-ended.txt").write_text("session=42\\nframe=101\\n")
(out/"regions.csv").write_text("region,reason,frames,world_tick\\n"+"".join(f"{r},Requested,101,101\\n" for r in range(4)))
(out/"seats.csv").write_text("global_id,region,local_slot,kind\\n"+"".join(f"{i},{i//30},{i%30},{'Local' if i==0 else 'Computer'}\\n" for i in range(120)))
(out/"strict-commit.csv").write_text("global_committed,owners\\n101,4\\n")
(out/"run.csv").write_text("scope,total_frames\\nmanaged_local_play,404\\n")
'''

FAKE_CLIENT = '''
import os, sys
from pathlib import Path
if sys.argv[1:]==["--federation-play-capability"]:
    assert "VERA20K_FEDERATION_VIEW_FILE" not in os.environ
    print("2")
    sys.exit(0)
assert sys.argv[1:]==["-SPAWN"]
assert Path("spawnmap.ini").is_file() and Path("spawn.ini").is_file()
assert "Size=0,0,64,64" in Path("spawnmap.ini").read_text()
assert os.environ["VERA20K_FEDERATION_PLAY_ADDR"]=="127.0.0.1:45678"
assert os.environ["VERA20K_FEDERATION_PLAY_SESSION"]=="42"
assert len(os.environ["VERA20K_FEDERATION_PLAY_TOKEN"])==64
assert "VERA20K_FEDERATION_VIEW_FILE" not in os.environ
path=Path(os.environ["VERA20K_FEDERATION_PLAY_CLIENT_READY"])
path.write_text("version=2\\nsession=42\\nframe=3\\nlocal_tick=0\\nactors=2\\n")
if "VERA20K_FEDERATION_PLAY_GUI_SMOKE_FRAME" in os.environ:
    path.with_name("client-smoke.txt").write_text("version=2\\nsession=42\\nframe=90\\nlocal_tick=0\\nactors=3\\nreceipt_frame=5\\ndelta=1\\n")
'''


class MetadataTests(unittest.TestCase):
    def test_ready_and_client_receipt_validation(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d)/"ready"
            ready="version=2\naddress=127.0.0.1:45678\nsession=42\nmap_hash=9\nrules_hash=2\ncols=2\nrows=2\ntile_size=32\nfocus_u=31\nfocus_v=32\n"
            p.write_text(ready)
            self.assertEqual(launch.read_ready(p,64)["port"],45678)
            for text in (ready.replace("127.0.0.1","0.0.0.0"), ready.replace("version=2","version=1"),
                         ready+"session=43\n", ready.replace("focus_v=32","focus_v=31")):
                p.write_text(text)
                with self.assertRaises(ValueError):
                    launch.read_ready(p,64)
            p.write_text("version=2\nsession=42\nframe=3\nlocal_tick=0\nactors=2\n")
            self.assertEqual(launch.read_client_ready(p,42)["frame"],3)
            p.write_text(p.read_text().replace("local_tick=0","local_tick=1"))
            with self.assertRaises(ValueError):
                launch.read_client_ready(p,42)

    def test_explicit_server_and_sanitized_environment(self):
        with patch.dict(os.environ, {"VERA20K_FEDERATION_VIEW_FILE":"stale","VERA20K_FEDERATION_PLAY_TOKEN":"old"}):
            env=launch.server_env("new",Path("source"),30)
            self.assertNotIn("VERA20K_FEDERATION_VIEW_FILE",env)
            self.assertEqual(env["VERA20K_FEDERATION_PLAY_TOKEN"],"new")
            self.assertEqual(env["VERA20K_FEDERATION_PLAY_ADDR"],"127.0.0.1:0")
        cmd=launch.server_command("server","retail","out",["a","b","c","d"],500,9000,1,3)
        self.assertEqual(cmd[cmd.index("--mode")+1],"playable")
        self.assertEqual(cmd[cmd.index("--computers")+1],"29")
        self.assertEqual(cmd[cmd.index("--tile-size")+1],"250")
        self.assertEqual(cmd.count("--map"),4)

    def test_journal_evidence(self):
        import struct
        with tempfile.TemporaryDirectory() as d:
            p=Path(d)/"commands.bin"
            order=dict(command={"Stop":{}},request=1)
            events=[{"Order":{"baseline":None,"order":order}},
                    {"Admission":{"request":1,"sequence":1,"frame":5}},
                    {"Receipt":{"sequence":1,"frame":5,"admitted":True}}]
            def encode(event):
                data=json.dumps(event).encode()
                return struct.pack("<I",len(data))+data
            p.write_bytes(b"".join(map(encode,events)))
            smoke={"orders":[dict(command="Stop",sequence=1,frame=5,receipt_frame=5)]}
            self.assertEqual(launch.verify_journal(p,smoke)["receipts"],1)
            p.write_bytes(p.read_bytes()[:-1])
            with self.assertRaises(ValueError):
                launch.verify_journal(p,smoke)

    def test_child_bounded_log_and_reaping(self):
        with tempfile.TemporaryDirectory() as d, patch.object(launch,"LOG_CAP",256):
            p=Path(d)/"log"
            child=launch.Child([sys.executable,"-c","print('x'*2000)"],p,os.environ.copy())
            self.assertEqual(child.stop(5),0)
            self.assertTrue(child.truncated)
            self.assertLess(p.stat().st_size,320)
            self.assertIsNotNone(child.proc.poll())

    def test_forced_fallback_is_marked(self):
        with tempfile.TemporaryDirectory() as d:
            child=launch.Child([sys.executable,"-c","import time;time.sleep(30)"],Path(d)/"log",os.environ.copy())
            child.stop(.05)
            self.assertTrue(child.forced)
            self.assertIsNotNone(child.proc.poll())


@unittest.skipUnless(platform.system()=="Linux" and hasattr(os,"sched_getaffinity")
                     and len(os.sched_getaffinity(0))>=8,"requires Linux and eight allowed CPUs")
class LauncherProcessTests(unittest.TestCase):
    def test_managed_gui_smoke_and_failed_client_cleanup(self):
        with tempfile.TemporaryDirectory() as d:
            root=Path(d)
            source,layout=fixture(root)
            server=executable(root/"server",FAKE_SERVER)
            client=executable(root/"client",FAKE_CLIENT)
            cpus=",".join(map(str,sorted(os.sched_getaffinity(0))[:8]))
            base=[sys.executable,"-m","tools.federation_playable","--server",str(server),
                  "--client",str(client),"--ra2-dir",str(root),"--source-map",str(source),"--layout",str(layout),
                  "--cpus",cpus,"--ticks","120","--startup-timeout","5","--smoke-timeout","10","--gui-smoke"]
            env=os.environ.copy()
            env["VERA20K_FEDERATION_VIEW_FILE"]="stale"
            out=root/"run"
            result=subprocess.run(base+["--out",str(out)],env=env,capture_output=True,timeout=25)
            self.assertEqual(result.returncode,0,result.stdout.decode()+result.stderr.decode())
            report=json.loads((out/"result.json").read_text())
            self.assertTrue(report["success"])
            self.assertEqual(report["server_report"]["global_frame"],101)
            self.assertEqual(report["gui_smoke"]["local_tick"],0)
            inputs=json.loads((out/"inputs.json").read_text())
            self.assertEqual(inputs["server_cpu_mask"],inputs["client_cpu_mask"])
            self.assertEqual(len(inputs["server_cpu_mask"]),8)
            self.assertNotIn("PLAY_TOKEN",(out/"inputs.json").read_text())
            self.assertEqual((out/"maps"/"source.map").read_bytes(),(out/"client"/"spawnmap.ini").read_bytes())
            # Client startup fails after the server binds; parent must stop
            # and reap server rather than leave it in the background.
            executable(client,FAKE_CLIENT.replace('path.write_text("version=', 'sys.exit(7)\npath.write_text("version='))
            bad=root/"bad"
            failed=subprocess.run(base+["--out",str(bad)],env=env,capture_output=True,timeout=25)
            self.assertNotEqual(failed.returncode,0)
            report=json.loads((bad/"result.json").read_text())
            self.assertFalse(report["success"])
            self.assertEqual(report["client_exit"],7)
            self.assertEqual(report["server_exit"],0)
            self.assertFalse(report["server_forced"])
