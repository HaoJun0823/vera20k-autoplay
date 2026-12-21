#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""12D native schema inventory. Not a Rust parser or a migration implementation.

Track explicit source declarations with field types and attributes. If a
declaration cannot be read, fail rather than silently omitting it. Unknown
fields and all unverified transfer policies remain visible (12E review gate).
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
BASELINE = ROOT / "tools" / "fixtures" / "federation-12d-state-inventory.json"

# Exact named source owners, not heuristic type-name searches across the tree.
DECLARATIONS = {
    "sim/game_entity/wire.rs": ["GameEntityWire"],
    "sim/game_entity_state.rs": ["GameEntity", "Seldom", "Attachments"],
    "sim/entity_store/components.rs": ["HotRow", "HotCore", "HotAux", "EventState"],
    "sim/entity_store.rs": ["EntityStore", "Columns", "EntityChanges"],
    "sim/mission/state.rs": ["MissionCom"],
    "sim/scenario_session.rs": ["ScenarioSession"],
    "sim/house_diplomacy_state.rs": ["HouseAlliances"],
    "sim/order/display_layers.rs": ["DisplayLayers"],
    "sim/order/logic_vector.rs": ["LogicVector"],
    "sim/cell_rect.rs": ["CellReservationGrid"],
    "sim/occupancy.rs": ["RawCellOccupationGrid", "AirSlotGrid", "OccupancyGrid", "HiddenOccupationGrid"],
    "sim/production/factory/state.rs": ["ProductionState"],
    "sim/snapshot/manager_stores.rs": ["ManagerStores"],
    "sim/world/substrate.rs": ["ObjectSubstrate"],
    "sim/world/mod.rs": ["Simulation"],
    "sim/snapshot.rs": ["GameSnapshot"],
    "sim/projectile.rs": ["Projectile", "ProjectileStore"],
    "sim/trigger_runtime.rs": ["TriggerRuntime"],
    "sim/team_script_vm/mod.rs": ["TeamScriptVm"],
    "sim/house_state.rs": ["HouseState"],
    "sim/world/expiry_listeners.rs": ["ExpiryListeners"],
    "sim/world/lifecycle_state.rs": ["ObjectLifecycle"],
    "sim/world/lifecycle.rs": ["LifecycleOutput"],
    "sim/movement/position.rs": ["Position"],
    "sim/movement/nav_state.rs": ["NavigationState"],
    "sim/movement/locomotor.rs": ["LocomotorState"],
    "sim/miner/miner_state.rs": ["Miner"],
    "sim/bomb_state.rs": ["Bomb"],
    "sim/capture_manager_state.rs": ["CaptureManagerState"],
    "sim/spawn_manager_state.rs": ["SpawnManagerState"],
    "sim/slave_manager_state.rs": ["SlaveManager"],
    "sim/cloak_disguise_state.rs": ["CloakRuntime"],
    "sim/command.rs": ["Command"],
}

