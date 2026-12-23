# Dedicated server — DS-A1 supervised native instance

**Experimental local prototype; not a multiplayer release.** The supervisor
owns a single match. The child owns the existing headless native Session and
all authoritative game mutations. No Federation code, alternate simulation
rules, default client changes, public game socket, lobby or rendering backend.

```
local administrator (JSONL stdin) -> long-lived host -> private worker (native sim)
                                             |         returned committed state
                                             +-> durable replay journal
                                             +-> bounded UDP sender -> observers
```

## Run

From repository root (with retail assets legally installed locally):

```sh
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- test -p vera20k-dedicated-server
python -m tools.cargo_run -- build --profile fast -p vera20k-dedicated-server
python -m tools.cargo_run --resolve vera20k-dedicated-server --profile fast
```

Launch the resolved executable:

```text
vera20k-dedicated-server --state-dir fresh-match --ra2-dir PATH --map Dustbowl.mmx --spectate --opponents 2 --max-ticks 1800 --watch-target 127.0.0.1:32020
```

Use a map with sufficient starting locations. With no admin input the worker
continues; with no observer the UDP sender never waits for a reply. State
directory must be new. A normal game ending or the optional tick cap leaves the
host in ended state, holding the final observation. No automatic next round.

Local stdin accepts JSONL:

- `{"cmd":"status"}`: host PID, worker PID, instance/generation, phase, tick,
  outstanding operation, saved frontier and observer counters.
- `{"cmd":"state"}`: last CLI observation for the local seat.
- `{"cmd":"pause"}`: stop scheduling additional batches. Wait for paused and
  operation_in_flight=false to establish the final pause frontier.
- `{"cmd":"save"}`: sync last confirmed replay prefix. Returns
  saved_replay_prefix and native_checkpoint=false.
- `{"cmd":"resume"}`: unpause. No wall-clock catch-up backlog.
- `{"cmd":"kill_worker"}`: explicit local fault injection (not a remote API).
- `{"cmd":"reset","state_dir":"new-match"}`: only in faulted state; new match
  identity and directory. Never deletes the previous match.
- `{"cmd":"stop"}`: stop child, sync confirmed prefix, exit host.
- Non-spectate mode accepts the existing CLI order JSON; no remote seats.

EOF is not a stop request. Admin output is diagnostic and bounded; it may be
dropped if the local reader stops consuming it. Default bind/target is
loopback. No public authentication or player-delivery protocol exists.

## Recovery contract

Restore the SAME launch manifest and exact executable via
`vera20k-dedicated-server --resume fresh-match`. Worker failure leaves the host
alive, flushes the confirmed journal, discards an uncertain in-flight
operation, recreates a child, and replays native operations. Each returned
native tick/frame/hash, accepted order frontier and terminal reason must match
the recorded prefix before publishing a new scene. An incomplete or divergent
prefix faults rather than fabricating state. The journal is exclusively locked,
bounded to 64 MiB / 100,000 operations. Fsync occurs at explicit save, child
failure, generation change, match end, stop and periodically (roughly 2 s).
Host/power loss does not guarantee unsynced records; torn tails are refused.
There is no memory dump after a dead process, and no exact native binary
checkpoint in this stage. Full replay cost grows with game length.

Consecutive child failures have backoff and a bounded restart budget
(default 3 retries). Deterministic replay divergence faults immediately.
Faulted status and diagnostics are retained in the old directory; worker stderr
should be captured by the operator. `--reset-on-failure` explicitly permits
one clean replacement match per host process after recovery exhaustion or
divergence, using a new ID/directory. Never use automatic reset for competitive
matches unless wanted. If reset fails or the replacement exhausts recovery,
remain faulted. A successful normal match never triggers reset.

## Observer transport

This is a **diagnostic** full-object read-only stream, not the final game
renderer or a fog-filtered player stream. Loopback only by default.
`--allow-lan-watch` opts in to a non-loopback target (including IPv4
broadcast); all receivers on that network may see hidden objects. Do NOT
expose it on an untrusted or competitive network.

