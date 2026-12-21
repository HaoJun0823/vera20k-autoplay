# Federation 12A.2 minimal validation — handoff-x (gate failed, preserved)

Base: 12A.1 `fa1177a837`. Patch commit: `2543810394`.
Binary SHA-256: `cfffbe15155f149b5939b47282596ad926f88ec2c814c39fc80cdad050b245cd`.

Run: `python -m tools.federation_12a1_suite --scenario handoff-x --fail-fast \
  --out evidence/12a2-handoff`, CPU 24-31, 500x500 source / 2x2, 120 seats,
fixed FFA, Hard, seed 24301, 600 ticks. Only serial + parallel (2 native runs).

## Outcome

Both native runs completed normally; serial/parallel samples match
(`regional_samples_match=true`), S/P elapsed = 2.587x. The single preset
FAILED its 2-crossing gate (`fixture_crossed=0`, `SMOKE_EXIT=1`) and is
preserved as evidence. Per the 12A.2 document, the remaining smoke scenarios
were NOT run because handoff-x did not pass.

## What the repair fixed, and what still blocks it

`source_diagnostics` (identical in all 4 slots):

```
reject=ineligible_ammo_reload|ineligible_status;
rule_ammo=-1; initial_ammo=-1; current=-1; max=-1;
pristine=true; dock=false; reload_start=80; reload_duration=0
```

The ammo-object predicate is now satisfied (12A.1 rejected at
`ineligible_health_or_ammo`): all ammo fields are -1 and pristine=true.
Two independent native-construction default states still violate the strict
pristine contract:

1. `ineligible_ammo_reload` (first reason): the adapter requires
   `ammo_reload_timer == CdTimer::default()` (start=-1, duration=0), but
   native construction (`world_spawn/construction.rs:140`) uses
   `CdTimer::started(construction_frame, 0)` -> observed reload_start=80.
2. `ineligible_status`: `disguise_state().is_some()` is always true because
   construction (`game_entity/construction.rs:135`) installs a
   `DisguiseRuntime` on every unit (disguised=false but object present).

`handoff_status=not_queued` in all slots; no queued/frozen/admitted/committed
status and no crossing receipt. The S/P ratio here is measured under zero
fixture traffic and is NOT active-traffic evidence. No condition was relaxed.
