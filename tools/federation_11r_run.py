#!/usr/bin/env python3
"""Build once, run the 11R headless performance gate, archive evidence even on failure."""
import argparse
import json
from pathlib import Path
import subprocess
import sys
from zipfile import ZipFile, ZIP_DEFLATED

from tools.cargo_run import resolve_binary
from tools.federation_playable_layout import validate


def run_logged(command, path, root):
    print("Running:", subprocess.list2cmdline(command), flush=True)
    with path.open("w", encoding="utf-8") as log, subprocess.Popen(
            command, cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            text=True, encoding="utf-8", errors="replace") as child:
        for line in child.stdout:
            log.write(line)
            log.flush()
            print(line, end="", flush=True)
        return child.wait()


def archive(out):
    dest = Path(str(out) + ".zip")
    # Exclusive archive creation: don't overwrite previous evidence.
    with ZipFile(dest, "x", compression=ZIP_DEFLATED) as z:
        for path in sorted(out.rglob("*")):
            if path.is_file() and not path.is_symlink():
                z.write(path, path.relative_to(out.parent))
    with ZipFile(dest) as z:
        if z.testzip() is not None:
            raise OSError("result archive failed CRC check")
    return dest


def execute(root, out, fixture, retail, cpus, ticks, warmup, dry_run=False):
    source = fixture / "federation-120-source.map"
    layout = fixture / "federation-120-regions" / "layout.json"
    info = validate(source, layout)
    if info["grid"] != "2x2" or info["seats"] != 120:
        raise ValueError("need the 120-seat 2x2 map fixture")
    if not retail.is_dir() or not out.parent.is_dir() or out.exists() or Path(str(out)+".zip").exists():
        raise ValueError("need a retail directory and a fresh output path with existing parent")
    ids = sorted(map(int, cpus.split(",")))
    if len(ids)!=8 or len(set(ids))!=8 or min(ids)<0 or not 0<=warmup<ticks<=100_000:
        raise ValueError("need eight distinct logical CPU IDs and valid frame limit")
    # Only the benchmark is pinned. Build may use the full CPU.
    python = sys.executable
    trim = [python,"-m","tools.cargo_run","--trim-cache","--dry-run","--if-low-space"]
    build = [python,"-m","tools.cargo_run","--","build","--release","-p","vera20k-authority","--bin","vera20k-federation"]
    tail = ["--ra2-dir",str(retail),"--source-map",str(source),"--layout",str(layout),
            "--out",str(out/"performance"),"--cpus",",".join(map(str,ids)),
            "--ticks",str(ticks),"--warmup",str(warmup),"--profile","release"]
    if dry_run:
        print(json.dumps([trim,build,[python,"-m","tools.federation_11r","--exe","<resolved release binary>",*tail]],indent=2))
        return 0
    # Verify the requested CPU mask on a disposable process, before a costly build.
    check = [python,"-c","from tools.authority_bench import pin; import sys; print(pin([int(s) for s in sys.argv[1].split(',')]))",",".join(map(str,ids))]
    out.mkdir()
    record = {"stage":"starting","exit":1,"cpus":ids,"ticks":ticks,"warmup":warmup,
              "git_head":subprocess.run(["git","rev-parse","HEAD"],cwd=root,capture_output=True,text=True).stdout.strip(),
              "source_map":str(source),"layout":str(layout)}
    try:
        for name, cmd in (("affinity",check),("cache-preview",trim),("build",build)):
            record["stage"] = name
            rc = run_logged(cmd,out/f"{name}.log",root)
            if rc:
                record["exit"] = rc
                return rc
        record["stage"] = "resolve-binary"
        exe, profile = resolve_binary(root,"vera20k-federation","release")
        if exe is None or profile != "release":
            raise ValueError("build runner did not record a verified release executable")
        record["exe"] = str(exe)
        record["stage"] = "performance"
        record["exit"] = run_logged([python,"-m","tools.federation_11r","--exe",str(exe),*tail],
                                    out/"performance.log",root)
        if record["exit"] == 0:
            record["stage"] = "completed"
        return record["exit"]
    except (OSError,ValueError) as exc:
        record["error"] = str(exc)
        print(f"11R: {exc}",file=sys.stderr)
        return 1
    finally:
        (out/"handoff.json").write_text(json.dumps(record,indent=2)+"\n",encoding="utf-8")
        print("Return this result archive:",archive(out),flush=True)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--fixture-dir",required=True,type=Path,help="Unpacked 11R kit directory")
    p.add_argument("--ra2-dir",required=True,type=Path)
    p.add_argument("--cpus",required=True)
    p.add_argument("--out",required=True,type=Path)
    p.add_argument("--ticks",type=int,default=9000)
    p.add_argument("--warmup",type=int,default=300)
    p.add_argument("--dry-run",action="store_true")
    a=p.parse_args()
    root=Path(__file__).resolve().parent.parent
    try:
        return execute(root,a.out.resolve(),a.fixture_dir.resolve(),a.ra2_dir.resolve(),
                       a.cpus,a.ticks,a.warmup,a.dry_run)
    except (OSError,ValueError,KeyError) as exc:
        p.exit(1,f"11R: {exc}\n")


if __name__=="__main__":
    raise SystemExit(main())