UDP datagrams are at most 1,200 bytes. Header is 44 bytes in network byte
order: magic VDS1 (4 bytes); match ID, worker generation, picture sequence,
committed tick (four u64); zero-based chunk index, chunk count (two u16);
total JSON length (u32). Each self-contained picture (max 512 KiB) contains
schema, identity, phase, tick, and optional observer with map dimensions,
binary frame and living objects. Reassemble by identity; discard incomplete
or stale pictures; no acknowledgments, retransmission or client pacing.
Recovering/faulted heartbeat publishes no scene until the replay is verified.
Default batch 9 ticks, nominal 45 TPS; when overloaded actual TPS may be lower.
Sender has a bounded one-frame queue, nonblocking socket and drop counters.
Projection/serialization still has CPU cost; no large-battle performance claim.

## Verify before promotion

```sh
python services/dedicated-server/tools/smoke.py --server PATH_TO_EXE --ra2-dir RETAIL_PATH --output FRESH_EVIDENCE_DIR
```

The short real-native smoke checks AI-vs-AI progression, actual reassembled
UDP, pause, explicit save, kill/replay under same host PID, new worker and
generation, resume, end/hold, new host reopen, and equality of final native
signature with an uninterrupted same-seed control. Keep all logs. Its 180-tick
limit is a small test, not a match-length performance benchmark.

Next gates: compile and smoke on the real engine; bounded repeated-failure
and divergence validation; exact checkpoint design and save/load equivalence;
render-only spectator proof; authenticated authoritative client command/seat
protocol, initial view/reconnect and fog-filtered player snapshots. These are
not implemented by DS-A1. Native game rules and existing lockstep stay intact.

## DS-B1: private authoritative checkpoint candidate (experimental)

The regular stock player-load path deliberately reinitializes Scenario RNG,
planning and several runtime timers. A crash recovery point must not do that.
DS-B1 uses a distinct local-only current-build binary envelope (VDSCHK01)
with the native serialized world, manager stores, explicitly retained map
continuation, Main RNG (normally skipped), and owner-hash evidence. It reuses
the engine's detached restore and authority rebuild, supplying an explicit
retention policy without changing stock game rules or normal player saves.

While in a fully settled PAUSED state after a committed live tick batch
(no pending admitted order at that boundary), send `{"cmd":"checkpoint"}`.
It first syncs the replay journal. The worker writes and syncs a fresh
`checkpoint-*.bin` file in the match directory, then the host checks its size,
SHA-256 and journal frontier and commits a corresponding JSON receipt.
The event `checkpoint_candidate_saved` identifies the receipt. A failed or
interrupted capture may leave an orphan file; a binary without a valid
receipt is not admitted. Maximum candidate size is 256 MiB. Do not use the
format as a public input parser; only local trusted same-build artifacts.

Stop the host before using the offline verifier (it owns an exclusive journal
lock):

```text
vera20k-dedicated-server --verify-checkpoint STATE_DIR RECEIPT_BASENAME.json
```

The verifier constructs a new native launch, compares its initial native
signature, checks manifest/executable/content identities and binary digest,
then loads the detached checkpoint. It rejects a mismatch in native
tick/frame/hash, individual hash owners or any of the three logical RNG
cursors. It then executes the existing confirmed journal tail and checks
every signature. It reports prefix steps skipped, tail steps verified and
separate load/tail times. A zero-length tail is not continuation evidence.

Run one bounded real-native experiment:

```sh
python services/dedicated-server/tools/checkpoint_smoke.py --server PATH_TO_EXE --ra2-dir RETAIL_PATH --output FRESH_EVIDENCE_DIR
```

