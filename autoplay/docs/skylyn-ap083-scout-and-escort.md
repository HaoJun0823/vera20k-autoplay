# AP083 — Scout initiative, screen and patrol continuity

AP083 extends AP082 within the existing L0/L1/L2 task ownership and native
admission contract. The aim is to restore AP022-style local initiative, not to
claim equivalent match strength yet.

* Survey and exact Intercept share a short, visible-coordinate infantry
  interception tool. A step is at most eight cells, closes on a currently
  observed compatible harmless infantry contact, and ends one or two cells
  away rather than entering the target tile. Native Attack requires Ready.
  Lost readiness revokes pursuit. Other active raids/exact intercepts take
  precedence over speculative pressure watches. Existing watches can orient
  toward currently visible infantry approaching a useful asset; no predicted
  hidden enemy path is used.
* Crush-capable contacts enlarge the fragile scout safety envelope. Withdrawal
  uses a native reachable improving leg; insufficient evidence does not
  authorize a long chase. Safety and existing directive admission are retained.
* Quiet capture support can use a nearby idle non-line scout without consuming
  the last conventional line bodies. A guard may select a safe forward screen
  two to five cells from the currently observed engineer, outside the capture
  site, and only when progressing meaningfully. This does not block independent
  engineer capture, create a purchase, or promise protection from all enemies.
* Keep up to four recent completed local patrol posts per actor for 900 ticks.
  Prefer fresh safe posts; allow bounded fallback when no fresh post qualifies;
  economic opportunities retain priority. Clear the memory with the actor/task
  lifecycle. Existing patrol/field task is still the only owner.
* AP082 investment, production ledger and AP081 regional defense/garrison
  contracts are retained.

## Evidence

`audit_ap078_activity.py` now separates requested scout stages from same-lease
observed arrival, native exact stage from native Ready Attack, native escort
screen destinations from mere proposals, actual proximity of an allocated
non-line scout escort, and patrol arrival by fresh/revisited choice. None is
a kill, capture, win or production-delivery receipt.

Run `cargo test -p vera20k-skylyn-core` and the existing host tests in a Rust
build environment, then run controlled AP022/AP083 single-opponent comparisons
on the same map and seed. Inspect scout vehicle losses, duplicate pursuits,
engineer capture/escort continuity, native field arrivals and idle units,
AP082 delivery receipts and regional defense latency separately. No actual
match or Rust build has been run in the patch-generation workspace.
