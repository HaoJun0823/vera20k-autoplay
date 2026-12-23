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
