# SkyLyn AP029 — Demand and commitment foundation

Base: AP028 commit `81541a46dd3d054d01507bd53011aa291bac32f5` on
`feature/skylyn-ap028`. AP029 is the first engineering milestone of the
integrated AP029–AP034 cycle, **not a new win-rate candidate**. It keeps the
AP028 policy gates, rules, command/replay format, and the original authoritative
native task and wallet owners.

## Intent and authority

The December 19 research supplement and design review require explicit L1
mandates even for standing reserves. An L2 coordinator must not manufacture
strategy, silently renew a purchase allowance, or take resources from another
commitment. Actual usable resources and prospective deliveries are distinct.
An old decision can be changed, but actual effects and in-flight liabilities
cannot disappear or revive the old mandate on late feedback.

| Module in `vera20k-skylyn-core` | Responsibility |
|---|---|
| `contracts` | DecisionId/revision, DemandRef (decision + requirement slot), TaskId, PurchaseId, task end reasons |
| `evidence` | Tick-stamped observed / estimated / missing data; estimates cannot certify effects |
| `demand::Mandates` | L1-owned explicit decision registration, revision, revocation and decision history |
| `demand::DemandBook` | L2-owned exclusive stock leases, observed readiness, purchase approvals, exact delivery settlement, organization history |
| `budget` | The existing per-think wallet arithmetic, moved from native plan.rs without changing arithmetic |
| `autonomy` | L3 task contract, independent action/method/local-goal/resource/risk limits, fallback candidates, assistance boundary |
| `task_record` and `history` | Generic, bounded, ordered committed lifecycle records, with explicit gaps |
| Existing cognition/tempo/etc. | AP028 policies stay intact; they will be reviewed in later milestones |

The core depends on Rust standard library collections and deterministic integer
arithmetic only. It imports no simulation, GPU, OS clock, file/network APIs,
engine interner, game-specific rule object, command, renderer or thread.
Nothing here is a JS API, a new C ABI, or a claim that a wasm build has been
verified. Host entry points and observation/command adapters remain native.
The logical contract types are **not** an immutable serialized protocol.

## Demand and procurement

L1 holds `&mut Mandates<K>`. L2 receives only `&Mandates<K>` alongside its own
`&mut DemandBook<K>`; call sites must preserve that ownership separation.
A requirement is one discrete, host-qualified product/capability key and
threshold, within one decision revision. A strategic reserve is a real
`Purpose::StrategicReserve` requirement and must explicitly carry a production
allowance if L1 wants new units. A missing allowance denies purchase, including
when cash is ample. A player production scope veto also denies purchase.

The host supplies a complete set of eligible current actor IDs for this
requirement: reachable, qualified, alive, observed, usable and within
authorization. An actor can have only one stock lease in this ledger.
Free eligible supply is allocated before considering procurement; it is not
automatically counted as assigned. A late release must name the exact stock
lease, not merely an actor ID or demand ID.

```text
D  = threshold
R  = currently usable stock reserved to this exact requirement
U  = currently qualified unallocated stock
I  = outstanding purchase tickets for this requirement (not R)
actual gap     = max(0,D-R)
procurement gap= max(0,D-R-I)
surplus        = max(0,R-D)
```

When U is positive, the purchase gate asks L2 to allocate first. Each purchase
is one discrete product. The key can incorporate theater/time qualification;
the core does not infer reachability, rule equivalence, ready time, or supply
from another island. AP030/032 must supply those facts. Multi-dimensional
requirements are represented by several requirements; continuous resources
(e.g. ore rates) need separate host-projected measures/calculators. Do not
treat future revenue as cash or future products as battle-ready.

Approval consumes an explicit per-revision count and quoted-cost allowance
even if a native proposal later fails. **This is an authorization ceiling,
not charged cash.** It never renews itself; L1 may approve a revision. The
conservative policy prevents unbounded retries while AP031 defines strategic
retry authority. The shared per-think real wallet is reserved once; its
native balance/debt is rebuilt next think, so accepted native debt must not
also be subtracted as a separate organizational balance.

Purchase state: Proposed -> Admitted(exact Attempt) -> Executing(exact Attempt)
-> Delivered(actor ID), Canceled or Unconfirmed. Refusals are explicit; receipt
admission / command application is not effect or usable supply. An admitted
or executing ticket remains settleable even after its mandate is revoked or
expired. No auto-cancel of real native work. Reconcile invalid stock claims,
then explicitly reassign compatible executing tickets when authorized without
stealing from a live commitment. Transfer keeps the original purchase and cost
identity. A delivered actor is separately qualified/leased; late completion
never reinstalls a dead decision.

The host must bind exactly the ticket that produced the native attempt.
The AP029 portable adapter contract requires monotonically ordered admission
IDs in allocation order (native Feedback already allocates increasing IDs);
execution and terminal responses can arrive out of order. A future async
adapter must preserve that ordering when binding or translate to fresh
portable admission ordinals, keeping the original token for receipt matching.
All IDs and clocks are local to one organization lifetime. A reset must replace
the entire lifetime and drop old callbacks; do not rehydrate an arbitrary
old ID into a new lifetime. Terminal receipt proof is host-provided.

