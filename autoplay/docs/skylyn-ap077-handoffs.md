# AP077 — organization roster, recovery accounting, native handoff

Cumulative on AP072 commit `750426c41c2966cd860d0c7af378d7d2e17a33ac` with
AP073–AP076. The frozen v2 ARCHITECTURE §§5–7 owns the design boundary:
L1 chooses requirements and fixed objects, L2 manages membership and
commitments, L3 owns local intent, L4 operates mechanisms. No AP022 source
or historical planner is imported. No new strategy, raid target, recall
permission or purchase allowance.

## Source-confirmed defects

1. `procurement::run` takes the broker out of AssistBrain during allocation.
   `supply::stock_qualified` → `economic_control::field_available` and
   `advantage::raid_actor_eligible` previously read the empty broker to
   infer an actor was unleased. The actual ledger prevented duplicate leases
   but the qualification itself could be based on a false free-stock fact.
2. `allocate` withheld replacement procurement for live but temporarily
   unusable exact actors. Its exception only checked ferry, support and
   income membership. An L1 pressure plan changing its selected actor
   without changing the portable DemandRef could leave the previous actor
   counted as recovery stock. The incoming selected actor then had no
   remaining seat. Front eligibility was similarly mixed with recovery.
3. Held physical stock was an integer in `Row.external`. If authorized
   recall moved that actor to a recipient before the donor row was
   processed, the donor's old integer could still cover its gap.
4. `tasking::sync` discarded the old software primary on retirement, but
   a native Attack target can remain standing. The previous field-hold
   hint stored an objective target, not necessarily the actual last
   attack (especially escort/support and protection). A new duty or
   release alone is not native interruption evidence.

## Implementation and ownership

| Owner | Actual implementation |
| --- | --- |
| L1 | Expose last published plan review epoch and distinguish `front_member` from health/route readiness. No new strategic decision policy. |
| L2 | Wake allocation on a fresh L1 review even when DemandRef IDs match. `State::member_authorized` is the common concrete member predicate for free candidates, held actors and `allows_duty`. Fixed pressure selection wins over old stock and arrival. A paid/open choice still requires the existing exact proof. Ferry manifest, income, support dependency and front membership retain existing boundaries. |
| L2 | Explicit current stock owner forwarded to qualification during allocation and deadline review. L1 callers use the actual broker wrapper. A conflicting lease that is not represented by current L3 lineage cannot become a recall candidate. |
| L2 | Held recovery now records the exact leases; `DemandBook::held_count` checks actual final owner and token. Re-evaluate the held contribution before each authoritative row and before combining with external native supply. Do not reuse a newly committed actor for another grant during the same allocation epoch. |
| L3 | `spec_for` and the final native step gate query the same live lease plus current member selection. A changed roster is not an L3 failure or an excuse to keep an obsolete task. |
| L3/L4 | `AttackHandoff` records a retired TaskId and a witnessed standing native exact/primary Attack. It remains pending until the observed native target changes, a current exact successor authorizes that same target, or scope is lost. The actor's new authorized planner goes first. If no replacement is proposed, issue normal shelter/stop using existing host order funnel. Legacy re-proposal of the same stale target without new provenance is rejected except ready immediate self-defence. A queued Stop is not native change. |

A roster removal is distinct from recall: L1 has withdrawn that member's
authorization, so holding the old lease is not permitted even if the
replacement fails. When both old and new mandates remain valid and a recall
is permitted, AP075's atomic reassignment remains the authoritative path.
Existing scope and native admission continue to decide whether a Stop can
actually execute; no raw native command bypass is added. The handoff
journal is bounded by actors with a currently outstanding retired attack;
emission of recovery proposals is bounded by the existing actor LIMIT.
Manual takeover, ownership loss and scope change clear the journal without
issuing a cleanup order against the player's wishes.

This increment addresses member/lease/attack handoffs, not a universal
native cancellation protocol. In-service Capture/Enter and paid production
retain the existing specialist and cancellation witnesses. An already
queued valid native action is not undone by deleting a software record.
If a stronger/late proposal blocks a cleanup step, the actual old attack
remains pending for later observation and review. No new asynchronous
queue, L0 registry, persistence scheme or independent strategy layer.

## Validation and follow-up

- 3 new Rust tests: fixed selection vs old recovered stock, stale held-token
  counting after failed/successful recall and same-demand return, and
  physical handoff status vs reauthorization/scope release.
- 5 new Python log-audit tests; 183 Python tests passed. Run
  `python tools/skylyn_review/audit_ap077_handoffs.py --log ra2.log --house 0`.
  It verifies explicit roster revocation vs exact release/retirement, old
  step receipts/proposals, and pending/changed/reauthorized/scope handoffs.
  Missing events are unknown, not observed success.
- Rust runner cannot start because cargo is absent. Compile core and host
  and run focused regressions on a Rust-enabled environment. No gameplay,
  strength, performance or native replay result is claimed.
- Integrated replay acceptance: changing pressure A→B with unexpired
  DemandRef must release A and allocate B if qualified; low health of the
  still-selected A instead retains its recovery lease. Recalling a held
  actor must open the donor's actual gap, not invent free or pending stock.
  During field-to-defense handoff, obsolete remote pursuit ends or a fresh
  currently authorized native intent replaces it; human takeover receives
  no cleanup command. Capture actual well ownership, defense continuity,
  simultaneous support/raid/front outcomes, sustained movement/attack
  progress, and tick/CPU percentiles on identical seed/map/settings.

Extra work: one allocation pass on L1 publish when not already due; current
member checks and exact recovery token lookups. No new whole-map scan.
Measure overhead alongside actual gameplay outcomes; test count alone is
not evidence. The current code still contains large adapter states;
the new query and journal should be reused rather than expanded into
separate competing organizers.
