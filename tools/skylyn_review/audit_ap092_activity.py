"""AP092 comparison evidence. Samples and proposals are not outcomes."""
import argparse
import collections
import json
import re
from pathlib import Path

def summarize(lines):
    proposals = collections.Counter()
    rotations = collections.Counter()
    idle = collections.Counter()
    replacements = same_goal = watch_transfers = 0
    samples = []
    profile = []
    latency = []
    ticks = []
    for line in lines:
        p = re.search(r"auto play: stable_u13_profile tick=(\d+) samples=(\d+) .*?mean_us=(\d+) peak_us=(\d+)", line)
        if p:
            profile.append(dict(zip(("tick","samples","mean_us","peak_us"),map(int,p.groups()))))
        p = re.search(r"auto play: stable_u19_latency tick=(\d+) samples=(\d+) p95_upper_us=(\w+)",line)
        if p:
            latency.append({"tick":int(p[1]),"samples":int(p[2]),"p95_upper_us":int(p[3]) if p[3].isdigit() else p[3]})
        m = re.search(r"auto play: (\w+) (\{.*\})", line)
        if not m:
            continue
        try:
            e = json.loads(m[2])
        except ValueError:
            continue
        if not isinstance(e,dict):
            continue
        if isinstance(e.get("tick"),int):
            ticks.append(e["tick"])
        kind = m[1]
        if kind == "ap033_step" and e.get("event") == "proposed":
            proposals[str(e.get("local")) + "/" + str(e.get("action"))] += 1
        elif kind == "ap067_rotation" and e.get("event") == "Begin":
            rotations[(e.get("house"), e.get("actor"))] += 1
        elif kind == "ap072_duty_replace":
            replacements += 1
            a,b=e.get("previous_decision"),e.get("next_decision")
            same_goal += bool(a and b and a[0]==b[0] and e.get("previous_goal")==e.get("next_goal"))
        elif kind == "ap092_watch_transfer":
            watch_transfers += 1
        elif kind == "ap068_snapshot":
            actors=[a for a in e.get("actors",[]) if a.get("role")=="Combat" and a.get("controllable") and not a.get("manual")]
            contexts=collections.Counter(a.get("idle_context") or "Unknown" for a in actors if a.get("idle_sample"))
            idle.update(contexts)
            samples.append({"house":e.get("house"),"tick":e.get("tick"),"version":e.get("version"),
                            "sampled_combat":len(actors),"idle":sum(contexts.values()),"idle_context":dict(contexts),
                            "rotating":sum(bool(a.get("rotating")) for a in actors),
                            "no_duty":sum(a.get("task") is None for a in actors),
                            "truncated":e.get("unit_count",0)>len(e.get("actors",[]))})
    return {"tick_range":[min(ticks),max(ticks)] if ticks else None,
            "proposals":dict(proposals),"rotation_begins":sum(rotations.values()),
            "actors_with_repeated_rotation":sum(n>1 for n in rotations.values()),
            "duty_replacements":replacements,"same_goal_decision":same_goal,"watch_transfers":watch_transfers,
            "idle_actor_samples":dict(idle),"snapshots":samples,
            "profile_status":"observed" if profile else "not_recorded",
            "profile":profile,"latency":latency}

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--log",required=True,type=Path)
    p.add_argument("--report",type=Path)
    args=p.parse_args()
    with args.log.open(encoding="utf-8",errors="replace") as f:
        result=json.dumps(summarize(f),indent=2)
    if args.report:
        args.report.write_text(result+"\n",encoding="utf-8")
    else:
        print(result)
if __name__=="__main__":
    main()