## Autonomy / feedback

A TaskContract carries its task identity, parent demand revision, actor,
objective and deadline. Action/method/goal choices are explicit allowed sets,
not a universal action whitelist. The resource ceiling applies cumulatively
to the assignment, not once per action. Local risk is host-projected.
Check current task, current demand, live host scope, task deadline and all
five dimensions before acting. L3 is not given a mutable organization or
other actor leases.

A fallback candidate is only a recommendation for L2 to validate and reserve,
never a second active assignment or guaranteed native action. For missing,
dead, consumed or hand-controlled subjects, do not issue a fallback order.
For unconfirmed outcome, report blocked unless that outcome's own authorized
alternative exists. Standard guard/safe wait is a legitimate default duty.
Fallback eligibility must include native legality, scope, actual risk and
other task reservations.

AssistanceRequest names a capability/quantity, source task, reason,
cost forecast and needed-by time, not an actor to seize. L2 acts directly
when delegated and resources are available. Temporary unresolved work can be
reported/deferred in policy; strategic trade-offs or unknown authority go to
L1; new player authorization goes to the player. Existing unrelated
commitments keep running. Detailed capability and policy evaluation is later.

## Already connected to Vera20K in AP029

- `assist/plan.rs` re-exports the portable Budget. Existing build, mobile
  composition, native debt and reserve call sites continue through that value.
- `assist/tasks.rs` uses portable TaskIds and EndReason, with unchanged
  native per-actor job map, proposal rollback, yard conversion evidence and
  target index. It owns one bounded ring (2,048 events/brain) of committed
  assignments, replacements, explicit local adjustments, retirements and
  rejected provisional changes. Uncommitted orders are not active history.
  No per-frame native position/event history and no new command issuer.
- `assist/tracked.rs` distinguishes scope transfer from safety abort in
  terminal history. Scope changes retire the same existing owners.
- `assist/task_receipt.rs` exports `ap029_commitment` JSON records with
  sequences when existing `AUTOPLAY_P1_TASK_RECEIPT=1` is enabled; the older
  `ap020_task_receipt` schema is unchanged. The sample exports a suffix
  periodically (600 ticks) and explicit history gap events. A terminated run
  may lack its final unsampled suffix. The ring's memory does not vanish
  because trace logging is off.
- `tools/skylyn_review/audit_ap029_commitments.py` checks observed predecessor
  identities, duplicate active actors and gaps in exported lifecycle records;
  it does not infer profits, death or success from release, or prove a
  complete run.

Legacy native jobs have explicit `Origin::LegacyUnattributed`. AP029 does
not invent L1 decisions for existing policy or create a parallel production
controller. New Mandates/DemandBook/TaskContract are foundation interfaces,
not yet the authoritative live production/mission system. The existing
TaskLedger remains the only native specialist assignment owner. Standard
army, ferry and mine directors still own their existing AP028 contracts.
No changes to actual micro, oil prioritization, factory policy, or behavior
toggles were intended.

## Integration milestones after AP029 (one combined later test)

- AP030: local L0 rules/capability, time, risk, income/prerequisite tools;
  qualify evidence and candidate sets without a centralized thinker.
- AP031: L1 register explicit goals, including baseline economy, defense,
  reserves, asset advantages and player-scope changes. Derive thresholds,
  costs/deadlines and allowable substitutions; no L2 implicit mandates.
- AP032: migrate production through the demand book, connect exact proposal
  / admission / execution / delivery feedback, reconcile old liabilities and
  resource leases; one allocation authority; no legacy bypass for migrated
  behavior. The AP029 strict admission-order assumption is an adapter test.
- AP033: attach demand revision and autonomy contract to live L3 assignment,
  implement conditional fallbacks/assistance for engineers and scouts,
  reconcile miners, group delivery and L4 native control.
- AP034: integrated removal of redundant old owners/branches, audit player
  handoff and performance, validate whole candidate. AP028 branch is the
  behavior baseline. Version boundaries can move; not separate 120-game runs.

The remaining policy and orchestration work is intentional, not a claim that
AP029 alone resolves the reported oil/idle/spending behavior. The aim is an
integrated candidate after the milestones, as agreed.

## Checks

Rust tests are provided but not executed in the cloud: this environment has
no Cargo/rustc in PATH and the designer will compile locally. Use the project
build-lock runner:

```sh
python -m tools.cargo_run -- test -p vera20k-skylyn-core ap029
```

For engine integration use the repository's existing focused tests_sim_p_s
test invocation/filter with `ap029_history` and `ap029_ferry`; the feature
and cfg routing is unchanged from AP028. For the log auditor:

```sh
python -m unittest discover -s tools/skylyn_review -p 'test*.py'
python tools/skylyn_review/audit_ap029_commitments.py your-autoplay.log --out audit.json
```

No replay was simulated and no new win rate or speedup is claimed.
