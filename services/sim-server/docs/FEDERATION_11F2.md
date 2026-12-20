# 11F.2 — Native foreign House provisioning gate

Parent: 6924e18. Follow-up to 11F.1; this implements the first native
proxy path in the disposable async migration diagnostic, not a playable
foreign House. No core engine, protocol or normal skirmish changes.

## Native ownership

* Read the actual source local House's name, country, side and tech level on
  its owner thread. Only strings/scalars cross to the destination setup;
  owner IDs are interned only in their own runtime.
* The destination owner creates one new dedicated House using the existing
  public runtime registration seam. Refuse any reserved-name collision,
  incompatible country/side, missing home or incorrect role/identity.
  Initialize zero credits, no human/player/bot seat, country multipliers,
  and existing passive semantics. No starting entities are created.
* Coordinator checks the two real home names plus the destination proxy
  name with the 11F.1 HouseBindings contract before releasing either
  startup gate. This is a two-seat probe identity, not the live 120 roster.
* Native held, staged, revealed and finalized objects must have the explicit
  expected regional owner. Source still uses its actual local House;
  destination uses VERA_FED_PROXY_0, NOT its local seat. The old synchronous
  diagnostic remains local-to-local. No per-tick synchronization.
* Check proxy role, country, tech, distinct home, roster size and zero
  credits/available/spent throughout the diagnostic. One terminal scan
  verifies the admitted actor is its only actor at Finalize. There is no
  new per-frame entity scan in the gameplay or benchmark path.
* New native-proxy-house.csv evidence is mandatory for the async runner
  and checked against the other native receipts. Older 11E.6 receipts
  intentionally do not pass the new parser. The output explicitly sets
  combat_proxy=false, gameplay_transfer=false and performance_comparison=false.

## Hard boundary: parking vs combat

Native MultiplayPassive is not a generic remote authority role. It gates
AI/team production, defeat, credit income, combat scans, targeting, sight
and other stock systems. This proxy is a parking-only diagnostic: do not
enable live migration or route gameplay into it. A zero wallet check is
not proof that no House update or AI code ran. In particular, it cannot
be interpreted as testing fair cross-region combat or global economy.

Source audit:
- src/sim/world/sim_state_access.rs: register_house and passive harness seam.
- src/sim/house_state.rs: make_multiplay_passive, country multipliers.
- src/sim/world/house_defeat.rs: house_rung, house_holds_nothing,
  multiplayer_decision; passive exemption and global winner scan.
- src/sim/combat/combat_targeting.rs and greatest_threat.rs: passive
  target exclusions. src/sim/credit_income.rs uses passive guards.
- src/sim/ai_base_building.rs, house_strategy.rs, team_script_vm/ai_team_creation.rs:
  passive AI gates.

Next design: narrowly separate foreign authority from combat policy under
the opt-in region-authority feature; foreign player ownership must not
be modelled as human, defeated, passive, or a different player. Establish
a home-only House strategy/production/defeat policy, keep object targeting
and relationships intact, account for foreign kills/economy at home,
and audit other House consumers before enabling any combat proxy. Prefer
on-demand provision and a bounded directory, never 120 active AI copies on
each region. Do not claim this can be done with zero engine edits.

## Checkpoint and test policy

47 federation + 3 authority Python tests passed (receipt tests are synthetic).
Git diff --check passed. Rust/Cargo absent in this environment. Native
compilation and gameplay execution unverified; no perf gain measured.
Do not request intermediate full builds or 120-seat runs. User schedules
first concentrated real-device validation for 11G; reserve 11G.1 to fix
actual compiler/runtime defects. No guarantee one fix pass suffices.

Next: 11F.3 connect real migration transaction and global directory to
owner frame boundaries, with epoch fencing; 11F.4 supported moving unit
transfer and hydration; 11F.5 combat proxy, local AI/foreign accounting,
four-region projection; 11F.6 local server startup/client attach; 11G
compare equivalent 120-seat scenarios on 8 logical CPUs; 11G.1 fixes.
If combat proxy or native runtime has a fundamental blocker, stop and
reassess rather than silently enabling parking proxies for gameplay.

11G diagnostic command (save output, no need to run now):
```powershell
python -m tools.cargo_run -- build --release -p vera20k-authority --bin vera20k-federation
target/release/vera20k-federation.exe --migration-smoke-only
python -m tools.federation_bench --exe target/release/vera20k-federation.exe --layout federation-120-regions/layout.json --ra2-dir "E:/RA2" --out federation-11g-native --cpus 0,1,2,3,4,5,6,7 --native-async-probe-only
```
The final full benchmark instructions will be updated in 11G.

Apply 11F.2 incremental patch on 6924e18; if still at 1ae0c5b use
11E.5-to-11F.2 combined patch; cumulative patch on abbb7a1.
