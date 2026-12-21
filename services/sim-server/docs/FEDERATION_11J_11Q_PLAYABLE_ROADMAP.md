# Federation 11J–11Q: from regional experiment to playable local dedicated server

Status: planned, supersedes the next-step order in the observer/native client
handoffs. Source baseline: `4250b12` (11I native client). This is a plan,
not a claim that the following gameplay systems are implemented.

## 1. Product goal and non-goals

One native VERA20k client launches or connects to one local authoritative
server, starts a 120-seat skirmish (one human + 119 AI), controls a real faction,
moves across the whole map, builds, fights, and reaches a global match outcome.
The server runs multiple persistent regional Simulation owners within a total
eight-logical-CPU affinity budget, shared with the client in the acceptance
test. The same server session model can later host remote clients.

The immediate deliverable is not a benchmark, recording tool, independent
regional matches, or complete persistent MMO. Do not request successive
manual performance or spectator tests. Preserve 11G measurements as a
control; use automated tests for each implementation batch, then one
consolidated real-machine build at **11R**: performance first, playable session only after the performance feedback is accepted. A build failure or
blocking correctness failure may require a targeted follow-up.

No general-purpose engine rewrite; no duplicate gameplay implementation in
the client; no changes to the default lockstep wire format or standard
skirmish behavior. Keep the existing standalone server and experimental
`federation-client` opt-in. Unlimited maps, 1024 players, remote authentication,
24-hour persistent recovery and dynamic redistribution of entire regions are
future work. Do not make them prerequisites of a playable 120-seat match.

## 2. What the current test established, and what it did not

11I loaded real server checkpoints in the native client. The user reported
that the picture looked stationary. The returned receipts contain 43 admitted
snapshots, ticks 30–1290, about 15.22 MB each (mean), with median restore
102.72 ms; the RA2 log ends in an orderly exit. Receipt admission does not
establish correct rendered movement. Region 0 alone was observed; no player
orders were possible. The diagnostic deliberately bypassed the ordinary
client tick and restored a complete regional snapshot every 30 frames.

Keep the diagnostic path as an opt-in developer tool. Do not spend an
implementation round making checkpoint playback smoother. It is not the
runtime transport. Do not interpret the receipts as gameplay verification.

The existing host (`host.rs`, `engine.rs`) already owns a real SimRuntime per
OS thread and drives ordinary simulation frames. `joint.rs` contains one
seeded actor, fenced migration and trusted ingress; identity, topology,
border and economy projections exist. They do not provide a global frame
clock, general unit lifecycle, a 119-AI shared world, or a unified playable
client. In particular the benchmark roster is four local seats plus 116 AI,
not one human plus 119 AI. Existing blocking single-command diagnostic calls
and local natural-match endings cannot be carried into the playable path.

The cutter supports a restricted synthetic, flat-map profile with regional
guards; its allocation topology is not a continuous traversal topology.
Treat terrain seams and routing as explicit implementation work, not a
feature already solved by coordinate translation.

## 3. Permanent architecture

- **One server session:** owns logical time, match lifecycle, canonical
  player/House identity, admissible command stream and global event order.
  Global state is single-writer. Region owners retain full native simulation
  instances and regional gameplay execution; do not split every subsystem
  into jobs just to make it parallel.
- **One authority per entity/terrain cell:** one active regional writable
  state. Global entity identity is stable over ownership changes; local
  native IDs and type intern indices never cross the interface as global IDs.
  Read-only border proxies/halos cannot apply independent gameplay mutation.
- **Strict first:** coordinator schedules epoch/tick/phase-tagged inputs;
  owners advance concurrently; required boundary effects resolve in canonical
  order; publish global committed tick only after required owner receipts.
  Do not publish a partially committed frame. A local match end is not global
  defeat; correct regional lifecycle must be explicit rather than fabricating
  successful ticks. On owner failure stop/fail the session with the last
  valid watermark; release waiters on errors, cancellation and shutdown.
  No client acknowledgement may block the simulation clock.
- **No blanket locks:** persistent workers, bounded mailboxes, ownership,
  immutable input and committed views. A coordinator waits for actual
  simulation dependencies, not for every mutable access. No shared mutable
  Simulation across worker threads and no per-entity cross-owner mutexes.
  Initially four owners + three shared-pool workers + coordinator, configurable;
  eight hardware threads is an affinity constraint, not a promise of eight
  physical cores or that presentation needs no CPU time.
