"""Evidence-only tests: synthetic native log schema, not host execution."""
import unittest
from tools import autoplay_benchmark as b
from tools import skylyn_regression_gate as gate

def marker(house=1, tick=0):
    return f"auto play: skylyn_ferry_service_metrics tick={tick} house={house} schema=1\n"

def event(tick, trip, event, actor=None, reason="test", carrier=10, target=40, house=1):
    a = "None" if actor is None else f"Some({actor})"
    return (f"auto play: skylyn_ferry_service tick={tick} house={house} trip={trip} "
            f"carrier={carrier} target={target} event={event} actor={a} reason={reason}\n")

def opened(tick, trip, *actors, kind="capture", carrier=10, target=40, house=1):
    kw = dict(carrier=carrier, target=target, house=house)
    return event(tick, trip, "created", reason=kind, **kw) + "".join(
        event(tick, trip, "reserved", actor, kind, **kw) for actor in actors)

class FerryServiceTests(unittest.TestCase):
    def test_legacy_and_zero_distinct(self):
        self.assertTrue(all(v is None for v in b.ferry_service_diagnostics(
            "auto play: stable_u9_ferry_delivered tick=8 carrier=10 passenger=12 target=40").values()))
        m = b.ferry_service_diagnostics(marker())
        self.assertEqual(m["ferry_trace_errors"], 0)
        self.assertEqual(m["ferry_appointments"], 0)
        self.assertIsNone(m["ferry_peak_eligible_carriers"])
        self.assertIsNone(m["ferry_median_delivery_ticks"])

    def test_multi_passenger_trip_and_repeated_observation_not_success_rate(self):
        text = (marker() + opened(10, 1, 11, 12, kind="combat")
                + event(20, 1, "boarded", 11, "native_inside_transport")
                + event(23, 1, "boarded", 11, "native_inside_transport")
                + event(25, 1, "boarded", 12, "native_inside_transport")
                + event(30, 1, "departed", reason="departure_phase_selected")
                + event(60, 1, "landed", 11, "connected")
                + event(60, 1, "combat_handoff", 11, "delivery_record")
                + event(60, 1, "released", 11, "combat_handoff")
                + event(61, 1, "landed", 12, "proximity_only")
                + event(61, 1, "combat_handoff", 12, "delivery_record")
                + event(61, 1, "released", 12, "combat_handoff")
                + event(62, 1, "closed", reason="review_empty"))
        m = b.diagnostics(text)
        self.assertEqual(m["ferry_trace_errors"], 0)
        self.assertEqual(m["ferry_appointments"], 1)
        self.assertEqual(m["ferry_reserved_passengers"], 2)
        self.assertEqual(m["ferry_boarded_passengers"], 2)
        self.assertEqual(m["ferry_landed_passengers"], 2)
        self.assertEqual(m["ferry_connected_landings"], 1)
        self.assertEqual(m["ferry_combat_handoffs"], 2)
        self.assertEqual(m["ferry_median_boarding_wait_ticks"], 12.5)
        self.assertEqual(m["ferry_median_delivery_ticks"], 50.5)
        self.assertEqual(m["ferry_released_passengers"], 2)
        self.assertEqual(m["ferry_closed_appointments"], 1)

    def test_provisional_transfer_and_native_handoff_distinct(self):
        text = (marker() + opened(10, 1, 11, kind="provisional_capture")
                + event(10, 1, "transfer_refused", 11, "native_refused")
                + event(10, 1, "closed", reason="transfer_not_admitted")
                + opened(20, 2, 11, kind="provisional_capture")
                + event(20, 2, "transfer_admitted", 11, "native_admission")
                + event(22, 2, "boarded", 11, "native_inside_transport")
                + event(50, 2, "landed", 11, "connected")
                + event(52, 2, "handoff_refused", 11, "native_refused")
                + event(54, 2, "capture_handoff", 11, "native_admission")
                + event(54, 2, "released", 11, "capture_handoff")
                + event(55, 2, "closed", reason="review_empty"))
        m = b.ferry_service_diagnostics(text)
        self.assertEqual(m["ferry_trace_errors"], 0)
        self.assertEqual(m["ferry_appointments"], 2)
        self.assertEqual(m["ferry_provisional_appointments"], 2)
        self.assertEqual(m["ferry_transfer_admissions"], 1)
        self.assertEqual(m["ferry_transfer_refusals"], 1)
        self.assertEqual(m["ferry_close_reasons"]["transfer_not_admitted"], 1)
        self.assertEqual(m["ferry_release_reasons"]["trip_closed:transfer_not_admitted"], 1)
        self.assertEqual(m["ferry_capture_handoffs"], 1)
        self.assertEqual(m["ferry_handoff_refusals"], 1)

    def test_scope_closure_and_censored_open_trip_no_delivery(self):
        text = (marker() + opened(10, 1, 11)
                + event(20, 1, "boarded", 11, "native_inside_transport")
                + event(30, 1, "closed", reason="player_scope")
                + opened(40, 2, 11)
                + event(41, 2, "boarding_refused", 11, "native_refused"))
        m = b.ferry_service_diagnostics(text)
        self.assertEqual(m["ferry_trace_errors"], 0)
        self.assertEqual(m["ferry_landed_passengers"], 0)
        self.assertEqual(m["ferry_boarding_refusals"], 1)
        self.assertEqual(m["ferry_released_passengers"], 1)
        self.assertEqual(m["ferry_open_appointments"], 1)
        self.assertEqual(m["ferry_open_passenger_reservations"], 1)

    def test_passenger_reuse_before_old_carrier_closes(self):
        text = (marker() + opened(10, 1, 11, 12, kind="combat")
                + event(15, 1, "released", 11, "safety_release")
                + opened(20, 2, 11, carrier=20)
                + event(22, 1, "closed", reason="player_scope")
                + event(25, 2, "boarded", 11, "native_inside_transport", carrier=20))
        m = b.ferry_service_diagnostics(text)
        self.assertEqual(m["ferry_trace_errors"], 0)
        self.assertEqual(m["ferry_open_passenger_reservations"], 1)
        self.assertEqual(m["ferry_released_passengers"], 2)
        self.assertEqual(m["ferry_boarded_passengers"], 1)
        self.assertEqual(m["ferry_release_reasons"], {"safety_release": 1, "trip_closed:player_scope": 1})

    def test_capacity_only_measured_where_actual_review_runs(self):
        text = (marker()
                + "auto play: skylyn_ferry_capacity tick=60 house=1 eligible=0 active=2\n"
                + "auto play: skylyn_ferry_capacity tick=120 house=1 eligible=3 active=1\n"
                + "auto play: skylyn_ferry_objectives tick=120 house=1 candidates=0\n")
        m = b.ferry_service_diagnostics(text)
        self.assertEqual(m["ferry_trace_errors"], 0)
        self.assertEqual(m["ferry_full_review_samples"], 2)
        self.assertEqual(m["ferry_no_eligible_samples"], 1)
        self.assertEqual(m["ferry_peak_eligible_carriers"], 3)
        self.assertEqual(m["ferry_objective_samples"], 1)
        self.assertEqual(m["ferry_no_objective_samples"], 1)

    def test_houses_independent_not_duplicate_ids(self):
        m = b.ferry_service_diagnostics(marker(1) + marker(2)
                + opened(8, 1, 11, house=1) + opened(8, 1, 11, house=2))
        self.assertEqual(m["ferry_trace_errors"], 0)
        self.assertEqual(m["ferry_appointments"], 2)

    def test_invalid_trace_never_publishes_false_effect_or_capacity(self):
        opened_one = marker() + opened(10, 1, 11)
        cases = (
            marker() + marker(tick=10),
            opened_one + event(12, 1, "landed", 11, "connected"),
            opened_one + opened(11, 2, 12),  # one carrier twice
            opened_one + opened(11, 2, 11, carrier=20),  # one passenger twice
            opened_one + event(20, 1, "closed", reason="player_scope")
                       + event(21, 1, "boarded", 11, "native_inside_transport"),
            opened_one + "auto play: skylyn_ferry_service malformed\n",
            marker() + "auto play: skylyn_ferry_service_unavailable tick=20 house=1 reason=id_exhausted\n",
            marker() + "auto play: skylyn_ferry_objectives tick=120 house=1 candidates=0\n",
            marker() + "auto play: skylyn_ferry_capacity tick=120 house=1 eligible=1 active=0\n",
            event(12, 1, "boarded", 11, "native_inside_transport"),
            opened_one + event(20, 1, "boarded", 11, "native_inside_transport", target=41),
        )
        for text in cases:
            with self.subTest(text=text):
                m = b.ferry_service_diagnostics(text)
                self.assertGreater(m["ferry_trace_errors"], 0)
                self.assertIsNone(m["ferry_landed_passengers"])
                self.assertIsNone(m["ferry_appointments"])

    def test_case_review_keeps_trace_separate_from_strength(self):
        row = {"map": "m", "local": "l", "opponent": "o", "outcome": "lost", "tick": 20}
        row.update(b.ferry_service_diagnostics(marker() + opened(10, 1, 11)))
        case = gate.case_review(7, row, dict(outcome="won", tick=18))
        self.assertEqual(case["ferry_service"]["ferry_appointments"], 1)
        self.assertIn("ferry_appointments_without_observed_landing", case["review_tags"])
        self.assertEqual(case["outcome"], "lost")

if __name__ == "__main__":
    unittest.main()