This produces two paused captures from the same uninterrupted worker, then
loads the EARLIER checkpoint in a new process and replays only its suffix.
Its final native signature AND all three RNG cursors must equal the LATER
capture. It also checks a cold load at the later capture and, where hardlinks
are available, corrupt-digest rejection. This is initial short-path evidence,
not proof for all maps, mods, mechanics or long matches.

**Admission policy:** even a saved candidate is tagged
`recovery_eligible:false`. Capture or cold admission alone does not establish
continuation. A failed hash-owner check is valuable evidence of an authority
not yet captured; do not suppress it, reseed RNGs or change normal gameplay
to force a pass. DS-B2 below adds an opt-in recovery trial, requiring an
independently recorded, nonempty native/RNG-witnessed suffix.


## DS-B2: opt-in automatic checkpoints and verified recovery

Example local AI match:

```text
vera20k-dedicated-server --state-dir new-match --ra2-dir RETAIL --map Dustbowl.mmx --spectate --opponents 2 --checkpoint-every-ticks 2700 --checkpoint-retain 4
```

- `--checkpoint-every-ticks N` (0/off by default, 9..1000000 otherwise)
  schedules a candidate on a settled committed tick boundary without changing
  admin pause state. It implies `--checkpoint-recovery`. No additional
  simulation batch runs while the worker serializes/syncs the checkpoint;
  this can stall the game clock briefly. It does NOT create a second active
  simulation nor make snapshot CPU/disk cost free. A failed attempt waits
  until the next interval, rather than looping immediately.
- `--checkpoint-recovery` by itself records canonical logical Scenario,
  Main and MapGen RNG digests on every acknowledged tick/order, and enables
  recovery trials from committed reference records. It can be specified with
  `--resume`; pass it again on reopen to keep RNG witnesses/automatic trials
  enabled. Without it, default recovery still uses full replay and verifies
  any RNG receipts already stored.
- The host syncs the binary and JSON receipt, checks the confirmed frontier
  and RNG digest, then appends and syncs a checkpoint reference with the
  receipt digest. Only a reference in this journal may be tried. Candidates
  without at least one subsequent real committed tick or with missing RNG
  witnesses anywhere in the suffix are not chosen. Prefer the latest
  suitable checkpoint; completed/ended state still preserves its final frame.
- After child failure or host reopen, start a fresh normal native loader and
  verify its original Ready identity. A single opt-in trial restores the
  selected checkpoint in that child, verifies the checkpoint identity, native
  owner hashes and RNGs and then executes ONLY recorded suffix operations.
  Every suffix state and RNG digest must agree. No view is published while
  recovery is in progress. `last_recovery.mode=checkpoint_tail` is reported
  only after all suffix checks pass; it reports skipped prefix, verified tail,
  and elapsed time. If the trial fails, times out or the child dies, reject
  that receipt durably, kill the trial child, and start a different child
  for original-world replay. No recursive checkpoint retries inside this
  recovery episode. If full replay also fails, existing bounded retry/fault
  policy applies; optional clean reset still creates a new match.
- `--checkpoint-retain N` (2..16; default 4) in periodic mode rotates old
  acknowledged binary candidates after a new durable reference. It leaves
  JSON receipts and all operation logs intact, and does not intentionally
  remove quarantined or orphan binaries. Manual-only checkpoint mode does not
  prune. Capture failures/orphans and suspicious files require operator
  inspection; retention is not a hard total storage quota.

### Journal segments and durability

`journal.jsonl` remains the first segment and lifetime exclusive lock.
The host rotates at 4096 confirmed operations per segment by default
(`--journal-segment-steps 4..100000` overrides), or approximately 8 MiB.
It creates and syncs an empty successor and directory (on Unix), writes
and syncs a seal with the next segment ID, global step count and native
frontier, then switches to the successor. Files have contiguous names
`journal-00000001.jsonl`, etc. Open refuses a gap, an extra nonempty
unsealed successor, a sealed segment without its successor, malformed/torn
records or records after a seal. One final empty, unsealed successor left
by an interrupted rotation can be reused. A server can still replay the
complete retained history across these segments.

