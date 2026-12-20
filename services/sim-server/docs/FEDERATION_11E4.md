# 11E.4 — Bounded owner-local migration transport (mock stage)

Parent 4d6b296. This adds the trusted in-process transport to the 11E.2
mock ownership state machine and exercises actual OS-thread independence.
It is not native actor migration or a production SimRuntime hook. No
core Simulation, ordinary game, packet format or benchmark changes.

## Transport

Each pair of cardinal neighbors has two independent directed transaction
lanes. Each direction has a request FIFO and a separate reply FIFO, each
capacity 2. The endpoint of one direction is split between the owner
and its peer at startup. No shared central queue, no diagonal/wraparound
links, no shared mutable Node and no cloned sender handles.

Each owner calls pump() at an owner-local boundary:
- poll at most two replies per peer, apply them against the existing
  state machine;
- poll at most two requests per peer, reply with try_send;
- attempt exactly once per peer to send its current pending request.
  A full queue skips the attempt; the state machine holds the current
  Prepare/Abort/Commit. A dropped reply is reproduced when the peer
  retries the matching request. Terminal replay is in Node, not transport.

The maximum per-pump work for four neighbors is 16 received packets
and 12 send attempts (the state machine's bounded mock actor scans
are separate). Maximum queue slots per undirected edge: 8. No dynamic
outbox, frame barrier, blocking channel send/receive, timeout rollback
or coordination with another region's tick. std sync_channel still
has internal synchronization; this is nonblocking capacity admission,
not a claim of hard real-time lock-free or wait-free execution.

Separate request and reply queues avoid two simultaneous source
transfers filling a single duplex queue and starving confirmations.
The channel is not durable: disconnect retains escrow and cannot
implicitly restore the source, either before or after Commit.
A real persistent server needs a durable journal, ownership epoch
fencing and reconciliation, not just another channel retry.

## Tests and evidence

Six runnable Rust transport cases:
1. duplex: concurrent opposite-direction transfers.
2. abort_full: cancellation under saturated request queue, explicit thaw.
3. reply_full_and_lost_ack: inject duplicate Prepare while reply lane
   is full, drop Committed, replay terminal result.
4. independent_neighbor: one stopped peer while another migration
   from the same source proceeds, then resume stopped peer.
5. disconnected: fail closed both before and after destination commit.
6. threaded_stall: two real OS threads, slow test owner deferred until
   fast owner has pumped 128 times, with >=126 full send attempts.
   Then resume peer and check sole destination admission.

The threaded stall's blocking gate and watchdog are ONLY test harness
control: no blocking inside pump(). Test wall clock is not a performance
measurement, and counts are mock pump iterations, not native simulation
frames. The other cases use deterministic owner stepping.

Existing --migration-smoke-only now runs all seven state machine cases
(including 64 fault schedules) plus the six transport cases without
retail data. Existing --control-smoke writes migration-transport-smoke.csv
before native loading; Python requires all six receipts, in order, and
writes migration_transport metadata with scope=threaded_mock.
The native staging probe remains optional and separate.

Local validation: 41 federation and 3 authority Python tests passed.
Cargo absent: Rust build and all Rust smoke cases remain unexecuted.
Python tests prove only the receipt parser and existing harness checks.

## Apply and optional verification

Use incremental patch on 4d6b296 or cumulative patch on abbb7a1, not both.

```powershell
git am vera20k-federation-11e4.git.patch
python -m tools.cargo_run -- test -p vera20k-authority --lib
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
target/release/vera20k-federation.exe --migration-smoke-only
```

No native maps or retail assets needed for this smoke. No need to rerun
a full benchmark. Ordinary perf mode never creates the transport.

## Next (11E.5)

Use the owner-local frame boundary to attach this transport (rather
than a standalone test loop). Integrate real legal paired gates,
global player to local House identity, native stage admission/rollback
and reliable state/epoch handling. Begin with one explicitly supported
unit; do not change native simulation internals indiscriminately.
The current Node uses logical seam strips, not 11E.3 native interior
gates, and mock state/capacity, not world occupancy; plugging it into a
native arena without an adapter would be incorrect. Source and destination
must also fence a staged reservation against occupancy changes between
Prepare and Commit before real migration. No performance claims yet.
