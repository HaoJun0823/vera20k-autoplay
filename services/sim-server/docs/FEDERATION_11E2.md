# 11E.2 — Mock exclusive ownership handoff

Parent 70b5173 (11E.1). This is a pure Rust state machine, not a native
entity transfer. It runs with no retail assets, no simulation mutation,
no thread synchronization added to the owner loop, and no network
protocol changes. A failed/slow transfer only affects the particular
mock actor, not an entire simulated frame or neighboring region.

## Chosen contract

The 11E.1 observation mailbox is lossy/latest-only, and must never be
used for reliable migration commands. Model a separate eventual-delivery
channel: trusted in-process peer endpoint, bounded retry of current
message, no requirement to receive any response before other gameplay
continues. Transport is NOT integrated in this increment.

Identity: a mock (origin region, unique birth serial) within a match.
Initial constructor accepts epoch 0 objects only in their origin and
has no reseed API. The owner epoch increments once on each commit. Native
stable IDs are not globally unique; a mapping and real match/session
epoch generator must be designed. A transaction is (match ID, source,
destination, monotonic per-directed-link sequence). All messages carry
same transaction ID. Commands must identify authenticated owner endpoint
if eventually used outside this trusted process.

```
Source owner                      Destination owner
active -> frozen escrow
                  Prepare ------> validate + reserve (not active)
                          <------ Ready
choose Commit (irreversible)
                  Commit -------> activate + increment epoch exactly once
                          <------ Committed
discard escrow (no longer active)
```

- Source freezes BEFORE Prepare, conservatively. Escrow owns the frozen
  mock record and keeps its source cell/capacity reserved so a failed
  transfer can restore it. It may not execute AI or movement while frozen.
  This pauses that actor during congestion, not the source worker.
- On Prepare destination validates adjacency, source/destination strips,
  projectable cells, identity, health, epoch, capacity and conflicts with
  active/escrow/reserved mock IDs and cells. It stores exact frozen payload
  in one reservation. No target actor exists before Commit.
- Commit activates exactly once with original player, health and ID,
  updated target and incremented epoch; records terminal result.
  Source remains frozen until explicit Committed acknowledgment. The
  frozen copy after destination activation is non-executing escrow, not
  a second active actor. If the ack is lost, retry Commit. The destination
  returns the same terminal result even if the actor has moved away.
- Source may cancel before choosing Commit. Abort can arrive ahead of
  Prepare, records Cancelled, and prevents the late Prepare from reserving.
  If Ready races Abort, source emits Abort again, never Commit. Restore
  only on matching explicit Rejected or Cancelled; no timeout rollback.
  Commit phase ignores/rejects contradictory negative responses and
  retains escrow (fail closed); cannot cancel after this decision.
- Destination can reject immediately before reservation. Receiving
  conflicting duplicate Prepare while reserved is an error without
  mutation. Repeated valid requests get the same response. The most
  recent terminal decision per directed link is retained for replay,
  older sequence is rejected after a later terminal. Sender may start
  the next sequence only when the current transaction concludes.
- One outgoing escrow and one incoming reservation per cardinal neighbor,
  so no unbounded transaction table or terminal history. At most four
  neighbor links in a 2D grid; different directions can proceed
  independently. MAX_ACTORS=4096 mock active+escrow+reserved per owner.
  Mock cell/identity checks scan this bounded map; do NOT use this scan
  as a native entity index or in the ordinary simulation path.
- Only active map entries are executable. There can be temporarily zero
  executing owners for an entity. No automatic recovery across process
  death, save/load or lost match state. This requires a durable journal,
  epoch fencing and native lifecycle integration before real persistence.

## Why not direct native migration yet?

Native GameEntity carries type/house intern IDs, relationships, missions,
transport/passenger state, movement/foundation/occupancy and various
runtime registrations. It cannot safely be copied to another SimRuntime
as a struct. Begin with a supported single unit category, a legal mapped
seam entry, fresh destination-local IDs and explicit original-house/type
mapping. Source removal/restore and destination admit must run at native
owner commit boundaries with lifecycle invariants. Audit the API and
native LocalSize traversability before any gameplay write.

## Tests

The Rust executable's mock-only suite covers:
1. duplicate/lost acknowledgment, irreversible commit and multiple
   round trips (epoch 3), stale prior transactions;
2. Abort before Prepare and delayed duplicates;
3. Abort after reservation, reordered Ready and late Commit;
4. rejection when target cell occupied, explicit thaw;
5. invalid peer, match, sequence, parity, commit-before-prepare,
   conflicting payload, and negative ack after commit;
6. two sources competing for same destination reservation;
7. 64 deterministic bounded lossy/reordered delivery schedules, with
   recovery by retry and invariant checks for sole active ownership.

These are executable checks, not a formal proof. They do not simulate
thread scheduling, crashes, native state or a real network. Rust tests
are included, and the same checks run before native loading in the
existing combined control smoke. Python only validates the mock case
receipt; it does not prove the Rust state machine works.

Apply incremental patch on 70b5173 or cumulative on abbb7a1, not both.
One build and one optional combined control smoke as before:

```powershell
git am vera20k-federation-11e2.git.patch
python -m tools.cargo_run -- test -p vera20k-authority --lib
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11e2-smoke --cpus 0,1,2,3,4,5,6,7 --control-smoke-only
```

If only validating the state machine after build, run:
```powershell
target/release/vera20k-federation.exe --migration-smoke-only
```
No retail data needed in that mode. Optional; not an additional
required test. The combined output includes migration-smoke.csv and
migration_mock in control-summary.json. Never label this native migration.

## Local validation

33 federation + 3 authority Python tests passed. Cargo not installed,
Rust compilation and all seven real mock cases (including the 64 fault
schedules) are unexecuted here. No actual 120-player performance data.

## Next (11E.3)

Audit and prototype the smallest native lifecycle adapter, with strict
category/admission exclusions and snapshot fields. Establish legal
crossing endpoints and reliable mailbox transport for transfer messages;
run mock owner threads first, then one explicitly supported native unit.
No general unit/passenger/production/global gameplay migration claim.
