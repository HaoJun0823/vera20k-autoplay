# AP074 — integrated AP022 behavior-recovery candidate

Base: AP072 `750426c41c2966cd860d0c7af378d7d2e17a33ac`. Includes AP073-A.
Capability reference: AP022 `deba49c`. No legacy second command issuer.

## Evidence and scope

User AP072 play report: variable execution enabled, 3/4 opening wells captured,
poor attack/defense/harassment coordination, overall better than AP070 and
worse than AP022. No AP072 replay was available for causal attribution.
AP071 archived trace has 337 same-tick direct Muster revision replacements,
not 337 proven interrupted missions. See the AP073-A evidence note.

AP022 `advance/ordinary.rs::run` retained effective native attacks,
evaluated ready contacts and weak native shots per actor, and acted on nearby
opportunities without waiting for an unrelated army cycle. AP072 has retained
native interfaces and useful assessment helpers but has only one permitted
duty issuer. This candidate ports observable capabilities into that issuer,
not the historical planner or its authority model.

| Runtime boundary | Source and change |
| --- | --- |
| L1 mandate lifetime | `demand.rs::stock_continues` records compatible immediate revisions; no purpose/key/deadline or core decision authority change. |
| L2 stock and priorities | `procurement.rs::allocate` requalifies before fresh leases, incumbent preference for open combat rows, nearby eligible defense before distant peers. `supply.rs::stock_qualified`, `advantage.rs::raid_actor_eligible` and allocation use a single open-stock stale-attack interruptibility query. No exact raid/attack/capture stolen and no live ready shot recalled. |
| L3 durable objective | `assignment.rs::Book::sync_continuing`, `tasking.rs::sync`: fresh TaskId/lease, retain local MissionId and negative retry constraint only after matching direct lineage, never old requests or terminal review. Applies to Muster, Rebuild, Defense, AirDefense, MobileStandby, not exact work. Compatible defense revisions retain a physical assembly anchor. |
| L3 local execution | `tasking.rs::field_actor` preserves a safe field leg through observed local fire, then re-samples remaining travel. Bounded visible economic contact opportunity uses short Move, not new Raid or remote Attack. MobileStandby uses existing ready-fire assessment; parasites retain special restrictions. |
| L0/L4 engineering | `safety.rs::CaptureRisk::with_control`, `engineer_current_approach`, `engineer_leg_safe`, `action_tools.rs::capture_detour`: shared current and learned control risk for direct entry, bounded detour and waypoint review. Current entry legality, site safety and final actual native-route prefix remain mandatory. `mandates.rs` / supply use the same bounded detour quote. |
| Host authority | `tasking.rs::filter` retains exact lease and duty checks; open field/standby Attack must be ready; contact waypoint must have current visible legal target and safe route. Safety/native admission still have last say. No fog object queries, no second command queue. |

Contact choices are reviewed on a deterministic actor-staggered 90-tick
schedule with at most three staging candidates, within 12 cells and a
waypoint within 10; native ready fire is checked on existing task period.
Defense contact list is capped (first 512 visible contacts, 32 home threats)
and distances are cached for sorting. Detour search retains existing 1800-step
budget; learned route checks add per-edge work. No claim of net CPU reduction.

## Known risk and acceptance

* Conservative safety may still defer the fourth well, especially when the
  real native prefix differs from visible geometry. Do not bypass native
  safety for the sake of four wells; record disposition and physical result.
* Incumbency may keep a less ideally positioned defender. New defense stock
  favors proximity, but existing exact operations and ready shots retain
  ownership. Coordination improvement remains to be measured.
* Economic waypoint may not yield a ready shot if the target moves, terrain
  or native motion changes. On target loss/unsafe leg the existing field
  retry and shelter path applies. No target ID inferred from memory.
* AP074 is a synchronous bounded slice, not completion of frozen SkyLyn:
  generic registered L0 SDK, full OA state/commitment and asynchronous
  result timing remain outstanding. No core responsibility migration has
  been hidden as a tactical patch.
* Two test fixture corrections: duplicate PRODUCTION_STEPS import and
  OverlayId type range mismatch. Other host test/build issues are unknown.

Compare AP022, AP072 and AP074 with one fixed map, seed, opponent, starting
seat, variables, rule settings, duration and same visibility model.
Retain logs and replay. First evaluate opening: wells attempted, captured,
held, ownership change, time to capture, abort reason, engineer paths.
Then evaluate actor footage: productive movement vs idle/Stop/retarget loops,
shot-to-previous-task recovery, visible local opportunity to actual effect,
attack/defense/raid concurrency and whether defense responds without
abandoning exact operations. Compare income, army losses, enemy pressure
and actual damage over like-for-like windows. No win-rate or strength target.
Require no cross-lease commands, duplicate stock, old receipts, or orders
after manual takeover. Check CPU/tick tail, query work and frame pacing on
the same replay horizon; allocation/mission counts alone are not outcomes.

Useful traces: ap072_capture_preflight (shared_approach true means the
same direct check also includes leg geometry, not an independent positive
test), ap072_capture safety disposition, ap073_stock_continuity,
ap073_mission_continuity, ap072_duty_replace, ap074_field_contact,
ap071_field, native admissions and effects. The continuity auditor accepts
older Muster events and the new open combat goal family.

Validation performed: Python skylyn_review test discovery 173 passed.
Rust test attempted with project cargo runner, but cargo is not installed
in the editing environment. No Rust binary or runtime result claimed.
