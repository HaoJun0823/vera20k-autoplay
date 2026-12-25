# VERA20K WASM Host / ReferenceBot baseline (W0)

Recorded 2026-12-25 (UTC+08:00). Scope: freeze the already-running guest and
the existing WASM host changes before adding a ReferenceBot and a host-enforced
standard-player contract. This is evidence about the baseline only.

## Source and preservation

| Item | Fixed state |
| --- | --- |
| Engine working branch | `feature/wasm-standard-reference` in `E:/Projects/vera20k-wasm-standard` |
| Engine ancestor | `8af9a9dd981a2c5afae04e80b1e3c6adb890194a` (`docs: propose initial scope for independent WASM AI`) |
| Uncommitted changes carried into this branch | 32 tracked files + `src/sim/ext_modules/bot_diagnostic.rs`, byte-copied from the dirty `wasm-ai/engine-budget-recovery` tree |
| Untracked baseline patch | `E:/Projects/vera20k-wasm-reference-runs/w0-baseline-20261225-2152/snapshot/engine-tracked.patch`; CRLF text form is not used for re-application |
| Existing working tree | Left untouched at `E:/Projects/vera20k-engine-budget-recovery`; no reset, checkout or cleanup |
| SDK dependency used by this guest | `83628381d659f7b490ebba450504f7770864b642`, recorded in its `Cargo.lock` |
| Local SDK repository | `E:/Projects/wasm-sdk`, separate clean `main` at `62ff7101f489691dc89c7961472f24f6eb2dd4bd` (not substituted for the pinned SDK in this baseline) |

The 32 imported tracked changes remove WASM operation/time metering from the
existing working copy. They were preserved as a baseline, not created by the
W0 packaging, and are not evidence that the new ReferenceBot passes. The
untracked `tools/ai_proxy/` directory in the old tree is not required by the
build and was not copied. The new worktree has the complete code needed by
the baseline host build.

## Immutable artifacts

Baseline snapshot directory (outside all repositories):
`E:/Projects/vera20k-wasm-reference-runs/w0-baseline-20261225-2152/`.

| Artifact | SHA-256 |
| --- | --- |
| `snapshot/skylyn_bot-b09597.wasm` — preserved current guest | `b09597bed579f887cb72ba741bd313da2dd3e952726a5a43782296360421cb53` |
| `snapshot/w0-sim-bench.exe` — labeled host from the dirty baseline source | `5f2571274eac33cb2cdfd3a750a57c2adc2b87341e6290489d246abca9b1840c` |
| Current SDK pin | `83628381d659f7b490ebba450504f7770864b642` |
| `Death.mmx` local resource | `e8174e8ff5fae62b40da452efcb112d21762db5491de96eeac7f5202f7febd43` |
| `Arena.mmx` local resource | `ed5fa0d7ec4b5e2d8a7110a0fff6cad413ae0437c62521c3c75fd9bc7422c874` |
| Local `ra2md.ini` | `fc81fa90548c155e62be9947e62f538a58a28a046f5793a2dff10e285da75e31` |

The old tick-16 failure is preserved in the prior review package and in
`E:/Projects/skylyn-vera20k-runs/tick16-locate-20261225-2112/` and
`C:/sly-05/normal-host-smoke-v1.log`. It used SHA-256
`e4ed7d61af746aee2eded7d46d0f97c74c4b5d0758fd9e455b71617ccfe82064`,
which is not the preserved candidate. No claim is made that this baseline
fixed that historical Trap.

## Toolchain and entry point

- Native host: `cargo 1.99.1 (5f94df478 2026-08-27)`, `rustc 1.99.1 (58cf8f9c3 2026-10-13)`, x86_64-pc-windows-msvc, compiled with `--locked --profile fast`.
- Run builds in the engine checkout only through `python -m tools.cargo_run -- build ...`; the baseline build used label `w0-baseline` and command `build --locked --profile fast --bin sim-bench`.
- Labeled executable resolved with `python -m tools.cargo_run --resolve sim-bench --profile fast --from-label w0-baseline`.
- Toolchain facts and complete build status are in the build's `manifest.json`.
- Retail data directory: `I:/SteamLibrary/steamapps/common/Command & Conquer Red Alert II` (existing user-provided local data; binaries and game data are not in the Git tree).
- The baseline runner is the real `sim-bench` executable, not a Python emulator.

## Literal baseline run

From the labeled executable's directory, using the preserved candidate:

```text
sim-bench.exe --scenario skirmish --map Death.mmx --seed 1592590337 --ticks 90 \
  --computers 7 --bot 1=<snapshot>/skylyn_bot-b09597.wasm --difficulty hard \
  --threads 2 --ra2-dir "I:/SteamLibrary/steamapps/common/Command & Conquer Red Alert II"
```

The 40-tick run was identical with `--ticks 40`. Exact argv, exit codes, and
hashes are in the baseline run manifest. `sim-bench` selected the existing
public bot seat: house `Computer1`, launch seat 2. The host loaded Death with
10 houses (7 computer seats), 217 live objects.

| Requested ticks | Host exit | Bot result | Frame count | More observed in raw stdout |
| --- | ---: | --- | ---: | --- |
| 40 | 0 | `stopped=no`, `stop_tick=-` | 40 | seat active with full raw domains, deployment proposal and `skylyn sent` at tick 1 |
| 90 | 0 | `stopped=no`, `stop_tick=-` | 90 | same startup evidence; no expected or unexpected stop line |

`ops_p50/p99/max` report zero under this budget-removal baseline, in a host
built with the existing uncommitted change. That counter is not evidence that
no work or commands happened. This run is a startup/lifecycle regression
baseline, not proof of complete economy, building, production, combat, S-mode
permission enforcement, or long-run acceptance. The candidate is not the new
ReferenceBot.

## Boundary for W1 onward

- The independent ReferenceBot is to be written from scratch against the
  official SDK and run through a real bot seat; do not link AP022/SkyLyn into it.
- Conformance probes drive real engine paths. Unit tests can document API
  semantics, but cannot substitute for true host runs.
- First classify every result as C (compatible, currently open bot seats) or S
  (host-enforced standard-player contract). Do not present C as S.
- Preserve the historical failure repro; do not spend rounds retrying the old
  bytes without a new diagnostic signal.
- Keep full raw runs outside the repository; commit compact manifests and
  conclusions with their hashes and exact commands.
