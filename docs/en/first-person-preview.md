# Experimental first-person battlefield preview

This is an opt-in, offline-only visual experiment, not a new game mode or a
replacement for the existing tactical simulation. It is intended to assess
the usefulness of single-view, always-camera-facing SHP art in a perspective
world. It uses existing game data from the user's installation; no replacement
retail artwork or new asset dependencies are supplied.

## Run locally

Use an ordinary supported native desktop configuration with the usual game
assets installed. In a shell at the repository root:

```sh
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- check --locked -p vera20k
python -m tools.cargo_run -- test --locked -p vera20k-app-presentation --lib app::presentation::render::first_person
python -m tools.group_tests check
VERA_FIRST_PERSON=1 python -m tools.cargo_run -- run --locked --bin vera20k
```

PowerShell: set `$env:VERA_FIRST_PERSON = "1"` before the last command (omit
the Bash environment prefix). Unset it to restore the unchanged default.
Use the project's customary build features/profile and game-data
configuration if required on the local machine.

Start an offline skirmish, wait for the normal battlefield to appear, then:

| Input | Effect |
| --- | --- |
| F6 | Enter/leave first-person preview |
| W / S | Move forward/back; OS key-repeat drives repeated steps |
| A / D | Strafe left/right |
| Left / right arrows | Turn horizontally |
| Up / down arrows | Look up/down |
| Page Up / Page Down | Raise/lower eye above terrain |
| Escape | Return to tactical view |

The camera starts near the current RTS viewport center, at 0.7 cells above
the height surface. The original tactical camera position is restored on
exit. The normal simulation keeps running; the camera never sends game
orders. This is deliberately not available in campaign, multiplayer, replays,
or blocking UI screens. No persistent setting or simulation state changes.

## Rendering architecture

- Perspective projection and depth testing in a separate wgpu pass composed
  after the normal battlefield, before screenshot capture. 65-degree vertical
  field of view, 0.12-cell near plane, 32-cell far plane and distance haze.
- TMP ground diamonds projected onto world-space terrain cells, using the
  resolved slope and level data. Solid underlay and simple cliff seams
  approximate steep boundaries. Terrain is real geometry.
- SHP actors and buildings use existing sprite atlas entries and indexed
  palette rows. Buildings use a single body frame (current frame with a
  frame-zero fallback), never select another view because of the camera.
  A vertical, yaw-only quad faces the viewer's world position; its bottom
  center remains fixed while its height and width preserve the sprite's
  aspect ratio. Height is estimated from the sprite pixel scale and the
  existing building dimensions query (not a recovered 3D model).
- VXL actors use bounded exposed-face meshes of the existing parsed voxel
  body, rotated by the actor's facing. Meshes are cached per map/device.
  This is true volume, but still a provisional static-body rendering path.
- Read existing presentation snapshot and terrain. No simulation RNG,
  commands, serialization, network protocol, or lockstep logic changes.

## Local verification checklist

1. Build/check the client and run the four new first-person geometry tests.
   The focused tests cover orientation from four quadrants, bottom anchoring,
   zero-distance safety, preserving sprite aspect, and camera orthogonality.
2. Run several ordinary skirmishes without the environment switch. F6 must
   keep its normal existing behavior; visuals, input and save/load remain
   unchanged. With the switch, F6 should toggle only on a normal offline
   skirmish battlefield; verify menu, campaign, network and replay are not
   affected. Check that WASD/arrow keys never issue RTS orders while active.
3. With actual assets, walk a full circle around a small house, a wide
   industrial building, and a high tower. The same art should face the
   camera throughout, remain vertical and grounded, and scale with distance.
   Look up and down; check palette/index transparency and occlusion where
   a vehicle passes behind or in front of a sprite.
4. Walk onto ramps and along different terrain elevations; inspect texture
   orientation, cliff seams, map edges and near clipping. Check that the
   preview cannot move outside the playable terrain.
5. Observe a turning VXL vehicle, including one close to a building; its
   geometry should actually rotate with its body facing, rather than
   face the player. Check scale, grounding, color and yaw orientation.
6. Resize the window, toggle repeatedly, change maps, exit a match, and
   confirm that tactical position returns and that the graphics backend
   reports no shader/pipeline/bind-group validation failures.
7. Record screenshots at several angles and frame-time measurements in a
   dense skirmish. Report the first compiler or wgpu validation error, if
   any, before attempting art calibration.

## Known limitations / intended follow-ups

This is an uncompiled prototype. The authoring environment had no Rust
compiler or native graphics/game-data test setup; the first real build and
visual test must happen locally.

- Fixed-facing SHP buildings retain their original isometric painted roof
  and visible sides. They are not reconstructed 3D volumes. Their flat
  depth surface, bottom anchor and scale are approximations; broad or tall
  foundations may need per-type visual anchor/height overrides.
- A single body layer only. Separate building animations, walls, shadows,
  attached objects, effects, overlay terrain, bridge deck geometry, and HD
  replacement art are not implemented by this prototype.
- VXL raw bounds and facing need calibration with actual artwork. HVA
  transforms, turrets, barrels, animation and house-color remap ramps are
  not handled. Very large models or scenes are bounded and may omit
  geometry.
- Free keyboard camera, not physics-driven player movement. No mouse-look,
  attack, collision with buildings, gameplay HUD, or first-person unit
  controls. The preview intentionally displays all snapshot actors rather
  than reproduce tactical fog/shroud; never expose it to multiplayer.
- No performance claim: the regular tactical pass still runs and the
  perspective vertices are rebuilt per frame. Geometry budgets and the
  view radius are conservative initial guards, not tuned LOD.
- F6 and the environment flag are temporary developer controls, not a
  final UI design. The existing custom game data may require adjustments
  to visual anchors, atlas entries and transforms.