# Policy candidates reviewed by source field identity, not claimed implemented.
# A nested type still requires a recursive reference/coordinate audit.
POLICIES = {
    "GameEntityWire": {
        "identity": "stable_id owner type_ref",
        "coordinate_transform": "position navigation locomotor",
        "portable_candidate": "health estimated_health category veterancy body_facing stage foot_speed body_frame_counter unit_firing_counter unit_death_counter flashing is_voxel deactivated keep_target_on_move barrel_facing turret_rotation_latch last_fire_frame turret_rotate_latch unit_delivery_no_base stealth_ability on_bridge invulnerability airstrike_tint berserk mover_facts move_sound rocking passive_scan turret_anim_frame",
        "native_lifecycle": "lifecycle in_playfield foot_air ion_blast_lift foot_occupation_enabled lift fall death crash sinking being_warped_out",
        "extension_review": "emp ares_super_weapon ares_super_target kratos_aircraft_attitude",
        "recursive_reference_review": "flight_attitude attack_target gattling voxel_recoil building building_art damage_fires animation cloak low_bridge_tube_state capture_manager temporal pending_entry passenger_role bunker door behind_anim infantry mission mission_leaf produce_cash drain parasite seldom",
        "legacy_decode_review": "legacy_miner_wire legacy_slave_wire legacy_spawn_wire legacy_bomb_wire",
        "derived_or_diagnostic_review": "cached_spatial_threat",
    },
    "GameEntity": {
        "identity": "stable_id owner type_ref",
        "coordinate_transform": "position navigation locomotor",
        "portable_candidate": "foot_speed veterancy category is_voxel keep_target_on_move unit_delivery_no_base stealth_ability barrel_facing",
        "recursive_reference_review": "seldom attachments bunker building building_art drain mission_leaf door infantry crash",
        "extension_review": "module_modifiers _kratos_aircraft_attitude",
        "derived_or_diagnostic_review": "names_unread",
    },
    "HotRow": {
        "recursive_reference_review": "core mission aux events",
        "presentation_review": "selected",
    },
    "HotCore": {
        "recursive_reference_review": "status attack_target mover_facts",
        "portable_candidate": "health body_facing rearm_timer estimated_health turret_rotation_latch",
        "native_lifecycle": "foot_occupation_enabled ion_blast_lift",
    },
    "HotAux": {"portable_candidate": "stage passive_scan move_sound flashing body_frame_counter unit_firing_counter turret_anim_frame"},
    "EventState": {
        "recursive_reference_review": "animation produce_cash",
        "portable_candidate": "airstrike_tint unit_death_counter last_fire_frame turret_rotate_latch",
        "derived_or_diagnostic_review": "cached_spatial_threat",
    },
    "MissionCom": {"recursive_reference_review": "current suspended queued handler_state",
                   "portable_candidate": "movement_bypass_latch mission_start_frame ai_counter dispatch_timer"},
    "Attachments": {
        "extension_review": "emp kratos_aircraft_attitude",
        "recursive_reference_review": "voxel_recoil rare_links passenger_role pending_entry cloak capture_manager parasite flight_attitude gattling low_bridge_tube_state temporal damage_fires",
        "native_lifecycle": "foot_air sinking fall lift",
        "portable_candidate": "invulnerability berserk rocking",
    },
    "Miner": {"recursive_reference_review": "reserved_refinery",
              "portable_candidate": "kind cargo capacity_bales unload_active harvesting"},
    "Bomb": {"recursive_reference_review": "planter planter_house seen_by weapon",
             "portable_candidate": "start_frame end_frame ticking_sound death_bomb"},
    "CaptureManagerState": {"recursive_reference_review": "nodes",
        "portable_candidate": "max_control infinite overload_sound_played overload_countdown overload_pip_countdown"},
    "SpawnManagerState": {"recursive_reference_review": "spawn_type slots current_target queued_target",
        "portable_candidate": "missile_family regen_rate reload_rate kamikaze_wait_frames update_timer spawn_timer mode"},
    "SlaveManager": {"recursive_reference_review": "slave_type nodes",
        "portable_candidate": "regen_rate reload_rate ai_timer state frame"},
    "CloakRuntime": {"portable_candidate": "state depth step_delta step_timer recloak_delay building_stage"},
    "ProjectileStore": {"external_manager": "projectiles scalable_members scaled_spawn_delays",
        "derived_or_diagnostic_review": "touched region_flights"},
    "ExpiryListeners": {"recursive_reference_review": "entities anims projectiles waves terrain",
        "derived_or_diagnostic_review": "found_scratch reached_scratch fixture_notes detached"},
    "ObjectSubstrate": {
        "identity_allocator": "next_stable_object_id next_air_tracker_order",
        "ordered_spatial_authority": "logic display occupancy raw_cell_occupation hidden_occupation air_slots base_reservations",
        "external_manager": "entities spawn_managers slave_managers miners anims voxel_anims spotlights particle_systems pending_delete",
        "extension_review": "phobos_limbo_control ares_temporal_factory_refresh",
        "recursive_reference_review": "discovery_follow_ups call_follow_ups",
    },
    "ManagerStores": {
        "external_manager": "miners bombs capture_managers spawn_managers slave_managers cloaks",
    },
    "EntityStore": {
        "ordered_spatial_authority": "cols",
        "derived_or_diagnostic_review": "lookups touched blocker_changes looks federation_lifecycle",
    },
    "GameSnapshot": {
        "external_manager": "manager_stores",
        "derived_or_diagnostic_review": "sidebar_order tactical_view local_view",
    },
    "Position": {"coordinate_transform": "rx ry z exact_z_leptons sub_x sub_y"},
    "Seldom": {
        "extension_review": "ares phobos_attach_effects phobos_revert_on_exit_latch phobos_placement",
        "recursive_reference_review": "radio_contacts tether slave on_carryall spawn_owner_id airstrike mind_control building_entry suspended_attack_target spark_particle_system fire_particle_system railgun_particle_system damage_smoke_system_id",
        "identity": "native_unique_id initial_owner",
    },
    "Projectile": {
        "identity": "id native_unique_id firer_house",
        "coordinate_transform": "position launch_origin launch_target previous_cell last_target_position",
        "recursive_reference_review": "source_id target proximity_reference awaited_anim payload trajectory guidance visual target_expiry collision",
        "portable_candidate": "speed_leptons_per_frame velocity arm_timer fuse_frames_remaining ranged_fuse last_distance_half tracks_target on_bridge awaiting_anim",
        "extension_review": "phobos_firer_house ares_nuke_sw",
    },
    "Simulation": {
        "identity_allocator": "native_unique_ids",
        "global_authority_review": "interner session scenario_rng main_rng mapgen_rng houses house_alliances production team_script_vm trigger_runtime super_weapons pending_commands local_commands frame_command_admissions",
        "external_manager": "substrate projectiles waves bombs expiry_listeners terrain_objects radiation disk_lasers ion_blasts unit_deliveries",
        "ordered_spatial_authority": "map fog playfield_bounds playfield_size_height",
        "extension_review": "ares_made_up_rules ares_chrono_warps ares_firestorm ares_tunnels ext_modules",
    },
    "ObjectLifecycle": {"native_lifecycle": "object_alive in_limbo cell_marked"},
    "NavigationState": {"coordinate_transform": "neighbor_state path_runtime path_replay nav_com overflow pending_destination_setter"},
    "LocomotorState": {"recursive_reference_review": "piggyback runtime_payload", "portable_candidate": "kind powered layer balloon_hover speed_type movement_zone"},

}
# Explicit future work entry points. Check existence without asserting behavior.
HOOKS = {
    "sim/world/lifecycle/uninit.rs": ["uninit_with_context"],
    "sim/world/lifecycle/pointer_expiry.rs": ["detach_all_pointer_expired"],
    "sim/world/lifecycle/placement.rs": ["remove_entity_occupancy"],
    "sim/world/sim_object_admission.rs": ["admit_projectile", "admit_wave"],
    "sim/world/sim_construction.rs": ["enable_federation_lifecycle", "take_federation_lifecycle"],
    "sim/entity_store.rs": ["insert_pair", "enable_federation_lifecycle"],
    "sim/snapshot.rs": ["deserialize_simulation"],
}
TOKEN = re.compile(
    r'//[^\n]*|/\*.*?\*/|r(?P<hash>\#*)"(?s:.*?)"(?P=hash)|'
    r'"(?:\\.|[^"\\])*"|\'(?:\\.|[^\n\'\\])\'|'
    r'->|[A-Za-z_][A-Za-z_0-9]*|\d[\w]*|[^\s]', re.S
)


