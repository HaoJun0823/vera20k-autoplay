#!/usr/bin/env python3
"""Audit explicit replay requests, not effects or authorship.

The native semantic request type ids are opaque without the exact registry.
No unseen object or command outcome is inferred. Row ticks (not execute_tick)
are used uniformly, matching the previous verified human study.
"""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path

COUNTRIES = ["America","Korea","France","Germany","GreatBritain","Libya","Iraq","Cuba","Russia","Yuri"]

def audit(path):
    raw = path.read_bytes()
    replay = json.loads(raw)
    b = replay["startup"]["blueprint"]
    owner = b["local_player_index"]
    rows = [(record["tick"], key, value) for record in replay["ticks"]
            for cmd in record["commands"] if cmd["owner"] == owner
            for key, value in cmd["payload"].items()]
    counts = Counter(kind for _, kind, _ in rows)
    first = {kind: next(t for t,k,_ in rows if k == kind) for kind in sorted(counts)}
    production = [(t,v["type_id"]) for t,k,v in rows if k == "QueueProduction"]
    moves = Counter(v["entity_id"] for _,k,v in rows if k == "Move")
    captures = [(t,v["engineer_id"],v["target_building_id"]) for t,k,v in rows if k == "CaptureBuilding"]
    last_move = {}
    repeat = 0
    repeat_90 = 0
    for t,k,v in rows:
        if k != "Move":
            continue
        actor = v["entity_id"]
        cell = (v["target_rx"],v["target_ry"])
        old = last_move.get(actor)
        if old and old[1] == cell:
            repeat += 1
            repeat_90 += t-old[0] <= 90
        last_move[actor] = (t,cell)
    focus = defaultdict(set)
    for t,k,v in rows:
        if k == "Attack":
            focus[(t,v["target_id"])].add(v["attacker_id"])
    groups = sorted(((t,target,len(actors)) for (t,target),actors in focus.items()),
                    key=lambda row:(-row[2],row[0],row[1]))
    terminal = replay["ending"].get("terminal_score_snapshot")
    tick = replay["ticks"][-1]["tick"]
    hz = replay["header"]["tick_hz"]
    return dict(file=path.name,sha256=hashlib.sha256(raw).hexdigest(),
                seed=replay["header"]["seed"],tick=tick,tick_hz=hz,
                map=replay["header"]["map_name"],map_sha256=replay["startup"]["map_sha256"],
                rules_hash=replay["header"]["rules_hash"],credits=b["options"]["starting_credits"],
                local=COUNTRIES[b["humans"][owner]["slot"]["country"]],
                opponent=COUNTRIES[b["opponents"][0]["country"]],
                terminal=terminal,counts=counts,first=first,
                production_first_12=production[:12], first_capture_claims=captures[:12],
                same_tick_focus_groups_top=groups[:10],
                same_tick_focus_groups_4plus=sum(n>=4 for _,_,n in groups),
                distinct_move_actors=len(moves),move_per_sim_second=round(counts["Move"]*hz/max(1,tick),3),
                repeated_move_same_cell=repeat, repeated_move_same_cell_90=repeat_90,
                move_request_heaviest=sorted(moves.items(),key=lambda pair:(-pair[1],pair[0]))[:8],
                phases=[dict(start=start,end=start+2700,counts=Counter(k for t,k,_ in rows if start<=t<start+2700))
                        for start in range(0,min(tick+1,10800),2700)],
                evidence_scope="local semantic requests; terminal snapshot if present; not native admission or human authorship")

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("files",nargs="+",type=Path)
    parser.add_argument("--out",type=Path,required=True)
    args=parser.parse_args()
    results=[audit(path) for path in args.files]
    args.out.write_text(json.dumps(results,indent=2,ensure_ascii=False)+"\n",encoding="utf-8")

if __name__=="__main__":
    main()
