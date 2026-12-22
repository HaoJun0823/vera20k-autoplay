# Native durable authority server — 12M

The opt-in `vera20k-native-server` owns the real tick-zero native
authority and its canonical region compute/ordered commit path. It supports
independent frame advance, bounded/continuous runs, trusted local command
reservations/cancellation, pause/resume/shutdown and a dedicated append-and-sync
journal with replay verification. This does not enable normal player saves
for authority lanes or a network protocol.

See [12M lifecycle and journal contract](../../docs/zh-CN/federation-12m-checkpoint.md)
for setup, recovery options, local stdin control, and validation limits.

For 12N evidence and matched correctness/pressure matrices, see
[12N native acceptance contract](../../docs/zh-CN/federation-12n-checkpoint.md).
See [12O.1 compile-gate repairs](../../docs/zh-CN/federation-12o1-checkpoint.md)
for production feature checks and focused Rust retests.
The evidence option is separate from ordinary usage, and diagnostic census
is separate from matched timing runs. No original-rules or performance
acceptance claim is made until the real 12O runs pass these gates.

---

# Experimental authority server — round 6b

This native, GPU-free target is intentionally separate from the normal game.
It owns a single ordinary offline-skirmish SimRuntime and progresses it without
client polling or frame-credit exchange. It does not start a second simulation,
listen on a socket or expose a complete presentation view. The optional
region-flight experiment leases disjoint authoritative projectile rows. All orders submitted through LocalClient are trusted in-process
intents; this is not an authenticated multiplayer ingress.

Build only the new target using the repository runner:

```sh
python -m tools.cargo_run -- build --profile fast -p vera20k-authority --bin vera20k-server
server=$(python -m tools.cargo_run --resolve vera20k-server --profile fast)
"$server" --ra2-dir /path/to/retail --map /path/to/120-player.map \
  --computers 119 --workers 6 --ticks 30 --passive-local
```

Use a map with sufficient starting slots and actual retail game data. The
loader checks map capacity and every requested computer seat; it does not
silently reduce the number. For the initial smoke use 30 committed frames,
then a larger bound only if desired. Set thread affinity independently to
the desired eight logical processors. The worker pool is the existing
process-wide pool, not eight per region.

`--paced` uses wall-clock pacing with no runaway catch-up. Without it the
bounded run advances as fast as possible. `--passive-local` is optional
and mirrors sim-bench's passive skirmish seat. The default keeps a normal
active local player. The CLI does not expose the local intent API yet.

The library also provides `AuthorityHost::spawn`; the caller must initialize
the shared worker pool before using it. `AuthorityHost::new` takes ownership
of the runtime and gives a LocalClient a bounded command queue, a nonblocking
diagnostic projection reader and an explicit stop request. A full input
queue returns Full; no client request or ACK is required. The server has
no callback into UI. At most 128 commands are accepted for examination per
frame; admission uses the current local seat and existing engine boundary.
Unadmitted payloads are counted, not treated as executed. Raw synchronized
records supplied by the caller are refused.

The projection is a **diagnostic summary only**, not a playable client
protocol. A busy reader causes a missed summary that the next committed
frame replaces. No full Simulation clone is produced. An unexpected
network/voice/movie suspension or frame error stops the run with an error
rather than publishing partial state. Normal uncommitted match-end stops
cleanly. The final report contains committed tick and counts, timing for
committed work (excluding pacing/hash at end), and final engine state hash.
The hash is diagnostic, not a durable checkpoint. No remote or save/load
API is implemented yet.

Focused tests (no retail assets required for the fake-driver host tests):

```sh
python -m tools.cargo_run -- test -p vera20k-authority --lib
```

Add `--region-flights` to enable the optional production Phase 4a experiment.
The 64x64-cell spatial jobs directly commit pure flights to disjoint mutable
projectile rows; terminal impacts and unsupported effects return to the
existing ordered authority path. Crossings rebind on the next flight phase.
The final `authority_region_flights` report counts batches, jobs, maximum
regions, pure commits, crossings and duplicate-ID fallbacks. These counts
show path coverage, not speedup. Legacy mode is the default, and no wire or
save layout is changed. Dense storage is still canonical; the region leases
are phase-local, not persistent shards or independent Simulation instances.
Building, infantry and vehicle ownership/occupancy are future milestones.
For focused regional combat tests use:

