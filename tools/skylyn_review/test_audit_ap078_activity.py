import json
import unittest

from audit_ap078_activity import analyze


def event(name, **fields):
    return "auto play: " + name + " " + json.dumps({"house": 0, **fields})


class ActivityAudit(unittest.TestCase):
    def test_native_progress_is_not_an_unrelated_move(self):
        leg = dict(actor=1, started=100, post=[6, 8], initial_distance=9)
        rows = [event("ap071_field", **leg, status="Proposed", distance=9, objective="Standby"),
                event("ap071_field", **leg, status="Travel", distance=5, observed=True, native_match=False)]
        self.assertEqual(analyze(rows)["matched_progress_by_objective"], {})
        rows.append(event("ap071_field", **leg, status="Travel", distance=3, observed=True, native_match=True))
        self.assertEqual(analyze(rows)["matched_progress_by_objective"], {"Standby": 1})

    def test_idle_on_a_real_post_is_separate(self):
        result = analyze([event("ap068_snapshot", tick=120, credits=1000, producer_count=1,
                                actors=[dict(role="Combat", controllable=True, idle_sample=True,
                                             field_post=[1, 2], field_distance=0),
                                        dict(role="Combat", controllable=True, idle_sample=True)])])
        self.assertEqual(result["samples"][0]["raw_idle"], 2)
        self.assertEqual(result["samples"][0]["idle_at_field_post"], 1)

    def test_proposal_never_counts_as_arrival(self):
        r = analyze([event("ap071_field", actor=3, started=100, post=[4, 5],
                           initial_distance=6, distance=6, status="Proposed", objective="Rally")])
        self.assertEqual(r["proposed_by_objective"], {"Rally": 1})
        self.assertEqual(r["observed_arrival_by_objective"], {})

    def test_watch_residence_and_interception_need_native_evidence(self):
        watch = dict(actor=7, started=100, post=[3, 4])
        rows = [event("ap079_watch", **watch, event="arrived", tick=200),
                event("ap079_watch", **watch, event="released", tick=560,
                      expired=True, valid=True, failed=False, residence=360),
                event("ap079_intercept", actor=7, target=8, tick=700,
                      from_watch=True, native_match=False),
                event("ap079_field_support", actor=9, target=8, tick=700, native_match=False)]
        r = analyze(rows)
        self.assertEqual(r["watch_completed"], 1)
        self.assertEqual(r["intercept_unique_pairs_native_confirmed"], 0)
        self.assertEqual(r["support_unique_pairs_native_confirmed"], 0)
        rows += [event("ap079_intercept", actor=7, target=8, tick=720, native_match=True),
                 event("ap079_field_support", actor=9, target=8, tick=720, native_match=True)]
        r = analyze(rows)
        self.assertEqual(r["intercept_from_watch_unique_pairs_confirmed"], 1)
        self.assertEqual(r["support_unique_pairs_native_confirmed"], 1)

    def test_intercept_confirmation_cannot_use_expired_lease(self):
        rows = [event("ap079_intercept", actor=7, target=8, tick=100,
                      from_watch=True, native_match=False),
                event("ap079_intercept", actor=7, target=8, tick=340, native_match=True)]
        self.assertEqual(analyze(rows)["intercept_from_watch_unique_pairs_confirmed"], 0)

    def test_escort_near_requires_matching_parent_and_native_position(self):
        plan = dict(site=3, actor=2, started=100, protected=[1])
        rows = [event("ap080_quiet_escort", **plan, tick=120, free_line_after=2),
                event("ap080_escort_observed", **plan, tick=180, near=False, distance=10),
                event("ap080_escort_observed", site=3, actor=2, started=100,
                      protected=[9], tick=240, near=True, distance=2)]
        r = analyze(rows)
        self.assertEqual(r["quiet_escort_unique_plans"], 1)
        self.assertEqual(r["quiet_escort_unique_near_observed"], 0)
        rows.append(event("ap080_escort_observed", **plan, tick=300, near=True, distance=6))
        self.assertEqual(analyze(rows)["quiet_escort_unique_near_observed"], 1)

    def test_product_quotes_dont_count_busy_or_unaffordable_lines(self):
        rows = [event("ap080_product_lines", tick=100, free=2000,
                      candidates=[dict(line="Vehicle", line_available=False, price=500),
                                  dict(line="Infantry", line_available=True, price=200),
                                  dict(line="Aircraft", line_available=True, price=1500)])]
        r = analyze(rows)
        self.assertEqual(r["affordable_available_line_quote_samples"], {"Infantry": 1})
        self.assertEqual(r["multi_line_quote_samples"], 0)
        rows.append(event("ap080_product_lines", tick=200, free=2000,
                          candidates=[dict(line="Vehicle", line_available=True, price=800),
                                      dict(line="Infantry", line_available=True, price=200)]))
        self.assertEqual(analyze(rows)["multi_line_quote_samples"], 1)
        self.assertEqual(analyze(rows)["purchase_quotes_by_native_type"], {})

    def test_defense_proposals_are_not_native_ready_fire(self):
        rows = [event("ap081_defense_response", actor=1, target=2, method="Stage", native_match=False),
                event("ap081_defense_response", actor=1, target=2, method="Fire", native_match=True, ready=False)]
        r = analyze(rows)
        self.assertEqual(r["defense_unique_pairs_native_stage"], 0)
        self.assertEqual(r["defense_unique_pairs_native_ready_fire"], 0)
        rows.append(event("ap081_defense_response", actor=1, target=2, method="Fire", native_match=True, ready=True))
        self.assertEqual(analyze(rows)["defense_unique_pairs_native_ready_fire"], 1)

    def test_asset_garrison_requires_exact_native_occupant(self):
        rows = [event("ap081_garrison_request", site=1, actors=[3], asset_only=True),
                event("ap081_garrison_installed", site=1, actor=4, native_occupant=True),
                event("ap081_garrison_installed", site=2, actor=3, native_occupant=True)]
        self.assertEqual(analyze(rows)["asset_garrison_unique_pairs_native_installed"], 0)
        rows.append(event("ap081_garrison_installed", site=1, actor=3, native_occupant=True))
        self.assertEqual(analyze(rows)["asset_garrison_unique_pairs_native_installed"], 1)

    def test_control_duplicate_release_requires_actual_arrival(self):
        base = dict(actor=1, task=2, post=[4,5], valuable=True, other_incumbent=True, retained=False)
        rows = [event("ap081_control_review", **base, distance=3)]
        self.assertEqual(analyze(rows)["control_unique_duplicate_releases"], 0)
        rows.append(event("ap081_control_review", **base, distance=1))
        self.assertEqual(analyze(rows)["control_unique_duplicate_releases"], 1)

    def test_capacity_offer_and_quote_do_not_imply_delivery(self):
        rows = [event("ap082_capacity_offer", tick=100, goal="Foundation(VehicleFactory)", product=7, threshold=2, have=1),
                event("ap032_native_quote", tick=105, purchase=9, goal="Foundation(VehicleFactory)", type_id=7, line="Building", threshold=2)]
        r = analyze(rows)
        self.assertEqual(r["ap082_investment_quotes"], {"capacity": 1})
        self.assertEqual(r["ap082_investment_deliveries"], {})
        rows.append(event("ap082_delivery", tick=130, purchase=9, actor=3, type_id=8, line="Building", present=True))
        self.assertEqual(analyze(rows)["ap082_investment_deliveries"], {})
        rows.append(event("ap082_delivery", tick=131, purchase=9, actor=3, type_id=7, line="Building", present=True))
        self.assertEqual(analyze(rows)["ap082_investment_deliveries"], {"capacity": 1})

    def test_parallel_offer_cannot_count_same_line_or_expired_offer(self):
        rows = [event("ap082_parallel_ready", tick=100, front_line="Vehicle", after_front=4000,
                      threshold=4, stock=1, candidates=[6]),
                event("ap032_native_quote", tick=101, purchase=1, goal="Muster", type_id=6, line="Vehicle"),
                event("ap032_native_quote", tick=221, purchase=2, goal="Muster", type_id=6, line="Infantry")]
        self.assertEqual(analyze(rows)["ap082_investment_quotes"], {})
        rows.append(event("ap032_native_quote", tick=110, purchase=3, goal="Muster", type_id=6, line="Infantry"))
        self.assertEqual(analyze(rows)["ap082_investment_quotes"], {"parallel_field": 1})

    def test_technology_receipt_must_be_exact_and_present(self):
        rows = [event("ap082_development_offer", tick=100, step=5, root=8, gain=600, chain_cost=4000, free=6000, conditional=True),
                event("ap032_native_quote", tick=105, purchase=2, type_id=5, line="Building",
                      goal="Infrastructure { capability: LineCombat, step: 15 }"),
                event("ap082_delivery", tick=120, purchase=2, actor=13, type_id=5, line="Building", present=False)]
        self.assertEqual(analyze(rows)["ap082_investment_quotes"], {"development": 1})
        self.assertEqual(analyze(rows)["ap082_investment_deliveries"], {})
        rows.append(event("ap082_delivery", tick=150, purchase=2, actor=13, type_id=5, line="Building", present=True))
        self.assertEqual(analyze(rows)["ap082_investment_deliveries"], {"development": 1})

    def test_scout_stage_arrival_requires_same_requested_post(self):
        key = dict(actor=1, target=2, started=100, post=[6, 7])
        rows = [event("ap083_scout_stage", **key, arrived=True, native_match=False)]
        self.assertEqual(analyze(rows)["ap083_scout_stage_arrivals"], 0)
        rows += [event("ap083_scout_stage", **key, native_match=False),
                 event("ap083_scout_stage", **key, arrived=False, native_match=True)]
        self.assertEqual(analyze(rows)["ap083_scout_stage_arrivals"], 0)
        rows.append(event("ap083_scout_stage", **key, arrived=True, native_match=False))
        self.assertEqual(analyze(rows)["ap083_scout_stage_arrivals"], 1)

    def test_exact_scout_proposals_not_native_attacks(self):
        key = dict(actor=1, task=2, target=3)
        rows = [event("ap083_exact_intercept", **key, post=[4, 5], ready=False, native_match=False)]
        self.assertEqual(analyze(rows)["ap083_exact_native_stage"], 0)
        rows.append(event("ap083_exact_intercept", **key, post=[4, 5], ready=False, native_match=True))
        self.assertEqual(analyze(rows)["ap083_exact_native_stage"], 1)
        self.assertEqual(analyze(rows)["ap083_exact_native_ready_attack"], 0)
        rows.append(event("ap083_exact_intercept", **key, ready=True, native_match=True))
        self.assertEqual(analyze(rows)["ap083_exact_native_ready_attack"], 1)

    def test_scout_escort_and_patrol_require_observed_evidence(self):
        plan = dict(site=1, actor=2, started=100, protected=[3])
        leg = dict(actor=4, started=100, post=[5, 6])
        rows = [event("ap083_scout_escort", **plan, consumes_line=False),
                event("ap083_patrol_choice", **leg, revisited=False)]
        self.assertEqual(analyze(rows)["ap083_scout_escort_near"], 0)
        self.assertEqual(analyze(rows)["ap083_patrol_arrivals"], {})
        rows += [event("ap080_escort_observed", **plan, near=True, distance=4),
                 event("ap071_field", **leg, status="Hold", observed=True, distance=1, initial_distance=7)]
        self.assertEqual(analyze(rows)["ap083_scout_escort_near"], 1)
        self.assertEqual(analyze(rows)["ap083_patrol_arrivals"], {"fresh": 1})

    def test_pressure_stage_requires_same_leg_and_native_progress(self):
        key = dict(actor=1, task=2, target=3, started=100, post=[4, 5])
        rows = [event("ap084_pressure", **key, event="observed", valid=True, status="Travel",
                      native_match=True, distance=3, initial_distance=6)]
        self.assertEqual(analyze(rows)["ap084_pressure_native_progress"], {})
        rows += [event("ap084_pressure", **key, event="proposed", kind="Protect"),
                 event("ap084_pressure", **key, event="observed", valid=True, status="Travel",
                       native_match=False, distance=3, initial_distance=6)]
        self.assertEqual(analyze(rows)["ap084_pressure_native_progress"], {})
        rows.append(event("ap084_pressure", **key, event="observed", valid=True, status="Travel",
                          native_match=True, distance=3, initial_distance=6))
        self.assertEqual(analyze(rows)["ap084_pressure_native_progress"], {"Protect": 1})

    def test_pressure_arrival_and_ready_attack_are_distinct(self):
        key = dict(actor=1, task=2, target=3, started=100, post=[4, 5])
        rows = [event("ap084_pressure", **key, event="proposed", kind="Economy"),
                event("ap084_pressure", **key, event="observed", valid=True, status="Hold",
                      native_match=False, distance=1, initial_distance=6),
                event("ap084_pressure", **key, event="ready", ready=True, native_match=False)]
        self.assertEqual(analyze(rows)["ap084_pressure_arrivals"], {"Economy": 1})
        self.assertEqual(analyze(rows)["ap084_pressure_ready_attacks"], {})
        rows.append(event("ap084_pressure", **key, event="ready", ready=True, native_match=True))
        self.assertEqual(analyze(rows)["ap084_pressure_ready_attacks"], {"Economy": 1})

    def test_asset_post_and_open_release_need_observed_evidence(self):
        k = dict(actor=1, task=2, started=100, post=[4, 5], asset_value=220, retained=True)
        rows = [event("ap084_control", **k, distance=3, other_incumbent=False),
                event("ap084_control", **k, distance=1, other_incumbent=True),
                event("ap084_open_release", actor=1, old=3, native_target=3)]
        self.assertEqual(analyze(rows)["ap084_retained_asset_posts"], 0)
        self.assertEqual(analyze(rows)["ap084_obsolete_target_cleared"], 0)
        rows += [event("ap084_control", **k, distance=1, other_incumbent=False),
                 event("ap084_open_release", actor=1, old=3, native_target=None)]
        self.assertEqual(analyze(rows)["ap084_retained_asset_posts"], 1)
        self.assertEqual(analyze(rows)["ap084_obsolete_target_cleared"], 1)

    def test_reinforcement_requires_exact_source_and_native_motion(self):
        key = dict(actor=1, task=2, leader=3, leader_task=4, target=5, started=100, post=[6,7])
        rows = [event("ap085_reinforce", **key, event="proposed", protective=True),
                event("ap085_reinforce", **dict(key, leader_task=8), event="observed", valid=True,
                      native_match=True, distance=2, initial_distance=6, status="Travel"),
                event("ap085_reinforce", **key, event="observed", valid=True,
                      native_match=False, distance=2, initial_distance=6, status="Travel")]
        self.assertEqual(analyze(rows)["ap085_reinforce_native_progress"], 0)
        rows.append(event("ap085_reinforce", **key, event="observed", valid=True,
                          native_match=True, distance=2, initial_distance=6, status="Travel"))
        self.assertEqual(analyze(rows)["ap085_reinforce_native_progress"], 1)

    def test_reinforcement_arrival_is_not_join_or_fire(self):
        key = dict(actor=1, task=2, leader=3, leader_task=4, target=5, started=100, post=[6,7])
        rows = [event("ap085_reinforce", **key, event="proposed", protective=False),
                event("ap085_reinforce", **key, event="observed", valid=True,
                      native_match=False, distance=1, initial_distance=6, status="Complete", joined=False),
                event("ap085_reinforce", **key, event="ready", ready=True, native_match=False)]
        r = analyze(rows)
        self.assertEqual(r["ap085_reinforce_arrivals"], 1)
        self.assertEqual(r["ap085_reinforce_joined"], 0)
        self.assertEqual(r["ap085_reinforce_ready_attacks"], 0)
        rows.append(event("ap085_reinforce", **key, event="ready", ready=True, native_match=True))
        self.assertEqual(analyze(rows)["ap085_reinforce_ready_attacks"], 1)

    def test_local_group_audit_ignores_unrelated_actor_and_duplicate_sample(self):
        row = event("ap085_local_group", tick=120, members=[1,2], ready_choices=[[1,3],[9,4]])
        r = analyze([row,row])
        self.assertEqual(r["ap085_local_group_samples"], 1)
        self.assertEqual(r["ap085_local_group_native_pairs"], 1)

    def test_maneuver_requires_exact_leg_and_native_progress(self):
        key = dict(actor=1, task=2, target=3, started=100, post=[4,5])
        rows = [event("ap086_maneuver", **key, event="proposed", loss=10),
                event("ap086_maneuver", **key, event="observed", valid=True,
                      native_match=False, distance=1, initial_distance=3),
                event("ap086_maneuver", **dict(key, target=9), event="observed", valid=True,
                      native_match=True, distance=1, initial_distance=3)]
        self.assertEqual(analyze(rows)["ap086_maneuver_native_progress"], 0)
        rows.append(event("ap086_maneuver", **key, event="observed", valid=True,
                          native_match=True, distance=1, initial_distance=3))
        self.assertEqual(analyze(rows)["ap086_maneuver_native_progress"], 1)
        self.assertEqual(analyze(rows)["ap086_maneuver_native_ready_attacks"], 0)

    def test_maneuver_invalidation_is_not_ready_attack(self):
        key = dict(actor=1, task=2, target=3, started=100, post=[4,5])
        rows = [event("ap086_maneuver", **key, event="proposed", loss=10),
                event("ap086_maneuver", **key, event="observed", valid=False,
                      native_match=True, distance=1, initial_distance=3),
                event("ap086_maneuver", **key, event="ready", ready=True, native_match=False)]
        self.assertEqual(analyze(rows)["ap086_maneuver_invalidated"], 1)
        self.assertEqual(analyze(rows)["ap086_maneuver_native_ready_attacks"], 0)
        rows.append(event("ap086_maneuver", **key, event="ready", ready=True, native_match=True))
        self.assertEqual(analyze(rows)["ap086_maneuver_native_ready_attacks"], 1)

    def test_field_rotation_rejoin_requires_exact_started_identity(self):
        key = dict(actor=1, task=2, started=100)
        rows = [event("ap086_field_rotation", **key, event="wounded", hp=500),
                event("ap086_field_rotation", **dict(key, started=200), event="ready", hp=800)]
        self.assertEqual(analyze(rows)["ap086_field_rotation_ready"], 0)
        rows.append(event("ap086_field_rotation", **key, event="ready", hp=800))
        self.assertEqual(analyze(rows)["ap086_field_rotation_ready"], 1)

    def test_front_purchase_separates_offer_quote_delivery(self):
        offer = event("ap087_front_product", tick=100, goal="Muster", type_id=7,
                      line="Vehicle", target=9, missing_milli=10000, bonus=400)
        quote = event("ap032_native_quote", tick=105, goal="Muster", type_id=7,
                      line="Vehicle", purchase=3)
        rows = [offer]
        self.assertEqual(analyze(rows)["ap087_front_candidate_keys"], 1)
        self.assertEqual(analyze(rows)["ap087_front_matching_quotes"], 0)
        rows.append(quote)
        self.assertEqual(analyze(rows)["ap087_front_matching_quotes"], 1)
        self.assertEqual(analyze(rows)["ap087_front_matching_deliveries"], 0)
        rows.append(event("ap082_delivery", tick=120, purchase=3, actor=8,
                          type_id=8, line="Vehicle", present=True))
        self.assertEqual(analyze(rows)["ap087_front_matching_deliveries"], 0)
        rows.append(event("ap082_delivery", tick=130, purchase=3, actor=8,
                          type_id=7, line="Vehicle", present=False))
        self.assertEqual(analyze(rows)["ap087_front_matching_deliveries"], 0)
        rows.append(event("ap082_delivery", tick=140, purchase=3, actor=8,
                          type_id=7, line="Vehicle", present=True))
        self.assertEqual(analyze(rows)["ap087_front_matching_deliveries"], 1)

    def test_front_offer_requires_current_exact_product_line_and_goal(self):
        offer = event("ap087_front_product", tick=100, goal="Muster", type_id=7,
                      line="Vehicle", target=9, missing_milli=10000, bonus=400)
        def quote(tick, goal, line):
            return event("ap032_native_quote", tick=tick, goal=goal, type_id=7,
                         line=line, purchase=tick)
        self.assertEqual(analyze([offer, quote(221, "Muster", "Vehicle"),
                                  quote(101, "Defense", "Vehicle"),
                                  quote(102, "Muster", "Infantry")])["ap087_front_matching_quotes"], 0)

    def test_zero_front_gap_is_not_candidate(self):
        self.assertEqual(analyze([event("ap087_front_product", tick=100, goal="Muster",
            type_id=7, line="Vehicle", target=9, missing_milli=0, bonus=400)])
            ["ap087_front_candidate_keys"], 0)

    def test_activation_requires_same_exact_purchase_actor_and_type(self):
        ready = event("ap088_activation", tick=110, purchase=3, actor=8, type_id=7,
                      delivered=100, event="ready")
        delivery = event("ap082_delivery", tick=100, purchase=3, actor=9, type_id=7,
                         line="Vehicle", present=True)
        self.assertEqual(analyze([delivery, ready])["ap088_exact_ready_deliveries"], 0)
        delivery = event("ap082_delivery", tick=100, purchase=3, actor=8, type_id=7,
                         line="Vehicle", present=True)
        self.assertEqual(analyze([delivery, ready])["ap088_exact_ready_deliveries"], 1)

    def test_activation_binding_not_native_work(self):
        base = dict(purchase=3, actor=8, type_id=7)
        rows = [event("ap082_delivery", **base, tick=100, line="Vehicle", present=True),
                event("ap088_activation", **base, tick=110, delivered=100, event="ready"),
                event("ap088_activation", **base, tick=115, delivered=100, ready=110,
                      task=5, lease=6, goal="Muster", event="bound")]
        self.assertEqual(analyze(rows)["ap088_exact_bound_deliveries"], 1)
        self.assertEqual(analyze(rows)["ap088_native_field_work"], 0)
        leg = dict(actor=8, task=5, tick=130, started=120, post=[12, 5],
                   status="Travel", initial_distance=10, distance=6, observed=True)
        rows.append(event("ap071_field", **leg, native_match=False))
        self.assertEqual(analyze(rows)["ap088_native_field_work"], 0)
        rows.append(event("ap071_field", **dict(leg, task=99), native_match=True))
        self.assertEqual(analyze(rows)["ap088_native_field_work"], 0)
        rows.append(event("ap071_field", **leg, native_match=True))
        self.assertEqual(analyze(rows)["ap088_native_field_work"], 1)

    def test_activation_expired_binding_does_not_claim_work(self):
        base = dict(purchase=3, actor=8, type_id=7)
        rows = [event("ap082_delivery", **base, tick=100, line="Vehicle", present=True),
                event("ap088_activation", **base, tick=110, delivered=100, event="ready"),
                event("ap088_activation", **base, tick=470, delivered=100, ready=110,
                      task=5, lease=6, goal="Muster", event="bound"),
                event("ap071_field", actor=8, task=5, tick=480, status="LocalFire", observed=True)]
        self.assertEqual(analyze(rows)["ap088_exact_bound_deliveries"], 0)
        self.assertEqual(analyze(rows)["ap088_native_field_work"], 0)

    def test_security_risk_plans_not_native_action(self):
        rows = [event("ap089_asset_risk", tick=100, risks=[[9, 5, 4]], ownership_lost=[]),
                event("ap089_security", tick=100, risk=[[9, 5, 4]], ready=[],
                      planned_busy=[], approaches=[[1, 9]])]
        self.assertEqual(analyze(rows)["ap089_planned_approaches"], 1)
        self.assertEqual(analyze(rows)["ap089_native_ready_fire_pairs"], 0)
        rows.append(event("ap089_response", tick=110, actor=1, target=9, asset=5,
                          method="Fire", native_match=False, ready=True))
        self.assertEqual(analyze(rows)["ap089_native_ready_fire_pairs"], 0)
        rows.append(event("ap089_response", tick=120, actor=1, target=9, asset=5,
                          method="Fire", native_match=True, ready=True))
        self.assertEqual(analyze(rows)["ap089_native_ready_fire_pairs"], 1)

    def test_security_response_requires_current_asset_identity(self):
        rows = [event("ap089_asset_risk", tick=100, risks=[[9, 5, 4]], ownership_lost=[]),
                event("ap089_response", tick=110, actor=1, target=9, asset=6,
                      method="Stage", native_match=True, post=[2,3]),
                event("ap089_asset_risk", tick=120, risks=[], ownership_lost=[5]),
                event("ap089_response", tick=130, actor=1, target=9, asset=5,
                      method="Stage", native_match=True, post=[2,3])]
        result = analyze(rows)
        self.assertEqual(result["ap089_native_stage_pairs"], 0)
        self.assertEqual(result["ap089_threatened_asset_ownership_losses"], 1)


    def test_ap091_watch_intention_not_presence_or_stationary_hold(self):
        post = dict(actor=1, task=2, asset=3, post=[10, 12], method="Defense")
        rows = [event("ap091_watch", **post, tick=100, cell=[5, 12],
                      native_match=False, arrived=True, holding=True)]
        self.assertEqual(analyze(rows)["ap091_observed_watch_arrivals"], 0)
        rows.append(event("ap091_watch", **post, tick=120, cell=[7, 12],
                          native_match=True, arrived=False, holding=False))
        self.assertEqual(analyze(rows)["ap091_native_watch_destinations"], 1)
        rows.append(event("ap091_watch", **post, tick=150, cell=[10, 12],
                          native_match=False, arrived=True, holding=False))
        self.assertEqual(analyze(rows)["ap091_observed_watch_arrivals"], 1)
        self.assertEqual(analyze(rows)["ap091_observed_watch_holds"], 0)
        rows.append(event("ap091_watch", **post, tick=180, cell=[10, 12],
                          native_match=False, arrived=True, holding=True))
        self.assertEqual(analyze(rows)["ap091_observed_watch_holds"], 1)