Rotation is NOT destructive compaction. This implementation retains all
confirmed history on disk and in memory for fallback/forensics, capped at
512 MiB and 1,000,000 operations (each segment capped at 64 MiB). When the
total limit is reached it fails closed instead of pretending to provide
unlimited persistence. Exact power-loss behavior, particularly filesystem
directory durability on Windows, requires platform validation. An old
executable cannot reopen a new build's state directory.

### End-to-end proof

```sh
python services/dedicated-server/tools/recovery_smoke.py --server PATH_TO_EXE --ra2-dir RETAIL_PATH --output FRESH_EVIDENCE_DIR
```

Use the same compiled binary for A1, B1 and B2 short smoke scripts. B2 proves
periodic checkpoint capture, retention, segment rotation, actual child
death, same-host verified suffix recovery, cold host reopen across segments,
deliberate digest mismatch and durable quarantine with new-child full replay,
then terminal native/RNG equality versus uninterrupted control. It checks
actual UDP publication after successful recovery. Deliberately corrupted
test binary and the original copy are retained in the disposable test
directory. Do not use this script against an existing match.

All real-native checks must pass before enabling DS-B2 for actual matches.
No 20,000-unit or complex-Mod claim, no remote player authority/GUI, no
production throughput guarantee and no unlimited log capacity is implied.

## DS-C4: live cell overlay projection

The optional native watcher now requires a regenerated schema-2
`--watch-background` PNG/metadata pair. The frozen native MapPicture omits
cell overlay bodies and their shadows (and overlay sparkle effects); the
existing ordinary MapPicture and checkpoint witness paths are unchanged.
Static terrain/TMP, authored terrain objects and smudges remain in the PNG.

The server publishes the bounded complete current overlay layer alongside
actor and effect projections, not the private simulation checkpoint. Resource
density/display identity, wall/crate bodies and high-/low-bridge overlay
identities and frames are read from the live cell grid, with current terrain
anchors. Resource and bridge raw-state fingerprints support diagnostics.
A separate art catalog prevents overlay types from using actor catalog slots.
A cache keyed by overlay and terrain write counters avoids rescanning unchanged
cells; server checkpoint restore explicitly invalidates it. Every accepted
baseline replaces the entire overlay layer, including empty state.

The viewer requires a C4 server and matching locally installed retail assets
for actual art. It reuses the GPU batch and bounded local sprite cache;
no local Simulation, input, checkpoint or asset transfer is needed.
Missing/deferred/clipped sprites and omitted rows are counted. A baseline
can carry at most 4096 overlay rows; VDS1 still caps the entire frame at
512 KiB. An oversized whole picture is dropped by the existing sender.
Neither limit is a claim about 20,000-unit scale.

The short `tools/live_watch_smoke.py` gate now requires two same-generation
GPU witnesses with resource art, later live effect art, a changed authoritative
resource fingerprint and a changed visible resource submission fingerprint,
and continued worker progression despite deliberate UDP loss. Bridge changes
are reported when observed but are not forced by this stock smoke. This is not
proof of exact harvesting behavior, high-bridge underpass occlusion, dynamic
TMP terrain replacement, destroyed terrain objects, native shadows/lighting,
shroud, or player joining. Those remain presentation/transport work.

## DS-C5: native TMP ground and map-revision reuse

Regenerate the watch PNG/metadata with the same `--watch-background` helper.
Schema 3 embeds a compact source-derived immutable ground template, extracted
by the same GPU-free map projection as the worker. Its structural SHA-256
binds cell positions, tile/subtile and level; process-local cosmetic TMP
variant differences do not invalidate the local base. The server projects the
native tactical tile/variant/height for changed cells and publishes the
complete replacement set relative to this base, including empty replacement.
Native saved terrain mutations and initial differences are tracked and a
periodic full audit also covers otherwise unrecorded changes. A mismatching
template, missing cell, or incomplete ground patch is refused, not painted
over the old PNG. The watcher requires `--ra2-dir` for actual native art.

