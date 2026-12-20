# 11K — coordinated roster, identity and local command admission

Base: 85e48b4. Source implementation only. No manual test before 11R.
11R first measures performance; native play follows after reviewing results.

## Native owner path

New opt-in `vera20k-federation --mode playable` selects an experimental
finite, strict, unpaced **roster/identity diagnostic**, not an already playable
client. With a 2x2 test layout and `--computers 29`, region 0 requests one
human and 29 native AI; the other three request a native observer and 30 AI
each. Observer Houses are excluded from the competitive roster. Native
boot verifies the actual local observer and competitive House role/binding,
and fails rather than passing off a dummy local player as an AI. Observer
color priority is reserved; capacity counts only competitors in observer
regions. Native launch and early outcome behavior still need real validation.

The standalone `playable::prepare` returns a prepared run and a trusted
process-local client capability. All owners load on their own threads,
publish actual House bindings and initial lifecycle metadata, then start
only after the coordinator has been initialized. No client acknowledgment
gates simulation. Old serial, parallel, strict and joint experiments retain
their semantics, and no legacy wire packet has changed.

## Identity and lifecycle

Reuse the existing `identity::Directory` and GlobalId/NativeKey/epoch
contract; extend it with trusted unowned actor registration, native reverse
lookup and owner rebinding. The native observer and neutral/system actors
never become player command authorities. Same numeric local IDs in different
regions are distinct. New stored actors are assigned an ID, removal retires
it, capture preserves ID and increments epoch, in-place type changes preserve
identity while updating the type key. The record set includes stored actors
in limbo, not only entities currently visible in an operator viewport.
An actual deploy/undeploy implemented as destroy/new native actor is still
a retirement and birth, not a proven persistent transformation identity.
Explicit continuity receipts for such native replacement and ownership
transfer are 11L work; do not infer continuity by position or type.

An optional `region-authority` lifecycle TouchLog is enabled only in the
new owner path. The existing EntityStore insertion/removal/owner-change/
look-change hooks notify it. It is independent of render logs, not saved or
hashed, and compiled out of builds without the feature. After initial
registration, owners emit sorted changed IDs rather than scanning every
actor each frame. The existing TouchLog full-refresh fallback handles
heavy churn with explicit reconciliation. Capacity is 262,144 live global
records; exceeding it aborts instead of silently dropping actors.

The final owner at the 11J strict fence integrates staged metadata in
region and stable local-ID order before advancing the shared frame. No
native simulation or renderer work is performed in the global commit lock.
If commit validation fails the capability is invalidated, preventing
publication of a partially integrated directory. Actual frame/phase
dependencies among combat and movement still require 11L/11M.

## Commands

- One authenticated in-process human attachment, no reconnect or remote
  authentication yet. Client sequence begins at 1 and must be consecutive;
  duplicate/out-of-order requests are refused. Server assigns C+2 (C is
  committed watermark), so no request is appended to an already executing
  frame. Admission is serialized against metadata commit.
- A bounded batch (128) is revalidated against the committed directory at
  the assigned frame and dispatched by the home owner. No command supplied
  by a caller contains arbitrary native records, raw House IDs or intern
  indices. Owner revalidates native subjects, playfield cells and native
  engine admission; production type names are resolved locally.
- Semantic Move, Stop, Deploy, Attack, QueueProduction and
  PlaceReadyBuilding adapters use existing Engine/Command code. Remote move,
  remote attack, stale epoch and foreign actor commands are explicitly
  refused. Attack is still an in-process trusted diagnostic; a proper
  player-specific visibility/knowledge contract is required before exposing
  this endpoint to remote clients. Native admission is not a proof that
  the requested mission or production completed.
- Receipts are published only after commit. A slow reader cannot block:
  exhausting the bounded 4096 receipt buffer invalidates the capability
  (accepted game commands remain scheduled/executed). Detach does not stop
  simulation; no reconnect is offered yet.
- The finite CLI mode currently runs without a human script; public
  Prepared/Client API supports scheduling before/while running. It emits
  the existing CSV timings plus strict wait files and
  `playable-audit.csv` (committed frame, actor count, admitted/refused).
  Manifest scope is `strict_roster_identity`. Do not confuse it with
  equivalent unified gameplay or end-to-end client performance.

## Validation and limits

Source checks: 83 federation Python tests and 3 authority Python tests
passed; Git diff check passed. New Rust cases cover roster, owner capture,
death and rebirth, duplicate/tick admission, staged receipts, command
revalidation, incomplete commit and opt-in core journal removal/changes.
Cargo/rustc absent; new Rust tests, native observer launch, and player
production/attack/deploy behavior have not been compiled or exercised.
This round makes no claim of a completed 120-player playable match.

The 11J fail-closed behavior remains: a native regional match ending
before the requested global limit aborts and wakes peers. The server must
implement correct global defeat/lifecycle in 11N, not manufacture local
frames. There is no migration of ordinary entities, remote ownership
routing, cross-border attack, global economy, or real streamed native client
in 11K. Next 11L: traversable seam and multi-actor native transfer, including
explicit identity continuity, target routing and transaction integration
at the strict boundary. Preserve a single active native owner per actor.
