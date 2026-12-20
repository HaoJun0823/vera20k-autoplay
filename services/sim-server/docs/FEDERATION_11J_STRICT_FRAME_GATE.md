# 11J — strict global frame fence (source implementation)

Base: 21bd0b8. User testing deferred to 11R (performance first, then real
client play after feedback). No new manual build requested now.

## Implemented

- New `frame_gate.rs`: one non-cloneable ticket per regional owner, fixed
  owner mask and finite frame limit, monotonic committed watermark. Owner
  arrival is accepted only for the next matching frame. Last arrival commits;
  other owners sleep on a condition variable, not a busy loop or entity lock.
- The existing `Host<Engine>` frame loop is reused. Optional strict gate checks
  a fresh native tick zero, validates native tick after each step, and publishes
  a projection/sample only after the common commit. Ordinary driver and its
  existing live diagnostic boundary callback are unchanged in behavior.
- Gate errors, owner failure, premature local match end, panic/unwind or a
  dropped owner ticket abort the strict group, retain the last committed
  watermark in the error, and notify all waiting owners. Startup release
  still occurs before joining parallel owners. This does not forcibly
  interrupt an indefinitely hung native computation.
- Opt-in `vera20k-federation --mode strict` for the finite unpaced
  independent-world experiment using the existing persistent owners. Old
  serial/parallel paths and joint diagnostics are not silently synchronized.
  Existing CSV schema retained; strict additionally emits
  `strict-sync-REGION.csv` (frame, fence elapsed time) and
  `strict-commit.csv` (verified final global watermark and count). Host
  elapsed time includes synchronization in strict mode. Fence timing includes
  mutex/notification overhead, not just sleeping. Manifest labels
  `strict_independent`; owner-frame totals are not global-frame totals.
  Failed groups do not emit successful completion manifests.
- The new scheduler does not allow old untagged commands, legacy live
  migration probes, or observers to enter its strict path. Tick-tagged
  command admission and causal phase boundaries are subsequent work.
  Nothing here changes the default game or the legacy network protocol.

## Test and acceptance status

New Rust tests exercise fast/slow owners, contiguous common frames, 32 owner
bits, cancellation, dropped owner release, invalid arrivals, and host
integration with silent clients and a premature native local end. These
are synthetic tests, independent of retail assets. Cargo and rustc are
not available in this workspace, so they have **not been compiled or run**.
Existing 83 federation Python tests and 3 authority Python tests passed;
git diff --check passed. Those regression tests are not a substitute for
the new Rust tests. Consolidate the Rust check and real run in 11R.
Do not report a measured synchronized speedup yet.

## Remaining

The current strict mode deliberately aborts on regional natural match
termination instead of inventing missing frames. An empty or defeated
region must participate correctly in the future global lifecycle. Adding
real global outcome semantics is a functional blocker, not solved by a
barrier. There is no playable shared world, tick-tagged ingress, phase-aware
cross-region resolution, or global committed client snapshot yet. The
controller currently supports finite headless runs, not live session
cancellation from a GUI; future live sessions must route shutdown directly
to the shared cancellation channel and join owners outside presentation.

Next 11K: canonical identity/roster and tick-assigned ingress on the
coordinated owner path, before native transfers and boundary phases.
The first real performance/output review is 11R, followed by native play
only if accepted. Do not ask the user to run this intermediate mode.
