#!/usr/bin/env python3
"""Compare real field activity, idle samples, and asset continuity; not a win-rate proxy."""
import argparse
import collections
import gzip
import json
from pathlib import Path


def analyze(lines, house=0):
    counts = collections.Counter()
    proposed = {}
    progress, arrived = set(), set()
    samples = []
    versions = set()
    products = collections.Counter()
    watch_arrivals, watch_expired, watch_failed = set(), set(), set()
    intercept_proposals, intercept_confirmed = set(), set()
    support_native = set()
    pending_intercepts = {}
    confirmed_watch = set()
    escort_plans, escort_near = set(), set()
    escort_samples = 0
    escort_floor_violations = 0
    product_line_samples = collections.Counter()
    multi_line_samples = 0
    defense_stage, defense_ready = set(), set()
    control_kept, control_released_duplicate = set(), set()
    garrison_requests, asset_requests, garrison_installed = set(), set(), set()
    capacity_offers, development_offers, parallel_offers = {}, {}, {}
    investment_quotes, investment_delivered = {}, set()
    workload_samples = []
    front_offers, front_quotes, front_delivered = {}, {}, set()
    activation_delivery, activation_ready, activation_bound = {}, {}, {}
    activation_work = set()
    security_risks, security_current, security_lost = set(), set(), set()
    security_plans, security_stage, security_fire = set(), set(), set()
    asset_watch, watch_native, watch_occupied, watch_holding = set(), set(), set(), set()
    scout_posts, scout_arrivals = set(), set()
    exact_stage, exact_fire, escort_screen = set(), set(), set()
    scout_escort, scout_escort_near = set(), set()
    patrol_choices = {}
    maneuver_proposals, maneuver_progress, maneuver_ready, maneuver_invalid = set(), set(), set(), set()
    field_rotations, field_rotation_ready, field_rotation_review = set(), set(), set()
    reinforce_proposals = {}
    reinforce_progress, reinforce_arrivals, reinforce_joined, reinforce_ready = set(), set(), set(), set()
    local_group_samples, local_group_native_pairs = set(), set()
    pressure_proposals = {}
    pressure_progress, pressure_arrival, pressure_ready = set(), set(), set()
    control_asset_posts, open_released = set(), set()
    markers = ("ap071_field", "ap068_snapshot", "ap072_host_profile", "ap032_native_quote",
               "ap079_watch", "ap079_intercept", "ap079_field_support",
               "ap080_quiet_escort", "ap080_escort_observed", "ap080_product_lines",
               "ap081_defense_response", "ap081_control_review",
               "ap081_garrison_request", "ap081_garrison_installed",
               "ap082_capacity_offer", "ap082_development_offer", "ap082_parallel_ready",
               "ap082_delivery", "ap082_capacity_sample",
               "ap083_scout_stage", "ap083_exact_intercept", "ap083_escort_screen",
               "ap083_scout_escort", "ap083_patrol_choice",
               "ap084_pressure", "ap084_control", "ap084_open_release",
               "ap085_reinforce", "ap085_local_group", "ap086_maneuver", "ap086_field_rotation", "ap087_front_product", "ap088_activation",
               "ap089_asset_risk", "ap089_security", "ap089_response", "ap091_watch")
    for line in lines:
        marker = next((m for m in markers if f"auto play: {m} " in line), None)
        if not marker:
            continue
        try:
            row = json.loads(line.split(f"auto play: {marker} ", 1)[1])
            if row["house"] != house:
                continue
            if marker == "ap072_host_profile":
                versions.add(row.get("baseline", "Unknown"))
            elif marker == "ap032_native_quote":
                products[str(row.get("type_id"))] += 1
                if all(k in row for k in ("purchase", "type_id", "line", "goal", "tick")):
                    goal, product, tick = row["goal"], row["type_id"], row["tick"]
                    front_key = (goal, product, row["line"])
                    front = front_offers.get(front_key)
                    if front is not None and 0 <= tick - front <= 120:
                        front_quotes[row["purchase"]] = (product, row["line"], tick)
                    kind = None
                    if (offer := capacity_offers.get((goal, product, row.get("threshold")))) is not None and 0 <= tick - offer <= 120:
                        kind = "capacity"
                    elif goal.startswith("Infrastructure { capability: LineCombat,") and (offer := development_offers.get(product)) is not None and 0 <= tick - offer <= 120:
                        kind = "development"
                    elif goal == "Muster" and (offer := parallel_offers.get(product)) is not None and 0 <= tick - offer[0] <= 120 and row["line"] != offer[1]:
                        kind = "parallel_field"
                    if kind:
                        investment_quotes[row["purchase"]] = (kind, product, row["line"], tick)
            elif marker == "ap087_front_product":
                if (row["goal"] == "Muster" and row["line"] and row["missing_milli"] > 0
                        and 0 < row["bonus"] <= 1200 and row["target"] is not None):
                    front_offers[(row["goal"], row["type_id"], row["line"])] = row["tick"]
            elif marker == "ap082_capacity_offer":
                if row["threshold"] == row["have"] + 1 and row["have"] > 0:
                    capacity_offers[(row["goal"], row["product"], row["threshold"])] = row["tick"]
            elif marker == "ap082_development_offer":
                if row["conditional"] and row["gain"] > 0 and row["chain_cost"] <= row["free"]:
                    development_offers[row["step"]] = row["tick"]
            elif marker == "ap082_parallel_ready":
                if row["after_front"] > 0 and row["threshold"] > row["stock"]:
                    for product in row["candidates"]:
                        parallel_offers[product] = (row["tick"], row["front_line"])
            elif marker == "ap082_capacity_sample":
                workload_samples.append(row)
            elif marker == "ap091_watch":
                key = (row["actor"], row["task"], row["asset"], tuple(row["post"]))
                if len(row["cell"]) != 2 or len(row["post"]) != 2:
                    raise ValueError("invalid watch coordinate")
                distance = max(abs(a-b) for a,b in zip(row["cell"], row["post"]))
                asset_watch.add(key)
                if row.get("native_match") is True:
                    watch_native.add(key)
                if row.get("arrived") is True and distance <= 1:
                    watch_occupied.add(key)
                    if row.get("holding") is True:
                        watch_holding.add(key)
            elif marker == "ap089_asset_risk":
                security_current = {(target, asset) for target, asset, urgency in row["risks"] if urgency > 0}
                security_risks.update(security_current)
                security_lost.update(row["ownership_lost"])
            elif marker == "ap089_security":
                assets = {target: asset for target, asset, urgency in row["risk"] if urgency > 0}
                security_plans.update((actor, target, assets[target]) for actor, target in row["approaches"]
                                      if target in assets and (target, assets[target]) in security_current)
            elif marker == "ap089_response":
                pair = (row["target"], row["asset"])
                if pair in security_current and row["native_match"] is True:
                    key = (row["actor"], *pair)
                    if row["method"] == "Fire" and row["ready"] is True:
                        security_fire.add(key)
                    elif row["method"] == "Stage" and row.get("post") is not None:
                        security_stage.add(key)
            elif marker == "ap088_activation":
                key = (row["purchase"], row["actor"], row["type_id"])
                if activation_delivery.get(key) != row["delivered"]:
                    continue
                if row["event"] == "ready" and row["tick"] >= row["delivered"]:
                    activation_ready.setdefault(key, row["tick"])
                elif row["event"] == "bound" and activation_ready.get(key) == row["ready"] and 0 <= row["tick"] - row["ready"] < 360:
                    activation_bound[row["actor"]] = (key, row["task"], row["tick"])
            elif marker == "ap082_delivery":
                if row["present"] is True and row["actor"] is not None:
                    activation_delivery[(row["purchase"], row["actor"], row["type_id"])] = row["tick"]
                front = front_quotes.get(row["purchase"])
                if (front and row["present"] is True and row["actor"] is not None
                        and (row["type_id"], row["line"]) == front[:2] and row["tick"] >= front[2]):
                    front_delivered.add(row["purchase"])
                quote = investment_quotes.get(row["purchase"])
                if quote and row["present"] and (row["type_id"], row["line"]) == quote[1:3] and row["tick"] >= quote[3]:
                    investment_delivered.add(row["purchase"])
            elif marker == "ap086_maneuver":
                key = (row["actor"], row["task"], row["target"], row["started"], tuple(row["post"]))
                if row["event"] == "proposed":
                    maneuver_proposals.add(key)
                elif key in maneuver_proposals:
                    if row["event"] == "observed":
                        if row.get("valid") and row.get("native_match") and row["distance"] < row["initial_distance"]:
                            maneuver_progress.add(key)
                        if not row.get("valid"):
                            maneuver_invalid.add(key)
                    elif row["event"] == "ready" and row.get("native_match") and row.get("ready"):
                        maneuver_ready.add(key)
            elif marker == "ap086_field_rotation":
                key = (row["actor"], row["task"], row["started"])
                if row["event"] in ("wounded", "exposure"):
                    field_rotations.add(key)
                elif key in field_rotations:
                    if row["event"] == "ready":
                        field_rotation_ready.add(key)
                    elif row["event"] == "review":
                        field_rotation_review.add(key)
            elif marker == "ap085_reinforce":
                key = (row["actor"], row["task"], row["leader"], row["leader_task"],
                       row["target"], row["started"], tuple(row["post"]))
                if row["event"] == "proposed":
                    reinforce_proposals[key] = "Protect" if row.get("protective") else "Field"
                elif key in reinforce_proposals:
                    if row["event"] == "observed" and row.get("valid"):
                        if row.get("native_match") and row["distance"] < row["initial_distance"]:
                            reinforce_progress.add(key)
                        if row["status"] == "Complete" and row["distance"] <= 1:
                            reinforce_arrivals.add(key)
                            if row.get("joined"):
                                reinforce_joined.add(key)
                    elif row["event"] == "ready" and row.get("native_match") and row.get("ready"):
                        reinforce_ready.add(key)
            elif marker == "ap085_local_group":
                members = tuple(sorted(set(row["members"])))
                if len(members) >= 2:
                    local_group_samples.add((row["tick"], members))
                    local_group_native_pairs.update((actor, target) for actor, target in row["ready_choices"]
                                                    if actor in members)
            elif marker == "ap084_pressure":
                key = (row["actor"], row["task"], row["target"], row["started"], tuple(row["post"]))
                if row["event"] == "proposed":
                    pressure_proposals[key] = row["kind"]
                elif key in pressure_proposals:
                    if row["event"] == "observed" and row.get("valid"):
                        if row.get("native_match") and row["distance"] < row["initial_distance"]:
                            pressure_progress.add(key)
                        if row["status"] in ("Hold", "Complete") and row["distance"] <= 1:
                            pressure_arrival.add(key)
                    elif row["event"] == "ready" and row.get("native_match") and row.get("ready"):
                        pressure_ready.add(key)
            elif marker == "ap084_control":
                if row["retained"] and not row["other_incumbent"] and row["asset_value"] > 0 and row["distance"] <= 1:
                    control_asset_posts.add((row["actor"], row["task"], row["started"], tuple(row["post"])))
            elif marker == "ap084_open_release":
                if row["native_target"] != row["old"]:
                    open_released.add((row["actor"], row["old"]))
            elif marker == "ap083_scout_stage":
                key = (row["actor"], row["target"], row["started"], tuple(row["post"]))
                if "arrived" not in row:
                    scout_posts.add(key)
                elif row["arrived"] and key in scout_posts:
                    scout_arrivals.add(key)
            elif marker == "ap083_exact_intercept":
                key = (row["actor"], row["task"], row["target"])
                if row.get("native_match") is True:
                    if row.get("ready") is True:
                        exact_fire.add(key)
                    elif row.get("ready") is False and row.get("post") is not None:
                        exact_stage.add(key)
            elif marker == "ap083_escort_screen":
                if row.get("native_match") is True:
                    escort_screen.add((row["actor"], row["task"], tuple(row["post"])))
            elif marker == "ap083_scout_escort":
                if row["consumes_line"] is False:
                    scout_escort.add((row["site"], row["actor"], row["started"], tuple(row["protected"])))
            elif marker == "ap083_patrol_choice":
                key = (row["actor"], row["started"], tuple(row["post"]))
                patrol_choices[key] = "revisited" if row["revisited"] else "fresh"
            elif marker == "ap079_watch":
                key = (row["actor"], row["started"], tuple(row["post"]))
                if row["event"] == "arrived":
                    watch_arrivals.add(key)
                elif row["event"] == "released":
                    if row.get("expired") and row.get("residence", 0) >= 360 and row.get("valid") and not row.get("failed"):
                        watch_expired.add(key)
                    if row.get("failed"):
                        watch_failed.add(key)
            elif marker == "ap079_intercept":
                key = (row["actor"], row["target"])
                if row.get("native_match"):
                    prior = pending_intercepts.get(key)
                    if prior is not None and 0 <= row["tick"] - prior[0] < 240:
                        intercept_confirmed.add(key)
                        if prior[1]:
                            confirmed_watch.add(key)
                else:
                    intercept_proposals.add(key)
                    pending_intercepts[key] = (row["tick"], bool(row.get("from_watch")))
            elif marker == "ap079_field_support":
                if row.get("native_match"):
                    support_native.add((row["actor"], row["target"]))
            elif marker == "ap080_quiet_escort":
                key = (row["site"], row["actor"], row["started"], tuple(row["protected"]))
                escort_plans.add(key)
                if row["free_line_after"] < 2:
                    escort_floor_violations += 1
            elif marker == "ap080_escort_observed":
                key = (row["site"], row["actor"], row["started"], tuple(row["protected"]))
                escort_samples += 1
                if key in escort_plans and row.get("near") and 0 <= row["distance"] <= 8:
                    escort_near.add(key)
                if key in scout_escort and row.get("near") and 0 <= row["distance"] <= 8:
                    scout_escort_near.add(key)
            elif marker == "ap080_product_lines":
                # A quote is not a purchase or production receipt.
                available = {c["line"] for c in row["candidates"] if c["line_available"]
                             and c["line"] is not None and c["price"] * 2 <= row["free"]}
                product_line_samples.update(available)
                multi_line_samples += len(available) >= 2
            elif marker == "ap081_defense_response":
                key = (row["actor"], row["target"])
                if row.get("native_match"):
                    if row["method"] == "Stage":
                        defense_stage.add(key)
                    elif row["method"] == "Fire" and row.get("ready"):
                        defense_ready.add(key)
            elif marker == "ap081_control_review":
                key = (row["actor"], row["task"], tuple(row["post"]))
                if row["distance"] <= 1 and row["valuable"]:
                    if row["retained"]:
                        control_kept.add(key)
                    elif row["other_incumbent"]:
                        control_released_duplicate.add(key)
            elif marker == "ap081_garrison_request":
                pairs = {(row["site"], actor) for actor in row["actors"]}
                garrison_requests.update(pairs)
                if row.get("asset_only"):
                    asset_requests.update(pairs)
            elif marker == "ap081_garrison_installed":
                key = (row["site"], row["actor"])
                if row.get("native_occupant") and key in garrison_requests:
                    garrison_installed.add(key)
            elif marker == "ap068_snapshot":
                actors = [a for a in row["actors"] if a.get("role") == "Combat"
                          and a.get("controllable") and not any(a.get(k) for k in
                          ("manual", "service", "handoff", "rotating"))]
                idle = [a for a in actors if a.get("idle_sample")]
                samples.append({"tick": row["tick"], "credits": row.get("credits"),
                                "producers": row.get("producer_count"),
                                "combat_eligible": len(actors), "raw_idle": len(idle),
                                "idle_at_field_post": sum(a.get("field_post") is not None
                                    and a.get("field_distance") in (0, 1) for a in idle)})
            else:
                status = row["status"]
                counts[status] += 1
                binding = activation_bound.get(row.get("actor"))
                if binding and row.get("task") == binding[1] and row.get("tick", -1) >= binding[2]:
                    ready_at = activation_ready[binding[0]]
                    if 0 <= row["tick"] - ready_at < 360 and (
                            status == "LocalFire" and row.get("observed") is True
                            or status in ("Travel", "Hold", "Complete") and row.get("observed") is True
                            and row.get("native_match") is True and row.get("started", -1) >= ready_at
                            and row["distance"] < row["initial_distance"]):
                        activation_work.add(binding[0])
                if status not in ("Proposed", "Travel", "Hold", "Complete", "Blocked"):
                    continue
                key = (row["actor"], row["started"], tuple(row["post"]))
                if status == "Proposed":
                    proposed[key] = row.get("objective", "Legacy")
                elif row.get("observed"):
                    if row.get("native_match") is True and row["distance"] < row["initial_distance"]:
                        progress.add(key)
                    if status in ("Hold", "Complete") and row["distance"] <= 1:
                        arrived.add(key)
        except (KeyError, TypeError, ValueError):
            counts["malformed"] += 1
    objectives = collections.Counter(proposed.values())
    return {"house": house, "versions": sorted(versions), "events": dict(counts),
            "proposed_by_objective": dict(objectives),
            "matched_progress_by_objective": dict(collections.Counter(
                proposed[k] for k in progress if k in proposed)),
            "observed_arrival_by_objective": dict(collections.Counter(
                proposed[k] for k in arrived if k in proposed)),
            "purchase_quotes_by_native_type": dict(products), "samples": samples,
            "watch_arrivals": len(watch_arrivals), "watch_completed": len(watch_expired & watch_arrivals),
            "watch_failed": len(watch_failed),
            "intercept_unique_pairs_proposed": len(intercept_proposals),
            "intercept_unique_pairs_native_confirmed": len(intercept_confirmed),
            "intercept_from_watch_unique_pairs_confirmed": len(confirmed_watch),
            "support_unique_pairs_native_confirmed": len(support_native),
            "quiet_escort_unique_plans": len(escort_plans),
            "quiet_escort_unique_near_observed": len(escort_near),
            "quiet_escort_observation_samples": escort_samples,
            "quiet_escort_floor_violation_samples": escort_floor_violations,
            "affordable_available_line_quote_samples": dict(product_line_samples),
            "multi_line_quote_samples": multi_line_samples,
            "defense_unique_pairs_native_stage": len(defense_stage),
            "defense_unique_pairs_native_ready_fire": len(defense_ready),
            "control_unique_retained_posts": len(control_kept),
            "control_unique_duplicate_releases": len(control_released_duplicate),
            "garrison_unique_pairs_requested": len(garrison_requests),
            "garrison_unique_pairs_native_installed": len(garrison_installed),
            "asset_garrison_unique_pairs_native_installed": len(asset_requests & garrison_installed),
            "ap082_capacity_offer_keys": len(capacity_offers),
            "ap082_development_offer_types": len(development_offers),
            "ap082_parallel_offer_types": len(parallel_offers),
            "ap082_investment_quotes": dict(collections.Counter(v[0] for v in investment_quotes.values())),
            "ap082_investment_deliveries": dict(collections.Counter(investment_quotes[k][0] for k in investment_delivered)),
            "ap082_workload_samples": workload_samples,
            "ap087_front_candidate_keys": len(front_offers),
            "ap087_front_matching_quotes": len(front_quotes),
            "ap087_front_matching_deliveries": len(front_delivered),
            "ap088_exact_ready_deliveries": len(activation_ready),
            "ap088_exact_bound_deliveries": len({b[0] for b in activation_bound.values()}),
            "ap088_native_field_work": len(activation_work),
            "ap091_watch_posts": len(asset_watch),
            "ap091_native_watch_destinations": len(watch_native),
            "ap091_observed_watch_arrivals": len(watch_occupied),
            "ap091_observed_watch_holds": len(watch_holding),
            "ap089_asset_risk_pairs": len(security_risks),
            "ap089_planned_approaches": len(security_plans),
            "ap089_native_stage_pairs": len(security_stage),
            "ap089_native_ready_fire_pairs": len(security_fire),
            "ap089_threatened_asset_ownership_losses": len(security_lost),
            "ap083_scout_stage_requests": len(scout_posts),
            "ap083_scout_stage_arrivals": len(scout_arrivals),
            "ap083_exact_native_stage": len(exact_stage),
            "ap083_exact_native_ready_attack": len(exact_fire),
            "ap083_escort_native_screen_posts": len(escort_screen),
            "ap083_scout_escort_near": len(scout_escort_near),
            "ap083_patrol_arrivals": dict(collections.Counter(patrol_choices[k] for k in arrived if k in patrol_choices)),
            "ap084_pressure_proposals": dict(collections.Counter(pressure_proposals.values())),
            "ap084_pressure_native_progress": dict(collections.Counter(pressure_proposals[k] for k in pressure_progress)),
            "ap084_pressure_arrivals": dict(collections.Counter(pressure_proposals[k] for k in pressure_arrival)),
            "ap084_pressure_ready_attacks": dict(collections.Counter(pressure_proposals[k] for k in pressure_ready)),
            "ap084_retained_asset_posts": len(control_asset_posts),
            "ap084_obsolete_target_cleared": len(open_released),
            "ap085_reinforce_proposals": len(reinforce_proposals),
            "ap085_reinforce_native_progress": len(reinforce_progress),
            "ap085_reinforce_arrivals": len(reinforce_arrivals),
            "ap085_reinforce_joined": len(reinforce_joined),
            "ap085_reinforce_ready_attacks": len(reinforce_ready),
            "ap085_local_group_samples": len(local_group_samples),
            "ap085_local_group_native_pairs": len(local_group_native_pairs),
            "ap086_maneuver_proposals": len(maneuver_proposals),
            "ap086_maneuver_native_progress": len(maneuver_progress),
            "ap086_maneuver_native_ready_attacks": len(maneuver_ready),
            "ap086_maneuver_invalidated": len(maneuver_invalid),
            "ap086_field_rotations": len(field_rotations),
            "ap086_field_rotation_ready": len(field_rotation_ready),
            "ap086_field_rotation_review": len(field_rotation_review),
            "note": "Matched movement is not attack success; occupancy/arrivals, asset retention, and actual game outcome need separate review."}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--log", type=Path, required=True)
    p.add_argument("--house", type=int, default=0)
    p.add_argument("--output", type=Path)
    a = p.parse_args()
    opener = gzip.open if a.log.suffix == ".gz" else open
    with opener(a.log, "rt", encoding="utf-8", errors="replace") as f:
        result = json.dumps(analyze(f, a.house), indent=2) + "\n"
    if a.output:
        a.output.write_text(result, encoding="utf-8")
    else:
        print(result, end="")


if __name__ == "__main__":
    main()
