# AP075 — integrated organization coordination

Cumulative on AP072 `750426c41c2966cd860d0c7af378d7d2e17a33ac`, including
AP073-A and AP074. Implementation follows the current SkyLyn frozen
responsibilities (v2 ARCHITECTURE §5–7, CONTRACTS ownership and authority);
it does not migrate or re-enable a historical gameplay planner.

## Engineering findings

1. `assist/procurement.rs::allocate` used independently qualified per-demand
   candidate sets, but consumed them one row at a time by L1 priority.
   A high-priority flexible task with candidates A/B could take A even
   when another independently authorized task could only use A. The
   existing lease and receipt logic prevents duplicate ownership but does
   not solve this joint scheduling problem. Multi-site capture also used
   actor ID as the default preference instead of observed proximity.
2. Same-pass recall released the donor before calling reserve on the
   recipient. A refused/stale replacement could therefore unnecessarily
   lose the original obligation. This is a transaction issue, not a reason
   to broaden recall permission.
3. `mandates_support.rs::review_all` quotes actual leased primary actors
   before `mandates.rs::reconcile_portfolio` and subsequent review requests.
   A changed parent revision could make the new support plan fail its own
   exact dependency immediately, even when the underlying work was
   unchanged. `procurement.rs::procure` also used a different anchor query
   from `front_support.rs::live_anchor` (including Capture-specific treatment).
4. `tasking.rs::support_front` repeatedly chose a preferred post while
   `front_moves` might already be executing another still qualified post.
   Its local ready-fire test rebuilt regional pressure and opponents
   despite a current shared group quote. The final native admission must
   remain independently checked.

These are source-confirmed structural findings, not attributed runtime
causes from an unavailable AP072 replay. No gameplay parity is claimed.

## Implementation and ownership

| Owner | Runtime path |
| --- | --- |
| L1 | Publishes exact goals, priorities, fixed actors and allowed choices. Within the same fresh review, binds a support quote to a direct compatible parent evidence revision using the existing mandate lineage witness. Any other parent transition remains unavailable; schedules an ordinary L1 review. |
| L2 | `coordination.rs::plan_free_stock` performs a bounded, deterministic joint advisory assignment of independently qualified FREE actors, in existing priority order. A lower-priority row can relocate a provisional higher-row choice only if another eligible free actor replaces it, never decreasing higher-row coverage or displacing a fixed choice. |
| L2 ledger | `procurement.rs::allocate` releases normal surplus first, ranks once, matches free stock, then commits through actual mandates and the original exclusive ledger. Re-reads the actual gap on every row. `DemandBook::reassign_stock` checks both current mandates, exact old lease, destination key, qualification and token availability before atomic ownership replacement. Recall still needs host interruptibility and existing L1 policy. |
| L2 shared query / L0 host geometry | `front_support::anchor_from_leases` derives current physical parent membership from the caller's actual ledger. The main dependency must be live, currently observable and have at least one real quoted primary member. Capture uses its own engineer anchor policy. New child stock, purchases and L3 support execution share this query. |
| L3 | `support_front` retains a native destination only if it is still a safe, visible, connected firing post at the actual current tether, for the selected threat, at no worse risk/travel than the new quote and within deadline. Current group ready-fire selection reuses the same observation pass's existing field, anchor and opponents. |
| L4 / native | Final support fire and waypoint gates independently recompute current evidence; exact lease, authorization, visibility, host legality and native feedback remain unchanged. |

Free-stock planning is NOT reallocation of active leases. For example:

- Higher-priority defense accepts A or B; lower-priority protection accepts
  only A. If A was a provisional flexible choice, B can replace A. If A
  was fixed for defense, or B is not independently qualified, no such
  replacement is made.
- The host still decides whether A or B is available, presently controllable,
  task-compatible, authorized and on a legal route. No new resource or
  purchase authority originates in the matching result.
- Capture ranking uses current observed distance; an actual compatible
  ongoing native capture and explicit ferry handoff are preferred. It does
  not infer unseen target locations or guarantee shortest native paths.

Bounds: 64 advisory rows, 128 provisional actors, 8192 candidate edges
retained / 8192 examined edges. Existing deterministic ranked allocation
handles omissions and incomplete planning; no blocking asynchronous task.
Existing valid leases, L1 fixed participants, native admission and budget
retain priority. The advisory planner may not maximize allocation across
active leases or fixed commitments; this is deliberate. An actual recall
may change the later gap and cause a different committed allocation.

## Risk and validation

- Matching optimizes simultaneous feasible commitments, not combat strength,
  travel distance globally, or strategic value. A high-priority unit may
  have a slightly worse local preference in exchange for another compatible
  task being filled. Fixed L1 participants and compatible incumbents remain
  protected once provisionally matched.
- Support parent rebinding is limited to fresh same-review direct compatible
  lineage. A changed deadline, revoked mandate, missing physical parent or
  skipped revision must not reuse the old quote. The child may wait, and
  L1 has to re-evaluate unavailable or no-progress work.
- Current bounded matching adds work, while cached siege sort keys and
  same-pass support observations remove repeated work. No claim of net
  frame-time improvement without actual measurements.
- Generic L0 discoverability, OA task stubs/persistence across restart,
  asynchronous execution, and complete L3/L4 generalized contracts are
  still separate implementation work. This slice does not change frozen
  core responsibilities or create an alternative task ledger.

Seven new portable Rust tests cover joint matching, chained choices,
fixed actors, priority, deterministic bounds, duplicate demand, budget
and atomic recall failures. Cargo is unavailable in this environment, so
these are authored tests, not observed passes. Python review suite:
178 passed (five new coordination audit cases).

Runtime audit:

```sh
python tools/skylyn_review/audit_ap075_coordination.py --log ra2.log --house 0
```

The audit checks planned uniqueness/bounds, matches actual ledger grant
events by tick, actor, lease and exact demand, distinguishes missing log
evidence from proven discrepancies, and verifies current parent lineage
and retained native destinations. A grant event is not a confirmed final
roster, a movement completion, a saved engineer, damage or an oil well.

For later integrated gameplay acceptance compare fixed seed/map/opponent,
variable settings and scope, actual well ownership and routes, simultaneous
attack/defense/raid execution, useful local initiative, damage and loss,
support response time and successful return to prior work. Inspect native
orders after manual takeover and stale receipt rejection, L2 uniqueness,
resource budget, and actual frame-time percentiles with the same horizon.
No further isolated user playtest is required at this stage.
