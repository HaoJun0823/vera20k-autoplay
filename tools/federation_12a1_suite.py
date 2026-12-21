#!/usr/bin/env python3
"""One-build, headless 12A.1 fixture matrix. All failing evidence retained."""
import argparse
import json
import subprocess
import sys
from pathlib import Path

from tools.federation_11r_run import archive, run_logged
from tools.federation_playable import write_json

# Each case has an independently fixed minimum before the run; never
# retry with lower requirements. The full matrix includes difficult cases.
SCENARIOS = {
    "handoff-x": (600, 60, "handoff:x:80:80:1:1", {"fixture_crossed":2}),
    "handoff-y": (600, 60, "handoff:y:80:80:1:1", {"fixture_crossed":2}),
    "march-x": (800, 60, "march:x:80:80:1:1", {"fixture_crossed":2}),
    "march-y": (800, 60, "march:y:80:80:1:1", {"fixture_crossed":2}),
    "pursuit": (1000, 60, "pursuit:x:80:80:1:2", {"fixture_crossed":4,"fixture_attack_latched":1}),
    "wide-wave": (1200, 60, "handoff:x:200:200:1:16", {"fixture_crossed":32}),
    "burst": (8000, 300, "march:x:2400:3200:128:8", {"fixture_crossed":16}),
    "sustained": (8000, 300, "handoff:y:1200:7200:256:16", {"fixture_crossed":64}),
    "pursuit-burst": (8000, 300, "pursuit:x:2400:3200:128:4", {"fixture_crossed":8,"fixture_attack_latched":2}),
}
QUICK = ("handoff-x","handoff-y","march-x","march-y","pursuit")


def plans(a):
    selected=a.scenario or (QUICK if a.tier=="smoke" else tuple(SCENARIOS))
    base=[sys.executable,"-m","tools.federation_12a","--exe",str(a.exe),"--ra2-dir",str(a.ra2_dir),
          "--source-map",str(a.source_map),"--layout",str(a.layout),"--cpus",a.cpus,"--workers",str(a.workers),
          "--cases","serial","parallel","--repeat",str(a.repeat),"--timeout",str(a.timeout)]
    for seed in a.seed or [24301]:
        base+=["--seed",str(seed)]
    result={}
    for name in selected:
        ticks,warmup,fixture,requirements=SCENARIOS[name]
        cmd=base+["--ticks",str(ticks),"--warmup",str(warmup),"--window",str(60 if ticks<=1200 else 200),
                  "--fixture",fixture,"--out",str(a.out/name)]
        for k,v in requirements.items():
            cmd+=["--require",f"{k}={v}"]
        result[name]=cmd
    return result


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for field in ("exe","ra2-dir","source-map","layout","out"):
        p.add_argument("--"+field,type=Path,required=True)
    p.add_argument("--cpus",required=True)
    p.add_argument("--workers",type=int,default=3)
    p.add_argument("--seed",type=int,action="append")
    p.add_argument("--repeat",type=int,default=1)
    p.add_argument("--timeout",type=int,default=7200)
    p.add_argument("--tier",choices=("smoke","full"),default="smoke")
    p.add_argument("--scenario",choices=tuple(SCENARIOS),action="append")
    p.add_argument("--dry-run",action="store_true")
    p.add_argument("--fail-fast",action="store_true",help="stop after the first failed case; retain all completed evidence")
    a=p.parse_args()
    try:
        for field in ("exe","ra2_dir","source_map","layout","out"):
            setattr(a,field,getattr(a,field).resolve())
        # Fixed expectations below are for 2x2 only. The lower-level
        # benchmark supports other square dimensions with custom gates.
        from tools.federation_playable_layout import validate
        info=validate(a.source_map,a.layout,allow_padded=True)
        if info["grid"]!="2x2":
            raise ValueError("preset matrix requires a 2x2 layout; use federation_12a for other grids")
        if not a.exe.is_file() or not a.ra2_dir.is_dir() or not a.out.parent.is_dir() or a.out.exists() or Path(str(a.out)+".zip").exists():
            raise ValueError("need existing executable/assets and fresh output with existing parent")
        commands=plans(a)
        if a.scenario and len(commands)!=len(a.scenario):
            raise ValueError("duplicate scenario")
        if a.dry_run:
            print(json.dumps(commands,indent=2));return 0
        a.out.mkdir()
        root=Path(__file__).resolve().parent.parent
        summary=dict(tier=a.tier,commands=commands,results={},fail_fast=a.fail_fast,skipped=[])
        failed=False
        try:
            for name,cmd in commands.items():
                rc=run_logged(cmd,a.out/(name+".log"),root)
                summary["results"][name]={"exit":rc}
                report=a.out/name/"summary.json"
                if report.is_file():
                    raw=json.loads(report.read_text(encoding="utf-8"))
                    summary["results"][name]["trials"]=[{
                        "seed":t["seed"],"repeat":t["repeat"],"status":t["status"],
                        "comparison":t["comparison"]} for t in raw["trials"]]
                failed|=bool(rc)
                if rc and a.fail_fast:
                    summary["skipped"]=[n for n in commands if n not in summary["results"]]
                    break
                write_json(a.out/"suite-summary.json",summary)
        finally:
            write_json(a.out/"suite-summary.json",summary)
            print("Return this suite (including failed cases):",archive(a.out),flush=True)
        return 1 if failed else 0
    except (OSError,ValueError,KeyError) as exc:
        p.exit(1,f"12A.1: {exc}\n")


if __name__=="__main__":
    raise SystemExit(main())
