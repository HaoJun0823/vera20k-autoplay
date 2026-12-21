# 11R.2 — fix Battle / global FFA policy mismatch

Base: 11R.1. The supplied native Release test built successfully and ran on
eight logical CPUs. The ordinary 120-seat case naturally ended at 8,790 frames;
the strict playable four-owner case failed at frame 26 for seed 24301 and four
additional seeds, reporting an unsupported competitive alliance. There is no
measured strict speedup yet.

## Cause and scoped policy

The server uses a native Battle launch. The native base-establishment logic
(`src/sim/world/house_base.rs`) can invoke `computer_paranoid`; the native
diplomacy routine (`src/sim/house_diplomacy.rs`) can then ally AI Houses against
human Houses. The observed first offending pair was not collected, so the
precise invocation has not been traced on the retail fixture, but the enabled
native path conflicts with 11N's fixed-FFA ledger.

The authority server now explicitly selects a **Battle-derived fixed FFA**
profile: keep the existing Battle load and all its other rules; set the loaded
`General.AlliesAllowed` to false before the first native frame. The stock
native Computer_Paranoid gate already observes this flag. A mode that bypasses
the flag is refused. Do not enable AINearestEnemy, which also changes target
choice. Do not erase the graph after native frames, waive the invariant, or
modify each AI's simulation. Startup and graph-generation validation remain;
an authored/unsupported competitive alliance still fails, with native tick
and offending directed House names (and region for the playable path).

The playable path always enables the profile, including direct library entry.
The one-owner comparison explicitly opts in via `--fixed-ffa`; its guard
checks the same competitive graph at boot and after writes. No per-frame pair
scan if the graph did not change. All ordinary default modes and upstream
Simulation code remain unchanged. The client source-map/rules asset handshake
is computed before the server-only profile is applied; the client is a
non-simulating presentation runtime, not a peer executing another ruleset.

This is not team/diplomacy support. The future global diplomacy owner must
serialize alliance intents, synchronize native ally masks and fog/targeting
effects, and support team-aware global defeat/victory. Local AI must not make
unpublished decisions about global relationships.

## Validation and quick retest

Use the existing 11R fixture and the same eight logical CPU IDs; no new maps,
retail content or protocol changes. First check a short 120-frame run to
cross the previously failing frame. On Windows, from the patched worktree:

```powershell
python -m tools.federation_11r_run --fixture-dir "D:/11R" --ra2-dir "D:/RA2" --cpus "24,25,26,27,28,29,30,31" --out "D:/11R2-smoke" --ticks 120 --warmup 0
```

Use the actual existing fixture/content directories. A successful smoke must
have 120 real frames for the monolith, 120 for each of the four owners,
global_committed=120, 120 competitive seats, income conservation, and
`diplomacy=fixed_ffa` in both completed run manifests. This is only a startup
regression test, not evidence of 2x performance. If it completes, run the
same command with a new output directory, `--ticks 9000 --warmup 300`.
Natural match endings remain valid outcomes, never fabricated fixed-work
success. A shorter fixed limit is diagnostic only under the existing 9,000
frame gate. The 11G/11R.1 Battle numbers used different diplomacy rules,
so do not mix them with the newly matched FFA timing comparison.

Development validation: 107 federation Python tests and 3 authority Python
tests passed; actual map/layout dry-run passed and showed the matched profile
argument on the monolith. Python tests cover the matched profile manifest and
rejection of old unmatched data, including early endings. Focused Rust tests cover native
rule selection and directed alliance guard behavior:
```text
python -m tools.cargo_run -- test -p vera20k-authority --lib fixed_ffa_tests
```

The development environment has no Rust compiler or retail runtime; the
focused Rust tests, native 120-frame startup smoke and performance run must
still be executed on the test machine. Source diagnosis is not native proof.
