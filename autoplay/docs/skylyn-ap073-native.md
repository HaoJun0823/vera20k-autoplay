# AP073-A — qualified Muster continuity pilot

Parent AP072: `750426c41c2966cd860d0c7af378d7d2e17a33ac`.
AP022 is a capability reference; this slice does not re-enable its issuer.

## Evidence and design decision

The newly supplied archived log is AP071 (candidate marker and 11294 ticks,
seed 0x1CF904D6); it matches the older 11293 replay, not the AP072 play report.
In that log all 337 same-decision Muster revision pairs are direct +1
revisions on the same slot and same-tick retire/assign pairs. This does NOT
establish they all have compatible semantics or current authority.

AP071/072 `decision.rs` republishes when Need or purchase authorization
changes. `demand.rs` releases exact stale stock; `procurement.rs` then ranks
qualified actors; `assignment.rs` retires any unequal full Spec and creates a
fresh Duty. `tasking.rs` carries some physical journals by matching the goal,
but resets core phase/retry and may even carry across independent mandates.
`decision.rs` Muster uses LineCombat/Field, ImmediateTask, no deadline, with
threshold depending on existing stock/readiness. It is a narrow suitable pilot.

The AP073-A decision is to preserve only compatible current field work across
an evidence revision, not to ignore authority versions. In particular:

- L1's `Mandates` records the immediately preceding compatible stock slots at
  publication of a ChangedEvidence revision. Key, purpose, and deadline must
  match and the prior deadline must not have expired. This metadata is not
  a mandate, budget, resource reservation, or general policy equivalence.
- L2 sees a candidate old Muster actor before normal stale lease reconciliation.
  It still releases obsolete reservations, requalifies candidates, and grants
  fresh exact leases via the sole existing ledger. Within the existing ranked
  Muster row, prefer a previously qualified incumbent over a new candidate.
  Other rows' priorities and recall checks are unchanged. No other goal gains
  this preference; no new lease for an unavailable actor.
- Existing Actor Duty Book allocates fresh TaskId (legacy exact binding) on
  revision. A distinct local MissionId survives only for this verified direct
  Muster renewal; it is not an organization Task or authority token. An
  absolute retry wait and recovering phase may survive, but no pending
  requests/refusals/terminal reviews are copied. Working resets to Assigned
  rather than pretending the old command succeeded.
- Physical movement/group handoff uses the existing AP034 paths, gated for
  Muster by the new verified lineage. No new execution queue, no duplicate
  command issuer, and no actor ownership/Host gate changes.

No compatibility assumed for a fresh decision ID, skipped revision, changed
scope/purpose/key/deadline, expired prior grant, actor no longer qualified,
manual takeover, duplicate actor specs, or terminal review.

## Implementation boundary

The organization Task ledger, policy lifetime, task dependencies and shared
OA information still need the next actual vertical slices. L3 attack/defense/
raid initiative, engineering treatment, team coordination, generic L0 SDK,
and asynchronous execution are not implemented by this patch.

## Verification

- Six new Rust tests in `contract_tests.rs` and `assignment/tests.rs` cover
  direct compatible lineage, changed authorization/key/deadline and skipped
  revisions, stock exclusivity, old request/outcome/lease rejection, recovery
  wait, manual scope and ambiguous/terminal duties.
- AP073 trace is correlated by `ap073_stock_continuity`,
  `ap073_mission_continuity`, and `ap072_duty_replace`. Snapshot has local
  mission identity; no proposal/receipt is interpreted as game success.
- Python test and historical gzip-log audit commands:

```sh
python -m unittest discover -s tools/skylyn_review -p 'test_audit_ap*.py'
python tools/skylyn_review/audit_ap073_continuity.py --log ra2.log --house 0
python tools/skylyn_review/audit_ap072_runtime.py --log ra2.log --house 0
python -m tools.cargo_run -- test -p vera20k-skylyn-core --lib ap073
python -m tools.cargo_run -- test -p vera20k-skylyn-core --lib
python -m tools.cargo_run -- build --profile fast -p vera20k --bin vera20k
```

At the first AP073 think reaching the revision report (and each 600 ticks),
the runtime prints the candidate and host profile. Use the AP072 environment
switches in the same launcher process. Check for `candidate=AP-073`;
copy the actual log and matching replay before another launch. Audit accepts
.gz files directly. A missing witness is not a successful test.

Compare same map, seed, rules, visibility and scopes. Test genuine revision,
priority recall, manual takeover and target changes; compare active field
movement/progress, actual enemy damage/losses, income/territory, production and
Host latency/CPU. A lower churn counter alone is not success.

Local validation: 138 Python audit tests passed. Old gzip audit correctly
reports instrumented=false. Cargo unavailable in this environment; new Rust
tests and full game runs have NOT been executed. Existing AP071 runtime test
compile failures (per user report) need a separate baseline repair.
