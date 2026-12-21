# AP078: open field activity and basic coordination
Base: `6dea6948f6db855a7e8dca6825697365d8de8849` (AP077).
This is an independent implementation along the existing SkyLyn contracts,
not a transplant of AP022 behavior code.

## Witnessed AP077 gap
The supplied AP077 run had 58 field-leg proposals, 49 legs with a
native-matching progress sample, and 37 with an observed arrival. 125
NoQualifiedPost samples and 680 Hold samples are not independent missions.
At tick 9600, 30 combat bodies were sampled idle; 16 were Defense members.
At tick 11212 the core alarm appeared, then yard loss was recorded at 11219.
The final production-facility loss was sampled at 11520. AP077's profile
label remained AP-073 even though AP077 handoff receipts were present.

## Implementation and boundaries
- Existing ordinary ground MobileStandby actors may run field deployment
  using **Standby**, not a fabricated Rally/Attack/Capture authorization.
  The journal remains owned by the exact live duty. No new command owner.
- L0 field guidance: compatible currently visible targets, publicly authored
  exploration sites and unrevealed possible duel starts. No inference of
  actual hidden enemy start; no object-target order from authored IDs.
  Up to four guides; twelve expensive actor/route candidates per category;
  at most 32 ranked native post checks per replan. A safe transit must
  reduce distance to a real guide, instead of arbitrary wandering.
- Open field actors do not occupy home ore indefinitely solely for its value.
  Local target checks, observed motion, recall and final admission remain.
- A visible engineer near friendly economic/home assets contributes to L1
  defensive demand, and changing threat count wakes review. Defensive
  approach filters out weapon-incompatible targets, prefers engineer
  contacts, and remains subject to native reach and threat assessment.
- Preserve qualified same-demand or directly compatible capture
  assignments during the approach, not just after native Capture starts.
- Include native crushing in incoming danger as a local two-cell caution
  distance, not an asserted weapon range or prediction.
- Quiet, positively valued garrison posts can use one existing body; exposed
  posts retain three-body entry and two-body mobile reserve constraints.
- If a real native-ready mobile response is available at no more than a
  third of current credits, narrow readiness product alternatives to that
  capability during an infantry-heavy deficit. L2 still decides against
  actual free budget, native producer availability, and authorization.
- New activity audit separates native-matching progress, arrival, idle
  at an observed post, product requests and producers. Historical logs
  without objective labels are marked Legacy.

## Verification
On the AP077 archive, 186 Python audit tests passed, including three new
activity-audit tests. Three new Rust tests cover local authorization,
transit value and quiet garrison policy; Rust toolchain unavailable here.
No runtime, win rate, resource advantage or CPU improvement is asserted.

## Acceptance and next work
Same map/seed/opponent settings when feasible: compare time from usable
stock to meaningful movement, actual garrison occupants, pressure effects,
capture-site success, protection of yard/factories, unit composition and
capital deployment with CPU tick overhead. Do not use raw commands as
success evidence. A dedicated scout ambush policy, persistent multi-unit
local suppression, and wider technology development still need work.
