# Dedicated lockstep prototype

One match, a real server, ordinary native players, and an independent
read-only spectator. Back to the engine's existing frame-sync architecture:

- `vera20k-relay` is the dedicated gameplay server. Its native Rust
  sequencer owns the clock, admits/orders input batches, writes the command
  journal and distributes sealed frames by UDP.
- `main.mjs serve` runs the relay as a child and supplies only the standalone
  match admission/ticket-renewal API already used by the native `-SPAWN`
  launcher contract. No account or online lobby is required.
- `main.mjs play` obtains a fresh player ticket and the immutable match
  setup, verifies the authored map, writes an isolated profile and starts
  the normal game executable. All normal simulation, rendering, sidebar,
  audio and input run through the engine's original online gameplay code.
- `main.mjs watch` obtains a separate read-only watch ticket for the same
  relay. It starts a separate game process in its native observer view.
  Its full simulation follows the server's command journal, not D4
  checkpoint polling. The spectator does not take a player seat or vote
  at the player start/latency barriers, cannot issue player commands, and
  may be launched after the match starts.

The existing DS-A/B/C/D code is unchanged. This is a separate small
transport-first prototype, not a replacement for the supervised headless
simulation process, and does not automatically run a game with no players.

## Requirements

Node.js 22+ (only built-in modules), a native client and native relay built
from the **same checkout**, and the user's locally installed game data on each
playing / observing machine. The server process does not need retail art or
game data: only the authored map file specified by its owner. Do not publish
the player's invite files, local profiles or signing credential.

Build only if needed (reuse existing native build cache):

```powershell
python -m tools.cargo_run -- build --profile fast -p vera20k-relay --bin vera20k-relay
python -m tools.cargo_run -- build --profile fast -p vera20k --bin vera20k
node --test tools/dedicated_lockstep/match.test.mjs
```

## First run — local 1v1 AI with a separate live observer

Open three terminals at the repository root. Choose directories that **do not
exist yet** and replace executable / retail paths with the actual local
paths (these are examples; the Cargo runner prints the real binary location).
Use a stock authored two-start map, e.g. the project's existing
`tests/maps/match.map` if available in your checkout.

Server terminal:

```powershell
node tools/dedicated_lockstep/main.mjs serve --state E:\DS-L1-test --relay-bin E:\build\vera20k-relay.exe --map tests/maps/match.map --players 1 --ai 1 --watchers 1
```

Wait for `Dedicated lockstep ready`. The server owns a new match ID, unique
per-seat invite files, and a relay journal. The default service is loopback
HTTP port 8787 and UDP relay port 5000. The relay's certificate explicitly
orders a solo player versus AI; it does not silently fall back to offline
Skirmish. Fixed clock pacing leaves a slow recipient to the relay's normal
recovery/lag handling instead of adaptive global slowing.

Player terminal:

```powershell
node tools/dedicated_lockstep/main.mjs play --invite E:\DS-L1-test\player-1.json --profile E:\DS-L1-player --ra2 G:\YR --game-bin E:\build\vera20k.exe
```

Wait until the battlefield is on screen. Deploy, build power, barracks and a
refinery; produce and move a few units normally.

Observer terminal:

```powershell
node tools/dedicated_lockstep/main.mjs watch --invite E:\DS-L1-test\watch-1.json --profile E:\DS-L1-watch --ra2 G:\YR --game-bin E:\build\vera20k.exe
```

Close **only** the observer. Continue playing; the server/player should
continue. Reopen with a new profile directory and the same observer invite,
after closing its previous process. Stop the match server explicitly with
Ctrl+C after the test. Check the player and watcher logs, their
`spawn_result.json`, and the server's `relay.log`.

Use `--players 2 --ai 0` for a human versus human test on a new instance.
Run both player invitations in separate terminals before their admission
deadline; the startup barrier requires all advertised humans.

For troubleshooting, add `--prepare-only` to play/watch to write the native
profile without opening a window. Then use the game's normal `-SPAWN -WIN`
from the profile directory promptly (ticket lifetime is 300 seconds).
Do not reuse a player invitation after that player has sent ready.

## LAN deployment (optional, not the first acceptance gate)

The native game requires a trusted HTTPS service origin for non-loopback
HTTP. Keep the admission API bound to loopback; make it reachable through
your existing HTTPS reverse proxy. Advertise the reachable IPv4 UDP address
with `--relay-bind 0.0.0.0:5000 --relay-address 192.168.1.20:5000
--origin https://your-match-host.example`. These addresses are examples;
use your actual machine's reachable IP and trusted HTTPS DNS name. Share
only the appropriate invite securely with each participant. The receiving
machine uses its own executable, local game directory and a fresh profile;
the authorized match API supplies the selected map and fresh grant.
The Rust relay's authentication, frame admission and checksum checks remain
unchanged. Do not disable TLS checks or publish the signing key.

## Explicit limits

- 2–8 total active seats, fixed match configuration, one match per supervisor,
  1–16 independent watch invitations. The engine supports more; this
  prototype deliberately does not change or benchmark that limit.
- Uses the upstream signed ticket codec through the existing spawn grant
  helper. No public lobby, ranking or account integration; no security audit.
- Server broadcasts the authoritative **command timeline**, not an
  authoritative full Simulation. Native players and observer run local Sim.
  The sequencer checks peer agreement; it has no independent truth for
  unit state and does not replace the headless DS-A/B simulation.
- No full-state network snapshot, reconnect takeover, automatic server restart
  or no-player AI continuation in this new mode. A watcher catches up from the
  command journal; long-history snapshot acceleration is not required for
  this first prototype. All pre-existing DS functionality is left untouched.
- The old Skirmish `Dedicated instance` checkbox still belongs to the D4
  snapshot experiment. For this test use the new commands, not that checkbox
  or `vera20k-watch`.
- Native build and actual gameplay must be verified locally; passing Node
  protocol tests alone cannot prove the Rust relay or client really played.
