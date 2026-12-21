#!/usr/bin/env python3
"""Recompute historical 11G prefix statistics, never extrapolate wall time."""
import argparse
import csv
import json
from pathlib import Path


def recheck(root):
    def read(name, region):
        with (root/name/f"region-{region}.csv").open(newline="") as file:
            rows=list(csv.DictReader(file))
        if any(int(row["tick"])!=i for i,row in enumerate(rows,1)):
            raise ValueError("noncontiguous 11G evidence")
        return [float(row["host_ms"]) for row in rows]
    mono=read("monolithic",0)
    output={}
    for name in ("partition_plain","joint_idle"):
        regions=[read(name,r) for r in range(4)]
        n=min(map(len,[mono,*regions]))
        if n<=300:
            raise ValueError("insufficient common prefix")
        def window(indices):
            indices=list(indices)
            a=sum(mono[f] for f in indices)
            b=sum(sum(r[f] for r in regions) for f in indices)
            c=sum(max(r[f] for r in regions) for f in indices)
            return dict(frames=len(indices),mono_host_ms=a,partition_sum_host_ms=b,
                        partition_max_owner_host_ms=c,mono_over_sum=a/b,strict_estimate=a/c,
                        mono_over_22ms=sum(mono[f]>22 for f in indices))
        all_post=window(range(300,n))
        spike=window(f for f in range(300,n) if (f+1)%8==5)
        output[name]=dict(common_prefix=n,whole=window(range(n)),post_warmup=all_post,
                          late=window(range(n//2,n)),phase_5=spike,
                          phase_5_time_share=spike["mono_host_ms"]/all_post["mono_host_ms"],
                          other_phases=window(f for f in range(300,n) if (f+1)%8!=5))
    return output


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("evidence",type=Path,nargs="?",default=Path("evidence/11g-8t-2431-9000"))
    print(json.dumps(recheck(p.parse_args().evidence),indent=2))