The live watcher builds an independent presentation-only TerrainDrawGrid
and native TMP tile atlas (including Z-depth); uses map-authored normal
lighting/tint at current levels; and draws the ground directly. The static
PNG is kept only for waiting/recovery display and view geometry. Stock live
terrain objects/spawners and flat smudge origins have independent local SHP
art and are replaced rather than baked. Partial/uneven smudges, Phobos shape
branches, dynamic lights/shadows, and cross-unit native Z/A-buffer ordering
are still limited. An observed changed TMP state is separate from a visual
bridge destruction/repair proof.

VDS1 adds a generation-scoped map revision covering ground, overlays and
scenery. On change or every fifth picture the sender includes a complete
map keyframe; otherwise the actor/effect picture carries only its revision.
The receiver publishes a reference only after a matching validated complete
keyframe. Losing a keyframe skips dependent pictures, not game ticks;
periodic keyframes recover without ACKs. No stale map layer can be mixed into
a newer revision. Packet, instance and generation validation otherwise stay
the same. Ground patch limit 4096, scenery limit 2048; prior overlay limit
4096 and whole-VDS1 limit 512 KiB remain. Animated scenery changes may cause
extra keyframes. This is a diagnostic bounded reference scheme, not an
independently chunked production map/actor transport and not bandwidth/TPS
evidence on a large battle. Worker projection and private IPC still emit
complete current layers.

The C5 live gate checks native TMP/Z draw, complete ground identity, actual
GPU readback and the earlier resource/effect/UDP loss witnesses in a single
bounded stock game. It reports changed ground patch fingerprints and map
keyframe/reference counts/bytes. A stock match need not deform any TMP; do
not label a static native ground witness as successful terrain destruction.

## DS-C6: paged observer transport (private prototype)

VDS2 is a new wire version, not an interoperable VDS1 publisher. Pair the
server with the C6 watcher; the watcher retains legacy VDS1 decoding for
existing fixtures. Schema-3 local immutable ground/art metadata is unchanged.

A compressed scene manifest (`VDS2`) defines the native tick, generation,
phase, catalogs, map revision and ordered SHA-256 page references. Separate
map (`VDM2`) and actor/effect (`VDA2`) messages use the same 44-byte identity
header and independently bounded 1200-byte UDP datagrams. Ground and overlay
rows are grouped into 32x32 map regions and up to 64 rows per page, then
restored to native row-major order. Actor/effect/scenery arrays use stable
source-order pages of up to 64 rows. An unchanged map page can serve a later
manifest by exact content identity, within the same instance and worker
generation; changed, emptied or removed rows never implicitly persist.
No ACK, client command, asset download or simulation barrier exists.

The receiver may retain valid independent pages across scene loss or
reordering; it publishes only when the current manifest's complete arrays
are reconstructed and the existing typed baseline/map validation succeeds.
Periodic full map page repeats (every five successful publication sequences,
or on first successful publication) support late joins and lost map pages.
An unlucky join may wait more than five seconds: this is not a guaranteed
delivery protocol. The immutable map base stays local as in C5. Map metadata
and actor art/effect catalogs remain in each manifest.

Bounds: 1 MiB compressed/inflated manifest, 64 KiB compressed/inflated page,
8 MiB reconstructed scene accounting, 8192 references per manifest, 16
incomplete messages, two separate 16 MiB raw page caches with 16384-entry
caps. These are wire-data bounds, not total heap-size guarantees. Actor cap
20,000, map projection caps from C5, and private worker IPC cap 8 MiB remain.
The sender has one pending picture and one in flight, a 3 MiB on-wire
picture budget, approximate 4 MiB/s paced UDP and a 900 ms publication
deadline; overload abandons a picture rather than blocking the host.
UDP/IP overhead is not included in byte counters. This is a local diagnostic
budget, not a public QoS guarantee. The desktop receiver drains the socket
and reconstructs scenes on its own thread, handing the latest committed
picture to the GPU loop through a single replaceable inbox.

