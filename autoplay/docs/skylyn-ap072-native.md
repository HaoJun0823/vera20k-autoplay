# AP072 — Native interaction baseline and runtime evidence

Parent: AP071 `e44d2b9`. AP022 `deba49c` is an ability reference, not a second
issuer. SkyLyn v2.0 is the design target; this candidate is **not** v2.0 conformance.

## Scope

The first implementation slice observes the existing runtime without changing
strategic selection, procurement, lease validity, safety policy, or native
admission. No new mission/ledger, no command path, no scheduler is introduced.
The existing capture predicates now expose their first failure in the same
short-circuit order. The old bool interface and AP071 diagnostic markers remain.

### Real interaction surface

| Contract | Existing native source | Current limit |
|---|---|---|
| Session / Identity | `control/observation.rs` house/tick, `sim/command_feedback.rs` AttemptId | Not a cross-session entity generation or restoration contract; audit one session per file. |
| Rule / Capability | `rules/ai_knowledge.rs::Knowledge::compile`, `control/knowledge_query.rs::Query` | Rule hash, typed queries, explicit work budget; no generic registration/negotiation/deadline protocol yet. |
| Observation | `control/observation.rs::Observation`; Board constructs scoped immutable observation | Live borrow, not independently owned async snapshot. Initial authored info and current facts must remain distinct. |
| Event / Change | Observation polling, native Feedback, task and stock receipts | Not a complete ordered world-event stream; unknown transitions remain unknown. |
| Authority | `control/board.rs::command_gate`, player authority, release scope, exact lease | Current generation and scope enforced; do not relax revision/lease checks for continuity. |
| Command / Effect | Outbox, Board admission, native dispatcher Feedback | Queued versus Applied versus observed effects; no guaranteed exactly-once or cancellation. Existing conversion correlation is limited to native witness. |
| Runtime | Brain::think, observation caches, assist/perf.rs | Synchronous on host; optional counters do not bound whole host tick. |
| External | `control/external.rs` schema and PolicySource | Reserved seam only; no transport or worker. |

Real path: Board scoped Observation -> Brain::think -> Outbox resolution +
tasking/safety filter -> Board gate -> native queue -> dispatcher -> feedback
drain -> current-authority policy callbacks. L0 queries are read-only. L2
procurement/lease ownership and current L3 Duty state are preserved unchanged.

## Evidence

- `ap072_host_profile`: actual house, tick, source rule hash, census honesty,
  domain flags, profiler state, native feedback and synchronous deployment.
  This is not a full rules/session identity nor a conformance claim.
- `ap072_duty_replace`: same-sync retired actor plus actual successor in Book;
  previous/next TaskId, Lease, DecisionRef, goal, threshold, deadline and
  retirement reason. The continuation candidate is the old AP034 condition,
  not proof that intent is unchanged or authority remains valid. A gap between
  assignments is only an adjacent historical pair, not a same-tick replacement.
- `ap072_capture_preflight`: actual predicate outcomes for final preflight
  failures; null = not evaluated. Existing detour-success paths are excluded.
- `ap072_capture_veto`: exact first failed capture predicate for native and
  proposed commands, actual path/exposure flags, task/lease/job before final
  safety mutation, disposition (proposal only, no exit, native/exposure).
  Replacement candidate is before request cooldown and is not native Stop.
  Native/exposure rows use the existing report throttle.
- `ap068_snapshot.actors[].idle_context`: observational context at sample time
  (proposed order, at field post, await review, duty with no observed motion,
  lease only, no duty). Not an exhaustive causal explanation of idle time.
- `ap072_native`: optional debug trace at the actual Board admission callback
  and feedback drain **before** filtering stale authority. Both share native
  AttemptId; actor/command are native projected values. A stale execution is
  factual history, never a permission to advance old policy. Unmatched rows
  may be truncation or bounded feedback. No join to TaskId is asserted just
  because actor and tick match. Native Applied is not task completion.

No extra route/target searches for the new evidence. Existing AP035 legacy
diagnostic calls remain unchanged. Profile and bounded census are reused; the
new native trace is opt-in to avoid serialization on every command. No clocks
affect decisions. Logs add overhead; compare both trace-disabled and enabled.

## Run / acceptance

For a research run of the same map, seed, rules, resources, visibility and
control configuration as AP071, enable the existing CPU meter:

```sh
AUTOPLAY_U13_PROFILE=1 AUTOPLAY_HONEST=1 RUST_LOG=info,skylyn_ap072_native=debug
```

Set these environment variables in the normal launcher/run environment; this
line is not itself a game launch command. Under Windows PowerShell set
`$env:AUTOPLAY_U13_PROFILE="1"`, `$env:AUTOPLAY_HONEST="1"`,
`$env:RUST_LOG="info,skylyn_ap072_native=debug"`.

```sh
python -m unittest discover -s tools/skylyn_review -p 'test_audit_ap072_runtime.py'
python tools/skylyn_review/audit_ap072_runtime.py --log ra2.log --house 0
python tools/skylyn_review/audit_ap071_deployment.py --log ra2.log --house 0
python tools/skylyn_review/audit_ap069_liveness.py --log ra2.log --house 0
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib capture
python -m tools.cargo_run -- test -p vera20k-skylyn-core
```

Use test filter/package appropriate to local workspace features if needed.
After compiling, compare AP071 and AP072 on identical conditions: native command
and effect traces, occupation/actual income, physical unit progress, production
continuity, and authority revocation. Use existing stable_u13_profile /
stable_u19_latency; separately measure Host tick tail latency and CPU/real
outcomes. No improvement claim until actual A/B data exists.

Legacy supplied AP071 log: 509 assigned, 472 retired, 381 adjacent same goal/same
decision identity with new revision, 84 goal changed, 3 new decision same goal;
453 same-tick replacements. Legacy log has no AP072 native/capture evidence;
this is a baseline, not an AP072 test run.

## Next gates

1. Build and run Rust regression tests and replay/native scenarios; collect
   AP072 new trace and compare actual effects to AP071.
2. Verify the capture path end-to-end; add effect attribution only when supported
   by real native witness (do not infer capture from ownership alone).
3. In AP073 separate long-lived organization Task identity from exact
   revocable decision/lease authorization. Do not merge solely by equal Goal.
4. Later migrate AP022 execution capabilities under L3/L4; do not re-enable the
   parallel legacy issuer. Async workers and generic L0 SDK remain separate
   work requiring timing and host-consistency evidence.