- **Client is a client:** never runs authoritative AI, economy, damage,
  mission or production logic. Reuse the native renderer, assets, command
  UI, selection and camera. Transport starts on loopback, versioned separately
  from the legacy protocol. World manifest/layout and static terrain once;
  bounded, sequenced, per-interest view keyframes/deltas and reliable commands
  thereafter. No full GameSnapshot per display refresh. Drop stale display
  samples when necessary, never accepted game commands or simulation frames.
  Resync a view on missing baseline. Static content hashes and capability
  negotiation are mandatory; invalid payloads fail closed.
- **Rendering time is not simulation time:** presentation interpolates
  authoritative transforms at a bounded display buffer, drives cosmetic
  animation locally, consumes one-shot event IDs once, and does not predict
  authoritative combat. Reconcile region handoffs with the same global ID.
  Only use information authorized by player fog; unrestricted observer views
  stay separate. Client does not own global simulation state or player ledger.

## 4. Implementation batches

Rounds are commit-sized milestone groups, not day estimates. Complex stages
may need multiple subcommits; do not fake a completed feature to keep the
numbering. Each round closes its own correctness tests before the next depends
on it. Interface changes, not an externally visible new mode, may be landed
early within this experimental branch.

### 11J — global frame scheduler and lifecycle foundation (high)

New focused scheduler module in sim-server with global frame/phase,
owner registration, bounded command batches, reports, commit watermark,
failure and cancellation handling. Integrate opt-in coordinated driver with
`host.rs`, `engine.rs` and `federation.rs`/joint launch without perturbing existing
unsynchronized benchmarks. Move publication to a verified global commit;
separate local step-complete from committed. Use strict lead 0. A simple
end-of-frame protocol is sufficient for independent owners, not for all
future boundary interactions: design a bounded deterministic phase interface
now and add phase fences where 11L–M require them. Avoid nested pool waits.
Replace local match-end behavior on the optional path with explicit
session-owned lifecycle handling, or fail closed until supported.

Gate: synthetic fast/slow owners, contiguous committed prefix, canonical
input order, no client-dependent wait, failure and stop while peers wait,
local premature-end rejection, default-mode regression. Record timing
counters but no manual performance benchmark. If the native runtime cannot
safely keep an empty/defeated region advancing, block playable launch until
its minimal lifecycle hook is implemented.

### 11K — canonical roster, entity lifecycle and playable command ingress (high)

Extend `identity.rs`, `live.rs`, `economy_view.rs`, existing native owner
bindings and command adapter. Assign one global human and 119 actual AI
(home 29 AI in first region and 30 each elsewhere); foreign Houses do not
count as competitors, independently run AI or create another wallet.
Stable IDs for born, existing, deployed, transformed, dead and transferred
actors; native owner-generated lifecycle receipts, tombstones/epochs and
bounded incremental indexes rather than scanning every world each frame.
Authenticate local session; command sequence, assigned tick, duplicate
handling, ownership check at execution and explicit accept/reject receipt.
Use existing command encoders for representative move, attack, stop, deploy,
production and construction orders; inventory unsupported variants explicitly.
Define the versioned command/view envelope so client work can target it.

Gate: global roster uniqueness, lifecycle identity, command ordering,
reject stale/foreign/duplicate commands, valid human build/move orders in
home region, idle or disconnected client never holds simulation. No
single blocking coordinator call per mouse command; adapt joint diagnostic
rather than using its 120-second call path as the gameplay API.

### 11L — continuous terrain and multi-actor ownership transfer (very high)

Retain `topology.rs`, `migration.rs`, `migration_transport.rs` concepts.
Extend cutter/manifest and pathing adapters with real traversable seams,
crossing reservation, global-to-native coordinate and subcell round-trips,
boundary occupancy and deterministic arbitration. Support a group traversing
multiple regions and automatic AI transfers, not only a seeded healthy tank.
Expand transfer payload and lifecycle contracts for movement mission, health,
veterancy, direction, ammo/status and relevant references; resolve unsupported
actor categories explicitly and keep the match from silently deleting or
duplicating them. Preserve one active owner before/during/after handoff.
Reservations and activation happen at a defined logical phase; no half-transfer
visible at global commit. Native route remains responsible for local paths.
Plan coarse inter-region routing, including blocked exits and reroutes.
Buildings crossing ownership edges require a canonical anchor and footprint
reservation or an explicitly limited first-playable map profile.

