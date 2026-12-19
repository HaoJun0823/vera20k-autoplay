# AP033 — L2 lease / L3 task integration

Base: AP032 `ebacc6ab9f0cd0b0c35721c5f51bf1949d4f891e`.
Part of the AP029–AP034 integrated experiment. Do not infer competitive
performance from the contract tests or change the 120-game baseline yet.

## Ownership and portable boundary

`skylyn-core::assignment` contains an engine-independent individual duty
book. A duty is created only for an exact active L1 decision revision and L2
stock lease. Steps have a declared action, method, local objective, risk
ceiling and zero new cost; native admission is distinct from observed effect.
A revised mandate, transferred lease, or manual scope release retires its task.
The native adapter `assist/tasking.rs` maps the obligation to actual visible
targets and safe reachable cells, uses existing tracked/native mission
admission, and checks the final reviewed Outbox. The native specialist
TaskLedger journals exact demand lineage when the native job is matched;
unmatched jobs remain explicitly legacy/unattributed.

L1 owns new strategic goals. L2 owns physical stock and purchasing. L3 can
continue an authorized local activity or seek shelter, but cannot create a
new capture target, buy a replacement or independently dispatch a cohort.
L4 remains the native tactical safety/fire layer, subject to the live scope.
No WASM host, rules, economic grant, or engine commands were duplicated.

## Native behavior

- Income and immediate-use assets still use L1 economic ranking. One primary
  engineer purchase project, with additional *stock-only* exact directives
  for eligible surplus engineers. Standby is lower priority, recalls existing
  engineers, and never buys another. Failed/changed targets return to review
  rather than spawning a replacement by default. An observed damaged bridge
  needs actual blocked-route evidence and an available engineer; bridge repair
  is not a standing economic priority.
- Exploration duties persist for available scouts; box collection and local
  infantry harassment continue under the general survey duty, with safe
  staging when exploration is exhausted. Exact asset survey is distinct.
- Cohort release counts physically assembled, healthy units, not queues or
  issued moves; replacement batches do not dispatch a single isolated unit.
  Actual home threats and compatible local fire are exceptions. A contest
  secures a prize rather than attacking that prize. A 450-tick target HP
  window with at least three observed weapon-cycle indicators and little net
  HP reduction reports ineffective pressure for reconsideration; elapsed
  time and standing Attack alone are not weapon evidence.
- Preserve the native miner harvest/dock/unload mission, only request a
  bounded recovery for observed idle/stalled trucks with safe visible ore
  and a reachable return region. Previous custom journey policy is disabled
  in the normal path but retained temporarily for AP034 comparison/cleanup.
- Legacy ground-front and independent raid dispatch have been constrained;
  matching native subtask adoption carries a new task identity. Scope
  release does not move human-owned actors.

## Research and remaining integration

Structured traces: `ap032_l2_ledger`, `ap033_duty`, `ap033_step`;
additional `ap033_cohort`, `ap033_subtask_end`,
`ap033_ineffective_group`, `ap028_miner_resume`.
Use `python tools/skylyn_review/audit_ap033_tasks.py GAME.log` to check
exact stock-to-duty lineage and proposal/receipt identity. Missing evidence
is unknown, not a proven violation. A queued order is never a capture,
delivery, successful harassment or economic outcome.

Rust tests cover portable exact authority, stale receipts, scope, retries,
cohort readiness, stagnation and native specialist identity adoption. The
Python audit has synthetic fixtures for missing/contradictory evidence.
No Rust toolchain is available in this execution environment; Rust compile
and simulation have not been run. Native path safety, owner admission,
rally sizes, role mix, target selection and actual income advantage remain
to be measured as one integrated candidate. Some specialist repair,
transport/garrison, naval/air, and tactical overrides remain native legacy
paths; AP034 must examine these and remove superseded/dead dispatch paths
after compatibility review. Risk or unreachable assembly may conservatively
delay an attack; do not treat waiting as an achieved advantage. Multi-factory
selection restrictions from AP032 remain in place.
