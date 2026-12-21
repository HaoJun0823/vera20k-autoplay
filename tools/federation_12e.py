#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Validate real 12E zero-turn residency evidence against a NativeStock control.

The quarantine is an isolated native EntityStore, not a live regional Simulation.
Scope classification does not establish safe relocation of nested references.
"""
from __future__ import annotations

import argparse
from collections import Counter
from pathlib import Path
import sys

from tools import federation_12d_inventory as inventory
from tools import federation_12d_oracle as oracle

# Explicit owner scopes, distinct from semantic per-field migration policies.
# A new owner is a review failure instead of silently falling into a default.
SCOPES = {
    "cold_native_row": "GameEntity Seldom Attachments Position NavigationState LocomotorState CaptureManagerState CloakRuntime",
    "hot_native_row": "HotRow HotCore HotAux EventState MissionCom ObjectLifecycle",
    "external_native_record": "Miner Bomb SpawnManagerState SlaveManager",
    "retained_world_authority": ("ObjectSubstrate Simulation EntityStore Columns EntityChanges DisplayLayers "
                                 "LogicVector CellReservationGrid RawCellOccupationGrid AirSlotGrid OccupancyGrid "
                                 "HiddenOccupationGrid Projectile ProjectileStore ExpiryListeners LifecycleOutput"),
    "retained_global_authority": "ScenarioSession HouseAlliances ProductionState TriggerRuntime TeamScriptVm HouseState Command",
    "save_format_only": "GameEntityWire GameSnapshot ManagerStores",
}


def scope_review(doc: dict) -> tuple[Counter, int, int]:
    names = {name: scope for scope, owners in SCOPES.items() for name in owners.split()}
    declared = {owner["name"] for owner in doc["owners"]}
    if declared != names.keys():
        raise ValueError(f"residency owner scope drift: {declared ^ names.keys()}")
    counts = Counter()
    unclassified = unverified = 0
    for owner in doc["owners"]:
        counts[names[owner["name"]]] += len(owner["members"])
        for member in owner["members"]:
            unclassified += member["policy"] == "unclassified"
            unverified += member["transfer"] != "verified"
    return counts, unclassified, unverified


def verify_residency(root: Path, control: Path | None = None,
                     expected_frame: int | None = None) -> dict:
    ev = oracle.read_evidence(root)
    if control is not None:
        # The ordinary outcome, all committed sampled owner hashes, initial/
        # final objects and receipts must still match the no-audit control.
        oracle.compare(ev, oracle.read_evidence(control))
    summary = oracle.read_csv(root, "residency-summary.csv",
        "tick,actors,staged,rolled_back,hash_before,hash_after,owners_equal,rng_equal,lifecycle_count")
    oracle.require(len(summary)==1,"expected one residency summary")
    s = summary[0]
    rows = oracle.read_csv(root,"residency-actors.csv",
        "id,house,type,category,miner,bomb,spawn,slave,capture,cloak,reaches_all_expiries,reference_count")
    refs = oracle.read_csv(root,"residency-refs.csv","source,role,slot,target,target_kind")
    count = oracle.number(s["actors"],"actor count")
    oracle.require(count>0 and count==len(rows)==oracle.number(s["staged"],"staged")
                   ==oracle.number(s["rolled_back"],"rollback"),"incomplete native roundtrip")
    oracle.require(bool(oracle.HASH.fullmatch(s["hash_before"])) and s["hash_before"]==s["hash_after"],
                   "native aggregate hash changed")
    oracle.require(s["owners_equal"]==s["rng_equal"]=="true","owner hash or RNG changed")
    oracle.number(s["lifecycle_count"],"lifecycle count")
    boot_tick = int(ev.tables["hash-owners.csv"][0]["tick"])
    frame = oracle.number(s["tick"],"residency tick") - boot_tick
    oracle.require(0<=frame<int(ev.manifest["committed_frames"]),"audit is outside committed frontier")
    if expected_frame is not None:
        oracle.require(frame == expected_frame,"wrong residency audit frontier")
    ids=[oracle.number(r["id"],"native id") for r in rows]
    oracle.require(all(ids) and ids==sorted(set(ids)),"duplicate or unordered native actor IDs")
    by_id = dict(zip(ids,rows))
    if frame == 0:
        initial = ev.tables["objects-start.csv"]
        oracle.require([(r["id"],r["house"],r["type"]) for r in rows] ==
                       [(r["id"],r["house"],r["type"]) for r in initial],"boot actor identity mismatch")
    samples = [r for r in ev.tables["hash-owners.csv"] if int(r["frame"])==frame]
    if samples:
        oracle.require(count==int(samples[0]["objects"]),"audit did not cover all sampled actors")
    flags = "miner bomb spawn slave capture cloak reaches_all_expiries".split()
    for r in rows:
        oracle.require(r["category"] in {"Unit","Infantry","Aircraft","Structure"}
                       and all(r[f] in {"true","false"} for f in flags),"invalid native actor row")
    per_actor=Counter()
    slots=set()
    foreign=unresolved=0
    for r in refs:
        source=oracle.number(r["source"],"reference source")
        slot=oracle.number(r["slot"],"reference slot")
        target=oracle.number(r["target"],"reference target")
        key=(source,r["role"],slot)
        oracle.require(source in by_id and target>0 and key not in slots
                       and r["role"] in {"native_expiry","miner_refinery","bomb_planter","slave_node"},
                       "invalid or duplicated native reference")
        slots.add(key)
        per_actor[source]+=1
        if r["target_kind"]=="Entity":
            oracle.require(target in by_id,"resolved entity target absent from native population")
        elif r["target_kind"]=="unresolved":
            unresolved+=1
        else:
            oracle.require(bool(r["target_kind"]),"missing native reference kind")
            foreign+=1
    for actor,r in by_id.items():
        oracle.require(per_actor[actor]==oracle.number(r["reference_count"],"reference count"),
                       "reference record omitted")
    return {"frame":frame, "actors":count, "categories":dict(Counter(r["category"] for r in rows)),
            "managers":{k:sum(r[k]=="true" for r in rows) for k in flags[:-1]},
            "references":len(refs), "non_entity_references":foreign, "unresolved_references":unresolved,
            "unbounded_expiry":sum(r["reaches_all_expiries"]=="true" for r in rows),
            "control_matched":control is not None}


def main() -> int:
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("audit",type=Path,nargs="?")
    p.add_argument("--control",type=Path)
    p.add_argument("--frame",type=int)
    p.add_argument("--require-cross-owner-ready",action="store_true")
    args=p.parse_args()
    try:
        doc=inventory.generate()
        import json
        oracle.require(doc==json.loads(inventory.BASELINE.read_text(encoding="utf-8")),
                       "native schema inventory has drifted")
        scopes,unknown,unverified=scope_review(doc)
        print(f"state scopes: {dict(scopes)}; semantic unclassified={unknown}; transfer unverified={unverified}")
        if args.audit:
            result=verify_residency(args.audit,args.control,args.frame)
            print("PASS native zero-turn roundtrip:",result)
        # Disallow implying safe attach from byte preservation and native
        # reference enumeration alone. 12E.2 probes shared stable IDs, names
        # and coordinates, but no native world publication/foreign execution.
        if args.require_cross_owner_ready:
            raise ValueError("cross-Simulation attach CLOSED: native numeric identity, unresolved field/reference and world publication contracts")
        return 0
    except (ValueError,OSError) as e:
        print(f"FAIL: {e}",file=sys.stderr)
        return 1

if __name__=="__main__":
    sys.exit(main())