Host status `observer_transport` reports map and actor page sends, skipped
map pages, bytes actually sent, raw serialization input, summed/max encode,
send and host publication time, queue drops and budget drops. GPU witness
JSON reports page/manifest bytes received, referenced cached pages, missing
scenes, maximum ingress and render times, and overwritten viewer pictures.
C5 map revision counts still reflect committed map identity changes/reuse;
legacy C5 keyframe/reference byte fields are zero on VDS2. Use the paged
metrics instead. A missed whole manifest is not counted as a missing
assembled scene. Measurements are diagnostic, not TPS measurements.

Limitations: all actor pages are still published each picture, worker capture
and IPC still copy full views, the map/actor page cache does not provide
reliable delivery under persistent loss, and large/crowded maps may hit
unchanged projection/IPC/art caps. There is no per-player interest filtering,
binary actor delta, fog, auth, command session, reconnect seat, or full
Tactical parity. At elevated loss a complete actor scene can still be rare.
Do not claim 20,000-unit real-time performance based on transport fixtures.
The next gate is one bounded actual service+watcher match and recovery
smoke, then the small playable authoritative client vertical slice.

## DS-D1: private reliable view and first active-seat development client

The DS-C6 Windows relay witness repeatedly lost one fragment of a specific
1157-byte compressed overlay page. That is a reported symptom, not a proven
root cause. The VDS3 sender recursively subdivides ordinary page rows toward
a 1000-byte compressed target and distributes fragments evenly (1157 bytes
becomes 579 + 578, rather than 1156 + 1). The Rust receiver and Python
witness accept VDS2 and VDS3; old VDS2-only clients cannot decode VDS3 sends.
The same exact digest, generation, typed state and ground checks remain.
Report actual sent/received fragments per lane; do not infer a recovered
live scene from a passing offline decoder.

For first playable development, a separate opt-in loopback TCP endpoint
avoids UDP/relay loss entirely. It uses bounded length-prefixed JSON (16 KiB
request, 10 MiB response), explicit local token and instance identity, one
active connection, one queued native order at a time, and a latest committed
complete view. The socket thread handles all blocking I/O. Native command
admission and journal recording still happen in the host/worker on the
existing settled frontier; admission is not execution or disk durability.
Worker recovery invalidates old generation commands; timeout is an unknown
outcome, never an automatic resend. A closing client does not stop the host.

`--local-view-listen 127.0.0.1:32021 --local-token TOKEN` on a **new** active
match (without `--spectate`) explicitly enables local_demo. Player demo
uses the full read-only projection with actual native actor art, separately
published owned object IDs, credits and factory state. It never broadcasts
the active demo's full view on UDP. This is a trusted LOCAL full-vision
development mode, NOT a competitive player protocol: fog, shroud, redaction
and remote authenticated roles are still required before multiplayer. If
`--spectate` is supplied the same endpoint is read-only, with no active seat.
No public bind, LAN player access, remote admin, game asset download, local
simulation or fallback to peer lockstep is introduced. Existing launch
manifests deserialize local_demo as false. Same-executable recovery rules
remain; use a fresh state directory for the first new-build demonstration.

Historical DS-D1 used a standalone interactive viewer. DS-D3 removes that
ownership: the game client now owns player commands; `tools/local_play.py
--spectate` is an independent AI-vs-AI observer helper only. The main
client retains D1's experimental LMB selection, Tab cycle, RMB order, D
deploy, S stop, B/P production and placement, V/I mobile completion, and
arrows/+/- camera controls. This is not complete RA2 tactical HUD parity.
Picking cells uses the projected ground heights and is approximate on
overlapping terrain. Native validates actual ownership, visibility,
buildability and order semantics. The client does not predict movement.

