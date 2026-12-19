# SkyLyn AP032 — Demand-driven native procurement and delivery

Base: AP031 (`428508b407f3e9b97323c7bd99bfc6f2b1c49486`).
Part of the AP029–034 integration, **not an individual win-rate candidate**.

## Authority and ownership

* L0/AP030 supplies current rule, product, price, timing, prerequisite and local
  reachability facts. It does not issue production or force orders.
* L1/AP031 owns goal, priority, quantity, deadline, scope, exact product
  substitutes and price ceiling. AP032 adds explicit critical-foundation
  prerequisite steps, exact regional producer approval and bounded maintenance
  initiation quotes. L1's unused authorization envelope subtracts only unused
  quantities/cost, not money already consumed and represented in native debt.
* L2/AP032 is the only live assistant acquisition coordinator. It assigns
  physically qualified stock before procurement, derives uncovered need,
  preserves accepted native work, checks the actual wallet and exact live
  mandate, and submits normal native intents. It does not invent strategic
  reserves, purchase prerequisites recursively, or cancel paid orders to
  satisfy a revised strategic choice.
* L3 still uses the previous task execution, recovery and fallback implementation.
  AP033 must bind task ownership to the L2 stock lease and provide structured
  completion/reassignment; a lease in AP032 alone is not an order.
* L4 and the native engine retain command admission, pathfinding, payment,
  production, placement, factory radio handoff and unit control.

## What is a delivered unit?

A purchase is not an object count. The portable `Broker<K,P,L>` extends AP029
without importing native types or time sources. It records exact purchase,
decision/slot, quote, producer, line, native attempt and product actor.
The lifecycle is:

    approved proposal -> exact native admission -> exact native execution
        -> held product -> exact physically present delivery

Refused, missing, mismatched or lost evidence ends as refusal or unconfirmed;
it does not fabricate delivery, return the strategic allowance, or imply a
unit died. Physical delivery is distinct from suitability for the requested
task; factory door handoff is not yet usable stock. One native production line
has at most one local speculative purchase. A still-held product belonging to
the player or an older version is a conditional prospective contribution only,
allocated at most once. A paid native refinery's rule-authored FreeUnit may
cover an expected miner but is never an actual miner before observation.

Existing usable actors have one exclusive stock lease. Re-evaluation checks
owner, scope, physical presence, job compatibility, route and local capture
risk. Paid work on an expired/revoked mandate can be transferred to a compatible
successor after exact execution, with immutable origin and cost; no second
purchase authorization is consumed.

## Native migration

`assist/procurement.rs` binds the portable broker to the native sidebar,
receipts and observation. `assist/supply.rs` contains read-only qualifications.
Old building/composition procurement and speculative after-queue regional
routing are no longer called from the live think path. Old source helpers
remain for existing regression fixtures and AP034 removal after integration.
Paid-ready native buildings still use the proven placement/exit/site checks,
not a new synthetic placement mechanism. Final assistant outbox guard rejects
unmatched queues, raw alternate expense paths, direct cancellation/suspension,
unapproved primary toggles and repair initiation. Player-issued commands do not
pass through this assistant-only guard.

L2 sees the exact current producer. If its delivery region is unsuitable, only
an L1-approved alternate is considered. A native primary toggle is requested
separately on an idle line and must be observed selected before acquisition.
No after-queue switch, no implicit cross-island transport. The native price and
readiness are rechecked at purchase time. Reviews contain exact decision
identity, gap, outstanding and available stock. L1 may renew an expired
use-only duty without a new purchase grant; subsequent acquisition requires
a fresh explicit review. Existing grants do not refill because of refusal.

Maintenance initiation is a separate L1 exact actor/epoch quote with urgency
and upper bound, charged against the same wallet before an assistant repair
toggle. Native repair subsequent payments remain engine-owned; the initiation
quote is not a guarantee of total repair cost during combat.

## Limits and research handoff

Default native global sidebar lines are supported. Experimental
`PerFactoryQueues` lacks the upstream exact queue-to-product receipt used by
this adapter: new AP032 acquisitions fail closed in that mode. Established
native products are not canceled. A census above 4096 entries likewise
withholds new acquisitions rather than assuming unobserved stock is absent.
Existing L3 task policies may still send a reserved engineer/army to the wrong
goal or fail to use it; AP033 closes that ownership boundary. Existing mission
and mining/recovery policies are not replaced in this phase. In particular,
AP032 does not claim improvements to win rate or micro.

Logs:
* `ap031_l1_decision` — rule/goal authorization, revision, exact substitutes.
* `ap032_native_quote` — exact request identity, producer, category, line, cost.
* `ap032_l2_ledger` — monotonic per-house stock/purchase transitions, immutable
  origin versus beneficiary and terminal outcome.
* `ap032_epoch`, `ap032_l2_review`, `ap032_primary_*`,
  `ap032_maintenance_*` — context for time, competition and blocked work.

Run on **one match log**:
```sh
python tools/skylyn_review/audit_ap032_procurement.py match.log --out ap032-audit.json
```
A missing or truncated trace is reported as incomplete evidence. An open
purchase at end of recording is not a failed delivery. The auditor checks
observed lineage, exact authorization and allowance, not whether tactical
behavior was good or financial charges matched a forecast.

Added 10 portable Rust tests and 2 native fixture tests (written, not run).
All 20 Python review-tool tests passed, including 5 new synthetic audit cases.
No Rust compiler/Cargo in the delivery environment. No game runs, win-rate or
WASM tests. User will compile and validate the integrated AP029–034 result.