def tokens(source: str) -> list[str]:
    return [m.group() for m in TOKEN.finditer(source)
            if not m.group().startswith(("//", "/*"))]


def split_members(ts: list[str], start: int) -> list[list[str]]:
    """Split brace body's top-level members; balance nested generic/field forms."""
    stack = ["}"]
    pairs = {"{": "}", "[": "]", "(": ")", "<": ">"}
    result, member = [], []
    for token in ts[start + 1:]:
        if token == stack[-1]:
            stack.pop()
            if not stack:
                if member:
                    result.append(member)
                return result
        elif token in pairs:
            stack.append(pairs[token])
        elif token == "," and len(stack) == 1:
            if member:
                result.append(member)
            member = []
            continue
        member.append(token)
    raise ValueError("unbalanced declaration")


def declaration(source: str, name: str) -> tuple[str, list[dict]]:
    ts = tokens(source)
    hits = [i for i in range(len(ts) - 1)
            if ts[i] in ("struct", "enum") and ts[i + 1] == name]
    if len(hits) != 1:
        raise ValueError(f"{name}: expected one declaration, got {len(hits)}")
    at = hits[0]
    kind = ts[at]
    start = ts.index("{", at + 2)
    rows = []
    for member in split_members(ts, start):
        attrs = []
        while member[:2] == ["#", "["]:
            depth, end = 1, 2
            while depth:
                depth += (member[end] == "[") - (member[end] == "]")
                end += 1
            attrs.append(" ".join(member[:end]))
            member = member[end:]
        if member and member[0] == "pub":
            member = member[1:]
            if member and member[0] == "(":
                member = member[member.index(")") + 1:]
        if not member or not re.fullmatch(r"[A-Za-z_]\w*", member[0]):
            raise ValueError(f"{name}: unreadable member {member}")
        field = member[0]
        if kind == "struct" and member[1:2] != [":"]:
            raise ValueError(f"{name}.{field}: not a named field")
        signature = " ".join(member[2:] if kind == "struct" else member[1:])
        policy = "unclassified"
        for label, names in POLICIES.get(name, {}).items():
            if field in names.split():
                policy = label
                break
        if kind == "enum" and name == "Command":
            policy = "native_dispatch_review"
        rows.append({"name": field, "signature": signature, "attributes": attrs,
                     "policy": policy, "transfer": "unverified"})
    if not rows:
        raise ValueError(f"{name}: empty declaration")
    for row in rows:
        same = [r for r in rows if r["name"] == row["name"]]
        if len(same) > 1 and (not all(any(a.startswith("# [ cfg (") for a in r["attributes"]) for r in same)
                             or len({tuple(r["attributes"]) for r in same}) != len(same)):
            raise ValueError(f"{name}.{row['name']}: duplicate without distinct cfg alternatives")
    absent = set(" ".join(POLICIES.get(name, {}).values()).split()) - {r["name"] for r in rows}
    if absent:
        raise ValueError(f"{name}: stale policy names {sorted(absent)}")
    return kind, rows


