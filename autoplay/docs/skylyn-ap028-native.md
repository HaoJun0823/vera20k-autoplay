# AP028 — Temporal advantage / native ownership

Parent AP027: 6563be7fc3d7df61bd33bd082fb8132e98f398ff. Native candidate;
no changes to the retail rules, engine replay schema, external command ABI,
or WASM module. AP028 is enabled by default only when AP026 and AP027 are
enabled. AUTOPLAY_SKYLYN_AP028=0 restores the old policy branches in this
binary, not the old executable or its timing.

## Contract and ownership

| Level | AP028 contract | Native implementation |
|---|---|---|
| L0 | Native live phase, cargo, build quote, actual armor and local observed enemies; no hidden state | Observation, asset_ops, combat_value |
| L1 | Opening horizon, conditional benefit, finite recovery, aggregate exchange | skylyn-core/tempo.rs |
| L2 | Existing budget and exact engineer selection; duration-aware cheap early infantry; one primary force | composition / asset_ops / ordinary |
| L3 | Existing reconnaissance and cohort leases, independently reviewed progress | recon / ordinary / mining |
| L4 | Native harvest owner, ready-only artillery, bounded dog contact, regional veto | mining / fire_support / safety |

All newly requested orders still go through the existing native authority,
tracker, outbox and safety boundary. The five-key player hand-off is not
changed. Native owner facts are read from Observation; tactical rules are
portable integer functions without engine handles or IO. L0 is still the
native adapter, not a fully portable world snapshot.

## Behavioral hypotheses

**Mine economics.** Native SearchOre / Harvest / ReturnToRefinery / Dock is
the first owner, including scanning empty or newly depleted cells. AP028's
ordinary ore-truck pass bypasses the legacy global assignment, standby and
raid-district veto logic. Either actual payload or meaningful movement is
progress; a two-post oscillation is not. Review every 15 ticks: no new
Harvest during normal progress, only after 900 ticks without progress in an
active mission or 450 in idle (minimum 450 between attempts). Never replace
Enter/Unload/service or user-controlled units. Retry into local visible
reachable ore or a safe current-cell native Harvest request; full cargo
uses the current cell to re-enter the native FSM rather than an outbound
long journey. Native admission/effect must be checked on replay. Live
compatible fire (actual target or native in-range) can still trigger
withdrawal, using outward live safety first. Memory remains available to
the legacy experiment and economy/escort observations, not a blanket ban
for new ordinary ore trips. Slave miners keep their own original deployment
director. Cash settlement, ore materialization and dock traffic remain
native; no synthetic profit credited. The two-position detector does not
prove three-position cycles or route congestion are resolved.

**Timing.** 0–5399 sim ticks (120 simulated seconds at 45 Hz) or until the
first observed combat vehicle (excluding harvester) ends early composition.
Vehicle development evidence is sticky for the match. Actual core emergency
and local counter paths precede speculative portfolio. The initial scout
uses the existing infantry production line, then concrete engineer
opportunities and cheap useful direct anti-infantry lines. Score combines
anti-infantry output per 90 ticks, durability, price and native base build
duration including live BuildSpeed/Ares modifiers. It is a relative quote,
not exact house/factory completion ETA. No fixed retail unit name or
assumption of an unseen tank. No requirement to always build an engineer
before the refinery; actual wallet commitments win. Other native tech and
emergency routes can still legitimately propose specialized infantry.

**Public assets.** Authored startup cash (paid only under native owner
conditions), recurring cash and actual ParaDrop/AmerParaDrop technology get
priority. Startup and recurring cash keep AP026's real travel/value quote;
paradrop is a separate priority, not invented credits or immediate
paradrop availability. Hospital and repair facility require a damaged
compatible own unit below 75% HP and no same-kind service already owned.
This is a provisional demand proxy, not a full repair-capacity estimator.
Initial-map priors authorize scouting a location only. The site survey,
purchase, standby and assignment filters share this demand rule. For
neutral immediate-benefit sites, a single mobile gun currently targeting
another own non-engineer permits a contest window; native engineer entry
risk, fixed guns and multiple covering mobiles still gate. On renewed
sight an old engineer failure circle no longer blocks actor-specific checks;
unseen failure memory has a 900-tick lifetime. Spy memory and native
control/terrain checks are unchanged. A future capture or proposal is not
a cash receipt.

**Cohorts and real counterfire.** Non-home discretionary ordinary fronts
seek 4–6 fighters, 50% strength margin in allocation, a majority physically
inside the 10-cell assembly region AND required observed points, not a
single firing member. Launch count is stricter for small armies; new
discretionary fronts are constrained to one until the roster reaches 18.
Existing operations, local defense, joint and specialized owners retain
their native duties. Reinforcements use existing gathering posts. L4
estimates compatible hostile fire from the actual or projected firing post,
not just the target: one weapon alternative per visible hostile, actual
armor, milli-HP, 90-tick output, and vested nearby friendly support. It
does not count a whole distant army. The new regional value check replaces
the old generic summed-strength isolation heuristic. Native-ready
low-risk shots remain possible while the main wave gathers. Risk thresholds
are hypotheses; special effects are uncertain, projected lines are not
native path predictions, and the short-radius/capped work budget trades
accuracy for performance. At most 96 visible enemies and 48 local support
actors per assessment.

**Rear support.** Rule-derived long-range ground vehicle reach (>=7),
not a name test. No automatic AttackMove or out-of-range Attack admission.
Native ready shot can remain; never drive into the objective because the
screen disappeared. The early support review catches old native chase
or march, returns from observed exposure, and screen-backed owner selects
a reachable explicit rear post. Specialists whose native task is still
exclusive remain with their task review. Long-range naval and flying
owners are not subjected to the new generic attack gate.

**Dog contact.** Existing recon director, not a new commander. A healthy
dog with a reachable visible compatible infantry contact may attack,
prioritizing engineers and ready/near targets. Other visible lethal
envelopes deny the interception; short contact lease 240 ticks, post-release
retry cooldown 180. A wounded or unsafe dog is released to reconnaissance
or a reset post. Dedicated reservations prevent role planner competition.
Does not force attack every rifleman or bypass native weapon/authority
admission.

## Receipt / manual validation

At log startup require candidate=AP-028 parent=AP-027 contract=4 and
skylyn_tempo_policy enabled=true (false for paired control). Validate
earlier parent policy receipts too. AP028 sample/proposal tags:
ap028_miner_observation, ap028_miner_resume, ap028_opening_scout,
ap028_opening_infantry, ap028_dog_contact, ap028_dog_release,
ap028_support_reset, ap028_cohort, ap028_region_veto. They are not success
receipts. Pair with native economy, ownership and terminal replay facts.

Use same seed/map/slots/start cash/rules/profile/binary, AP028=0 vs 1,
first 2700, 5400, 9000 and 12000 ticks. In particular focus on replay seeds
380085953 (loss), 380400312 (terminal unknown), 380151718 (survival/win
control). Run beyond the early cap only when required to see V3 or actual
midgame attrition. Check native mining cargo/deposit changes, liquid
cash/credit/debt, time of first oil ownership not first click, how many
shooters actually gather, engagement loss per investment and meaningful
HP effect. Do not make win-rate claims from three selectively supplied
replays.

Rust tests added in portable core; local execution is the owner's build
step. Python review/benchmark and patch integrity are checked here.
