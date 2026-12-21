# 11P — managed, opt-in local federation match

## Delivered source contract

The desktop Python launcher owns the lifetime of two separate executables.
The federation server retains four native regional Simulation owners and the
strict global commit watermark. It is authoritative for 120 seats (one human,
119 AI), economy, commands and game state. The optional native client loads the
original flat map as a presentation bootstrap and does not advance a local
simulation tick. Ordinary skirmish and multiplayer entry points are unchanged.

- Validate the exact original map and split manifest before spawning either
  executable; copy all input maps into a fresh run directory.
- Pin the launcher and both child processes to the same eight explicitly
  selected logical CPUs and verify the inherited masks. Default budgets are
  three shared server job threads and one client Rayon thread, in addition to
  the regional owners and auxiliary threads. This is a shared affinity budget,
  not a promise of exactly eight OS threads or an optimized allocation.
- The managed server binds only IPv4 loopback on a kernel-selected port,
  publishes its actual endpoint and manifest atomically, and waits for the
  authenticated client's first valid view poll. No autonomous warm-up frames
  are counted as part of the match. Capability and session checks fail closed.
- Escape/GUI exit, launcher cancellation or parent stdin EOF request a clean
  server stop at a common committed-frame boundary. Startup and shutdown have
  deadlines; forced termination is explicitly a failed run. No worker may
  publish a partially completed final frame as a successful match.
- Preserve the run configuration, diagnostics and bounded command journal
  (orders, admissions, native ingress receipts). A receipt confirms delivery
  to a native owner, not successful execution or an eventual game outcome.
  This is not a deterministic save/replay or crash-recovery implementation.
- Wire smoke and native GUI smoke use the same live protocol and launcher.
  Neither changes normal play. No public network listener, reconnect, remote
  multiplayer, indefinite persistence or relaxed frame policy is enabled.

## Build and use (11Q/11R candidate, not yet native-validated)

From the repository root, use the shared project runner:

```sh
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- build --profile fast -p vera20k-authority --bin vera20k-federation
python -m tools.cargo_run -- build --profile fast -p vera20k --bin vera20k --features federation-client
```

Focused native tests, with the default test profile:

```sh
python -m tools.cargo_run -- test -p vera20k-authority frame_gate
python -m tools.cargo_run -- test -p vera20k-authority playable_socket
python -m tools.cargo_run -- test -p vera20k-core --features region-authority federation_wire
```

Launch an ordinary managed graphical match, using actual absolute executable
paths (suffix `.exe` on Windows), an installed game content directory and the
supplied map fixture. The command is deliberately a single line for either shell:

```text
python -m tools.federation_playable --server SERVER --client CLIENT --ra2-dir RA2_DIR --source-map ../federation-120-source.map --layout ../federation-120-regions/layout.json --out ../11p-local-run --cpus 0,1,2,3,4,5,6,7 --ticks 100000 --workers 3 --client-workers 1
```

Select the eight logical CPU IDs actually intended for the comparison, not
necessarily 0–7. The output directory must not exist. Default limit is
100,000 frames; stop early by exiting the GUI. The current finite cap is
intentional for a first local test; this is not a 24-hour uptime certification.
The launcher is separate from the ordinary game menu for now.

For automated acceptance, use a new output directory for each mode:

- `--wire-smoke`: omit `--client`. The probe authenticates, observes frame 0,
  polls committed snapshots/deltas, submits commands and checks admission and
  receipt, requests a full reset, traverses interest across the seam and checks
  server progress without client polling, then disconnects and verifies a clean
  common boundary. Conditional deploy/production/attack opportunities are
  reported separately; absence does not establish correctness of those actions.
- `--gui-smoke`: keep `--client`. The graphical adapter must apply a committed
  picture, observe its own actor, submit a Stop through its normal queue, receive
  the native receipt and at least one delta, remain at local simulation frame 0,
  and reach the smoke frame threshold. This proves the adapter path when run
  with real binaries, not visual correctness or GPU timing.

## Evidence to retain

- `inputs.json`, `result.json` (configuration, process statuses, readiness and
  smoke evidence, common final frame); do not share the ephemeral session token.
- `server/commands.bin` (length-framed JSON records, capped at 16 MiB), server
  CSVs including `regions.csv`, `seats.csv`, `strict-commit.csv`, and `run.csv`.
- Bounded stdout/stderr logs for each child; client markers and error file when
  relevant. Client samples `federation_stream` (RTT/age/actors/partial state),
  `federation_present` (frame gap/apply cost/local tick), and `federation_render`
  (CPU render-pass mean/max; not GPU frame time). Existing server timing CSVs
  remain the basis for owner/commit wait and workload comparisons.

## Acceptance status

Source integration, Python regression suite and fixture validation are separate
from native acceptance. The available environment lacks Cargo/Rust and the built
executables, so neither the Rust tests nor the two real-binary smoke modes have
been run here. Python tests include real subprocess and affinity management and
loopback sockets, but use synthetic server/client implementations. They do not
prove compilation, game parity, performance or graphical presentation.

11Q: consolidate native build fixes if a toolchain is available, inspect the
actual strict-gate critical path and improve workload allocation/buffers/parking,
prepare a matched original 120-seat vs federated 120-seat benchmark on the same
shared eight logical CPUs. Compare frame counts, P95/P99, ownership/economy
invariants and client costs; a target of >=2x is not a measured 11P result.
11R: run the consolidated performance check first, then native gameplay after
review. Do not ask for repetitive manual testing before that gate. Preserve the
11M–11O documented fidelity gaps; strict synchronization remains default.
