# AP084 — Local conventional pressure and regional control

AP084 is an activity-recovery slice over AP083. It modifies the SkyLyn
decision adapter and portable L0 advice only, not the host game rules or
the production/lease ownership. AP022 remains the behavioral reference.

## Runtime behavior

- Muster and MobileStandby actors reuse their existing field lease. Current
  visible compatible direct-fire contacts are ranked: protect nearby income
  or home, assist a threatened or firing ally, economic target (including
  production and yard), ordinary combat contact. Regional safety admission
  and the current local engagement assessment remain mandatory.
- Stagger the pressure search on 30-tick intervals. Ordinary choices respect
  the existing 90-tick routine cooldown; an observed protective opportunity
  can replace a non-protective movement leg, but not an already admitted
  ready shot. At most two live field approach legs for a given contact are
  considered; distinct uncovered contacts win within a priority class.
- Evaluate each candidate before choosing: visible/reachable coordinate,
  one to ten cells of travel, meaningful closing distance, not target cell,
  outside modeled minimum range and safe under existing envelopes.
  Prefer geometry consistent with the selected native direct weapon's
  reach, then closer posts. This heuristic is not a shot guarantee:
  only observed native Ready allows Attack. On a real arrival with another
  viable step, the actor can continue without a full quiet-post dwell. No attack-move, speculative
  vehicle chase, new strategic Raid or risk exemption.
- Observed outlying friendly/passive economic or strategic asset anchors
  now add local control value alongside mineral cover. Do not choose the
  anchor cell itself. A physically arrived controller retains a useful
  safe post until another incumbent, lost value, a ready shot or a viable
  pressure step changes the local decision. A merely nearby unsafe contact
  does not invalidate a useful post.
- Clear stale MobileStandby handoff suppression when the obsolete native
  attack has actually disappeared (or become a ready shot for normal
  evaluation). Do not keep a fresh unit on hold for the entire old timer.
- AP083 scout/escort ownership, AP082 investment and AP081 defense and
  garrison behavior are preserved. No new specialist attack owner.

## Verification

The Python activity audit distinguishes a pressure proposal, matching native
movement and reduced distance, arrival, and native ready attack under the
same actor/task/target/post/start identity. Asset retention requires an
observed arrived controller, not a planned post. Stale handoff release is
reported separately when the old native target is gone.

Run focused Rust core tests and native host tests when the Rust toolchain
is available. For later controlled AP022/AP084 duel comparison, compare
actual field arrival, protection response, pressure engagement, useful
asset occupancy, idle time and losses. This patch has no match-strength
claim and does not override conservative risk envelopes.
