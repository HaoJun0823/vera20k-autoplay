import json
import unittest
from tools.skylyn_review.ap119_capital import summarize


def event(marker, tick, **values):
    return "auto play: " + marker + " " + json.dumps(dict(house=0, tick=tick, **values))


class CapitalReview(unittest.TestCase):
    def test_delivery_is_not_service_and_first_receipt_once(self):
        delivery = event("ap119_production_timeline", 60, purchase=1, actor=9, selected=2,
                         proposed=4, admitted=5, executed=6, delivered=60)
        service = event("ap119_production_service", 90, purchase=1, actor=9, delivery_to_service=30)
        result = summarize([delivery])["houses"]["0"]
        self.assertEqual(result["delivered_without_observed_terminal"], [1])
        self.assertEqual(summarize([delivery, service])["houses"]["0"]["delivered_without_observed_terminal"], [])
        self.assertEqual(summarize([delivery, service, service])["status"], "INVALID")

    def test_neutral_option_sign_and_capacity(self):
        chosen = event("ap119_neutral_option", 15, capacity=3, room=3, installed=0,
                       required=1, realized=600, activation_cost=400, net="200")
        reserve = event("ap119_neutral_reserve", 15, capacity=10, activation_cost=2430, net="-1830")
        result = summarize([chosen, reserve])["houses"]["0"]
        self.assertEqual(result["neutral_chosen_capacity"], {"3": 1})
        self.assertEqual(result["neutral_reserved_capacity"], {"10": 1})

    def test_only_contiguous_known_idle_producer_samples(self):
        def sample(t, count=1, pending=False):
            return event("ap119_line_sample", t, production_enabled=True, cash=6000,
                         lines=[dict(line="Vehicle", producer_count=count, idle=True,
                                     pending=pending, switch_pending=False)])
        result = summarize([sample(0), sample(120), sample(360), sample(480, count=0),
                            sample(600), sample(720, pending=True), sample(840)])
        self.assertEqual(result["houses"]["0"]["high_cash_sampled_idle_line_ticks"], {"Vehicle": 120})

    def test_missing_and_invalid_receipts(self):
        self.assertEqual(summarize([])["status"], "NOT_RECORDED")
        self.assertEqual(summarize([event("ap119_production_timeline", 12, actor=9, purchase=1,
                                         selected=None, proposed=4, admitted=7, executed=6,
                                         delivered=12)])["status"], "INVALID")
