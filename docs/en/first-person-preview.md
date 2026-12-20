# Experimental FPS / TPS control proxy

Optional native desktop, offline skirmish only; default off. The classic RTS
renderer, command payloads, simulation, rules, network, world hash and saves
are unchanged. No art is distributed with this patch.

## Enable and control

Set `VERA_FIRST_PERSON=1` before launching. Optionally set
`VERA_FIRST_PERSON_ASSETS` to the local model-pack root containing
`assets_3d/` (not that subdirectory itself). Example (PowerShell):

    $env:VERA_FIRST_PERSON = "1"
    $env:VERA_FIRST_PERSON_ASSETS = "D:\Games\RedShift-5D-Assets"
    # Launch your normally built VERA executable.

In a normal skirmish, select exactly one commandable mobile unit and press
F6. Infantry uses FPS (own body hidden); vehicles and aircraft use a trailing
TPS camera. F6 without an eligible selection opens the read-only observer.
V in observer mode attaches to the retained eligible selection. F6 or Escape
returns to tactical view; the saved tactical camera is restored.

| Input | Attached | Observer |
|---|---|---|
| Mouse | FPS: relative free-look and centered reticle; TPS: free aiming reticle | Optical yaw and pitch |
| Right-drag / arrows | TPS orbit / optical yaw and pitch; FPS arrows also look | Arrow keys: optical yaw and pitch |
| Wheel | TPS follow distance (3.5–9 cells) | - |
| Space | Native Stop | - |
| WASD | Extend native Move destinations before reaching the previous goal | Move camera |
| Left click | Native entity Attack or exact ground ForceAttackCell, only when admitted and in range | No command |
| Ctrl + left click | Native forced attack or admitted ground cell | No command |
| Page Up/Down | Increase/decrease vertical FOV (55–90 degrees) | Change optical height |
| Escape / F6 | Detach and restore tactical camera | Restore tactical camera |

Red means an admitted in-range native attack; green means out of range,
forbidden, no target, or an answer not yet available from the home runtime.
A matched attackable entity gets a red dashed screen-space bracket around
its rendered bounds; the targeted visible entity and controlled unit show
actual health percentages. This bracket is not a geometric silhouette.
FPS defaults to a 78-degree vertical FOV and centered free mouse look on
desktop; TPS defaults to 72 degrees and retains the free pointer.
Infantry reads actual window mouse deltas, recenters near an edge and ignores
the generated warp event. When native warping is unavailable, a supported
relative grab can be used; the browser uses its Pointer Lock callback.
Neither view movement nor cursor recentering issues unit commands. Move and
Attack still cause turning through the original rules.
It is not a reload/ready indicator. Click submits an existing Attack mission,
not a per-shot FPS hit: release no longer immediately cancels a quick click.
Space, a new movement goal, or exit can end the mission through ordinary
native orders. A click before the next draw waits for that exact pointer's
ray; changing the pointer cancels the pending click. A real trigger always
rechecks native admission. A ground hit with no object uses the native
ForceAttackCell command without Ctrl, provided the exact visible cell is
legal and within range. Ctrl retains the range-clamped farthest legal
cell; sky/misses and forbidden entity targets do not silently turn into
ground attacks. The preview cache matches ground cells distinctly.
Held movement looks ahead 4 cells for infantry, 6 for vehicles (shorter
native destinations on failure), and renews at 1.75/2.5 cells before
the endpoint or on a significant direction change. The entry tick
driver services this proxy when the world is home before lending.
There is no independent Turn/SetFacing command; Move and Attack cause native
turning. The camera does not force an entity to rotate. No handpad backend is
added; the view and direction helpers are platform-independent input seams.

## Resource priority and bounds

1. Local external GLB, then external VXL (+ optional same-name HVA), using
   the deployed infantry variant when available, object ID and then ART Image alias (uppercase names).
2. Original VXL from the rules catalog (atlas fallback), native turret slot and barrel elevation, body grounding and ART turret pivot.
3. Existing SHP frame, including the previous grounded building impostor.
   `VERA_FP_FLAT_BUILDINGS=1` retains its diagnostic flat-card override.
4. If none can be drawn, the object is not pickable by this geometry pass.

