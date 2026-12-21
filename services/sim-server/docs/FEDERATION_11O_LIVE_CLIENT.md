# 11O — live presentation and command transport (source checkpoint)

Baseline: 11N, `28945de`. This is the first live client source increment,
not the completed native-client acceptance gate. 11I file checkpoints remain
an independent diagnostic. No legacy network protocol or default skirmish
mode changes.

## Runtime design

- Optional paced playable server: a single trusted loopback TCP capability,
  versioned independently of legacy multiplayer. Explicit address/port and
  32–128 byte locally generated token; reject incorrect protocol and local map
  or simulation rules digest. Manifest records the whole grid and every
  region's static content identity. Only the home bootstrap content is checked
  by the initial native renderer. No remote authentication, encryption, or
  reconnect. Keep the token private; never reuse it for another session.
- Length-prefixed JSON packets capped at 4 MiB, max 32 commands per poll,
  2,048 actor rows and 4,096 projected lattice cells per interest. This is a
  straightforward first wire format, not final bandwidth optimization.
- The request is frozen at the existing common F-frame start. Only
  intersecting regions traverse cell/air indexes. Capture live visible
  actor rows, native subcell position/elevation, facing, type, health and
  mapped/current-sight cells. Human visibility uses 11N owner-local fog
  and conservatively rejects frozen/cloaked/disguised enemies.
  No hidden enemy identity, position, or wallet is intentionally exported.
  Unknown or capped rows are absent, partial is explicit. Absence means
  interest eviction, NOT simulated death.
- Commit maps local identities through the directory after lifecycle and
  handoff receipts; stable global IDs and ownership epochs survive migration.
  Only publish a picture when all owner stages have the common frame and
  the requested generation is still current. At most every three frames
  once the initial interest has a picture. New/substituted interest may
  sample immediately. No additional authoritative barrier.
- A latest immutable picture replaces the previous one. Socket thread
  builds baseline-relative upserts/removals, sends a full interest
  keyframe when the client baseline differs, and carries the own committed
  player status and fog mask. It does not hold the coordinator lock while
  encoding or writing. Slow/disconnected readers cannot accumulate world
  snapshots; disconnect removes view demand. Command sequence/admission
  uses the existing Book, and receipts use existing bounded reliable
  storage. Named targets must have appeared in the client's acknowledged
  picture, and native execution still verifies ownership and visibility.
- UI IO is on a separate thread with a bounded command queue and latest
  immutable replica. Replica admission is atomic: validate version, bounds,
  cell projection, baseline, generation, duplicate IDs, epochs and fog mask.
  No native Simulation snapshot restore. Lost delta baseline is repaired by
  requesting a full interest snapshot; malformed packets terminate the
  connection. The first client does not auto-reconnect.
- Native draw adapter reuses the home map's assets, static terrain,
  camera, native display layers and renderer. Discard bootstrap actors and
  dynamic effects, then upsert only draw actors that change and remove
  interest evictions; no gameplay spawn, LogicVector or local tick.
  Apply sparse server fog cells to a presentation-only native viewer plane,
  shrouding omitted cells and clearing bootstrap frozen objects. Mirror the
  human cash locally for display. Initial controls: native camera arrows
  and zoom, left anchor selection, right click move or visible attack,
  S stop and D deploy. Controls are only home-tile anchor based; the
  wire also supports queue production, building placement and force fire,
  but those native UI entry points are not integrated.

## Explicit gaps / next increment

- Global wire coordinates, seam-straddling interest and stable IDs are
  implemented; the native renderer is still **region 0 only**. Other
  region assets/static terrain must be composed into a common camera
  lattice. Cross-region visual ownership transfer, exact enemy faction
  color, building/infantry animation/pose, projectile/impact effects and
  interpolation remain open. Draw records are deliberately minimal.
- Fog mask is a bounded known-cell/current-sight projection, not native
  saved fogged-object silhouettes, radar parity, arbitrary elevated
  terrain and sensor/cloak/disguise behavior. Render-side shroud edge
  correctness is not verified. No dynamic terrain updates yet.
- The native client uses the existing isolated -SPAWN bootstrap; automatic
  local server start/stop and readiness handshake orchestration are 11P.
  Server still has a finite frame limit and runs independently even before
  client connection. No manual test requested before 11R.
- Current source environment has no Rust toolchain. Written Rust cases
  (wire packet caps, exact global projection, baseline recovery, identity
  migration, duplicate/invalid fog refusal, interest generation and
  visible order capability) are unexecuted. Existing 83 federation and
  3 authority Python tests passed. No native rendering or gameplay results,
  no speedup claim.

## Opt-in launch contract (for later 11R launcher integration)

Both processes get the same loopback address (e.g. 127.0.0.1:39170) and a
locally generated per-session 32–128 byte token in
`VERA20K_FEDERATION_PLAY_ADDR` and `VERA20K_FEDERATION_PLAY_TOKEN`.
Start the server with existing playable map/grid/tick arguments; in this
mode it is paced. Launch a feature-enabled native client with the isolated
home map -SPAWN configuration, matching map/rules digest. Do not also set
`VERA20K_FEDERATION_VIEW_FILE`. The ordinary `--mode playable` benchmark
without the address remains unpaced with view work disabled. Performance
tests of the live path must measure server AND client within the agreed
eight-logical-CPU budget, not compare paced FPS to unpaced throughput.
