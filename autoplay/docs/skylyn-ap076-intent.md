# AP076 — persistent local intent and qualified execution feedback

## Scope / checkpoint

Base: AP075 cumulative working tree over AP072 commit
`750426c41c2966cd860d0c7af378d7d2e17a33ac`. AP073–AP075 remain in the
integrated patch. No AP022 source is copied or used as the implementation
template. No new native issuer, economic objective, purchase rule or strategy
threshold. Preserve the frozen responsibility boundaries; this is a vertical
repair with reusable movement evidence and bounded recovery.

## Source audit and ownership

| Evidence in source | Previous failure mode | AP076 responsibility |
|---|---|---|
| core `assignment.rs: Book::propose/receipt/suspend` | Pending request omitted its Step, so accepted shelter or local fire reset primary refusals and recovery, and suspension erased backoff. | Book (L3) associates exact Request with Step; subordinate admission does not modify objective phase/refusal budget. Objective retry remains monotonic on suspension. No effect credited from a receipt. |
| host `control/observation.rs: destination`; core `execution.rs: Motion`; adapter `tasking.rs: capture_detour, authored_approach, front_progress, breach_work, support_front, protect_income` | Any displacement toward a waypoint renewed a proposed leg, even while executing a different native order. | L0 current native cell destination, L4 shared TravelEvidence and Motion, L3 chooses bounded alternative or reports failure. First match and reacquisition are baselines; actual arrival is independent physical evidence. |
| core `knowledge/deployment.rs: Leg`; adapter `field_actor` | Travel lifetime was reset when a local attack interrupted a field leg. | Keep the same field commitment and hard travel lifetime; resume only a still-safe post, and sample matching native destination. Valid occupied high-value posts may still be held. |
| host `tasking.rs: raid, State::outcome, filter`; `tasks.rs: TaskLedger::reconcile` | Safety or unconfirmed subtask feedback immediately ended exact pressure duty; unrelated movement could renew EconomicRaid journal. | L3 retains the same exact duty during finite method recovery; L4 native subtask is retired and reissued only when legal; loss of sight is not a kill; final review checks target and eligibility again. Native progress only from matching Attack mission and target; parasite effect remains host-observed. |

L1/L2 continue owning decision, demand, leased stock and recall. The new raid
window lives only in the L3 adapter and is keyed by current task; it is erased
on release, scope change and replacement, including same-target revision.
Existing current lease, scope, human ownership, host native admission and
parasite gates remain mandatory. Recovery cannot revive a revoked lease or
authorize another remote target. The exact contract still permits a currently
ready local shot; during cooldown this is restricted to an immediate threat.
No extra scan of all actors or map path search is introduced. The final raid
admission does repeat the existing eligibility predicate for the selected
order; measure its cost rather than assuming this is free.

## Recovery policy chosen for this increment

Reuse existing Recovery (3 failed attempts or 240 ticks), with a 120-tick
method pause; identical failures within a wait do not consume another
attempt. A valid native job with actual post-retry progress may close the
episode. A hard-aged native job (900 ticks) ends normally, and no deadline or
lease is extended by recovery. The existing local deployment travel limit of
900 ticks is preserved across tactical interruption. No new L1 review timing
is implied. If the demand disappears (including loss of current L1 target
evidence), the L3 duty must retire, not persist behind the organization's
back. A separate L1 policy for retaining uncertain pressure objectives would
require an explicit design review; AP076 does not make that change.

## Validation

- Added Rust regressions for isolated subordinate receipts and cooldown,
  local fire vs primary phase, matching destination/mismatched travel,
  field resume hard lifetime, and deduplicated bounded retry.
- Existing Python review suite: 178 passed. This is diagnostic tooling only,
  not evidence of Rust compilation, native gameplay or strength.
- Rust runner attempted; the execution environment has no cargo executable.
  Compile core and host, run the focused Rust tests, then run native replays
  before calling this validated gameplay. Patch checks are not compilation.
- Live trace: `ap076_motion` distinguishes stalled matching vs absent native
  destination. `ap071_field` includes native_match on movement/hold samples.
  `ap076_raid_suspend/resume/review` can be joined with `ap033_step`,
  `ap072_duty_replace`, `ap033_task_review`, and current leases.
- Combined acceptance on same maps/seeds/options: engineer detours that
  reach/capture real wells, wasted walks / reversals, native movement
  idle/stall time, local-shot interruptions and return to same legal post,
  raid stop/retry/actual attack cycles and observed economic effect, home
  defense/income retention, and front assembly/support participation. Check
  no former exact TaskId gets an accepted strategic step after revocation,
  no fog-only success, no unauthorized attack, no manual-control interference.
  Compare elapsed game outcomes and per-tick CPU / p95 / p99 against AP075
  and the user's AP022 gameplay expectation. No parity or performance claim
  before observations.
