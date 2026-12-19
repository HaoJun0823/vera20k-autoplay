# SkyLyn AP-023 — native strategic intervention and portable kernel

Status: implementation candidate, **not Rust-compiled or gameplay-validated in the development environment**.
Base: AP-022 commit `deba49cf56e331b8f012960c86539d642d02708f`,
tree `9f04698e520578830c650ac44d0461e107d6ed62`. No upstream rebase,
retail rules/assets, native command protocol, WASM ABI or game mechanics changes.

## Why this candidate is deliberately larger

The AP-022 120-game corpus had 96 wins, 21 losses and 3 simulation timeouts.
The supplied report recorded no AP-021-to-AP-022 win/loss flips; that comparison
was not independently rerun. 23/24 non-wins ended at a sampled zero yards;
eight losses retained at least 10,000 credits. Across runs, 697/915 core
protection episodes were at most 30 ticks. 43 cross-region opens/withdrawals
and no cross-operation deliveries exposed a lifecycle/procurement gap;
26 continuity support proposals and no backup-maker proposals. This is
descriptive evidence of bottlenecks, **not** proof of any causal effect.
A particularly difficult known seed (20345) is a diagnostic probe, not a
special case in strategy. No seed, map, faction or named retail unit is used
to tune the new policy.

## Behavior changes (enabled by default)

| Chain | AP-023 intervention | What establishes success |
| --- | --- | --- |
| Core survival | Separate actual current hostile contacts from recent friendly asset pressure. Maintain a 120-tick quiet window per exact owned asset; protect goals keyed by asset. | Native surviving owned asset and subsequent pressure-free observations; a lost pointer is not victory. |
| Redundancy | Vulnerable sole yard (below 90% HP) or mature screen (12 available fighters, 2 harvesters) enables a legal support building / actual backup MCV; existing native plot preflight, placement owner, and exact purchase receipt. | Exact bound product and native yard conversion, then observation of two functioning yards. |
| Capital allocation | One advisory discretionary lease, 900 ticks maximum and 450-tick global rest; real cost and two vehicle prices as operating floor. Priority: damaged sole yard 100, direct cross product 80, cross facility 70, ordinary continuity 60. Critical work always outranks. | Shared budget hold, actual queue request, matching admission/execution/product, placement for structure. No paid native queue cancelled. |
| Construction / income recovery | Rank direct yard (4), missing land producer (3), missing maker prerequisite (2), income (1). Use actual known catalog/own stocks; bounded two-engineer stock while recovering. Rank existing eligible engineers as well as purchases. | Actual engineering claim plus observed ownership, then native ability and income restoration. No hidden target or capture privilege. |
| Cross-region | Can survey inland as well as coastal visible hostile buildings; may use absent ordinary front instead of legacy push-gate string. Still require revealed whole eligible ground perimeter, adequate idle ground mass and sustained fresh positive evidence. Pause a batch on interruption, retain any admitted exact in-flight product until settled; never procure against stale target. Consider legal direct air/ship and compatible facility then product, not only shipyard savings. | Placement/product/hand-off identity separately, distinct delivered actors; log actual target assignment and ready engagement sample, not attributed damage or destruction. |
| Army utilization | Loan at most four eligible idle or already assigned ordinary defenders when safe; retain local screen of four actors at important base and measured local strength, invalidate on emergency/takeover. Existing ordinary planner chooses viable front, native trade and route checks still apply. | Existing planner owns orders, native observed mission and local screen; loan is not a successful attack. |

Parameters are first experiment settings, not established optimal thresholds.
The new shared optional wallet does not replace all economy policies; core
income/power/first factories retain first refusal. A held project has no
authority over production or player actors. If the lease stalls or the quote
becomes unavailable, the existing normal planner resumes. Native urgent
defense can preempt the reserve; proposal costs are counted by existing
budget/Outbox paths, not charged by the portable kernel.

## Five logical layers: concrete port seam

The existing engine dependency order remains. In SkyLyn logical responsibility
numbering L0 is shared read-only knowledge and L4 is native admission, not a superior
commander. Do not move native behavior across the boundary just to rename it.

| Responsibility | New portable implementation | Native integration / remaining dependency |
| --- | --- | --- |
| L0 observation/identity contracts | `crates/skylyn-core/src/contracts.rs`: typed tick, actor identity, generic catalog key & quote | Observation, RuleSet, visibility, ControlBoard, Scope, Outbox and typed receipts remain native. Host maps identities; no ABI assumed. |
| L4 admission and execution | none in new kernel | Existing `build`, `composition`, `expand`, `orders`, `advance/ordinary`, `siege_counter`, `naval` retain execution and precise native queries. |
| L2 coordination | `coordination.rs`: lease, deterministic review, exact distinct delivery and defender loan selector | `strategic_projects.rs`, `operations.rs`, normal ordinary owner adapt and settle receipts. Existing single wallet and single ordinary combat owner. |
| L1 strategy | `strategy.rs`: readiness, investment/continuity priorities, recovery capability ranking | Native adapters project rule-specific capabilities and quote options; objective selection still partly native. |
| L0 cognition | `cognition.rs`: recent positive pressure with expiry/revocation | `strategic_board.rs` extracts current legally observed pressure; cross topology, native site and route knowledge remain in native owners. |

