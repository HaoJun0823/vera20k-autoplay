# VERA20k — Project contract

VERA20k is a cross-platform Rust reimplementation of the Command & Conquer:
Yuri's Revenge engine, using original retail rules and assets.

The goal is a reliable game that plays like the original by default, with easy
online play and optional extensions.

## Git

Check actual Git, worktree and process state before mutating, and verify current source
before trusting past conclusions. Never alter another task's files, refs or processes;
find the cause of a failure in a file you didn't touch.

Start `feature/<topic>` from fetched `origin/main` in a checkout of its own and commit
validated increments; never commit or push to `main`. Publishing needs user or goal
authority; PRs target `main`. Remove a worktree or branch only once its work is merged
or saved, with `git worktree remove` and `git branch -d`, never forced.

After each fetch, fast-forward the main checkout (`merge --ff-only origin/main`) when it
is on `main` with no tracked changes and no Cargo run from it: sessions load this
contract from it. Its `ini/`, config and `LOCAL.md` are machine-local.

## Tests and builds

- **Build discipline.** All checkouts share one build lock. Batch edits, then run
  one focused test run per change set. Start CI or Release workflows only when
  asked.

Before opening a PR, run only focused tests that cover the change. Do not pass
`--profile fast` or `--release` to `cargo test`, `cargo check`, or
`cargo clippy` (unless explicitly requested): the default `test`/`dev` profiles
compile much faster (`[profile.test]` uses `opt-level = 0` with `debug_assert!`
active, whereas `fast` inherits `release` `opt-level = 3` and splits the cache).
Use `--profile fast` only for runnable targets (`cargo build`/`run --profile fast`,
or Wasm/Android `cdylib` iteration builds), and `--release` only for
timing/benchmark builds or when explicitly requested.

Run Cargo builds and tests through `python -m tools.cargo_run -- <cargo arguments>`
so worktrees share the compile lock.

Before a large build, run
`python -m tools.cargo_run --trim-cache --dry-run --if-low-space`. This checks
free space immediately and previews cleanup if the reserve is short.
Keep `CARGO_TARGET_DIR` unset or shared and rely on the runner's
[free-space retention](tools/README.md#cargo-ownership-and-labeled-builds).

## Gameplay changes

Give shared state one owner and keep simulation deterministic. Handle invalid
external data gracefully and switch optional gameplay features on at runtime.

Match `gamemd.exe` on player-visible rules, mechanics, and feel — not its
execution strategy or exact intra-tick object (`LogicVector`) order. Prefer
data-oriented, system-by-system parallel phases with deterministic deferred
commits over preserving single-tick object interleaving; intra-pass reordering
and one-tick cross-object visibility shifts are acceptable when player-visible
rules and lifecycle invariants hold. Determinism means identical state across
peers, platforms, and thread counts on the same build, not an unchanged state
hash across refactors.

Finish one player-visible gameplay chain per PR. Maintain a concise
[checkpoint](.agents/skills/_shared/handoff.md) for sustained work.

## Platforms and shells

This repository is the engine. For each platform it keeps only the Rust entry
point and the native half of the bridge to the platform (Android:
`android/lib_main`, `android/lib_mappic`, `src/util/android_*`). Platform
projects, the platform-language half of a bridge (Kotlin, Swift, ArkTS, ...),
icons, splash art and other app assets, packaging, signing and app releases
belong to a shell, not here: official apps in
[YuriPlanet/vera20k-shell](https://github.com/YuriPlanet/vera20k-shell); other
apps that embed the engine, such as the launcher, keep their own. Desktop
installers and `integrations/launcher` stay here until they are moved.

A bridge is a contract of package, class, method and symbol names. Change the
engine side first, keep it compatible or name in the PR the shells that must
follow, then update every shell that carries the other half. Never put
material under a platform holder's NDA, such as Nintendo's Switch SDK, in a
public repository.

## Critic review

Run one independent, read-only critic after validation and before merging each PR.
For gameplay or online-play PRs you prepare, run it before opening the PR.

Give the critic the request, exact commit and diff, relevant evidence, and validation
results. The critic reports actionable findings with sources and impact, marks them
confirmed or plausible, and lists coverage gaps.

The owner handles builds, fixes confirmed issues in the change, and verifies the fixes.

## SkyLyn development knowledge (domain adoption)

For SkyLyn/AutoPlay behavior, architecture, Host adaptation, reusable
tools or validation, use the authorized umbrella repository before
making a meaningful design choice. The reviewed source for this adoption is
SkyLyn v2.0 at `0a44fc14dfa63895e2c2a3e9413716a9b8d2d416`, Skill 0.5.0,
DR-002 revision 0.2. A later source requires an explicit version review,
not an assumed update. Locate the actual supplied checkout (or a maintainer-
specified `SKYLYN_ROOT`); do not assume a sibling path or fetch anything
without authority. If unavailable, request the source/path, not the answers
again. Read its AGENTS.md, seven baseline files on first architecture
integration, Skill, QUICK-REFERENCE, and relevant original clauses.

Before asking about a material design choice, run
`python <actual-skylyn-root>/skills/skylyn-development/scripts/knowledge.py --repo <actual-skylyn-root> decision "<topic or ID>"`
(or use DECISION-INDEX and verify the original and later qualifications).
Reuse settled applicable decisions and take reversible delegated engineering
choices; raise only the new conflict, missing authority or blocking gap.
For ownership, policy and L0 extensions consult DR-002, RM-021–023 and
delegation-and-l0.md. D01–D08 are confirmed directions; A/P/M candidates
do not override frozen v2.0. No serial approval chain or separate runtime
owner is added by this workflow. The engine's existing authority, native
effects, build lock, Git and publishing restrictions above remain binding.
Record source, route/decision IDs, actual owner/call path, evidence and
limits. Cross-domain reuse follows the umbrella sharing/ under SHARING
v1.1; don't duplicate canonical policy or publish restricted originals.
Local active plan: [SkyLyn Native development](autoplay/docs/skylyn-development.md).
