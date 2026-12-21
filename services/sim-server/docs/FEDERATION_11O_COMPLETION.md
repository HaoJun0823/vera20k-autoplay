# 11O closeout — global native presentation candidate

Baseline: the 11O initial live view commit `1fdac6b`. This batch is a
source-side candidate for 11P launch integration, **not** a native
rendering/performance acceptance result.

## Architecture and changes

- Protocol v2 remains separate from all retail/legacy network messages.
  The server can bind the original unsliced square flat map using
  `VERA20K_FEDERATION_PLAY_WORLD_MAP`. Its parsed identity and the regional
  rules digest are the bootstrap handshake identity; every region must use
  the same rules digest. Without that setting, region-0 diagnostic mode
  remains available. The original source map supplies native terrain,
  assets, camera bounds, depth order and fog; no second renderer and no
  region-local clients. The server provides its own initial home focus
  from an actual owned actor, not a guessed client spawn.
- `tools.federation_playable_layout` verifies the source SHA-256, exact
  compiled region content, start relocation and terrain counts against
  the existing split compiler. This is mandatory for the 11P launcher;
  the server alone checks size, theater and parsed map/rules identity,
  not the full static equivalence of arbitrary region files.
- Region-local coordinates are converted to the source's native
  cell/lepton coordinates, preserving subcell position. Camera interest
  follows the global camera, using a 64x64 maximum lattice rectangle
  quantized to 8 cells to reduce generation thrash. Actors are keyed by
  global ID and ownership epoch, and the native draw ID survives a
  transfer that remains visible. Nearby poses interpolate between
  committed samples, with a 150 ms duration cap and a 30 Hz display
  update cap. Large discontinuities, owner/type/elevation changes snap;
  no extrapolation or physics. Fog is server-sampled and bounded.
- Basic stock tactical controls: left click/drag, Shift selection toggle,
  at most 32 selected actors, right click move or visible target attack,
  Shift+right force fire, S stop, D deploy. Commands use current epochs;
  no native gameplay input is sent to the client's bootstrap Simulation.
  An actor that leaves interest is evicted and deselected (not declared
  dead). Group formation and native cursor/drag-box polish are not
  reproduced. Cross-region destination routing uses the existing
  authority command path; force-fire is a region-local authority action.
- Home production state is sampled at the common commit, even if the
  client's viewport is remote: actual buildable options, queue status,
  completed buildings, power and available money. An opt-in
  app-presentation projection uses the native sidebar's strips, assets,
  tabs and scroll layout, rather than constructing simulated factories.
  Left cameo queues/resumes; ready cameo arms placement; click on a
  region-0 cell to request placement; right click cancels placement or a
  cameo's queued type (Shift+right all). The server retains native
  build/placement validation. Queues are bounded to 512 entries per
  list and progress percentages are not yet exported. No per-factory
  queues, superweapon, repair/sell or dedicated pause control.
- Visible overlay IDs/data are sampled only for currently visible cells
  and update the native display overlay grid. Fogged cells keep their
  last observed overlay. Detached visible native SHP animation samples
  use a local-only (non-LogicVector) draw record, bounded to 256 per
  picture and 4096 examined animations per intersecting region. No
  native constructor/AI/RNG/effect dispatch on the client. Short-lived
  effects may be missed; attached/owner-specific effects, bullet and
  beam/trail streams, terrain object deletion, precise fogged silhouettes,
  radar, audio and exact remote House remap are not complete. Enemy
  colors are stable palette approximations from bootstrap Houses.
- No extra authoritative barrier, no client acknowledgement required to
  advance a frame, no new work on the unpaced benchmark path. Home
  production sampling and the bounded visual-effect scan have an
  unmeasured cost in the optional interactive path; include them in
  11R profiling. Sidebar and interpolation cache invalidations also
  require measurement on the eight-logical-CPU shared budget.

## Validation and acceptance status

Executed on this source host:

- 87 federation Python tests (including four source/layout validation
  regressions); 3 authority Python tests, all passed.
- Verified actual 500x500 source, 2x2 region grid, 120 seats:
  `python -m tools.federation_playable_layout --source-map ../federation-120-source.map --layout ../federation-120-regions/layout.json`.
  Source SHA-256:
  `09694735e3b7f9a39c507b9530a1b3c29eb9ffe8704361f679e84c059ad9d910`.
- `git diff --check` passed.
- Added Rust round-trip coverage of every projected cell of a four-tile
  grid, subcell transforms, rule-hash mismatch, hidden overlays/effects,
  oversized production and non-extrapolating interpolation.
  The host has no cargo/rustc; these cases, crate builds, socket smoke
  and native rendering are **not executed**.

11O source integration can advance to 11P. The playable visual gate
still requires a real-client build and automated launch/command/delta
smoke. Do not infer live visual parity or performance improvement from
the Python suite or earlier 11G unpaced benchmarks.

## 11P integration contract

1. Validate the source/layout with the new helper before spawn. Use
   the original source as the isolated client bootstrap map; the same
   rules/art/game content, and set the server world-map environment.
   Use identical loopback capability/address on both processes.
2. Start server first, explicit readiness before client loading,
   protocol v2 authentication, finite startup timeout and clear
   failure diagnostics. On exit or failure stop/reap both processes.
   Bind/inherit the same 8 logical CPU affinity for both, not 8 each.
3. Configure 1 human +119 AI in four regional owners; bootstrap client
   only needs a draw-world roster/palette and map (not 119 running
   duplicate AI). Validate the global map size and original hash.
4. Automated smoke: verify session/world manifest, first committed
   picture, home focus, move/attack and production receipt, changing
   interest across a seam, delta/keyframe recovery, slow/disconnected
   reader and shutdown. Verify client never ticks the local sim.
   Protect endpoint token, retain bounded logs and reproducible launch
   metadata. Normal skirmish and legacy multiplayer remain unchanged.
5. 11Q may fix build/runtime/visual blockers and reduce optional view
   costs before 11R real-device evaluation. Do not request a separate
   manual 11O/11P performance run. Exact native-client cosmetic parity
   remains outside the first proof unless a missing effect blocks play.