```sh
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib sim::combat::parallel_bullets
```

No simulation speedup or complete local-server integration is claimed.

### Resident actor component experiment

Add `--region-actors` independently of `--region-flights` to use 64x64
region-resident MissionCom pages for all actors. EntitySlots remain the
canonical identity directory; the dense mission column is replaced, not
mirrored. Phase 1 contiguous, admitted sleep counts can commit through
exclusive page jobs with a deterministic flush before world effects.
The existing large ground-pose batch uses spatial instead of dense-row
jobs. Occupancy and active building/Foot AI remain on their existing
authority paths. The new mode is disabled by default; this package enables the opt-in
region-authority Cargo feature, whereas ordinary default builds omit the
resident mission page variant and spatial ground-worker path. The final report
includes resident rows, migrations, sleep batches/jobs/visits and
ground batches/jobs/steps; these counters are not measurements of speedup.

### Certified idle building guard renewal (Round 4a)

`--region-buildings` implies `--region-actors`. Only a structure already
certified by the upstream idle-sleep predicate is eligible. At its exact
wake frame workers re-evaluate that predicate. If it is still fit, they
plan a cap renewal or the original fixed-delay, no-RNG StupidGuard mission
dispatch. The coordinator rejects invalidation, live sound, pending world
calls, damage, changed identity, power, voice, or bomb. The batch writes
the authoritative mission clocks to the resident pages; short runs use
the serial local kernel. All unadmitted buildings run the original visit.
Round 4b additionally admits a normal unarmed Guard after its body has
entered status 1. It excludes weapons factories, bunkers, garrisons,
storage animation, moving bodies and active effects. An empty repair or
reload facility may qualify only with empty radio slots and no pending
raise/lower artwork. All other original eligibility checks still apply.
Normal Rate jitter is drawn only *after* admission in the original Logic
slot's Scenario stream, by the existing shared rate helper. The worker
writes the resulting raw timer directly. A zero/negative/one-frame rate
commits the timer without issuing a sleep mark. Disabling the mode
invalidates outstanding certificates. Actual combat, repair service,
factory and production remain serial.

The `authority_region_buildings` line reports renewal and dispatch counts
and the number of multi-page batches with at least one renewal.
`rate_dispatches` counts the newly admitted random-rate handlers;
`rate_worker_dispatches` counts that subset submitted in multi-page batches.
These counters are not measured worker CPU time. Run a same-seed A/B with the previous flags
unchanged, adding only `--region-buildings` to B. Require equal committed
frames and hash before evaluating performance. Do not assume a speedup if
the counter is small. No wire or save format change.

### Region-local read planning (Round 5a)

Add `--region-planning` (implies `--region-actors`) to group existing
target scans, path waits and mission admission reads by the real resident
MissionCom page. Jobs are bounded at 128 Logic entries. Small batches
(fewer than 256 live actors) and single-region batches retain the original
schedule. The existing worker pool and route-search stage are reused.
Non-entities are preserved; all outputs are restored to original Logic
order before path restarts, wait registration and scan installation.
Actual combat effects and unsupported live turns still use the ordered
authority. This is not independent region simulation or a new network protocol.

The `authority_region_planning` line reports accumulated batches, region
visits, jobs, actor visits, answered scans and building scans. These are
submission/coverage counts, not proof of CPU parallelism or speedup. Grouping
and scatter/sort introduce overhead; leave the flag off unless evaluating it.

### Region-owned pure post-turn writes (Round 5b)

`--region-post` (implies `--region-actors`, independent of `--region-planning`)
stages pure Phase 3 infantry action/fear/firing-latch/facing and vehicle
facing/rotation-latch edits. The original ordered walk still records wake,
dirty and touch journals; jobs borrow disjoint real component rows grouped
by current post-movement cell region. All writes finish before any deferred
combat or world callbacks. Small batches and repeated resolved actor slots
use the original ordered path; jumpjet facing edits are not staged.
`authority_region_post` counts batches, multi-region worker submissions,
jobs and actual infantry/facing edits. This is coverage, not a speed claim.

### Fused regional motion/post commits (Round 6a)

