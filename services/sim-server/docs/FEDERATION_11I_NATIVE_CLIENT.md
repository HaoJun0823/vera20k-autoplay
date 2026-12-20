# 11I-client A — Native client / dedicated regional server smoke

This is the first opt-in **native graphics client** experiment, not a 120-player
shared-world gameplay milestone. Four region owners in the actual
`vera20k-federation` process advance ordinary Simulation frames; a separate
`vera20k` process draws the original VERA20k presentation of region 0. It
never asks the client for permission to advance. This checkpoint bridge is a
temporary diagnostic path, not the future multiplayer protocol.

## Windows real-machine run

Apply the cumulative git-am patch if still on `57bcf59` (uploaded 11G), or the
incremental patch if on `fe06d08` (11H observer). Do not apply both. Unpack
`federation-120-regions/` into the checkout root. Build both targets with
matching source; default client builds cannot attach.

```powershell
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
if ($LASTEXITCODE -ne 0) { throw "Server build failed" }
python -m tools.cargo_run -- build --release -p vera20k --bin vera20k --features federation-client
if ($LASTEXITCODE -ne 0) { throw "Client build failed" }
$server = (python -m tools.cargo_run --resolve vera20k-federation --profile release).Trim()
$client = (python -m tools.cargo_run --resolve vera20k --profile release).Trim()
python -m tools.federation_native_client --server "$server" --client "$client" --ra2-dir "E:/RA2" --layout federation-120-regions/layout.json --out 11i-native-demo --cpus 24,25,26,27,28,29,30,31 --workers 3 --ticks 9000
```

Change the retail path as needed. New output directory only. Both child
processes inherit the same eight logical processor affinity, not eight each.
No new Python dependency. The client has an isolated test profile, map copy,
spawn.ini and working directory. The launcher verifies the client build
capability before launching either match. Close other VERA instances first.
The four real workers load their own regions and the native client loads the
region-0 map to build existing native assets; neither step is instant.

When the client window says **READ ONLY | server tick N** (Windows/macOS), it
has admitted real server state. WAITING and VIEW REJECTED mean it has NOT
admitted a new server checkpoint. The initial local bootstrap picture may be
visible while waiting: do not record it as a live result. The client retains
the last state even if the server exits naturally. Close the client or press
Escape to end the test. Arrows pan, mouse wheel and +/- zoom. Mouse orders,
normal hotkeys, save/restart and chat are disabled by the diagnostic input
route. Use OBS window capture of the native game, optionally record the title
bar with the server tick. Prefer 60–120 seconds around mid/late combat.

Return:
- `client-receipts.csv` (actual applied server ticks and restore cost)
- `result.json`, `native.log`, `client.log`; if GUI logging is not redirected,
  logs under the isolated profile/client directory
- `native/observer-summary.csv`
- video, and build errors if applicable.

No need to send the retail files or the large `observer.jsonl`/binary checkpoint
unless specifically diagnosing an admission or render issue.

## Contract and current limitations

* Server opt-in `--joint-observe --native-view`; captures only region 0 at
  30 committed-frame intervals (~0.66s at nominal 22ms). Normal benchmark and
  legacy match paths do not enable checkpoint publication. Post-commit encode
  runs on the owner; a single pending buffer is used, and only the coordinator
  writes the latest file. Atomically replace `native-view.bin`; 64 MiB payload
  limit, one temporary file, no growing snapshot history.
* This is trusted local file IPC. No listener, website, remote player protocol
  or player commands. It will not be offered on a multiplayer network. The
  checkpoint contains complete local world state including hidden units.
* Explicit desktop build feature `federation-client` and launch environment
  select the diagnostic route. A content/layout mismatch or missing/corrupt
  checkpoint never authorizes local frame advancement. The client starts with
  its normal graphics bootstrap, retains its rules/terrain/assets, rebuilds
  the snapshot's reference and map caches, and replaces only the detached
  display world. Strict current-layout marker and map/rules digests, monotone
  tick acceptance. No fallback to running local AI. Legacy lockstep packets
  and standard default build are untouched. The client holds the last admitted
  image on end or feed failure. Client receipt records applied state, not
  proof of a successful drawn frame.
* The original native renderer is reused. Presentation-only local state is
  incomplete: animation continuity, sounds, sidebar, palette mappings (spawn
  refuses reserved color 8, bootstrap colors may differ), texture residency
  and evolving terrain require real-machine verification. The client displays
  a single region, not all four at once. There is no interpolation between
  snapshots. User commands and cross-region combat/migration are not included.
* Snapshot serialization, disk IPC, full cache restoration and native drawing
  add considerable diagnostic overhead. A periodic checkpoint is deliberately
  **not** the final streaming architecture or proof of smooth play / improved
  framerate. The 11G benchmark remains the separate performance evidence.
  A full snapshot here is temporary to get the actual client path exercised.
* Next: prove snapshot admission and native presentation, then establish a
  stable regional camera-view/delta contract and server-owned input routing;
  only then add native multi-region draw, migration and cross-region combat.
  Do not turn the checkpoint loop into our permanent hot path.

## Validation here

83 federation Python tests and 3 authority tests passed, including three new
launcher tests. Git diff checked. New Rust mailbox and admission tests added,
not executed: this workspace has no cargo/rustc or installed retail files.
Native client build, actual checkpoint restore and real rendered frames remain
unverified until the user's machine runs them. Report the exact build errors
rather than guessing at the graphical result.
