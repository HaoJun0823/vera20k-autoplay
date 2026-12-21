#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""12E+ handoff acceptance contract (isolated ownership transaction only).

A caller must export complete pre/post actor populations and normalize state,
coordinates, manager payloads and pointer references before computing digests.
This checker does not extract them from the native simulation. It is not a
claim that 12C or 12D implements full stock migration.
"""
from __future__ import annotations

from dataclasses import dataclass
import re

DIGEST = re.compile(r"[0-9a-f]{64}")


@dataclass(frozen=True)
class Reference:
    # Native semantic role and ordered slot, not a destination-local pointer.
    role: str
    slot: int
    target: int


@dataclass(frozen=True)
class Actor:
    global_id: int
    owner_region: int
    epoch: int
    # Hash of all canonical actor state excluding residency and epoch.
    state_digest: str
    # Hash of all attached external native manager state, including their refs.
    manager_digest: str
    references: tuple[Reference, ...] = ()


@dataclass(frozen=True)
class Handoff:
    sequence: int
    global_id: int
    source: int
    destination: int
    epoch_before: int


def population(rows: list[Actor]) -> dict[int, Actor]:
    actors: dict[int, Actor] = {}
    for actor in rows:
        if (actor.global_id <= 0 or actor.global_id in actors or actor.owner_region < 0
                or actor.epoch < 0 or not DIGEST.fullmatch(actor.state_digest)
                or not DIGEST.fullmatch(actor.manager_digest)):
            raise ValueError("invalid or duplicate actor authority")
        roles = [(ref.role, ref.slot) for ref in actor.references]
        if roles != sorted(set(roles)) or any(not role or slot < 0 for role, slot in roles):
            raise ValueError(f"noncanonical reference slots for {actor.global_id}")
        actors[actor.global_id] = actor
    for actor in rows:
        if any(ref.target not in actors for ref in actor.references):
            raise ValueError(f"dangling global reference for {actor.global_id}")
    return actors


def validate_handoff(before: list[Actor], after: list[Actor], events: list[Handoff]) -> None:
    """A zero-native-turn ownership transaction must conserve all actor state.

    Deletions/creations, combat, economy changes and mission execution belong
    to separate native phases; they cannot be disguised as successful handoff.
    One transfer per actor per transaction; group transfer is all-or-nothing.
    """
    left, right = population(before), population(after)
    if left.keys() != right.keys():
        raise ValueError("actor identity lost or created during handoff")
    if [e.sequence for e in events] != list(range(1, len(events) + 1)):
        raise ValueError("missing, duplicate or unordered handoff event")
    moved: set[int] = set()
    for e in events:
        if e.global_id in moved or e.global_id not in left or e.source == e.destination:
            raise ValueError("duplicate or invalid handoff")
        old, new = left[e.global_id], right[e.global_id]
        if (old.owner_region, old.epoch, new.owner_region, new.epoch) != (
                e.source, e.epoch_before, e.destination, e.epoch_before + 1):
            raise ValueError("handoff ownership or epoch mismatch")
        moved.add(e.global_id)
    for id, old in left.items():
        new = right[id]
        if (old.state_digest, old.manager_digest, old.references) != (
                new.state_digest, new.manager_digest, new.references):
            raise ValueError(f"canonical actor/manager/reference state changed: {id}")
        if id not in moved and (old.owner_region, old.epoch) != (new.owner_region, new.epoch):
            raise ValueError(f"unrecorded ownership change: {id}")