`--region-fused` implies `--region-post` and `--region-actors`, but not
`--region-planning`. Reuses the same Phase 3 region row lease to apply
body animation, move-sound countdown, turret animation and ion-lift clearance
together with the pure infantry/facing writes. Only a frame with no
Start/Release sound edge, no planned jumpjet update, unique exact candidate
slots and sufficient edit density can fuse the whole motion/post boundary.
Otherwise motion and sound remain ordered; the eligible post-only batch can
still fuse its own turret/lift clocks and action edits. All global tail,
team, sound-loop and deferred fire work remains in the original order.
Fused write jobs hold at most 128 independent rows per region job; crowded
regions can supply multiple jobs to the same existing pool. No actor copies.
The multi-region threshold still requires more than one actual region.

`authority_region_fused` reports full and post-only batches/worker batches,
actual clock and mixed-row writes, accumulated distinct-per-batch regions/jobs,
largest job and reasons the full path was rejected (sound, jumpjet,
identity/density admission). No world event or RNG runs on these jobs.
Full fused work is timed inside FIRING; MOVEMENT/FIRING subphase numbers
are not directly comparable when this flag is toggled. Compare total frame work.

### Ordered terminal event mailboxes (Round 6b)

`--region-events` implies `--region-flights`. Terminal projectile messages
return from existing flight workers with their original Logic order and
prepared payload. The coordinator routes each to the destination impact-center
mailbox (same or different region from the start-of-flight projectile), or
the global mailbox for multiple centers, expiry and unknown/deferred turns.
A predicted center is **not** a damage footprint or local-write certificate.
The coordinator drains every mailbox in Logic order, using an order-index
join for dense message spans and a queue-head heap for sparse spans. The
existing live geometry, identity, lifecycle and prepared-state checks are
unchanged, and all damage and callbacks still run on the authority.
No persistent queue, new RNG, remote protocol or autonomous region tick.

`authority_region_events` reports queued route counts, mailbox depth and join
mode, plus removed, prepared-reuse, replan and deferred *attempts*, not
successful combat commits. Compare against the previous `--region-flights`
path; this routing experiment may add overhead and does not parallelize damage.


### Shared animation clock leases (Round 8b)

`--region-anims` is independent of all earlier region switches and defaults
off. It gives Phase 4b jobs exclusive mutable shared AnimClass rows grouped
by signed 64x64-cell regions, with at most 128 rows per job. Only the same
pure clock transitions admitted by the normal Phase 4b planner are applied
on the jobs. The original LogicVector order is restored for completion,
damage, spawning and any other callbacks. Sparse/small batches, local anim
IDs and repeated IDs use the original path before writing anything.
No ownership, occupancy, RNG, save layout or client protocol is changed.
The lease is phase-local, not a persistent shard or independent Simulation.

`authority_region_anims` reports eligible batches, job submissions, spatial
coverage, pure writes, no-ops, deferred/missing IDs and fallback counts.
`worker_batches` counts submissions, not measured thread overlap; for each
successful call, requests equal updates + noops + deferred + missing.
These counters are coverage evidence, not evidence of a speedup. The server
already separates suitable picture-only anims; those remain on their
existing path. This switch may offer only a small or negative net speedup.

Focused correctness test:

```sh
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority,tests-sim-a-b region_shared_animation_clocks_match_ordered_plans
```

For the 120-seat benchmark, build only once using the above build command.
Run the same existing server arguments (119 computers, 6 workers, 8 logical
processors of host affinity, seed, map and fixed tick count) twice, adding
only `--region-anims` in the second run. First check committed frame count
and final state hash equality, then compare work times and counters.


### Sparse active ground pose leases (Round 9a)

`--region-active` implies `--region-actors` and is disabled by default.
Previously the ground pose batch required at least 2048 candidates and at
least one quarter of all entity slots, then swept the dense actor columns.
The optional path sorts only staged live slot indices and uses monotonic
mutable slice splits to lease actual pose, facing, speed, path and locomotor
rows without scanning or allocating a dense edit column. It bounds each
64x64 region's jobs to 128 rows, even when a single region is crowded.
Notifications/wakes still run in the original issue order. No worker owns
the lifecycle, global occupancy or claim authority.