Gate: repeated crossing in both directions, 2+ simultaneous/conflicting
transfers, blocked seam, cancellation, destruction near crossing, stale
commands, AI and human routes; stable identity and orders; no artificial
dead strip on the supported test layout. No arbitrary teleports substituted
for normal movement. If movement needs a native hook, add narrow optional
hook, not a separate movement system.

### 11M — cross-region combat and boundary dependencies (very high)

Extend `border.rs` from sampled diagnostics to tick/phase-tagged gameplay
exchange for relevant local neighbors. Provide canonical read-only targets,
occupancy, teams and vision inputs; route weapon/projectile/area effects
to authoritative owners exactly once, with deterministic same-phase
resolution or documented semantics consistent with existing player-visible
rules. Define owner and lifecycle for flights, splash spanning seams, target
loss and shot-versus-transfer races. No remote unit used as a second living
combatant. Reuse native combat/damage logic wherever possible; a generic
replacement combat service would violate the maintenance goal.
Make any necessary narrow lifecycle/phase seams in the core explicit and
reviewable. If the full ordinary frame cannot expose a required dependency,
add a specific phase hook; do not permit a region to run ahead and hide
incorrect outcomes.

Gate: native same-side and cross-seam cases with equivalent scripted inputs,
mutual damage, blocked shots, group fights, death and transfer races,
deterministic event order despite artificial thread skew. Include a
cross-border AI attack chain. Initial supported unit/rule set must suffice
for the chosen playable skirmish; no silent effect loss.

### 11N — global gameplay rules and complete 120-seat skirmish (very high)

Use a central player ledger with one writer per player's economic truth,
ordered credit/debit/reservations and no cloned proxy spending. Keep local
resource gathering/production in region owners; bridge transactions,
alliances, ownership, fog/vision, trigger/event semantics, unit/building
counts and global win/defeat. Audit AI targeting/attack teams, rebuilding and
cross-region orders; AI factions cannot remain isolated matches. Expose
match result and final state once for the whole server. Fixture scope:
supported standard skirmish ruleset/map; campaign scripts, mod-specific
unsupported triggers and special unit mechanics require an explicit
compatibility list, not an unnoticed simulation fork.

Gate: 120 valid seats and one human; player can gather/spend/build/produce,
attack across seams, lose home but survive through other assets when rules
permit, and win/lose globally. Deterministic coordinated replay under
different scheduling perturbations, canonical state/effects rather than
unrelated monolithic hash comparison. Test global accounting, elimination,
fog leakage and failure paths. This is a functional server milestone.

### 11O — real native world client and streaming presentation (high–very high)

Replace use of checkpoint polling in the playable mode, preserving 11I as
diagnostic. Reuse the 11K envelope and 11L topology. New focused transport
and read-only presentation world; adapt `battle_view.rs` incrementally with
global identities, native asset keys, transforms, elevation, facing, animation,
health/selection, visibility, terrain changes, effects, player/sidebar data
and complete/partial semantics. Add global isometric camera transform,
viewport culling, consistent depth ordering and terrain composition over
seams using the existing native renderer. Do not merge independent local
frames into a fake authoritative world or rehydrate full SimRuntime every
render update. Add normal mouse selection, target cursor, groups, move/attack,
build queue and relevant sidebar controls from native input to command
adapter; no client mutation of authority. First baseline then deltas over
bounded loopback connection; local animation/interpolation and generation
tracking preserve visual continuity. Build the interface incrementally
during 11K–N but integrate and validate here.

Gate: viewport spans seam, moving actors visibly transition with unchanged
identity, selection/commands survive transfer; state streams in order,
despawn vs out-of-interest, baseline loss/resync, fog and slow-client
backpressure. No local sim tick, no whole checkpoint per display refresh.
No cosmetic success claimed from receipt logs alone.

### 11P — integrated local server launch; first playable candidate (high)

