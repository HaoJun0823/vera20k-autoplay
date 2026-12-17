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
  resolved slope and level data. The 60x30 diamond is sampled in an affine
  inset region of its opaque rows, not at its transparent mathematical tips;
  the same UV plane spans both triangles. A single surface per cell avoids
  conflicts between a textured surface and a near-coplanar underlay. A solid
  radar-color tile remains the fallback for missing/invalid atlas entries.
  Simple cliff seams approximate steep boundaries. Terrain is real geometry.
- SHP actors and buildings use existing sprite atlas entries and indexed
  palette rows. Buildings use a single body frame (current frame with a
  frame-zero fallback), never select another view because of the camera.
  Ordinary units still use a vertical, yaw-only quad. Buildings now use a
  subdivided camera-facing folded impostor: undo their painted, V-shaped
  contact baseline; infer the lower silhouette from the existing indexed
  frame (or estimate it from Foundation); give the image wings shallow
  world-space depth; and fold a conservative lower band along the terrain.
  The texture remains the same single SHP frame from any direction.
  Horizontal pixel scale and vertical ART Height hint are independent,
  with bounded correction. A soft, map-aligned foundation contact shadow
  alpha-blends into the ground without writing depth.
- VXL actors use bounded exposed-face meshes of the existing parsed voxel
  body, rotated by the actor's facing. Meshes are cached per map/device.
  This is true volume, but still a provisional static-body rendering path.
- Read existing presentation snapshot and terrain. No simulation RNG,
  commands, serialization, network protocol, or lockstep logic changes.

## Local verification checklist

1. Build/check the client and run the first-person geometry tests.
   The focused tests cover orientation from four quadrants, bottom anchoring,
   zero-distance safety, preserving sprite aspect, camera orthogonality,
   the grounded building profile and its missing-mask fallback, and opaque
   affine TMP sampling including extra-plane offsets.
2. Run several ordinary skirmishes without the environment switch. F6 must
   keep its normal existing behavior; visuals, input and save/load remain
   unchanged. With the switch, F6 should toggle only on a normal offline
   skirmish battlefield; verify menu, campaign, network and replay are not
   affected. Check that WASD/arrow keys never issue RTS orders while active.
3. With actual assets, walk a full circle around a small house, a wide
   industrial building, and a high tower. The same art should face the
   camera throughout, and the folded lower edges should sit on the terrain.
   Compare ground contact and painted facade angle, especially on a broad
   industrial concrete pad and city buildings with V-shaped bases. Rotate
   near a tall, narrow tower and look up: the roof is still the original
   painted SHP, not recovered geometry. Check palette/index transparency
   and occlusion where a vehicle passes behind or in front of a sprite.
   For A/B screenshots with corrected terrain and the old flat building
   cards only, restart with `VERA_FP_FLAT_BUILDINGS=1` (unset for default
   folded geometry).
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

The initial preview was tested locally and the screenshots showed the
original V-shaped building feet appearing to float above terrain. This
follow-up corrects that geometry, but this revision has not been compiled
or run by its author: the authoring environment has no Rust compiler or
native graphics/game-data test setup. The updated build and visual test
must happen locally.

- Fixed-facing SHP buildings retain the original painted roof and visible
  sides. They are not reconstructed 3D volumes. The folded contact profile
  is heuristic: a shallow ground band cannot semantically distinguish all
  paving from walls. Unusual silhouettes, overhangs, large pads, irregular
  foundations, art with no usable indexed mask, and steep terrain may need
  per-type visual anchor, height, fold-width or ground-mask overrides.
  The shadow is an approximate footprint, not a reconstructed cast shadow.
  Its single quad may clip on steep terrain. No collision changes.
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
  perspective vertices are rebuilt per frame. Building silhouette profiles
  are cached, with a bounded Foundation-only fallback when the cache is
  full. Folded building meshes have more triangles than flat cards. Geometry
  budgets and the view radius are conservative guards, not tuned LOD.
- F6 and the environment flag are temporary developer controls, not a
  final UI design. The existing custom game data may require adjustments
  to visual anchors, atlas entries and transforms.