The lower admission threshold (128 local steps) is permitted only when the
whole movement commit contains no waits, ordered updates or unmark operations.
Deferred and not-admitted entries only queue outcomes during this pass.
Otherwise, the previous dense threshold is retained, and mixed sparse
passes keep their original inline commit. Large passes already using
deferred pose writes use the same barrier with the new sparse leases.

`authority_region_active` reports sparse lease batches, worker submissions,
rows, jobs, spatial regions, and cumulative full slot domain. The last
counter is the extent of the dense layout avoided, not measured CPU work.
The path does not schedule independent region ticks. It is not a server
protocol or a persistent full actor shard.

Focused store equivalence test (including a hot region and border crossings):

```sh
python -m tools.cargo_run -- test -p vera20k-sim-world --lib --features region-authority,tests-sim-world regional_sparse_active_poses_match_inline
```

For the next combined benchmark keep `--region-actors` in both A/B runs
and add only `--region-active` to B. Compare the committed frame count,
state hash and work times. Worker submissions do not establish actual
parallel overlap or speedup.

### Joint local infantry crossing leases (Round 9b)

`--region-joint-crossings` implies `--region-actors` and
`--region-occupancy`, and is disabled by default. Phase 2 already admits
callback-free infantry cell crossings using its existing movement planner.
For a contiguous run of at least 64 such same-region crossings over at
least two 64x64 regions, the coordinator validates every live generational
slot and rejects duplicate slots before handing out any mutable rows.
It issues the existing dirty/wake notifications in visit order, then
leases the real entity/core rows and matching ordered CellClass page to the
same region job. Each job removes the old list entry, applies the shared
actor crossing routine and inserts the new list entry in original page
order. The coordinator publishes the derived presence index and journals
at the barrier, with no intervening global reader. Raw reservations,
pathfinding, lifecycle, transition callbacks and cross-region moves remain
on the existing paths. Small runs, one-region runs and stale/duplicate
slots also use the original actor and list commits.

`authority_region_joint_crossings` counts admitted joint batches, worker
submissions, rows and jobs; these counters measure coverage, not speed.
This is not a persistent full-actor shard or an independent region tick.
A crowded single page cannot be divided without a finer conflict proof.

Focused live movement-commit equivalence test:

```sh
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority,tests-sim-movement regional_joint_walk_crossings_match_ordered_actor_and_cell_lists
```

In a 120-seat A/B test both runs should enable `--region-actors` and
`--region-occupancy`; B adds only `--region-joint-crossings`.
Check committed ticks, hash, timing and joint path counters.

### Joint fresh reservations and actor rows (Round 10a)

`--region-joint-claims` implies `--region-actors` and `--region-claims`,
and defaults off. The existing ordered claim run and raw-page conflict graph
are retained. A run of at least 64 eligible fresh claims may lease its
exclusive actor/core rows alongside the raw page leases. Only an accepted
raw transaction executes its actor-local edit, in the same component job.
The original fresh infantry head helper and track-start latch/path helpers
are shared with serial replay. The actor-side Ares last-plane latch is
updated without issuing a second raw write.

Eligible tracks have a fresh start with no batched route installation,
turn-completion verification, slope sample, cell-list crossing or old
reservation release. Fresh infantry heads without route installation are
also eligible. Any unsupported member sends the entire run through the
previous claim path; stale or duplicate actor slots also fall back before
mutating either store. If the raw dependency graph is one connected
component, the existing serial fallback applies without executing any actor
payload. Multi-cell and cross-region reservations are still atomic within
their original conflict component (not divided among page workers).

The coordinator publishes accepted actor dirty/wake journals and transient
vehicle claim ownership in original order after the barrier. Rejected
requests do not mutate actor fields or wake stamps and preserve deferred
order. This does not move cross-region actors, change occupancy-list
ownership or eliminate the phase barrier.

`authority_region_joint_claims` reports admitted joint batches, jobs,
requests and accepted actor rows. This is coverage, not measured speedup.

Focused movement test:
```sh
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features region-authority,tests-sim-movement regional_claim_run_replays_entities_in_order
```

For the next 120-seat A/B run enable both `--region-actors` and
`--region-claims` in A and B, adding only `--region-joint-claims` to B.

## Round 10B: common 120-seat benchmark

See [the matched A/B/C performance protocol](ROUND10B_BENCHMARK.md).
`--csv PATH` is optional, bounded and writes committed frame samples after the run.
