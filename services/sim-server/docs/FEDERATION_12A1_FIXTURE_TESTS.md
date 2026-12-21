# Federation 12A.1 — Controlled native fixtures

**Base:** 12A (local commit 4e77bba; tested applied base d7ce680a38). Headless only. No client integration, no production feature request.

## What the supplied 12A hardware evidence proves

The supplied ZIP was read and its summary JSON checked independently. Release, Ryzen 9 7950X3D CCD1, CPUs 24–31 (4C/8T), 500×500 source, four 250×250 owners, one unattended human +119 AI, explicit fixed FFA. All four natural trials have matching serial/parallel final hashes, activity, object trajectories and ledger summaries under the existing necessary parity checks.

| Seed / repeat | Serial / parallel elapsed | Traffic |
|---|---:|---|
| 24301 / 1 | 2.534× | idle |
| 24301 / 2 | 2.593× | idle |
| 24311 / 1 | 2.487× | idle |
| 24311 / 2 | 2.489× | idle |

Paired median ≈2.511×, range 2.487–2.593×. This isolates the effect of concurrent native owner steps on the same split problem: it is strong evidence for the scheduling mechanism, not yet for a seamless battlefield. Short and sustained 12A pressure had 2.496× and 2.499× matching idle speed ratios but failed their preregistered positive crossing thresholds. No actual transfer load was exercised. Preserve these runs as failed traffic gates.

The live AI pressure filtered out every candidate at every due frame. The restrictions on targets, rearm, relationships, ammo, active effects, status and object type are real, but the old logs cannot establish which individual predicate rejected each unit. The new shared eligibility diagnostic preserves the exact original checks in the same order, reports the first rejection category for each supported live AI tank, and does not relax any condition. Pressure profiles = eligible + first target rejection + first rearm rejection + other first rejection. The Windows unittest path separator issue is fixed.

## Why a controlled fixture is necessary

An arbitrary live AI match is not an appropriate oracle for a transport subsystem if no unit happens to exercise it. Use bounded, explicitly non-stock test-only creation of actual native MTNK objects at known map positions. The source belongs to global player 0 (whose native House bindings already exist in every region); an optional defender belongs to a genuine local competitor. This is not a disconnected miniature combat simulator, an entity mock, or a fabricated crossing. Owner-local creation uses the standard native world spawn method, validates ownership, type, coordinates, health, logic/occupancy and lifecycle, then captures normal identity and player data. The production migration adapter still performs its original safety checks and native freeze, admit, retirement and identity commit. The regular AI remains running. No changes to native combat, rules, FFA, networking, or default playable behavior.

The three controlled fixture kinds:

- **handoff:** spawn at a legal paired gate. If the normal native arrival check already proves the source is live, occupied and resting, reserve and fence that exact gate; otherwise submit a normal move and wait for the existing real arrival check. Subsequent movement into the destination is a native final-leg order. The corresponding global ID must survive a real transaction, and destination local ID is recorded only after actual retirement and commit. This is a targeted handoff test, not proof of cross-boundary pathfinding.
- **march:** spawn 12 lattice steps inside the source gate; reserve a real gate and use ordinary native pathfinding/movement and handoff. Native arrival is mandatory. Uses the unchanged migration restrictions.
- **pursuit:** spawn a source tank and an enemy native MTNK eight lattice steps inside the receiver's gate. Submit the existing logical pursuit operation through the trusted offline coordinator; do not alter native target visibility or damage. Verify actual migration, routed attack dispatch and the real native target latch. A latch is evidence of a real attack target, **not evidence that damage was applied or that a projectile travelled across an open seam**. AI may act, targets may disappear, or visibility may refuse the command. Preserve those outcomes. Direct cross-seam weapon/splash correctness and 100v100 simultaneous combat remain future open-geometry tests.

Directed links pair even columns with the next column (x), or even rows with the next row (y), avoiding opposing injections into the same paired gate. There must be the requested number of actual candidate gate pairs for each link; otherwise boot fails explicitly. Native occupancy and existing reservations still apply at each wave. Blocked gates, rejected births, and unsupported payloads are reported, not retried by cheating or changing rules. At most 16 slots per link/wave and 4096 fixture attempts per run. Waves are scheduled in advance after warmup. Units are not deleted to manufacture additional capacity. The current global 128-journey limit and 16-gate-per-link limit remain.

## New evidence

`strict-fixture.csv` records one row for **every** planned slot, including blocked or ineligible attempts: source/destination owner and gate geometry, native creation status and IDs, optional direct arrival proof, actual global identity, requested journey/pursuit admission, actual crossing frame and destination native ID, and native attack dispatch and latch receipt counts/first frames.

