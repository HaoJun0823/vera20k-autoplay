"""AP033 task lineage audit. Admission is not task completion."""
import argparse
import json
from collections import Counter

MARKERS = ("ap032_l2_ledger", "ap033_duty", "ap033_step")


def audit(lines):
    houses = {}
    for line in lines:
        marker = next((m for m in MARKERS if m + " {" in line), None)
        if marker is None:
            continue
        row = json.loads(line.split(marker + " ", 1)[1])
        state = houses.setdefault(str(row["house"]), {
            "stock": {}, "duties": {}, "pending": {}, "closed": set(),
            "counts": Counter(), "violations": [], "unknown": [], "seq": 0,
        })
        actor = row.get("actor")
        tick = row["tick"]

        def issue(kind, uncertain=False):
            state["unknown" if uncertain else "violations"].append(
                {"tick": tick, "actor": actor, "kind": kind})

        if marker == MARKERS[0]:
            event = row["event"]
            if row["seq"] != state["seq"] + 1:
                issue("ledger_gap", True)
                state["stock"].clear()
            state["seq"] = row["seq"]
            actor = event.get("actor")
            if event["kind"] == "stock_reserved":
                state["stock"][actor] = (event["lease"], tuple(event["demand"]))
            elif event["kind"] == "stock_released":
                state["stock"].pop(actor, None)
            continue
        state["counts"][row["event"]] += 1
        task = row["task"]
        lease = row["lease"]
        if marker == MARKERS[1]:
            if row["event"] == "assigned":
                if actor in state["duties"]:
                    issue("overlapping_duties")
                expected = (lease, tuple(row["decision"]))
                stock = state["stock"].get(actor)
                if stock is None:
                    issue("assignment_lease_missing", True)
                elif stock != expected:
                    issue("assignment_lease_mismatch")
                state["duties"][actor] = (task, lease, tuple(row["decision"]))
            elif row["event"] == "rebound":
                old = state["duties"].get(actor)
                prior = (task, row["previous_lease"], tuple(row["previous_decision"]))
                expected = (lease, tuple(row["decision"]))
                if old is None:
                    issue("rebound_without_assignment", True)
                elif old != prior:
                    issue("wrong_rebound_predecessor")
                if (prior[1] == lease or prior[2][0] != expected[1][0]
                        or prior[2][1] + 1 != expected[1][1]
                        or prior[2][2] != expected[1][2]
                        or row["previous_threshold"] == row["threshold"]):
                    issue("invalid_rebound_delta")
                stock = state["stock"].get(actor)
                if stock is None:
                    issue("rebound_lease_missing", True)
                elif stock != expected:
                    issue("rebound_lease_mismatch")
                for serial, req in list(state["pending"].items()):
                    if req[:3] == (actor, task, prior[1]):
                        del state["pending"][serial]
                        state["closed"].add(serial)
                state["duties"][actor] = (task, *expected)
            elif row["event"] == "retired":
                old = state["duties"].get(actor)
                if old is None:
                    issue("retirement_without_assignment", True)
                elif old[:2] != (task, lease):
                    issue("wrong_retirement")
                else:
                    del state["duties"][actor]
                for serial, req in list(state["pending"].items()):
                    if req[:3] == (actor, task, lease):
                        del state["pending"][serial]
                        state["closed"].add(serial)
            continue
        serial = row["serial"]
        ident = (actor, task, lease, tick)
        if row["event"] == "proposed":
            duty = state["duties"].get(actor)
            if duty is None:
                issue("step_without_duty", True)
            elif duty[:2] != (task, lease):
                issue("step_wrong_duty")
            elif state["stock"].get(actor) != (lease, duty[2]):
                issue("step_lease_not_live", actor not in state["stock"])
            if serial in state["pending"] or serial in state["closed"]:
                issue("duplicate_serial")
            state["pending"][serial] = ident
        elif row["event"] == "receipt":
            state["counts"]["receipt_" + row["result"]] += 1
            previous = state["pending"].pop(serial, None)
            if serial in state["closed"]:
                issue("late_or_duplicate_receipt")
            elif previous is None:
                issue("receipt_without_proposal", True)
            elif previous != ident:
                issue("receipt_identity_mismatch")
            state["closed"].add(serial)
    return {house: {"counts": dict(s["counts"]), "violations": s["violations"],
                    "unknown": s["unknown"], "open_duties": len(s["duties"]),
                    "unsettled_steps": len(s["pending"])}
            for house, s in houses.items()}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log")
    args = parser.parse_args()
    with open(args.log, encoding="utf-8", errors="replace") as stream:
        print(json.dumps(audit(stream), ensure_ascii=False, indent=2))