Temporary vertex or cache pressure must not substitute an isometric SHP
for an admitted external model. No model LOD/downsampling: VXL meshes retain
the exact voxel grid and merge only same-color exposed faces. Full external
meshes outside the camera frustum are conservatively culled by bounding
spheres. The frame budget is the lower of six million vertices and the
device's maximum buffer size (in vertices); cache and per-model parsing
limits still guard pathological allocations. The cache distinguishes
deferred from missing/invalid and evicts only entries not referenced by the
current frame. At hard limits a model may be omitted, not coarsened.
External VXL uses its embedded palette
(6-bit expands by left shift), static
frame-zero transform and bounded exposed-face/greedy meshes. A local pack is
never added to the retail asset manager or rules. GLB supports static single
node, indexed triangle primitives sharing one material and embedded PNG;
unsupported formats fall back. No external URLs or arbitrary relative paths
are read. GLB is recentered in the horizontal plane and grounded. Each
successfully rendered model uses the stable object identity for picking.
Separate camera, asset/cache and input state never enter the simulation.

## Live map scenery

The perspective renderer additionally reads the retained OverlayGrid and
TerrainObjectStore, not the static authored map-pack list or the detached
EntityStore. Ore/gems use the native display-image selector, live density
and atlas frame, laid as a slope-conforming textured decal. Walls/crates use
the actual cell overlay frame, including wall connection/damage and house
remap. Terrain objects use native live/death, stage, damage and crumble
frame selection and their retained ground coordinate. Intact static trees
prefer a matching named external VXL/GLB when available; otherwise native
atlas cards are used. Sprite cards are approximate, not reconstructed 3D
geometry. On a wall or tree hit the proxy can propose the native owning
cell (not a fabricated actor ID), with the same live command admission.
Bridge and rubble overlay coverage remains separate work.

Community model source: RedShift-5D Assets,
https://github.com/xcjk-tofuture/RedShift-5D-Assets . The external pack has
asset-specific rights; consult its LICENSE.md and each source/attribution
file. Obtain required authorization, retain attribution, and do not include
the assets in a patch or redistribute them just because they are public.

## Known initial-integration limitations

* Static external models and native HVA frame zero; no dynamic part mapping,
  full animated infantry, weapon viewmodel, damage variants, snow variants,
  aircraft banking, or underwater rendering. The native turret/barrel pose
  shares the grounded body origin and ART pivot; final attachment, slope/recoil and elevation require visual verification.
* Model mesh generation and draw/picking are CPU-side and bounded, not yet
  profiled. TPS optical position follows smoothly; full wall collision is not implemented. SHP triangle picking
  approximates the card and does not alpha-test each pixel.
* The visibility filter conservatively removes concealed/disguised objects
  and blackens unavailable cells. This is not a certification of RTS fog
  equivalence. Unit/target admission is revalidated before every command.
  The detached presentation copy never answers a live entity query. The
  preview uses a kept native range/admission answer for the exact published
  generation, actor, target and force-fire input, or green when unavailable.
  Forced fire also matches the ray point; unmodified ground fire matches its cell. Before a worker tick is lent, the
  last rendered aim is answered while the live world is home. A real trigger
  always revalidates against the home runtime; a preview is never authority.
  This fixes the debug-build detached EntityStore panic.
* The perspective pass now reads retained SHP bullets, free Anim frames
  (published world coordinates) and laser beams. Missing/voxel-only bullet
  art, particles, electric arcs, waves, attached building animations,
  native translucency and exact effect anchor alignment remain incomplete.
  Conservative visibility and a fixed budget may omit effects.
* Window recentering and fallback relative capture require OS/backend
  testing; when both are denied, absolute look remains available inside the
  window only. Relative capture is temporary, not a persistent RTS lock
  setting. Controller binding, original cursor-art integration, special
  actions and network/campaign support remain deferred. Do not expand the
  mode's eligibility until local tests and visibility review pass.

## Focused verification

Use the project build wrapper, not a direct cargo invocation. On the
supplied baseline the commands to try are:

    python -m tools.cargo_run -- check --locked
    python -m tools.cargo_run -- test --locked -p vera20k-app-input first_person --lib
    python -m tools.cargo_run -- test --locked -p vera20k-app-presentation first_person --lib

If the wrapper requires a test-group feature for the render geometry tests,
use the repository's app-presentation render test group. Run the normal input,
presentation, render and deterministic simulation regression suites as well.
These commands and real GPU validation must be completed on a Rust-enabled
machine; patch-application checks alone do not establish compilation.

Manual acceptance: test ordinary RTS with mode disabled; missing/invalid
pack; GAWEAP/GAPOWR from all angles and distance; native VXL with independent
turret yaw; missing model SHP fallback; FPS/TPS camera height; WASD and
release; hostile/friendly/hidden/out-of-range targets; force-fire at ground
and a weapon-range boundary; AA vs aircraft; underwater target eligibility;
death, ownership change, focus loss, pause/menu, save/load and map changes.
Inspect submitted commands and replay/state hashes, not only the camera.
Confirm no unexpected Stop/Attack on view-only transitions, no network or
replay admission, no GPU validation errors, and no regression with flag off.
