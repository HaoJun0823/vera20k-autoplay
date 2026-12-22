import unittest
import json
from ap118_capital import summarize

def line(marker, **row):
    return "auto play: " + marker + " " + json.dumps({"house":0,**row})

class CapitalAudit(unittest.TestCase):
    def test_quote_not_delivery(self):
        rows=[
            line("ap118_time_investment",conditional=True,first_effect=500,horizon=5400,
                 conditional_cycles=3,chain_cost=2000,free=5000,root=4),
            line("ap118_garrison_capacity",capacity=10,room=8,installed=2,required=8),
            line("ap118_garrison_entry",capacity=10,room=8,installed=2,members=6,
                 proposed=6,standing=0,planned=8),
        ]
        report=summarize(rows)
        self.assertEqual(report["status"],"OBSERVED")
        self.assertEqual(report["houses"]["0"]["native_installed_members"],0)
        self.assertEqual(report["houses"]["0"]["distinct_tech_roots_quoted"],1)
    def test_overbooking_is_invalid(self):
        report=summarize([line("ap118_garrison_capacity",capacity=5,room=4,installed=1,required=5)])
        self.assertEqual(report["status"],"INVALID")
    def test_empty(self):
        self.assertEqual(summarize([])["status"],"NOT_RECORDED")
