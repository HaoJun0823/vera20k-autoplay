# Experimental authority server — round 1

This native, GPU-free target is intentionally separate from the normal game.
It owns a single ordinary offline-skirmish SimRuntime and progresses it without
client polling or frame-credit exchange. It does not start a second simulation,
listen on a socket, expose a complete presentation view, or enable region
ownership yet. All orders submitted through LocalClient are trusted in-process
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
python -m tools.cargo_run -- test -p vera20k-authority
```

Round 2 introduces region-owned real engine state; this round does not claim
simulation speedup or complete local-server integration.