def generate(root: Path = ROOT) -> dict:
    owners, hooks = [], []
    for path, names in DECLARATIONS.items():
        source = (root / "src" / path).read_text(encoding="utf-8")
        for name in names:
            kind, fields = declaration(source, name)
            owners.append({"source": "src/" + path, "name": name, "kind": kind, "members": fields})
    for path, names in HOOKS.items():
        source = (root / "src" / path).read_text(encoding="utf-8")
        ts = tokens(source)
        for name in names:
            if not any(ts[i:i+2] == ["fn", name] for i in range(len(ts)-1)):
                raise ValueError(f"missing lifecycle hook {path}:{name}")
            hooks.append({"source": "src/" + path, "function": name, "transfer": "unverified"})
    digest = hashlib.sha256(json.dumps(owners, sort_keys=True).encode()).hexdigest()
    return {"schema": "12D-state-v1", "declarations_sha256": digest,
            "owners": owners, "lifecycle_hooks": hooks}


def summary(doc: dict) -> str:
    members = [m for owner in doc["owners"] for m in owner["members"]]
    unknown = sum(m["policy"] == "unclassified" for m in members)
    return (f"{len(doc['owners'])} owners, {len(members)} members, "
            f"{unknown} unclassified, {len(doc['lifecycle_hooks'])} lifecycle hooks; "
            f"{sum(m['transfer'] != 'verified' for m in members)} transfer-unverified")


def render_baseline(doc: dict) -> str:
    """One member per line keeps generated drift reviews small and legible."""
    lines = ["{", f'  "schema": {json.dumps(doc["schema"])},',
             f'  "declarations_sha256": {json.dumps(doc["declarations_sha256"])},',
             '  "owners": [']
    for i, owner in enumerate(doc["owners"]):
        header = {k: v for k, v in owner.items() if k != "members"}
        lines.append("    " + json.dumps(header)[:-1] + ', "members": [')
        for j, member in enumerate(owner["members"]):
            comma = "," if j + 1 < len(owner["members"]) else ""
            lines.append("      " + json.dumps(member, ensure_ascii=False) + comma)
        lines.append("    ]}" + ("," if i + 1 < len(doc["owners"]) else ""))
    lines.extend(['  ],', '  "lifecycle_hooks": ['])
    for i, hook in enumerate(doc["lifecycle_hooks"]):
        lines.append("    " + json.dumps(hook) + ("," if i + 1 < len(doc["lifecycle_hooks"]) else ""))
    lines.extend(["  ]", "}"])
    return "\n".join(lines) + "\n"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", type=Path, help="write a reviewed declaration baseline")
    parser.add_argument("--check", type=Path, help="fail on any schema/policy drift")
    parser.add_argument("--migration-gate", action="store_true",
                        help="fail if any inventory member or hook is not verified")
    args = parser.parse_args()
    doc = generate()
    print(summary(doc))
    if args.write:
        args.write.parent.mkdir(parents=True, exist_ok=True)
        args.write.write_text(render_baseline(doc), encoding="utf-8")
    if args.check and doc != json.loads(args.check.read_text(encoding="utf-8")):
        raise SystemExit("inventory drift: review and update the baseline before migration")
    if args.migration_gate and (
        any(m["transfer"] != "verified" or m["policy"] == "unclassified"
            for owner in doc["owners"] for m in owner["members"])
        or any(h["transfer"] != "verified" for h in doc["lifecycle_hooks"])
    ):
        raise SystemExit("stock migration gate CLOSED: unresolved or unverified authority remains")


if __name__ == "__main__":
    main()
