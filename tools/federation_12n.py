#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""12N: strict, streaming comparison of native durable authority traces.

The harness does not infer gameplay success from a hash or type registration.
Diagnostic and timing cases are separate, and 12O owns real retail testing.
"""
from __future__ import annotations

import argparse
import csv
from collections import deque
from dataclasses import dataclass, field
import hashlib
import itertools
import json
import math
from pathlib import Path
import platform
import subprocess
import sys
import time

from tools.authority_bench import pin, sha256
from tools.federation_12d_oracle import NATIVE_OWNERS

SCHEMA = "12N-native-v1"
REGISTRIES = {"object", "weapon", "warhead", "projectile", "superweapon"}
MAX_LINE = 16 * 1024 * 1024
MAX_FRAMES = 100_000
BOUNDARY = set("tick binary_frame state_hash next_ordinal session grant_sequence grant_start grant_end consumed high_water dummy map_globals_revision global_evidence identity_evidence".split())
IDENTITY = set("source tick_ms numeric_demand rules_hash rules_inputs_hash region_rects halo seat_owners initial".split())
ASSOCIATIONS = set("miner bomb spawn_manager enslaved passenger garrison mind_control parasite fully_cloaked disguised tethered deployed active_teams".split())
COMMON_ACTIVITY = set("house strategy team born retired footprint cells halo wallet production alliances team_changed".split())
REGIONAL_ACTIVITY = set("movement admission dummy_deferred cross_flights cross_impacts cross_receivers impacts receivers stages animations radiation_sites sw_called_launch participants observed".split())
START = set("kind schema identity workers regional diagnostic requested schedule houses boundary sample".split())
COMMIT = set("kind tick boundary native management receipts elapsed_ns sample activity".split())
FINISH = set("kind tick frames reason terminal management boundary".split())


def require(condition, message):
    if not condition:
        raise ValueError(message)


def fields(value, keys, label):
    require(isinstance(value, dict) and value.keys() == keys, f"{label}: wrong fields")
    return value


def uint(value, label, maximum=2**64-1):
    require(type(value) is int and 0 <= value <= maximum, f"{label}: invalid unsigned integer")
    return value


def boolean(value, label):
    require(type(value) is bool, f"{label}: expected boolean")


def digest(value, label):
    require(isinstance(value, list) and len(value) == 32, f"{label}: missing digest")
    for byte in value:
        uint(byte, label, 255)


def no_duplicates(pairs):
    row = {}
    for key, value in pairs:
        require(key not in row, f"duplicate JSON key {key}")
        row[key] = value
    return row


def read_row(stream):
    data = stream.readline(MAX_LINE + 1)
    if not data:
        return None
    require(len(data) <= MAX_LINE and data.endswith(b"\n"), "oversize or incomplete trace line")
    result = json.loads(data, object_pairs_hook=no_duplicates,
                        parse_constant=lambda s: (_ for _ in ()).throw(ValueError(f"invalid {s}")))
    require(isinstance(result, dict), "trace row is not an object")
    return result


def native_boundary(value):
    fields(value, BOUNDARY, "native boundary")
    for key in BOUNDARY - {"dummy", "global_evidence", "identity_evidence"}:
        uint(value[key], key)
    require(value["session"] > 0 and value["next_ordinal"] > 0, "bad authority identity")
    require(value["grant_start"] <= value["consumed"] <= value["grant_end"] <= value["high_water"],
            "invalid NumericAuthority grant cursor")
    require(isinstance(value["dummy"], list) and len(value["dummy"]) == 8, "bad Dummy state")
    for word in value["dummy"]:
        uint(word, "Dummy word")
    digest(value["global_evidence"], "global")
    digest(value["identity_evidence"], "identity")


def boundary(value):
    fields(value, {"native", "book", "pending"}, "boundary")
    native_boundary(value["native"])
    digest(value["book"], "book")
    uint(value["pending"], "pending", 4096)
    return value["native"]["tick"]


def validate_key(value, seats):
    fields(value, {"owner", "sequence"}, "command key")
    require(uint(value["owner"], "owner", 2**32-1) in seats, "unknown human seat")
    require(uint(value["sequence"], "sequence") > 0, "zero sequence")


def receipt(value, seats, allowed):
    fields(value, {"ticket", "status"}, "receipt")
    ticket = fields(value["ticket"], {"key", "frame"}, "ticket")
    validate_key(ticket["key"], seats)
    uint(ticket["frame"], "ticket frame")
    require(value["status"] in allowed, "unexpected receipt status")


def sample(value, header, *, initial=False):
    if not header["diagnostic"]:
        require(value is None, "timing-only run contains diagnostic census")
        return
    fields(value, {"owner_hashes", "types", "categories", "region_foot", "foot_crossings",
                   "factory_products", "actors", "associations"}, "sample")
    fields(value["owner_hashes"], set(NATIVE_OWNERS), "all native hash owners")
    for val in value["owner_hashes"].values():
        uint(val, "owner hash")
    for key in ("types", "categories"):
        require(isinstance(value[key], dict), f"invalid {key}")
        for name, count in value[key].items():
            require(bool(name) and uint(count, key) > 0, f"invalid {key} count")
    require(sum(value["types"].values()) == sum(value["categories"].values()) <= uint(value["actors"], "actors"),
            "live actor census disagreement")
    regions = value["region_foot"]
    require(isinstance(regions, list) and len(regions) == len(header["identity"]["region_rects"]), "region census length")
    require(sum(uint(n, "region count") for n in regions) <= sum(value["types"].values()), "duplicate live Foot count")
    require(uint(value["foot_crossings"], "crossings") <= sum(regions), "impossible crossing count")
    if initial:
        require(value["foot_crossings"] == 0, "segment-start crossings not measured")
    uint(value["factory_products"], "factory products")
    fields(value["associations"], ASSOCIATIONS, "associated states")
    for key,n in value["associations"].items():
        uint(n, key)
        if key != "active_teams":
            require(n <= value["actors"], f"{key}: count exceeds actor census")


def read_catalog(root):
    path = root / "catalog.csv"
    registered = {k: set() for k in REGISTRIES}
    with path.open(encoding="utf-8", newline="") as file:
        reader = csv.DictReader(file, strict=True)
        require(reader.fieldnames == "registry,index,name,category,locomotor,regional_support".split(","), "catalog header")
        for row in reader:
            require(None not in row and None not in row.values(), "malformed catalog row")
            key, name = row["registry"], row["name"].casefold()
            require(key in registered and name and name not in registered[key], "duplicate/unknown catalog registration")
            require(row["index"] == str(len(registered[key])), "noncanonical catalog index")
            require(row["regional_support"] == "unverified", "registration is not rules coverage")
            registered[key].add(name)
    require(all(registered.values()), "missing stock registry")
    return sha256(path), registered


def validate_start(row):
    fields(row, START, "start")
    require(row["kind"] == "start" and row["schema"] == SCHEMA, "invalid trace schema")
    for key in ("regional", "diagnostic"):
        boolean(row[key], key)
    require(1 <= uint(row["workers"], "workers", 128) and 1 <= uint(row["requested"], "requested", MAX_FRAMES), "invalid execution budget")
    digest(row["schedule"], "schedule")
    ident = fields(row["identity"], IDENTITY, "identity")
    source = fields(ident["source"], {"build", "map_hash", "seed", "computers", "mode_id"}, "source")
    digest(source["build"], "build")
    uint(source["map_hash"], "map hash")
    uint(source["seed"], "seed", 2**32-1)
    require(source["mode_id"] in (1, 2) and type(source["mode_id"]) is int, "not supported stock mode")
    require(1 <= uint(source["computers"], "computers", 119), "no stock AI")
    for key in ("tick_ms", "numeric_demand"):
        require(uint(ident[key], key, 2**32-1) > 0, "zero native budget")
    for key in ("rules_hash", "rules_inputs_hash", "halo"):
        uint(ident[key], key)
    rects = ident["region_rects"]
    require(isinstance(rects, list) and 1 <= len(rects) <= 1024, "no canonical region geometry")
    for rect in rects:
        require(isinstance(rect, list) and len(rect) == 4 and all(type(v) is int for v in rect)
                and 0 <= rect[0] < rect[2] <= 65536 and 0 <= rect[1] < rect[3] <= 65536, "invalid region rect")
    native_boundary(ident["initial"])
    require(ident["initial"]["tick"] == 0, "missing tick-zero identity")
    seats = ident["seat_owners"]
    require(isinstance(seats, list) and seats and len(set(seats)) == len(seats), "invalid seats")
    houses = row["houses"]
    require(isinstance(houses, list) and houses, "missing actual House registry")
    by_name = {}
    active = []
    owners = set()
    for h in houses:
        fields(h, {"owner", "name", "human", "passive", "bot", "profile", "difficulty"}, "house")
        owner = uint(h["owner"], "house owner", 2**32-1)
        require(isinstance(h["name"], str) and h["name"] and h["name"] not in by_name and owner not in owners, "duplicate house")
        for flag in ("human", "passive", "bot"):
            boolean(h[flag], flag)
        if h["human"] and not h["passive"] and not h["bot"]:
            active.append(owner)
        by_name[h["name"]] = h
        owners.add(owner)
    require(active == seats and len(seats) == 1, "not single active local stock seat")
    for i in range(1, source["computers"] + 1):
        h = by_name.get(f"Computer{i}", {})
        require(h.get("human") is False and h.get("passive") is False and h.get("bot") is False
                and h.get("profile") == "Original" and h.get("difficulty") == 0,
                f"Computer{i}: not an actual Original Hard AI controller")
    require({h["name"] for h in houses if not h["passive"] and not h["human"]}
            == {f"Computer{i}" for i in range(1, source["computers"] + 1)},
            "unexpected active nonhuman House roster")
    tick = boundary(row["boundary"])
    require(tick + row["requested"] <= MAX_FRAMES, "run exceeds maximum absolute frontier")
    if tick == 0:
        require(row["boundary"]["native"] == ident["initial"] and row["boundary"]["pending"] == 0,
                "start differs from actual boot or contains pending orders")
    require(row["boundary"]["native"]["session"] == ident["initial"]["session"], "start session changed")
    sample(row["sample"], row, initial=True)


def validate_activity(a, header):
    fields(a, COMMON_ACTIVITY | {"regional"}, "activity")
    for key in COMMON_ACTIVITY - {"production", "team_changed"}:
        uint(a[key], key)
    for key in ("production", "team_changed"):
        boolean(a[key], key)
    require(a["house"] == len(header["houses"]), "actual House completion coverage")
    r = a["regional"]
    if not header["regional"]:
        require(r is None, "ordinary run published regional activity")
        return
    fields(r, REGIONAL_ACTIVITY, "regional activity")
    for key in REGIONAL_ACTIVITY - {"participants", "observed"}:
        uint(r[key], key)
    require(r["stages"] == 21 and r["dummy_deferred"] <= r["movement"] and
            r["cross_impacts"] <= r["impacts"] and r["cross_receivers"] <= r["receivers"], "broken regional receipts")
    require(isinstance(r["participants"], list) and isinstance(r["observed"], list), "malformed regional observations")
    if not header["diagnostic"]:
        require(not r["participants"] and not r["observed"], "timing-only observation leakage")
    nr = len(header["identity"]["region_rects"])
    for item in r["participants"]:
        require(isinstance(item, list) and len(item) == 4, "bad participant")
        fr, to, attacker, target = item
        require(uint(fr, "from") < nr and uint(to, "to") < nr and fr != to and
                uint(attacker, "attacker") > 0 and uint(target, "target") > 0, "invalid cross receiver route")
    require(len({tuple(p) for p in r["participants"]}) == len(r["participants"]), "duplicate participant route")
    for item in r["observed"]:
        require(isinstance(item, list) and len(item) == 2 and item[0] in REGISTRIES - {"object"}
                and isinstance(item[1], str) and item[1], "bad rule activity")


def validate_commit(row, header, prior):
    fields(row, COMMIT, "commit")
    require(row["kind"] == "commit" and uint(row["tick"], "tick") == prior["native"]["tick"] + 1,
            "missing, repeated or out-of-order committed frontier")
    tick = boundary(row["boundary"])
    require(tick == row["tick"], "boundary tick mismatch")
    old, new = prior["native"], row["boundary"]["native"]
    require(old["session"] == new["session"] and (old["binary_frame"] + 1) % 2**32 == new["binary_frame"]
            and old["next_ordinal"] <= new["next_ordinal"] and old["high_water"] <= new["high_water"]
            and old["grant_sequence"] <= new["grant_sequence"], "authority clock or allocator regression")
    actual = fields(row["native"], {"after", "order_keys", "native_admitted_count", "native_admissions", "map_receipt"}, "native commit")
    require(actual["after"] == new, "journal proof differs from published boundary")
    digest(actual["native_admissions"], "admissions")
    digest(actual["map_receipt"], "map")
    uint(actual["native_admitted_count"], "admitted count")
    seats = header["identity"]["seat_owners"]
    require(isinstance(actual["order_keys"], list) and len(actual["order_keys"]) <= 128, "bad order keys")
    for key in actual["order_keys"]:
        validate_key(key, seats)
    require(isinstance(row["management"], list) and len(row["management"]) <= 128, "management batch")
    for r in row["management"]:
        receipt(r, seats, {"Reserved", "Cancelled", "FrameCommitted"})
    require(isinstance(row["receipts"], list), "invalid frame receipts")
    for r in row["receipts"]:
        receipt(r, seats, {"FrameCommitted"})
        require(r["ticket"]["frame"] == tick, "receipt at wrong committed tick")
    require([r["ticket"]["key"] for r in row["receipts"]] == actual["order_keys"], "reservation/commit receipt mismatch")
    require(uint(row["elapsed_ns"], "elapsed_ns") > 0, "invalid timing")
    sample(row["sample"], header)
    validate_activity(row["activity"], header)


def validate_finish(row, header, prior, frames):
    fields(row, FINISH, "finish")
    require(row["kind"] == "finish" and row["tick"] == prior["native"]["tick"]
            and uint(row["frames"], "committed frames") == frames and boundary(row["boundary"]) == row["tick"],
            "final frontier mismatch")
    require(row["boundary"]["native"] == prior["native"], "terminal state mislabeled as committed")
    if row["reason"] == "Limit":
        require(frames == header["requested"] and row["terminal"] is None and row["management"] == []
                and row["boundary"] == prior, "short/inconsistent bounded run")
    else:
        require(row["reason"] == "MatchEnded" and frames < header["requested"], "unexpected termination")
        terminal = fields(row["terminal"], {"frontier", "native_terminal_hash", "score_finalized", "order_keys"}, "end")
        require(terminal["frontier"] == row["tick"] and row["boundary"]["pending"] == 0, "phantom terminal commit")
        uint(terminal["native_terminal_hash"], "terminal hash")
        boolean(terminal["score_finalized"], "terminal score")
        require(isinstance(terminal["order_keys"],list) and len(terminal["order_keys"]) <= 128, "terminal order keys")
        for key in terminal["order_keys"]:
            validate_key(key, header["identity"]["seat_owners"])
        require(isinstance(row["management"],list) and len(row["management"]) <= 128, "terminal management batch")
        for r in row["management"]:
            receipt(r, header["identity"]["seat_owners"], {"Reserved", "Cancelled", "FrameCommitted"})


@dataclass
class Stats:
    registered: dict
    observed: dict = field(default_factory=lambda: {k: set() for k in REGISTRIES})
    activities: dict = field(default_factory=dict)
    participants: dict = field(default_factory=dict)
    pair_peaks: dict = field(default_factory=dict)
    timings: list = field(default_factory=list)
    associated_peaks: dict = field(default_factory=dict)
    prior_owners: dict | None = None
    peak_two_regions: int = 0

    def observe(self, row):
        census = row["sample"]
        if census is not None:
            self.observed["object"].update(x.casefold() for x in census["types"])
            if self.prior_owners is not None:
                for owner,digest_value in census["owner_hashes"].items():
                    key="owner_changed:"+owner
                    self.activities[key]=self.activities.get(key,0)+(digest_value!=self.prior_owners[owner])
            self.prior_owners=census["owner_hashes"]
            for key,count in census["associations"].items():
                self.associated_peaks[key] = max(self.associated_peaks.get(key,0),count)
            counts = sorted(census["region_foot"], reverse=True)
            self.peak_two_regions = max(self.peak_two_regions, counts[1] if len(counts) > 1 else 0)
            self.activities["foot_crossings"] = self.activities.get("foot_crossings", 0) + census["foot_crossings"]
            self.activities["factory_occupied_frames"] = self.activities.get("factory_occupied_frames", 0) + bool(census["factory_products"])
        if row["kind"] != "commit":
            return
        self.timings.append(row["elapsed_ns"])
        a = row["activity"]
        r = a["regional"]
        for key, value in a.items():
            if key != "regional":
                self.activities[key] = self.activities.get(key, 0) + value
        if r is not None:
            for key in REGIONAL_ACTIVITY - {"participants", "observed"}:
                self.activities[key] = self.activities.get(key, 0) + r[key]
            for key, name in r["observed"]:
                self.observed[key].add(name.casefold())
            for fr, to, attacker, target in r["participants"]:
                lo, hi = sorted((fr, to))
                pair = self.participants.setdefault((lo, hi), (set(), set()))
                pair[0 if fr == lo else 1].add(attacker)
                pair[0 if to == lo else 1].add(target)
                if census is not None:
                    size = min(census["region_foot"][lo],census["region_foot"][hi])
                    self.pair_peaks[(lo,hi)] = max(self.pair_peaks.get((lo,hi),0),size)

    def report(self):
        ns = sorted(self.timings)
        def percentile(p):
            return ns[max(0, math.ceil(len(ns) * p) - 1)] / 1e6 if ns else None
        coverage = {}
        for registry, names in sorted(self.registered.items()):
            seen = self.observed[registry]
            coverage[registry] = {"registered": len(names), "observed": len(names & seen), "observed_names": sorted(names & seen),
                                  "unobserved": sorted(names - seen), "not_in_catalog": sorted(seen - names)}
        return {"frames": len(ns), "advance_ms": {"mean": sum(ns) / len(ns) / 1e6 if ns else None,
                "p50": percentile(.5), "p95": percentile(.95), "p99": percentile(.99),
                "max": percentile(1)}, "coverage": coverage, "activity": self.activities,
                "peak_second_region_foot": self.peak_two_regions, "associated_state_peaks": self.associated_peaks,
                "cross_receiver_participants": [{"regions": list(pair), "counts": [len(a), len(b)],
                                                "exclusive_counts": [len(a-b),len(b-a)],
                                                "peak_foot_at_cross_receiver": self.pair_peaks.get(pair,0)}
                                               for pair, (a,b) in sorted(self.participants.items())]}


def parse_schedule(data):
    require(len(data) <= 1024*1024, "schedule too large")
    operations = {}
    prior = 0
    total = 0
    for line in data.decode("utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        frontier, op, argument = line.split(maxsplit=2)
        require(frontier.isascii() and frontier.isdecimal(), "invalid scheduled frontier")
        tick = int(frontier)
        require(prior <= tick < MAX_FRAMES and len(line.encode()) <= 4096 and total < MAX_FRAMES,
                "schedule frontier/order/size")
        prior = tick
        total += 1
        parts = argument.split(":")
        require(op in ("order","cancel") and (len(parts) >= 3 if op == "order" else len(parts) == 2),
                "bad scheduled operation")
        require(all(p.isascii() and p.isdecimal() for p in parts[:2]), "invalid scheduled seat/sequence")
        owner, sequence = map(int,parts[:2])
        require(0 <= owner < 2**32 and 0 < sequence < 2**64, "invalid scheduled command key")
        batch = operations.setdefault(tick,[])
        require(len(batch) < 128, "schedule batch too large")
        batch.append((op,owner,sequence))
    return operations


class ScheduleLedger:
    """Reconstruct native C+2 reservation status independently of trace equality.

    The server still owns admission, payload validation, gameplay and journal.
    This ledger models only the observable ticket/status/pending contract.
    """
    def __init__(self):
        self.recent = {}
        self.pending = {}
        self.last_sequence = {}
        self.finished = deque()

    @staticmethod
    def receipt(key, frame, status):
        return {"ticket": {"key": {"owner": key[0], "sequence": key[1]},
                           "frame": frame}, "status": status}

    def finish(self, key, status):
        frame = self.pending.pop(key)
        self.recent[key] = (frame, status)
        self.finished.append(key)
        if len(self.finished) > 4096:  # native_server::MAX_RECEIPTS
            del self.recent[self.finished.popleft()]
        return self.receipt(key, frame, status)

    def manage(self, tick, operations):
        result = []
        for op, owner, sequence in operations:
            key = (owner, sequence)
            old = self.recent.get(key)
            if op == "order":
                if old is None:
                    require(sequence == self.last_sequence.get(owner, 0) + 1,
                            f"frontier {tick}: expired or out-of-order sequence {key}")
                    frame = tick + 2
                    require(len(self.pending) < 4096 and
                            sum(f == frame for f in self.pending.values()) < 128,
                            f"frontier {tick}: pending reservation/frame full")
                    self.last_sequence[owner] = sequence
                    self.pending[key] = frame
                    self.recent[key] = old = (frame, "Reserved")
                result.append(self.receipt(key, *old))
            else:
                require(old is not None and old[1] in ("Reserved", "Cancelled"),
                        f"frontier {tick}: cannot cancel non-pending reservation {key}")
                if old[1] == "Reserved":
                    result.append(self.finish(key, "Cancelled"))
                else:
                    result.append(self.receipt(key, *old))
        return result

    def due_keys(self, tick):
        return [key for key, frame in self.pending.items() if frame == tick]

    def commit(self, tick):
        require(all(frame >= tick for frame in self.pending.values()),
                f"tick {tick}: stale pending reservation")
        return [self.finish(key, "FrameCommitted") for key in self.due_keys(tick)]

    def advance_through(self, frontier):
        # Used only for offline schedule preflight. Skip empty frontiers.
        for tick in sorted({frame for frame in self.pending.values() if frame <= frontier}):
            self.commit(tick)

    def terminal(self, frontier):
        # End attempts the next frame without committing it. Native shutdown
        # cancels ALL pending tickets, including ones due at later frames.
        due = [{"owner": owner, "sequence": sequence}
               for owner, sequence in self.due_keys(frontier + 1)]
        for key in list(self.pending):
            self.finish(key, "Cancelled")
        return due


def validate_schedule_plan(data, frames, split=None):
    """Reject impossible C+2 operations before launching a process.

    The native server must still validate actual seats, actors and payloads;
    idempotent payload equality is not inferred from the schedule key.
    """
    operations = parse_schedule(data)
    require(all(tick < frames for tick in operations), "schedule beyond frame budget")
    ledger = ScheduleLedger()
    for frontier, batch in operations.items():
        ledger.advance_through(frontier)
        ledger.manage(frontier, batch)
    ledger.advance_through(frames)
    result = {"operations": sum(map(len, operations.values())),
              "pending_at_limit": len(ledger.pending)}
    if split is not None:
        # A segment ending at C has committed frame C; operations dispatched
        # at C belong to the resumed segment, not the checkpoint.
        require(0 < split < frames, "split must be an interior committed frontier")
        ledger = ScheduleLedger()
        for frontier, batch in operations.items():
            if frontier >= split:
                break
            ledger.advance_through(frontier)
            ledger.manage(frontier, batch)
        ledger.advance_through(split)
        result["pending_at_split"] = len(ledger.pending)
    return result


def verify_management(tick, receipts, operations, ledger):
    expected = ledger.manage(tick, operations.get(tick, []))
    require(len(receipts) == len(expected), f"tick {tick}: scheduled management count mismatch")
    require(receipts == expected, f"tick {tick}: scheduled management receipt/status mismatch")


class Run:
    """A fresh complete trace, or ordered contiguous planned-restart segments."""
    def __init__(self, dirs, schedule_data=b""):
        require(bool(dirs), "no evidence directories")
        self.dirs = list(map(Path, dirs))
        self.header, self.catalog, registered = self.open_start(self.dirs[0])
        self.stats = Stats(registered)
        self.finish = None
        self.segments = []
        require(bytes(self.header["schedule"]) == hashlib.sha256(schedule_data).digest(),
                "schedule digest mismatch; supply the exact schedule file")
        self.operations = parse_schedule(schedule_data)
        require(boundary(self.header["boundary"]) == 0, "comparison must begin at tick zero")

    @staticmethod
    def open_start(root):
        require((root / "COMPLETE").is_file() and (root / "COMPLETE").read_text(encoding="utf-8").strip() == SCHEMA, "missing completion marker")
        catalog, names = read_catalog(root)
        with (root / "trace.jsonl").open("rb") as f:
            header = read_row(f)
        validate_start(header)
        return header, catalog, names

    def frames(self):
        prior = self.header["boundary"]
        prior_sample = None
        ledger = ScheduleLedger()
        for index, root in enumerate(self.dirs):
            h, catalog, _ = self.open_start(root)
            for key in ("identity", "regional", "diagnostic", "schedule", "houses"):
                require(h[key] == self.header[key], f"restart changed {key}")
            require(catalog == self.catalog and h["boundary"] == prior, "restart catalog or frontier/book mismatch")
            if index == 0:
                self.stats.observe(h)
            elif h["sample"] is not None:
                # Start has no movement interval; compare all other census evidence.
                require({k:v for k,v in h["sample"].items() if k != "foot_crossings"} ==
                        {k:v for k,v in prior_sample.items() if k != "foot_crossings"}, "restart start census mismatch")
            with (root / "trace.jsonl").open("rb") as f:
                require(read_row(f) == h, "trace header changed")
                frames = 0
                while True:
                    row = read_row(f)
                    require(row is not None, "trace missing finish")
                    if row.get("kind") == "finish":
                        validate_finish(row, h, prior, frames)
                        require(read_row(f) is None, "trailing records after finish")
                        require(index + 1 == len(self.dirs) or row["reason"] == "Limit", "terminal session restarted")
                        if row["reason"] == "MatchEnded":
                            verify_management(row["tick"], row["management"], self.operations, ledger)
                            require(row["terminal"]["order_keys"] == ledger.terminal(row["tick"]),
                                    "terminal attempted orders differ from due reservations")
                        require(row["boundary"]["pending"] == len(ledger.pending),
                                "finish pending reservation census mismatch")
                        prior = row["boundary"]
                        self.finish = row
                        self.segments.append({"start_tick": h["boundary"]["native"]["tick"],
                                              "start_pending": h["boundary"]["pending"],
                                              "finish_tick": row["tick"],
                                              "finish_pending": row["boundary"]["pending"],
                                              "reason": row["reason"]})
                        break
                    validate_commit(row, h, prior)
                    verify_management(row["tick"]-1, row["management"], self.operations, ledger)
                    require(row["receipts"] == ledger.commit(row["tick"]),
                            f"tick {row['tick']}: due reservation commit receipts mismatch")
                    require(row["boundary"]["pending"] == len(ledger.pending),
                            f"tick {row['tick']}: pending reservation census mismatch")
                    prior = row["boundary"]
                    prior_sample = row["sample"]
                    frames += 1
                    require(frames <= h["requested"], "frame budget exceeded")
                    self.stats.observe(row)
                    yield row
        if self.finish["reason"] == "Limit":
            require(all(tick < self.finish["tick"] for tick in self.operations), "schedule extends beyond completed run")


def compare(left_dirs, right_dirs, *, allow_early_end=False, allow_timing_pair=False, schedule_data=b""):
    left, right = Run(left_dirs,schedule_data), Run(right_dirs,schedule_data)
    a, b = left.header, right.header
    for key in ("identity", "schedule", "houses", "boundary"):
        require(a[key] == b[key], f"startup mismatch: {key}")
    require(left.catalog == right.catalog, "loaded rule catalog differs")
    both_diagnostic = a["diagnostic"] and b["diagnostic"]
    require(a["diagnostic"] == b["diagnostic"] or allow_timing_pair, "mixed diagnostic/timing comparison")
    if both_diagnostic:
        require(a["sample"] == b["sample"], "initial native owner/census mismatch")
    for x, y in itertools.zip_longest(left.frames(), right.frames()):
        require(x is not None and y is not None, "run committed different frame counts")
        tick = x["tick"]
        if both_diagnostic:
            changed = [k for k in NATIVE_OWNERS if x["sample"]["owner_hashes"][k] != y["sample"]["owner_hashes"][k]]
            require(not changed, f"first divergence tick {tick}: native owners {', '.join(changed)}")
            require(x["sample"] == y["sample"], f"first divergence tick {tick}: native census")
        for key in ("tick", "boundary", "native", "management", "receipts"):
            require(x[key] == y[key], f"first divergence tick {tick}: {key}")
        common_x = {k:v for k,v in x["activity"].items() if k != "regional"}
        common_y = {k:v for k,v in y["activity"].items() if k != "regional"}
        require(common_x == common_y, f"first divergence tick {tick}: native global activity")
        if a["regional"] and b["regional"]:
            xx, yy = x["activity"]["regional"], y["activity"]["regional"]
            keys = REGIONAL_ACTIVITY if both_diagnostic else REGIONAL_ACTIVITY - {"observed", "participants"}
            require(all(xx[k] == yy[k] for k in keys), f"first divergence tick {tick}: regional activity")
    require(left.finish is not None and right.finish is not None, "missing final receipt")
    for key in ("tick", "reason", "terminal", "boundary", "management"):
        require(left.finish[key] == right.finish[key], f"terminal mismatch: {key}")
    if not allow_early_end:
        require(left.finish["reason"] == "Limit", "native match ended early; not a full pressure budget")
    return {"equivalent": True, "both_diagnostic": both_diagnostic, "stop": left.finish["reason"],
            "left": left.stats.report(), "right": right.stats.report(),
            "left_segments": left.segments, "right_segments": right.segments}


def audit(dirs, *, schedule_data=b"", allow_early_end=False):
    run = Run(dirs, schedule_data)
    for _ in run.frames():
        pass
    require(run.finish is not None, "missing final receipt")
    if not allow_early_end:
        require(run.finish["reason"] == "Limit", "native match ended early; not a full pressure budget")
    return {"validated": True, "equivalence_checked": False,
            "regional": run.header["regional"], "diagnostic": run.header["diagnostic"],
            "source": run.header["identity"]["source"], "houses": run.header["houses"],
            "stop": run.finish["reason"], "pending_at_finish": run.finish["boundary"]["pending"],
            "segments": run.segments, "stats": run.stats.report()}


def check_activity(report, *, require_cross=0, require_balanced=0, states=(), activity=(), rules=()):
    a = report["activity"]
    require(a.get("strategy", 0) > 0, "no actual AI strategy completions observed")
    if require_cross:
        require(a.get("cross_receivers", 0) >= require_cross, "insufficient actual cross-region receiver calls")
    if require_balanced:
        require(report["peak_second_region_foot"] >= require_balanced, "insufficient simultaneous Foot population in two regions")
        require(any(min(p["exclusive_counts"]) >= require_balanced and
                    p["peak_foot_at_cross_receiver"] >= require_balanced for p in report["cross_receiver_participants"]),
                "insufficient distinct cross-receiver participant IDs/population per region pair")
    for name in states:
        require(report["associated_state_peaks"].get(name,0) > 0, f"unobserved associated state: {name}")
    for name in activity:
        require(a.get(name,0) > 0, f"unobserved native activity: {name}")
    for entry in rules:
        key,sep,name = entry.partition(":")
        require(sep and key in REGISTRIES and name.casefold() in report["coverage"][key]["observed_names"],
                f"unobserved catalog rule: {entry}")


def matrix(args):
    """Return an explicit process matrix; a separate process owns every pool."""
    require(1 <= args.frames <= MAX_FRAMES and 1 <= args.computers <= 119, "invalid run budget")
    require(2 <= args.workers <= 128 and 0 < args.cols * args.rows <= 1024 and args.cols > 0 and args.rows > 0,
            "invalid worker/region budget")
    require(0 <= args.halo <= 32 and args.tick_ms > 0 and args.numeric_demand > 0 and args.timeout > 0 and args.mode in (1,2)
            and 0 < args.session <= 2**64-1 and 0 <= args.seed <= 2**32-1, "invalid timing/map bounds")
    require(args.split is None or 0 < args.split < args.frames, "split must be an interior committed frontier")
    common = [str(args.server.resolve()), "--ra2-dir", str(args.ra2_dir.resolve()), "--map", args.map,
              "--computers", str(args.computers), "--seed", str(args.seed), "--stock-mode", str(args.mode),
              "--session-id", str(args.session), "--cols", str(args.cols), "--rows", str(args.rows),
              "--halo", str(args.halo), "--tick-ms", str(args.tick_ms), "--numeric-demand", str(args.numeric_demand)]
    if args.schedule:
        common += ["--schedule", str(args.schedule.resolve())]
    plans = {}
    for label, regional, workers in (("ordinary", False, args.workers), ("serial", True, 1), ("parallel", True, args.workers)):
        cmd = common + ["--workers", str(workers)] + ([] if regional else ["--ordinary"])
        for diagnostic in (True, False) if not args.audit_only else (True,):
            name = label + ("-audit" if diagnostic else "-timing")
            base = cmd + ([] if diagnostic else ["--timing-only"])
            plans[name] = [(args.out / name, base + ["--journal", str(args.out / (name + ".journal")),
                          "--frames", str(args.frames), "--acceptance-dir", str(args.out / name)])]
    if args.split is not None:
        name = "restart-audit"
        base = common + ["--workers", "1", "--journal", str(args.out / (name + ".journal"))]
        plans[name] = [(args.out / (name+"-a"), base + ["--frames", str(args.split), "--acceptance-dir", str(args.out / (name+"-a"))]),
                       (args.out / (name+"-b"), base + ["--resume", "--workers", str(args.workers), "--frames", str(args.frames-args.split),
                                                       "--acceptance-dir", str(args.out / (name+"-b"))])]
    if getattr(args, "coverage_first", False):
        plans = {"parallel-audit": plans["parallel-audit"], **plans}
    return plans


def execute(args):
    plans = matrix(args)
    schedule_bytes = args.schedule.read_bytes() if args.schedule else b""
    schedule_plan = validate_schedule_plan(schedule_bytes, args.frames, args.split)
    require(not getattr(args, "require_restart_pending", False) or
            schedule_plan.get("pending_at_split", 0) > 0,
            "restart pending gate: no reservation survives the planned committed split")
    if args.plan:
        print(json.dumps({k:[cmd for _,cmd in rows] for k,rows in plans.items()}, indent=2))
        return
    require(args.server.is_file() and args.ra2_dir.is_dir(), "server or retail data unavailable")
    require(args.cpus is not None, "explicit CPU allocation required on real runs")
    cpus = [int(s) for s in args.cpus.split(",")]
    require(len(cpus) == len(set(cpus)) and min(cpus) >= 0 and args.workers <= len(cpus), "invalid CPU mask")
    actual = pin(cpus)
    args.out.mkdir()
    report = {"schema": SCHEMA, "server_sha256": sha256(args.server),
              "schedule_sha256": hashlib.sha256(schedule_bytes).hexdigest(),
              "launcher_affinity": actual, "platform": platform.platform(), "runs": {}, "checks": {},
              "schedule_plan": schedule_plan, "coverage_first": getattr(args, "coverage_first", False),
              "require_restart_pending": getattr(args, "require_restart_pending", False),
              "required_coverage": {"cross_receivers": args.require_cross, "balanced": args.require_balanced,
                                    "states": args.require_state, "activity": args.require_activity,
                                    "rules": args.require_rule}}
    try:
        for case, segments in plans.items():
            report["runs"][case] = []
            for out, cmd in segments:
                if args.schedule:
                    require(args.schedule.read_bytes() == schedule_bytes, "schedule changed between runs")
                started = time.monotonic()
                with (args.out / (out.name + ".log")).open("wb") as log:
                    proc = subprocess.run(cmd, stdout=log, stderr=subprocess.STDOUT, timeout=args.timeout)
                row = {"directory": str(out), "exit": proc.returncode, "process_wall_s": time.monotonic()-started}
                report["runs"][case].append(row)
                require(proc.returncode == 0, f"{out.name}: native server failed ({proc.returncode}); see log")
                h, _, _ = Run.open_start(out)
                def option(name):
                    return cmd[len(cmd)-1-cmd[::-1].index(name)+1]
                require(h["workers"] == int(option("--workers")) and h["requested"] == int(option("--frames"))
                        and h["regional"] == ("--ordinary" not in cmd)
                        and h["diagnostic"] == ("--timing-only" not in cmd), "actual execution case differs from plan")
                i = h["identity"]; src = i["source"]
                require((src["computers"],src["seed"],src["mode_id"],i["initial"]["session"],i["tick_ms"],
                         i["numeric_demand"],len(i["region_rects"]),i["halo"]) ==
                        (args.computers,args.seed,args.mode,args.session,args.tick_ms,
                         args.numeric_demand,args.cols*args.rows,args.halo), "native bootstrap differs from requested case")
                require(bytes(h["identity"]["source"]["build"]).hex() == report["server_sha256"] and
                        bytes(h["schedule"]).hex() == report["schedule_sha256"], "actual startup executable/schedule differs")
            if case == "parallel-audit" and getattr(args, "coverage_first", False):
                report["parallel_preflight"] = audit([p for p, _ in segments], schedule_data=schedule_bytes)
                check_activity(report["parallel_preflight"]["stats"],
                               require_cross=args.require_cross, require_balanced=args.require_balanced,
                               states=args.require_state, activity=args.require_activity, rules=args.require_rule)
        paths = lambda case: [p for p,_ in plans[case]]
        for name in ("serial-audit", "parallel-audit", "restart-audit"):
            if name in plans:
                report["checks"][name] = compare(paths("ordinary-audit"), paths(name),schedule_data=schedule_bytes)
        report["checks"]["serial-parallel-audit"] = compare(paths("serial-audit"),paths("parallel-audit"),
                                                            schedule_data=schedule_bytes)
        if "restart-audit" in plans:
            report["checks"]["restart-parallel-audit"] = compare(paths("parallel-audit"),paths("restart-audit"),
                                                                 schedule_data=schedule_bytes)
            if getattr(args, "require_restart_pending", False):
                first, second = report["checks"]["restart-audit"]["right_segments"]
                require(first["finish_tick"] == second["start_tick"] == args.split and
                        first["finish_pending"] == second["start_pending"] == schedule_plan["pending_at_split"] > 0,
                        "restart pending gate: durable split did not retain the planned reservations")
        for label in ("ordinary", "serial", "parallel"):
            name = label + "-timing"
            if name in plans:
                report["checks"][name] = compare(paths(label+"-audit"), paths(name), allow_timing_pair=True,schedule_data=schedule_bytes)
        if "parallel-timing" in plans:
            report["checks"]["timing-parity"] = compare(paths("ordinary-timing"), paths("parallel-timing"),schedule_data=schedule_bytes)
            report["checks"]["serial-timing-parity"] = compare(paths("serial-timing"), paths("parallel-timing"),schedule_data=schedule_bytes)
        check_activity(report["checks"]["parallel-audit"]["right"],
                       require_cross=args.require_cross, require_balanced=args.require_balanced,
                       states=args.require_state,activity=args.require_activity,rules=args.require_rule)
        if "parallel-timing" in plans:
            # These are matched durable-advance measurements, not a
            # pre-authority/classic engine speedup or a proof of retail accuracy.
            timings = {label:report["checks"][label+"-timing"]["right"]["advance_ms"]
                       for label in ("ordinary","serial","parallel")}
            report["matched_durable_advance_ms"] = timings
            report["mean_speedup"] = {label:timings[label]["mean"]/timings["parallel"]["mean"]
                                      for label in ("ordinary","serial")}
            for quantile,limit in (("p95",args.max_p95_ms),("p99",args.max_p99_ms)):
                if limit is not None:
                    require(timings["parallel"][quantile] <= limit, f"parallel {quantile} exceeds requested budget")
        report["complete"] = True
    except Exception as exc:
        report["complete"] = False
        report["error"] = str(exc)
        raise
    finally:
        (args.out / "report.json").write_text(json.dumps(report, indent=2), encoding="utf-8")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="command", required=True)
    c = sub.add_parser("compare")
    c.add_argument("--left", nargs="+", type=Path, required=True)
    c.add_argument("--right", nargs="+", type=Path, required=True)
    c.add_argument("--allow-early-end", action="store_true")
    c.add_argument("--schedule",type=Path)
    c.add_argument("--allow-timing-pair", action="store_true")
    c.add_argument("--require-cross", type=int, default=0)
    c.add_argument("--require-balanced", type=int, default=0)
    a = sub.add_parser("audit", help="validate existing single-run evidence, not equivalence")
    a.add_argument("--run", nargs="+", type=Path, required=True)
    a.add_argument("--allow-early-end", action="store_true")
    a.add_argument("--schedule", type=Path)
    a.add_argument("--require-cross", type=int, default=0)
    a.add_argument("--require-balanced", type=int, default=0)
    r = sub.add_parser("matrix")
    for key in ("server", "ra2-dir", "out"):
        r.add_argument("--"+key, required=True, type=Path)
    r.add_argument("--map", required=True)
    r.add_argument("--schedule", type=Path)
    r.add_argument("--cpus")
    for key, default in (("frames",18000),("computers",119),("seed",24301),("mode",1),("session",71),
                         ("cols",2),("rows",1),("halo",2),("tick-ms",66),("numeric-demand",4096),("workers",8),
                         ("timeout",86400),("require-cross",0),("require-balanced",0)):
        r.add_argument("--"+key, type=int, default=default)
    r.add_argument("--split", type=int)
    r.add_argument("--audit-only", action="store_true")
    r.add_argument("--plan", action="store_true")
    r.add_argument("--require-restart-pending", action="store_true",
                   help="require actual retained C+2 reservations at the planned restart boundary")
    r.add_argument("--coverage-first", action="store_true",
                   help="validate parallel-audit coverage before other matrix cases")
    for parser in (c,a,r):
        parser.add_argument("--require-state",action="append",choices=sorted(ASSOCIATIONS),default=[])
        parser.add_argument("--require-activity",action="append",default=[])
        parser.add_argument("--require-rule",action="append",default=[],metavar="REGISTRY:NAME")
    r.add_argument("--max-p95-ms",type=float)
    r.add_argument("--max-p99-ms",type=float)
    args = p.parse_args()
    try:
        require(args.require_cross >= 0 and args.require_balanced >= 0, "negative coverage gate")
        if args.command == "compare":
            report = compare(args.left,args.right,allow_early_end=args.allow_early_end,allow_timing_pair=args.allow_timing_pair,
                             schedule_data=args.schedule.read_bytes() if args.schedule else b"")
            if args.require_cross or args.require_balanced or args.require_state or args.require_activity or args.require_rule:
                check_activity(report["right"],require_cross=args.require_cross,require_balanced=args.require_balanced,
                               states=args.require_state,activity=args.require_activity,rules=args.require_rule)
            print(json.dumps(report,indent=2))
        elif args.command == "audit":
            report = audit(args.run, schedule_data=args.schedule.read_bytes() if args.schedule else b"",
                           allow_early_end=args.allow_early_end)
            print(json.dumps(report, indent=2))
            if args.require_cross or args.require_balanced or args.require_state or args.require_activity or args.require_rule:
                check_activity(report["stats"], require_cross=args.require_cross, require_balanced=args.require_balanced,
                               states=args.require_state, activity=args.require_activity, rules=args.require_rule)
        else:
            for limit in (args.max_p95_ms,args.max_p99_ms):
                require(limit is None or (math.isfinite(limit) and limit>0 and not args.audit_only),
                        "performance gate requires positive finite threshold and timing runs")
            execute(args)
    except (ValueError, OSError, subprocess.SubprocessError, KeyError, TypeError) as exc:
        print(f"12N acceptance failed: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