`tools/local_play_smoke.py` is a small real native proof: receive a complete
TCP authoritative snapshot, reject stale generation/non-owned actor,
admit MCV deploy, separately observe a new native construction yard, then
verify host progress after disconnect. Run it once with built server and
retail assets, and use the main client to manually witness interaction.
Do not demand a large stress test or a successful UDP relay smoke as a
precondition for exercising this loopback path. Revalidate UDP separately
on real Windows before claiming the original fault is fixed.

### DS-D3: client-owned remote match; headless authority; separate observer

This supersedes D2's host-launched interactive viewer. Three programs have
distinct ownership:

* `vera20k-dedicated-server`: persistent native authority host and supervised
  headless worker, journal/checkpoints, bounded loopback player projection
  and command admission, separate existing authorized-observer UDP feed.
  It never launches a graphics or viewer process.
* `vera20k`: ordinary game client. Opt in via Skirmish > Game Options >
  Dedicated instance. The client starts its own one-shot hidden static map
  export (temporary prototype terrain preparation), starts the headless
  authority, discovers its bound loopback endpoint, and attaches in the
  **existing** game window/GPU. No second interactive window and no local
  simulation match. The existing native projection renderer is temporarily
  embedded; normal tactical HUD, fog-of-war, group selection, client-side
  interpolation and complete gameplay parity remain future work.
* `vera20k-watch` (feature `dedicated-watch`): explicitly launched,
  read-only authorized-observer application. UDP is unchanged, and reliable
  TCP snapshot mode is restricted to observer-only instances: this program
  has no usable player/admin command queue. It is not required for players.

Build/install server next to game executable. The observer binary is
optional. Use a fresh state directory for each launch; old D2 state cannot
be assumed compatible after changing the executable. Dedicated mode
currently supports fixed stock YR maps, one active local seat, 1–7 native
AI; no co-pilot/mod AI/bots. An independent AI-only authority and observer
can still be launched using the explicit observer helper. The checked mode
is full-view, strictly private loopback development; do not expose player
data remotely or treat it as a competitive player protocol. Unchecked
Skirmish keeps the original native local match path.

Start shows a startup notice in the existing window and then the remote
projection. Escape cancels a picker/placement, then detaches back to
Skirmish; F6 in Skirmish reconnects to the last endpoint in this game
process. Closing the game does not stop the authority. F8 toggles pause,
F9 saves, F7 requests a checkpoint (pause first), F10 twice stops; B/P
select native build / ready types. Use a new launch for a new match.

The host accepts `--local-endpoint-file FILE` with a loopback listener,
including port 0. This JSON publishes only the bound address and instance
ID; no token or renderer paths. The client owns the separate private
capability. If detached, administer an instance explicitly:

```text
vera20k-dedicated-server --local-admin INSTANCE_PARENT_DIRECTORY pause
vera20k-dedicated-server --local-admin INSTANCE_PARENT_DIRECTORY stop
```

The legacy `--desktop-admin` alias still works. The one-client TCP endpoint
does not serve simultaneous admin/player sockets; disconnect the player
first. The admin subcommand supports pause/resume/save/checkpoint/stop
only. The host never spawns a viewer; old `--desktop-client`,
`--desktop-watch`, `--desktop-settings`, `--desktop-output` and
`--desktop-reopen` are removed. For independent observation, use the UDP
observer feed of an AI-only instance or the explicit `--spectate`
helper, not the active player's full-vision TCP endpoint.

Do not share `client-token` or `local-connection.json`. The actual
authority state directory is INSTANCE_PARENT_DIRECTORY/instance. Check
host.log and map-export.log for errors. Never delete a running state
directory. The same executable/map/rules and existing recovery limits
still apply. Current-process F6 does not implement reconnect across a
game process restart; detached administration remains available.