Add opt-in match launcher (initially one executable command or launcher
toggle; no need to redesign front end). One human +119 AI; original
content/map manifest, same 8 logical CPU affinity inherited by both
processes, optional connection of client only when server ready,
clean shutdown/cancellation/error reporting and retained diagnostics.
Keep normal single-player and multiplayer path untouched. Persist
configuration, command/replay metadata and bounded diagnostic logs, not
full crash-recovery persistence in v1. Automated smoke chain: spawn,
authenticate, simulate, submit command, receive committed delta,
disconnect and stop. All known blockers of first playable chain closed.

Prepare the first real-device package for 11R, but do not request a manual session at 11P. Provide a
cumulative patch/bundle, map fixture, one batch of builds through the project
runner, and a single launch command. After the 11R performance check is accepted, play normally: build base, gather,
form teams, pan across regions, move a group across a seam, fight AI,
continue to match outcome or at least sustained play. Record optionally;
logs automatically report global/local ticks, command receipts, ownership
and economy failures, frame costs/wait, stream age/backpressure and render
frame time. No manual benchmark matrix or independent observer tests.
A build error or clearly blocking gameplay issue justifies a focused fix.

### 11Q — optimize the critical path and prepare the 11R test package (high)

Use source-side and automated evidence before 11R, not the old independent-world throughput ratio as a target that can override rules. Real-device measurements and fixes follow in 11R.1. Separate CPU budget among server owners,
shared jobs, coordinator and client; improve P95/P99 and worst-frame waits.
Start with static work-aware region assignments, reusable buffers, eligible
shared-pool help, and prioritizing slow owners; park ahead/idle workers.
Prepare the 11R headless performance comparison against original 120-seat skirmish first; label any workload differences and do not treat headless results as evidence of playable equivalence. Then review results before asking for the native session. Performance
goal remains >=2x simulation throughput for a representative matched
scenario where the architecture permits it; gameplay responsiveness,
correctness and end-to-end frame times decide whether to keep the feature.
If a hotspot proves irreducibly serial, report it.

Only after the strict reference is correct, implement optional 1- and 2-frame
lead policies (11Q.1/11Q.2 or later). Safe lookahead/immutable work only,
global commit watermark unchanged, retain required phase dependencies and
fall back to strict when unsafe. No speculative mutable frame rollback in
this milestone. Load balancing should speed the slowest critical path, not
just artificially throttle the fastest worker. Dynamic region transfer,
adaptive lead and remote networking remain separately gated.

## 5. Milestone estimates and integration discipline

Seven major implementation batches to the first playable candidate
(11J–11P), plus one source-side correction/optimization batch (11Q).
11R is the consolidated user-run performance gate followed by a real native
client session only after review. Any real-device findings are handled at
11R.1 or later; no user-side build/test implied for 11Q. Allow approximately
2–4 extra focused batches if native cross-boundary lifecycle, phase
semantics, global rules or native rendering reveal deeper coupling. This is
a planning estimate, not an elapsed-time promise; full rule compatibility
or remote dedicated service could need substantially more. 11L–N and 11O
are the principal risk, not the barrier implementation.

Each batch = one coherent feature, focused automated tests, format/diff
checks and a Git commit (or subcommits). Compile/test Rust through the
project runner when toolchain is available; otherwise retain precise
unexecuted checks, consolidate the Windows build and never mark a source-only
review as passing Rust tests. No user testing requested before 11R unless
a missing build/runtime fact blocks safe continuation. Do not run CI or
Release workflows unless asked.

Use optional server/client adapters and narrowly bounded native hooks
rather than a parallel fork of the simulation. Preserve ordinary-mode
behavior as an explicit regression gate. Since the repo's rules allow
deterministic deferred phases and certain one-tick visibility shifts when
player-visible mechanics/lifecycle are preserved, use that flexibility only
with documented, tested semantics. We do not need exact legacy internal
execution order; we do need coherent deterministic game outcomes.

Stop/go gate: if supporting the first playable ruleset requires duplicating
large portions of AI, movement, combat or rendering, or rewriting Simulation
as a general parallel ECS, pause and narrow/reevaluate the integration
contract with upstream rather than accumulating an unmaintainable fork.
The point remains regional whole-Simulation parallelism with explicit
interfaces. Prefer original rule implementations and a strict single
authority per object. Keep build/runtime overhead opt-in.

