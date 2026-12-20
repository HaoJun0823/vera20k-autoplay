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
| Relative mouse / arrows | Optical yaw and pitch | Optical yaw and pitch |
| WASD | Propose short native Move goals | Move camera |
| Left click | Native Attack, only when admitted and in range | No command |
| Ctrl + left click | Native forced attack or admitted ground cell | No command |
| Page Up/Down | - | Change optical height |
| Escape / F6 | Detach and restore tactical camera | Restore tactical camera |

A green crosshair means a native attack candidate, red means out of range,
gray means unavailable. It is not a reload/ready indicator. Attacks are
existing mission commands, not per-shot FPS hits. Release/exit attempts
ordinary Stop when the proxy has a movement goal or matching active attack.
A click released before simulation admission can leave the ordinary attack
mission running. Stop can cancel all native movement and combat intent.
There is no independent Turn/SetFacing command; Move and Attack cause native
turning. The camera does not force an entity to rotate. No handpad backend is
added; the view and direction helpers are platform-independent input seams.

## Resource priority and bounds

1. Local external GLB, then external VXL (+ optional same-name HVA), using
   the object ID and then ART Image alias (uppercase names).
2. Admitted original VXL and available turret/barrel parts in the unit atlas.
3. Existing SHP frame, including the previous grounded building impostor.
   `VERA_FP_FLAT_BUILDINGS=1` retains its diagnostic flat-card override.
4. If none can be drawn, the object is not pickable by this geometry pass.

External VXL uses its embedded palette (6-bit expands by left shift), static
frame-zero transform and bounded exposed-face/greedy meshes. A local pack is
never added to the retail asset manager or rules. GLB supports static single
node, indexed triangle primitives sharing one material and embedded PNG;
unsupported formats fall back. No external URLs or arbitrary relative paths
are read. GLB is recentered in the horizontal plane and grounded. Each
successfully rendered model uses the stable object identity for picking.
Separate camera, asset/cache and input state never enter the simulation.

Community model source: RedShift-5D Assets,
https://github.com/xcjk-tofuture/RedShift-5D-Assets . The external pack has
asset-specific rights; consult its LICENSE.md and each source/attribution
file. Obtain required authorization, retain attribution, and do not include
the assets in a patch or redistribute them just because they are public.

## Known initial-integration limitations

* Static external models and native HVA frame zero; no dynamic part mapping,
  full animated infantry, weapon viewmodel, damage variants, snow variants,
  aircraft banking, or underwater rendering. The native turret/barrel pose
  uses its real yaw but offsets require verification against actual assets.
* Model mesh generation and draw/picking are CPU-side and bounded, not yet
  profiled. No camera wall collision or interpolation. SHP triangle picking
  approximates the card and does not alpha-test each pixel.
* The visibility filter conservatively removes concealed/disguised objects
  and blackens unavailable cells. This is not a certification of RTS fog
  equivalence. Unit/target admission is revalidated before every command.
  The detached presentation copy never answers a live entity query. The
  preview uses a kept native range/admission answer for the exact published
  generation, actor, target and force-fire input, or gray when unavailable.
  Forced fire also matches the ray point. Before a worker tick is lent, the
  last rendered aim is answered while the live world is home. A real trigger
  always revalidates against the home runtime; a preview is never authority.
  This fixes the debug-build detached EntityStore panic.
* Actual pointer confinement, controller binding, original cursor-art
  integration, special-action commands and network/campaign support are
  deferred. The native relative pointer callback consumes motion, but does
  not implement OS pointer locking. Do not expand the mode's eligibility
  until the local tests and visibility review have passed.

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