```
native Observation + RuleSet
     | facts: ids / tick / capability / cost / validity
     v
portable skylyn-core (std only, no game or ABI dependencies)
     | quote / ranked recovery / loan / delivery progress
     v
native strategic adapters -> existing Budget / Outbox / ControlBoard
     | typed admission -> execution -> exact observed effect
     +-----------------------> next portable review
```

The portable crate exposes only deterministic state updates, no process env,
clock, filesystem, randomness, engine references, raw pointers or unsafe.
It is not an entire portable AutoPlay implementation. No WASM code is added
or tested. For a future WASM host, implement observation/capability, native
legality and exact receipt adapters first, then migrate further native strategy
chains with parity tests. Do not serialize native InternedId, Attempt or
object pointers as a promised cross-host ABI.

Legacy AP-022 behavior branches remain only at the experiment switch for
continuity and cross procurement; shared delivery math is now one owner.
After experiment, remove the losing path as an explicit smaller change.
Do not delete unmeasured specialist/compatibility code wholesale.

## Experiment

Set `AUTOPLAY_SKYLYN_AP023=0` for the same-binary reference policy and
`=1` for treatment; unset defaults to 1. This is a policy bundle, not
byte-identical AP-022. Some shared lifecycle internals have been refactored;
the real historical AP-022 binary provides a distinct descriptive reference.
Keep P3 switches, mod/rules, AI profile, jobs, binary and source fixed.
No switch changes during a process. Both AP-023 log streams must explicitly
identify AP-023 and their policy value; the runner rejects mixed/missing stamps.

1. Commit/apply the exact patch, check `git status --short`, run the portable
   tests and native candidate gate (see handover commands below).
2. Smoke: 24 fixed seeds in the dev suite for both arms. Verify all result
   receipts, opening, runtime, ownership, no scope violation; include losing
   logs. Do not select only observed AP-022 failure seeds as denominator.
3. Complete the 120 dev pairs. Treat a gain on previously chosen dev seeds
   as exploratory. Check objective activation *and* actual delivered effect;
   in particular monitor prior wins and per-map/faction distribution.
4. If stable, freeze candidate and run a prespecified subset of independent
   holdout or preferably full 982 holdout pairs. Do not tune from it before
   recording a result; new tuning gets a fresh evaluation set. The 24 smoke
   cases are contained in dev, not extra observations. Original benchmark
   1,102 total includes both dev and holdout.
5. Maintain full transition matrix including timeout/wallclock, exact
   discordant-pair test (win vs all normal non-wins), deterministic descriptive
   paired bootstrap interval and all exclusions. Do not interpret missing or
   errored runs as normal losses; report their number and investigate separately.
   A successful objective event is not itself evidence of win-rate improvement.

Local commands (PowerShell; set `$bin`, `$ra2`, `$jobs` to the actual
fresh binary, retail path and originally selected job count; examples use
the explicit original profile — if research uses vera, choose that for both):

```powershell
python -m tools.cargo_run -- test --locked -p vera20k-skylyn-core --lib
python -m tools.autoplay_candidate_check --require-clean --build-fast
$env:AUTOPLAY_SKYLYN_AP023 = "0"
python -m tools.autoplay_benchmark run --suite dev --stage smoke --binary $bin --ra2-dir $ra2 --jobs $jobs --ai-profile original --require-candidate AP-023 --label ap023-off --run-dir runs/ap023-off
$env:AUTOPLAY_SKYLYN_AP023 = "1"
python -m tools.autoplay_benchmark run --suite dev --stage smoke --binary $bin --ra2-dir $ra2 --jobs $jobs --ai-profile original --require-candidate AP-023 --label ap023-on --run-dir runs/ap023-on
# Resume both arms with the same labels/dirs, replacing --stage smoke with --stage dev.
python -m tools.autoplay_benchmark compare --suite dev --before runs/ap023-off --run-dir runs/ap023-on --skylyn-ap023-ab --output runs/ap023-pairs.csv --all-pairs-output runs/ap023-all-pairs.csv
```

Use distinct run directories with `--suite holdout` for held-out validation.
Record native gate receipt, run.json, results, all logs including failures,
pair CSV and all-pairs CSV. Compare task lifecycle separately by purpose.
`skylyn_project_attempt proposed=true` = proposal, `skylyn_project_receipt`
= facility queue execution, `skylyn_project_placed` = exact placement,
`skylyn_operation_delivery` = observed delivery, `skylyn_operation_engagement`
= sampled ready/assigned; `skylyn_recovery_capture_owned` = observed ownership
with engineering claim after a recovery request, not proof of downstream
yard/economy recovery. AP-022 and policy-missing metrics remain unknown rather
than fabricated zeros.

## Verification limitations

Python runner/gate unit tests and source/patch checks were run. This environment
has no rustc/cargo, so the eight portable and two new native Rust tests,
native build, architecture guards, performance and gameplay are pending local
validation. Existing native route/structure eligibility remains conservative:
custom prerequisite groups, unrevealed regions, and a fully portable carrier
assembly/transport chain are not implemented by AP-023. Legacy tactical transport
owners remain active. Cross air/sea facility estimates may still fail native
placement or sortie safety, and cash reserves may be too conservative/aggressive.
Do not infer win improvement, no regression, or WASM compatibility from static
checks. The first gameplay result may be negative; that remains useful.