Current checkpoint: 11J–11M.2 source increments (11M.2 partial combat milestone); see
[FEDERATION_11M1_NATIVE_IMPACTS.md](FEDERATION_11M1_NATIVE_IMPACTS.md).
11M pursuit and the narrow ordinary AP/HE ground splash relay use the same
strict ownership path, with explicit next-frame receipt/exclusion semantics.
[FEDERATION_11M2_PROJECTILE_OWNERSHIP.md](FEDERATION_11M2_PROJECTILE_OWNERSHIP.md)
adds owner-local projectile reference fencing and narrow foreign-terminal
impact routing without a second projectile. Direct cross-owner object-target
admission and continuous flight through receiving terrain are still open.
Do not mark 11M complete on the basis of terminal impact transport alone.
Full splash/credit/weapon compatibility is not yet established. AI contact is a limited FFA policy; general strategy,
global alliances/fog and player ledger remain 11N obligations. Do not
revisit full checkpoint rendering as the primary task.


11M Final source checkpoint:
[FEDERATION_11M_FINAL_COMBAT.md](FEDERATION_11M_FINAL_COMBAT.md).
The initial pursuit-based profile now includes stable reciprocal rendezvous,
target re-pursuit, and owner-routed stock tank native kill experience.
Proceed to 11N development for the 120-seat prototype. The original 11M
direct-fire/continuous-flight and native parity gate is explicitly still open;
the narrow scope is a development sequencing decision, not an acceptance pass.

11N source checkpoint:
[FEDERATION_11N_GLOBAL_PLAYERS.md](FEDERATION_11N_GLOBAL_PLAYERS.md).
Global home-wallet receipts, native cross-owner holdings/elimination,
sticky FFA result, bounded regional AI raid fallback and human owner-local
target visibility proof are connected to the existing frame commit. The
first playable profile still excludes foreign spending/building, dynamic
teams, general triggers, complete fog/sensor/seam presentation and full
native combat parity. Proceed with 11O presentation/transport development;
11N native compile, coordinated replay and representative gameplay gates
are not yet passed. Preserve the consolidated 11R test plan.

11O initial source checkpoint:
[FEDERATION_11O_LIVE_CLIENT.md](FEDERATION_11O_LIVE_CLIENT.md).
Versioned loopback capability, bounded committed player interest, delta
replica, native home-tile picture and simple tactical input are connected.
The original 11O gate remains partial: native global terrain/camera,
animated effects and full native command/sidebar/visibility integration
are the next 11O work before 11P launch integration. Rust compile/runtime
remain unverified; preserve 11R consolidated performance and gameplay gate.

11O closeout source batch: [FEDERATION_11O_COMPLETION.md](FEDERATION_11O_COMPLETION.md).
Global source-map bootstrap, cross-tile pose/selection, stock production
projection, visible overlays and bounded detached SHP samples are now
implemented in source. Move on to 11P integration; Rust compilation,
live seam/command smoke and actual cosmetic/performance acceptance remain
unverified. See the closeout for explicit limitations and launcher contract.

11P source closeout: [FEDERATION_11P_LOCAL_LAUNCH.md](FEDERATION_11P_LOCAL_LAUNCH.md).
Opt-in two-process launcher, exact map validation, shared eight-logical-CPU
mask, authenticated startup, strict common-frame shutdown, command journal,
wire/native GUI smoke drivers and diagnostic sampling are connected in source.
The Python subprocess/loopback regressions are not native-binary validation;
Rust compile, real smoke, parity and CPU performance remain acceptance gates.
Proceed to 11Q source-side correction/critical-path and consolidated 11R
package work; ordinary mode, strict commit semantics and native regional
Simulation ownership remain the reference. No user manual test at 11P.

11Q source checkpoint: [FEDERATION_11Q_PERFORMANCE.md](FEDERATION_11Q_PERFORMANCE.md).
Cached static crossing routes and halo geometry, reusable ledger scratch,
reduced staging/replica work, exact strict commit-interval timing and the
two-case 11R benchmark driver are integrated. 102 federation and 3 authority
Python regressions passed. Native compilation, smoke and performance are
unverified; the strict reference and existing shared-pool scheduling remain
intact. Dynamic balancing and frame lead are deferred pending real critical
path evidence. Next action: 11R consolidated native headless comparison
and review, then optional native play. Do not claim >=2x before evidence.