`strict-activity.csv` adds live-pressure diagnostic counts and tagged fixture attempt, birth, eligibility, queue, completion and target latch counts. The standard aggregate crossing count alone is no longer sufficient to qualify a fixture; a naturally occurring unrelated crossing cannot satisfy its gate. The analyzer validates the exact schedule and all requested slots, unique fixture object identities, crossing frame and destination receipt, totals/frame watermarks and serial/parallel parity. It automatically requires at least one tagged verified crossing on every fixture run and at least one tagged native target latch for pursuit; explicit higher minimums cannot lower these defaults. Per-frame injection, crossing and latch costs have separate timing subsets. Receipt consistency is necessary evidence, not exhaustive native game state equivalence.

## One build; start with the short suite

Use the same executable path resolving approach from 12A. Build once in the updated worktree:

```powershell
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
python -c "from pathlib import Path; from tools.cargo_run import resolve_binary; print(resolve_binary(Path.cwd(),'vera20k-federation','release'))"
$exe = "PATH_TO_NEW_RELEASE_EXE"
$retail = "PATH_TO_RA2_ASSETS"
$source = "PATH_TO_EXISTING_120_SOURCE_MAP"
$layout = "PATH_TO_EXISTING_2X2_LAYOUT_JSON"
$common = @("--exe",$exe,"--ra2-dir",$retail,"--source-map",$source,"--layout",$layout,"--cpus","24,25,26,27,28,29,30,31","--workers","3")
python -m tools.federation_12a1_suite @common --tier smoke --out evidence/12a1-smoke
```

The preset suite is for 2×2 maps. It runs serial/parallel in paired runs and collects all results even when individual traffic minimums fail. If the smoke suite fails, send **12a1-smoke.zip**; do not spend time repeating the historical natural runs. The lower-level command remains flexible for other square partition counts and seeds.

| Preset | Fixture plan | Fixed minimum |
|---|---|---|
| handoff-x | 600 ticks; frame 80; 1 tank/link, horizontal | 2 tagged crossings |
| handoff-y | 600 ticks; frame 80; 1 tank/link, vertical | 2 tagged crossings |
| march-x | 800 ticks; frame 80; 1 tank/link | 2 tagged crossings via native movement |
| march-y | 800 ticks; frame 80; 1 tank/link | 2 tagged crossings via native movement |
| pursuit | 1000 ticks; frame 80; 2 attacker/defender pairs/link | 4 tagged crossings and 1 target latch |

After the appropriate short tests pass, use new output paths. Full matrix can be run with `--tier full` (includes short tests), or select only the harder cases to avoid duplicate testing:

```powershell
python -m tools.federation_12a1_suite @common --scenario wide-wave --scenario burst --scenario sustained --scenario pursuit-burst --out evidence/12a1-load
```

| Preset | Fixture | Fixed minimum |
|---|---|---|
| wide-wave | 16 gates/link, one wave at frame 200, 32 slots | 32 tagged crossings |
| burst | 8 per link every 128 frames, 2400–3200, 112 slots | 16 tagged crossings |
| sustained | 16 per link every 256 frames, 1200–7200, 768 slots | 64 tagged crossings |
| pursuit-burst | 4 per link every 128 frames, 2400–3200, 56 slots | 8 tagged crossings and 2 target latches |

Neither 768 slots nor any request count implies simultaneous active actors or crossings. Report achieved counts, slot conversion, active/inactive/actual crossing timing, timings above the frame budget, and blocked/rejected categories. These prescribed stress windows do not assert a natural battlefield's actual duty cycle. No timing from an unqualified fixture should be presented as an active-traffic speedup.

For one fully configurable pair:
```powershell
python -m tools.federation_12a @common --cases serial parallel --ticks 600 --warmup 60 --window 60 --fixture handoff:x:80:80:1:1 --require fixture_crossed=2 --out evidence/12a1-one-handoff
```
Use `--dry-run` to inspect commands (no native execution). Repeat with `--seed 24301 --seed 24311 --repeat 2` only after correctness.

## Remaining gates and limitations

1. Confirm fresh native spawn contract and committed transfer receipts at 1 tank/link in both orientations. If fresh MTNK fails transfer eligibility, the exact first rejection reason is now recorded; repair the real adapter only after investigating native state preservation.
2. Confirm movement from inside the region, not just a gate-local handoff. Confirm pursuit/target latch independently. None of these alone proves damage equivalence.
3. Once current path is actually stressable, measure paired parallel speedup under increasing achieved traffic. Compare actual active-phase costs with quiet periods and stress deliberately sustained and multi-link demand. A short battle is plausible but occurrence and duration are empirical, not assumed.
4. 12B still requires open seam geometry. 12C still requires a native same-work battle oracle, cross-boundary weapon/target/occupancy semantics, real hit/kill/damage receipts, and no silent unsupported effects before claiming equivalence. No claim of 100v100 at a continuous seam, stock retail map compatibility, or 120 human clients.

## Validation here

The supplied 12A evidence is actual hardware data; this turn's 12A.1 work has **not** compiled or executed natively (no Rust toolchain/retail content in the editing environment). Python benchmark/fixture audit and existing parser tests passed; both command plans dry-ran with a generated smaller source/split. New Rust tests cover window constraints, one-way gate choice, reservation exclusivity, and the fact that a gate arrival is not itself a crossing. They await the user's real build.
