//! The build list, and the wallet that pays for it.
//!
//! What the base builds is one ordered list, read top to bottom, and what it
//! may spend is the wallet minus what the lines have already been promised.
//! Those were one question before this module: the order was a chain of
//! conditions, each one reading the wallet of the moment, and a queue is
//! money the wallet has not been charged for yet — a build starts owing its
//! `Cost_Of` and pays it down as it steps (`sim::production::factory`), so
//! queuing costs the house nothing today. The same credits were therefore
//! spent twice: a structure was started with money the army had already been
//! promised, and the wallet never got to the price of a tank.
//!
//! Three numbers come out of here:
//!
//! - **What the house earns per minute**, measured: two samples of
//!   [`Observation::earned`] a window apart. It is what turns the list into a
//!   budget — a structure that costs a minute's income is a decision, not a
//!   reflex, and the log line the brain writes every ten seconds says how the
//!   house is doing rather than only what it holds.
//! - **What is still free**: the wallet minus [`Census::committed`], the
//!   money no line has been promised yet. Every gate below reads that and
//!   none of them reads the balance.
//! - **Whether the base is short of power**, counting the plants still
//!   building at the output they will have when they finish
//!   ([`power_short`]). A plant under construction supplies its `Power=`
//!   scaled by the health it has built, while everything it feeds draws in
//!   full — read naively that is a brownout for as long as the plant is
//!   being built, and the answer it produced was a second plant: the opening
//!   became two plants and one refinery.
//!
//! Determinism: integer arithmetic over the rules' arrays in their own order,
//! and the meter is a ring of samples keyed by the frame they were taken at,
//! so the same replay gives the same rate.

use std::collections::{BTreeMap, VecDeque};

use crate::rules::object_type::{FactoryType, ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::control::observation::Observation;
use crate::sim::intern::InternedId;
use crate::sim::production::ProductionCategory;

use super::build;
use super::census::Census;
use super::expand;

/// A minute at play cadence: the simulation steps 15 logic frames a second,
/// the rate every retail mode runs at, so this is the frame count a per-minute
/// figure is scaled over.
const FRAMES_PER_MINUTE: u64 = 900;

/// How far apart the meter takes its samples: three seconds. Close enough
/// that a rate is current, far enough that the ring stays short.
const SAMPLE_FRAMES: u64 = 45;

/// The shortest window the meter will extrapolate from: ten seconds. Under it
/// one deposit — or no deposit — is the entire sample, and a rate read off
/// that swings by thousands.
const MIN_WINDOW_FRAMES: u64 = 150;

/// How much history the meter keeps: one minute. A rate older than that is a
/// rate from a base that no longer stands.
const WINDOW_FRAMES: u64 = FRAMES_PER_MINUTE;

/// The house's income, measured rather than modelled.
///
/// A model would need the distance from the base to the ore, the harvester's
/// speed and how long a bay takes to unload — every one of them map- and
/// type-specific, and the answer is wrong in exactly the cases that matter (a
/// field that is running out, a bay that is too far away, a harvester that was
/// killed). The house's own books are simpler and always right: what it has
/// earned is the wallet plus everything `Spend_Money` has taken out of it.
pub(super) struct IncomeMeter {
    /// `(frame, earned)` samples, oldest first.
    samples: VecDeque<(u64, i32)>,
}

impl IncomeMeter {
    pub(super) fn new() -> Self {
        Self {
            samples: VecDeque::new(),
        }
    }

    /// Take a sample of `earned` at `frame`, if the last one is old enough.
    pub(super) fn sample(&mut self, frame: u64, earned: i32) {
        if self
            .samples
            .back()
            .is_some_and(|(at, _)| frame.wrapping_sub(*at) < SAMPLE_FRAMES)
        {
            return;
        }
        self.samples.push_back((frame, earned));
        while self.samples.len() > 2
            && frame.wrapping_sub(self.samples.front().map_or(0, |(at, _)| *at)) > WINDOW_FRAMES
        {
            self.samples.pop_front();
        }
    }

    /// Credits per minute over the window the meter holds, or `None` before
    /// the window is long enough to extrapolate from.
    pub(super) fn per_minute(&self) -> Option<i32> {
        let (first_frame, first_earned) = *self.samples.front()?;
        let (last_frame, last_earned) = *self.samples.back()?;
        let frames = last_frame.wrapping_sub(first_frame);
        if frames < MIN_WINDOW_FRAMES {
            return None;
        }
        let earned = i64::from(last_earned.wrapping_sub(first_earned));
        let window = i64::try_from(frames).unwrap_or(i64::MAX);
        let minute = i64::try_from(FRAMES_PER_MINUTE).unwrap_or(i64::MAX);
        i32::try_from(earned * minute / window).ok()
    }
}

/// What the wallet can actually spend this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Budget {
    /// What the lines have been promised and have not paid out yet.
    pub(super) committed: i32,
    /// The wallet minus the commitment.
    pub(super) free: i32,
    /// Credits per minute, when the meter has a window.
    pub(super) income: Option<i32>,
}

impl Budget {
    pub(super) fn without_reserve(self, credits: i32) -> Self {
        Self { free: credits.saturating_sub(self.committed), ..self }
    }

    /// Reserve an *accepted* new queue request against this frame's shared
    /// wallet. A building, soldier, aircraft and vehicle all see the same
    /// available credits; production itself charges later, so without this
    /// ledger each idle line can independently spend the entire snapshot.
    pub(super) fn try_commit(&mut self, cost: i32) -> bool {
        if cost < 0 || self.free < cost {
            return false;
        }
        self.free = self.free.saturating_sub(cost);
        self.committed = self.committed.saturating_add(cost);
        true
    }

    /// Account for already proposed same-frame purchases. This is debt,
    /// not an optional reserve which emergency code may release.
    pub(super) fn after_commitment(self, cost: i32) -> Self {
        Self { committed: self.committed.saturating_add(cost.max(0)),
            free: self.free.saturating_sub(cost.max(0)), ..self }
    }

    /// The same budget with `credits` held back.
    ///
    /// The yard reserves what it is saving for ([`super::build`]), and a
    /// factory that spends it is a house that never finishes the structure it
    /// decided on. One owner for "how much may the lines spend", so a caller
    /// cannot reserve money one place and spend it in another.
    pub(super) fn reserving(&self, credits: i32) -> Self {
        Self {
            committed: self.committed,
            free: self.free.saturating_sub(credits.max(0)),
            income: self.income,
        }
    }
}

/// Accepted-for-submission proposals still have to be paid by native factories.
pub(super) fn proposed_cost(rules: &RuleSet, obs: &Observation<'_>, out: &crate::sim::control::brain::Outbox) -> i32 {
    use crate::sim::control::intent::Intent;
    out.intents.iter().filter_map(|intent| match intent {
        Intent::QueueProduction { type_id } => Some(obs.object_type(rules,*type_id)
            .map_or(i32::MAX, |ty| obs.cost_of(rules,ty).max(0))),
        _ => None,
    }).fold(0i32,i32::saturating_add)
}

pub(super) fn line_proposed(rules: &RuleSet, obs: &Observation<'_>,
    out: &crate::sim::control::brain::Outbox, category: ProductionCategory) -> bool {
    out.intents.iter().any(|intent| match intent {
        crate::sim::control::intent::Intent::QueueProduction { type_id } =>
            obs.object_type(rules, *type_id).is_some_and(|ty|
                crate::sim::production::category_for_object(ty) == category),
        _ => false,
    })
}

/// Read the budget: the ledger's own commitment, the reserve the house will not
/// spend, and the wallet beside them.
pub(super) fn budget(
    rules: &RuleSet,
    obs: &Observation<'_>,
    census: &Census,
    income: Option<i32>,
) -> Budget {
    let committed = census.committed(rules, obs);
    // The reserve comes off here rather than at each gate, so every reader of
    // `free` — the build list's gates, the production lines' floors, the
    // ceiling on what one unit may cost — is answering about money the house is
    // actually free to spend. One owner, so a caller cannot reserve money in
    // one place and spend it in another.
    // Do not reserve a tank's price while the income chain is broken. With
    // the last refinery gone, the old one-vehicle floor could keep the free
    // wallet below the refinery price forever, even if the house had enough
    // actual credits to rebuild it. The same applies after the last harvester
    // is lost: its replacement must outrank the normal fighting reserve.
    let held = if census.refineries == 0 || census.harvesters == 0 {
        0
    } else {
        super::economy::reserve(rules, obs, income)
    };
    Budget {
        committed,
        free: obs
            .credits()
            .saturating_sub(committed)
            .saturating_sub(held),
        income,
    }
}

/// One kind of structure the list asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    /// Not an entry of [`STEPS`]: power is spliced in ahead of the list, the way
    /// native `AI_Choose_Building` (`0x004FE6F6..0x004FE943`) does it, because a
    /// brownout outranks every plan. It is a variant here so a spliced plant can
    /// be named by the same answer type the list's own entries are.
    Power,
    Refinery,
    Barracks,
    Weapons,
    Defense,
    Radar,
    Tech,
    /// A water-edge naval factory, only when native placement can find a berth.
    Shipyard,
    /// The plant an `Aircraft` line needs, read off `Factory=` rather than off
    /// a name list.
    Aircraft,
    /// The `OrePurifier=` structure (`[GAOREP]`): every load the bays take is
    /// worth more while one stands. Read off the rules' own flag, so a mod's
    /// purifier is answered by the same query.
    Purifier,
    /// The `FactoryPlant=` structure (`[NAINDP]`): `UnitsCostBonus=0.75` is a
    /// quarter off every vehicle for 2500 credits, which pays for itself the
    /// moment the house has a war factory running. Read off the flag, not the
    /// name: the industrial plant is a Soviet structure in retail and a mod may
    // put the key on something else.
    IndustrialPlant,
    /// `PowersUnit=` control centre; a `PoweredUnit=` robot is inert without it.
    /// The actual provider may have another name in a mod.
    RobotControl,
    /// The `SpySat=yes` structure (`[GASPYSAT]`): the whole map's radar, which
    /// the player can see. `[AI] AIBuildThis=no` says the *computer* does not
    /// build it — but auto play is a hand on the player's own base, and a
    /// revealed map is worth more to a player than to the AI that already has
    /// the map. So this step exists where the native AI's does not.
    SpySatellite,
    /// The `Cloning=yes` structure (`[NACLON]`): the cloning vats, which put a
    /// second copy of every infantryman the house trains into the field. Read
    /// off the rules' own flag, the same one `production_queue` reads to decide
    /// that a cloning house produces two soldiers per click, so the plan and the
    /// production line cannot disagree about which building does it.
    CloningVats,
    /// The `UnitRepair=` shed (`[GADEPT] UnitRepair=yes`): where a hurt vehicle
    /// stops being a loss. Without one the retreat has nowhere to send a
    /// damaged unit, and the army shrinks by every fight it survives.
    Repair,
    /// What the yard maker's `Prerequisite=` list asks for: the way back from
    /// a lost yard.
    Support,
    /// A building that grants a power which changes the map (`SuperWeapon=`,
    /// `NukeSilo=`): the plot a house buys once its wallet outruns its lines.
    Superweapon,
    /// A distinct second SuperWeapon= facility: Chronosphere, Iron Curtain,
    /// or Genetic Mutator, never an unwanted duplicate of the first plot.
    SupportSuperweapon,
}

/// When a step of the list is allowed to answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gate {
    Always,
    /// The bays have the harvesters that reachable ore supports: a second bay before the first
    /// one's harvesters is a bay with nothing to unload.
    HarvestersServed,
    /// The free wallet is past this. Throughput and tech are luxuries the base
    /// pays for out of a surplus, never out of the army's money.
    Free(i32),
    /// The house is earning more than its lines can spend: a wallet that is big
    /// once is luck ([`Gate::Free`]), an income the factories cannot turn into
    /// army is a bottleneck, and a bottleneck is the honest reason to buy
    /// throughput.
    Surplus,
    /// The base can replace what a push spends: a barracks and a war factory
    /// both stand.
    CanReplace,
    /// The tech stage: a surplus and an army worth unlocking types for.
    Tech,
    /// A strategic strike requires an operational army and surplus funds;
    /// a known enemy superweapon lowers the cash threshold.
    StrategicStrike,
}

/// One entry of the build list: what is wanted, how many, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Step {
    pub(super) item: Item,
    pub(super) want: usize,
    pub(super) gate: Gate,
}

/// The list, in the order a player builds a base.
///
/// Power is not an entry: it is spliced in ahead of whatever the list answers
/// ([`power_short`]), the way a player does it, because a plant is not a step
/// towards anything — it is what lets the other steps run.
pub(super) const STEPS: &[Step] = &[
    // Power first, as a step rather than only as the splice below. The retail
    // prerequisites say the same thing: `[GAPOWR]` needs nothing but the yard,
    // and every structure after it has `POWER` in its list — `[GAREFN]` most
    // explicitly. Naming it is also what makes the opening one plant: a plant
    // that is only spliced in when something else would brown the base is a
    // plant the base buys twice.
    Step {
        item: Item::Power,
        want: 1,
        gate: Gate::Always,
    },
    // The soldiers first: the barracks is the cheaper of the two, it is what a
    // dog comes out of — the only early answer to an enemy engineer walking
    // into the base — and it is what an engineer comes out of, and an engineer
    // is the one unit that pays for itself on the map's own buildings.
    Step {
        item: Item::Barracks,
        want: 1,
        gate: Gate::Always,
    },
    // Then the income. A bay with a truck at it is the whole of what the house
    // earns, and every step below this one is paced by the wallet.
    Step {
        item: Item::Refinery,
        want: 1,
        gate: Gate::Always,
    },
    // The war factory is part of the tech chain, not a throughput luxury: the
    // lab's own `Prerequisite=GAWEAP,RADAR,GACNST`, and the harvester the
    // second bay needs comes out of it.
    Step {
        item: Item::Weapons,
        want: 1,
        gate: Gate::Always,
    },
    // Then tech, as fast as the wallet allows: the plant an aircraft line
    // needs (which is also the Americans' radar — `[AMRADR]
    // Factory=AircraftType,Radar=yes`), the radar, and the lab the rest of the
    // tree hangs off (`[GAOREP] Prerequisite=GATECH,...`).
    //
    // Ahead of the defenses and of every second line, because the list answers
    // with the first step that is short and open: with a tower ahead of them
    // the house bought towers out of the money the lab needed, and the tech
    // stage never came.
    Step {
        item: Item::Aircraft,
        want: 1,
        gate: Gate::Free(super::economy::TECH_START_CREDITS),
    },
    Step {
        item: Item::Radar,
        want: 1,
        gate: Gate::Free(super::economy::TECH_START_CREDITS),
    },
    Step {
        item: Item::Tech,
        want: 1,
        gate: Gate::Tech,
    },
    // The shed that puts a damaged vehicle back in the line, once the tree is
    // open: a fight the army survives is still a fight it cannot repeat while
    // every hurt tank is parked for good. Ahead of the towers because a base
    // with no repair is a base whose army only ever gets smaller.
    Step {
        item: Item::Repair,
        want: 1,
        gate: Gate::CanReplace,
    },
    // Naval power is useful on a map with a legal coastline but should not
    // waste a fragile opening's first factory budget. Native placement is a
    // hard gate: an inland map gets no shipyard request at all.
    Step { item: Item::Shipyard, want: 1, gate: Gate::Free(6_000) },
    // A strategic weapon is a real arms-race decision, not the final leftover
    // after cloning vats, satellite, towers and three production plants.
    // The new gate skips it during the opening or an income collapse.
    Step {
        item: Item::Superweapon,
        want: 1,
        gate: Gate::StrategicStrike,
    },
    Step {
        item: Item::SupportSuperweapon,
        want: 2,
        gate: Gate::StrategicStrike,
    },
    // The second and third bays before the towers and the extra lines: the ore
    // a bay unloads is what pays for everything below it, and a house that
    // reaches the midgame on one bay earns a third of what it could.
    Step {
        item: Item::Refinery,
        want: 3,
        gate: Gate::HarvestersServed,
    },
    // The purifier, once the bays are there to feed it: `[GAOREP]` costs 2500
    // and is worth it only against three bays' worth of ore. After the refineries
    // rather than before, because a purifier pays a percentage of an income that
    // does not exist yet.
    Step {
        item: Item::Purifier,
        want: 1,
        gate: Gate::Surplus,
    },
    // The plant that takes a quarter off every vehicle. After the lab, because
    // `Prerequisite=NATECH,PROC,NACNST` puts it behind the whole tree, and
    // behind a surplus because 2500 is the army's money until the war factory
    // can spend it on something cheaper.
    Step {
        item: Item::IndustrialPlant,
        want: 1,
        gate: Gate::Surplus,
    },
    // The spy satellite, which the native computer does not build and a player
    // would: the whole map on the radar. After the tree, because it needs the
    // lab, and behind a surplus because 1500 is an army's worth.
    Step {
        item: Item::RobotControl,
        want: 1,
        gate: Gate::Surplus,
    },
    Step {
        item: Item::SpySatellite,
        want: 1,
        gate: Gate::Surplus,
    },
    // The cloning vats: every infantry the house trains arrives twice, so the
    // step pays for itself against a barracks that is already running. Behind
    // the surplus and after the lab, because `Prerequisite=YATECH,YACNST` puts
    // it behind the whole tree and 2500 is an army's worth.
    Step {
        item: Item::CloningVats,
        want: 1,
        gate: Gate::Surplus,
    },
    // Ground to stand on, once the tree is open: before that the same money
    // unlocks the rest of the tree, which is worth more than a second tower.
    //
    // Six, not two. Two towers is a 1v1's ring; seven houses send seven times
    // the raids, and the towers are the only exchange that costs the house
    // nothing but credits — measured, a 1v7 with two towers lost its war
    // factory and barracks in the first ten minutes, stopped replacing its
    // army, and its fighters fell from 95 to 10.
    Step {
        item: Item::Defense,
        want: 2,
        gate: Gate::CanReplace,
    },
    // Once the core economy and lab exist, surplus can fund a second
    // repair bay (for several wounded vehicles) or aircraft pad (for a
    // larger rearming air force). These are conditional capacity purchases,
    // never part of the cash-starved opening.
    Step { item: Item::Repair, want: 2, gate: Gate::Surplus },
    Step { item: Item::Aircraft, want: 2, gate: Gate::Surplus },
    // Throughput, once the wallet says the factories cannot spend it. Every
    // extra factory shortens a build by `[General] MultipleFactory=`.
    Step {
        item: Item::Weapons,
        want: 3,
        gate: Gate::Surplus,
    },
    Step {
        item: Item::Barracks,
        want: 2,
        gate: Gate::Surplus,
    },
    // The way back from a lost yard, bought while the yard still stands: last,
    // because it is insurance against a loss the house has not had.
    Step {
        item: Item::Support,
        want: 1,
        gate: Gate::Free(super::economy::SUPPORT_MIN_CREDITS),
    },
];

/// The list's answer, and the entry of the list it came from.
pub(super) struct Chosen<'r> {
    /// The index of the step in [`STEPS`], which is what a hold names: an item
    /// appears more than once (the first war factory is a `want` of one and the
    /// second a `want` of three), and holding "a war factory" would hold the
    /// wrong one. `None` for the spliced power plant, which is no step at all.
    pub(super) step: Option<usize>,
    pub(super) item: Item,
    pub(super) ty: &'r ObjectType,
    pub(super) type_id: InternedId,
}

/// The structure the list wants now, keeping the one it wanted before while
/// `held` still stands.
///
/// A gate that opens on the wallet closes again as soon as the wallet is spent
/// — [`Gate::Surplus`] is the obvious one — so a list that re-decides every
/// frame answers a different entry on every dip: the surplus for a second
/// factory became a defense the moment the wallet fell under the line, and the
/// factory was never bought. A house does not do that. It decides and then
/// saves for the thing it decided on, and that is what `held` is: the same
/// entry, for as long as it is still short, whatever the wallet does in
/// between.
///
/// Power is not held: it is spliced in ahead of this by the caller, because a
/// brownout outranks every plan the house has.
pub(super) fn answer<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    census: &Census,
    budget: &Budget,
    held: Option<usize>,
) -> Option<Chosen<'r>> {
    answer_where(rules, obs, census, budget, held, |_| true)
}

/// The same ordered, hold-aware plan with a long-lived strategic purchase
/// policy. Filter *before* picking: skipping an unaffordable luxury after
/// choosing it would hide useful refinery, factory and defensive steps below.
pub(super) fn answer_where<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    census: &Census,
    budget: &Budget,
    held: Option<usize>,
    admits: impl Fn(Item) -> bool,
) -> Option<Chosen<'r>> {
    answer_where_available(rules,obs,census,budget,held,admits,|_,_|true)
}

pub(super) fn answer_where_available<'r>(
    rules:&'r RuleSet,obs:&Observation<'_>,census:&Census,budget:&Budget,
    held:Option<usize>,admits:impl Fn(Item)->bool,
    available:impl Fn(&ObjectType,InternedId)->bool,
)->Option<Chosen<'r>> {
    // A held entry that is no longer short, or that the house can no longer
    // build, falls through to the list: the hold is a promise to save for
    // something, not a promise to wait for something that is already there.
    //
    // The gate is deliberately not asked: the whole reason for the hold is
    // that the gate has closed with the wallet that opened it.
    if let Some(step) = held
        && let Some(entry) = STEPS.get(step)
        && admits(entry.item)
        && (census.refineries > 0 && census.harvesters > 0 || census.alternate_income
            || matches!(entry.item, Item::Power | Item::Refinery | Item::Weapons | Item::Barracks))
        && (entry.want<=1||census.refineries>0&&census.harvesters>0
            ||entry.item==Item::SupportSuperweapon)
        && owned(rules, obs, census, entry.item) < want(entry, census)
        && let Some((ty, type_id)) = pick_available(rules, obs, census, entry.item, &available)
    {
        return Some(Chosen {
            step: Some(step),
            item: entry.item,
            ty,
            type_id,
        });
    }
    STEPS
        .iter()
        .enumerate()
        .filter(|(_, step)| admits(step.item))
        .filter(|(_,step)| {
            // Measured, funded extra capacity replaces the old absolute
            // surplus gate. Keep normal gates for first/essential facilities.
            (step.want>1&&census.refineries>0&&census.harvesters>0
                &&matches!(step.item,Item::Refinery|Item::Barracks|Item::Weapons
                    |Item::Repair|Item::Aircraft))
                ||open(step.gate,rules,obs,census,budget)
        })
        .filter(|(_, step)| owned(rules, obs, census, step.item) < want(step, census))
        .find_map(|(step, entry)| {
            pick_available(rules, obs, census, entry.item, &available).map(|(ty, type_id)| Chosen {
                step: Some(step),
                item: entry.item,
                ty,
                type_id,
            })
        })
}

/// How many of `step`'s item the base wants, which for towers is a question
/// about the war and not about the plan.
///
/// Two towers is a 1v1's ring: one house sends the raid the two of them meet.
/// Seven houses send seven times the raiding, and the towers are the only
/// exchange that costs the house nothing but credits — measured, a 1v7 with
/// two towers lost its production in the first ten minutes, stopped replacing
/// its army, and its fighters fell from 95 to 10 while the enemy's count did
/// not move. Every twelve hostiles the house can see is one more tower.
fn want(step: &Step, census: &Census) -> usize {
    match step.item {
        // A tower budget scales with the productive base, not the tech it
        // used to have. With a single working refinery two towers are enough;
        // six may make sense once three bays feed the army. If the last bay or
        // harvester dies, stop asking for nonessential defenses entirely.
        Item::Defense if (census.refineries == 0 || census.harvesters == 0)
            && !census.alternate_income => 0,
        Item::Defense => {
            let local=census.enemies.iter().filter(|e|
                census.yard_cells.iter().chain(census.refinery_cells.iter())
                    .any(|at|super::squared_distance(*at,e.cell)<=18*18)).count();
            step.want+local.div_ceil(6)
        },
        // The opening refinery is always wanted. Every additional bay must
        // have enough known, reachable ore to pay for its unloading capacity.
        Item::Refinery if step.want>1=>census.investment.refineries.max(1),
        Item::Barracks if step.want>1=>census.investment.barracks.max(1),
        Item::Weapons if step.want>1=>census.investment.weapons.max(1),
        Item::Repair if step.want>1=>census.investment.repair.max(1),
        Item::Aircraft if step.want>1=>census.investment.aircraft.max(1),
        // The picker, not a house-wide building count, decides whether
        // another distinct strategic power has a legal missing provider.
        Item::SupportSuperweapon=>usize::MAX,
        _ => step.want,
    }
}

/// A capacity commitment refers to an actual effect, not the number of
/// actors requesting it. Two engineers or controllers targeting one building
/// cannot both add its demand. A conversion belongs to the source actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum PowerTransition {
    Acquire(u64),
    Deploy(u64),
}

pub(super) type PowerTransitions = BTreeMap<PowerTransition, i32>;

/// Read a requested acquisition or transformation. No credit for hypothetical
/// generators; only positive incremental demand is reserved. Unknown contact
/// is not an invitation to inspect a hidden entity.
pub(super) fn transition_demand(rules: &RuleSet, obs: &Observation<'_>,
    actor: u64, goal: crate::sim::control::Goal) -> Option<(PowerTransition, i32)> {
    use crate::sim::control::Goal;
    match goal {
        Goal::Capture { target } | Goal::Attack { target } => {
            if obs.owns_object(target) { return None; }
            let draw = obs.observed_structure_demand(rules, target)?;
            if draw <= 0 { return None; }
            let acquires = match goal {
                Goal::Capture { .. } => obs.capture_acquires_structure(rules, actor, target),
                Goal::Attack { .. } => obs.attack_controls_structure(rules, actor, target),
                _ => false,
            };
            acquires.then_some((PowerTransition::Acquire(target), draw))
        }
        Goal::Deploy => {
            if !obs.owns_object(actor) { return None; }
            let source = obs.entity_type(rules, actor)?;
            // SimpleDeployer/infantry toggles and bunker release are not
            // building creations. This also covers Mod DeploysInto towers.
            if source.category == ObjectCategory::Building { return None; }
            let result = rules.object(source.deploys_into.as_deref()?)?;
            let draw = result.power.saturating_neg().max(0);
            (result.category == ObjectCategory::Building && draw > 0)
                .then_some((PowerTransition::Deploy(actor), draw))
        }
        _ => None,
    }
}

/// Actual native ownership-transfer targets read once during Census refresh.
/// No future capacity is created by a task journal or a proposed command.
pub(super) fn observe_native_transition(rules: &RuleSet, obs: &Observation<'_>,
    actor: u64, mission: crate::sim::mission::MissionId, can_channel: bool, deploy_pending: bool)
    -> Option<(PowerTransition, i32)> {
    use crate::sim::{control::Goal, mission::MissionType};
    if deploy_pending { return transition_demand(rules, obs, actor, Goal::Deploy); }
    if mission.known() == Some(MissionType::Capture) {
        let target = obs.own_destination_object(actor).or_else(|| obs.attack_target(actor))?;
        return transition_demand(rules, obs, actor, Goal::Capture { target });
    }
    if can_channel {
        let target = obs.attack_target(actor)?;
        return transition_demand(rules, obs, actor, Goal::Attack { target });
    }
    None
}

/// Read existing task owners, after their ordinary lifecycle reconciliation.
/// Repairs, spies, invalid/unobserved targets and native commitments are not
/// a second power bill. The resulting view is rebuilt, never a durable lease.
pub(super) fn observe_task_power(brain: &mut super::AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>) {
    use super::tasks::JobKind;
    let mut tasks = PowerTransitions::new();
    if obs.forces_enabled() {
        let native = &brain.census.power_transitions;
        let mut consider = |target: u64| {
            let key = PowerTransition::Acquire(target);
            if obs.owns_object(target) || native.contains_key(&key) { return; }
            if let Some(draw) = obs.observed_structure_demand(rules, target).filter(|draw| *draw > 0) {
                tasks.entry(key).and_modify(|old| *old = (*old).max(draw)).or_insert(draw);
            }
        };
        for (actor, job) in brain.tracked.tasks.settled_entries() {
            if !matches!(job.kind, JobKind::Engineer | JobKind::Garrison) || obs.owned_by_hand(actor)
                || !obs.owns_object(actor) || !obs.health(actor).is_some_and(|hp| hp > 0) { continue; }
            if let Some(target) = job.target.filter(|target|
                obs.capture_acquires_structure(rules, actor, *target)) { consider(target); }
        }
        for (&actor, &(target, _, _, progress, end)) in &brain.specialist_waypoints {
            if obs.tick() >= end || obs.tick().saturating_sub(progress) >= 450
                || obs.owned_by_hand(actor) || !obs.health(actor).is_some_and(|hp| hp > 0)
                || !obs.entity_type(rules, actor).is_some_and(|ty| ty.engineer && !ty.agent)
                || !obs.capture_acquires_structure(rules, actor, target) { continue; }
            consider(target);
        }
        for (&carrier, trip) in &brain.specialist_shuttles {
            if !obs.owns_object(carrier) || obs.owned_by_hand(carrier)
                || !obs.health(carrier).is_some_and(|hp| hp > 0) { continue; }
            if let Some(target) = trip.power_capture_prize(rules, obs) { consider(target); }
        }
    }
    brain.census.task_power_transitions = tasks;
}

fn transition_total(transitions: &PowerTransitions) -> i32 {
    transitions.values().copied().fold(0i32, i32::saturating_add)
}

/// Transient allocator for this frame's actual transition requests.
/// Both the live and projected grids must have room. Native commitments are
/// already counted in the projected grid and only deducted once from live.
/// A speculative power plant cannot pay for an immediate acquisition.
#[derive(Debug, Clone)]
pub(super) struct TransitionCapacity {
    remaining: i32,
    reserved: PowerTransitions,
    recovery_available: bool,
}

impl TransitionCapacity {
    fn new(pool: PowerPool, committed: &PowerTransitions) -> Self {
        let live = pool.available_live().saturating_sub(transition_total(committed));
        let projected = pool.deficit(0).saturating_neg();
        Self { remaining: live.min(projected), reserved: committed.clone(), recovery_available: false }
    }

    fn new_demand(&self, key: PowerTransition, draw: i32) -> i32 {
        draw.saturating_sub(self.reserved.get(&key).copied().unwrap_or(0)).max(0)
    }

    fn allows(&self, key: PowerTransition, draw: i32, recovery: bool) -> bool {
        let additional = self.new_demand(key, draw);
        additional == 0 || additional <= self.remaining
            || (recovery && self.recovery_available)
    }

    /// Tasks are a demand forecast until the meter can actually afford them.
    /// Only successfully backed tasks join reserved; an unbacked task may
    /// not bypass the native transition admission just because it exists.
    fn reserve_tasks(&mut self, tasks: &PowerTransitions,
        mut recovery: impl FnMut(PowerTransition) -> bool) {
        // Recovery yards get the same bounded exception before ordinary
        // acquisitions. Other ties are stable by target identity.
        if self.recovery_available {
            for (&key, &draw) in tasks.iter().filter(|(key, _)| recovery(**key)) {
                self.reserve(key, draw, self.recovery_available);
            }
        }
        for (&key, &draw) in tasks {
            if !self.reserved.contains_key(&key) { self.reserve(key, draw, false); }
        }
    }

    fn reserve(&mut self, key: PowerTransition, draw: i32, recovery: bool) -> bool {
        if !self.allows(key, draw, recovery) { return false; }
        let additional = self.new_demand(key, draw);
        if additional > 0 && recovery { self.recovery_available = false; }
        self.remaining = self.remaining.saturating_sub(additional);
        self.reserved.entry(key).and_modify(|prior| *prior = (*prior).max(draw))
            .or_insert(draw.max(0));
        true
    }
}

/// Without a construction line the grid may be impossible to restore by
/// production. One real yard acquisition is a bounded recovery exception,
/// not free power and not permission to spend a second recovery allowance.
fn recovery_yard(rules: &RuleSet, obs: &Observation<'_>, key: PowerTransition) -> bool {
    let PowerTransition::Acquire(target) = key else { return false; };
    obs.current_contact(rules, target).is_some_and(|contact| !contact.own
        && obs.object_type(rules, contact.type_id).is_some_and(|ty|
            ty.construction_yard || ty.build_const_eligible()))
}

/// A read-only selection hint for engineer procurement and allocation.
/// The final surviving requests reserve capacity exactly once below.
pub(super) fn capture_capacity(rules: &RuleSet, obs: &Observation<'_>,
    census: &Census, out: Option<&crate::sim::control::brain::Outbox>) -> TransitionCapacity {
    let mut base = PowerPool::read(rules, obs, census);
    // The building plan sees all desired task demand. The actual allocator
    // first removes the *soft* forecast, then grants the tasks only the
    // currently affordable portion; native commitments stay deducted.
    base.committed_drain = base.committed_drain
        .saturating_sub(transition_total(&census.task_power_transitions));
    let pool = out.map_or(base, |out| base.with_proposals(rules, obs, out));
    let mut capacity = TransitionCapacity::new(pool, &census.power_transitions);
    capacity.recovery_available = obs.production_enabled() && !expand::yard_stands(census)
        && !census.power_transitions.keys().any(|&key| recovery_yard(rules, obs, key));
    capacity.reserve_tasks(&census.task_power_transitions, |key| recovery_yard(rules, obs, key));
    capacity
}

pub(super) fn transition_fits(capacity: &TransitionCapacity, rules: &RuleSet,
    obs: &Observation<'_>, key: PowerTransition, draw: i32) -> bool {
    capacity.allows(key, draw, capacity.recovery_available && recovery_yard(rules, obs, key))
}

pub(super) fn can_acquire_target(capacity: &TransitionCapacity, rules: &RuleSet,
    obs: &Observation<'_>, target: u64) -> bool {
    // Unknown target remains the existing reconnaissance problem, not a
    // fabricated electric bill. The final click still needs current contact.
    let key = PowerTransition::Acquire(target);
    obs.observed_structure_demand(rules, target).is_none_or(|draw|
        transition_fits(capacity, rules, obs, key, draw))
}

pub(super) fn reserve_acquire_target(capacity: &mut TransitionCapacity, rules: &RuleSet,
    obs: &Observation<'_>, target: u64) -> bool {
    let key = PowerTransition::Acquire(target);
    obs.observed_structure_demand(rules, target).is_none_or(|draw|
        capacity.reserve(key, draw, capacity.recovery_available && recovery_yard(rules, obs, key)))
}

/// One allocation from the existing L2 pool over final actor winners after
/// safety/fallback, before Tracker settles proposals. Never issue a command
/// or cancel a native running mission here. A removed proposal rolls back
/// through normal reconciliation; player and native orders are unaffected.
pub(super) fn allocate_power_transitions(rules: &RuleSet, obs: &Observation<'_>,
    census: &Census, out: &mut crate::sim::control::brain::Outbox) {
    use crate::sim::{command::Command, control::Goal};
    // Classify only effect-producing winners. On ordinary combat frames
    // there is no additional production/own-entity scan for this allocator.
    let may_acquire = |actor, goal| !matches!(goal, Goal::Attack { .. })
        || census.unit(actor).is_none_or(|unit| unit.traits.power_controller
            || unit.slot == super::census::Slot::Building);
    let requests: Vec<_> = out.orders.iter().filter(|order| may_acquire(order.actor, order.goal))
        .filter_map(|order| transition_demand(rules, obs, order.actor, order.goal)
            .map(|(key, draw)| (order.actor, key, draw))).collect();
    let commands: Vec<_> = out.commands.iter().enumerate().filter_map(|(index, command)| {
        let (actor, goal) = match *command {
            Command::CaptureBuilding { engineer_id, target_building_id } =>
                (engineer_id, Goal::Capture { target: target_building_id }),
            Command::Attack { attacker_id, target_id } =>
                (attacker_id, Goal::Attack { target: target_id }),
            Command::DeployMcv { entity_id } => (entity_id, Goal::Deploy),
            _ => return None,
        };
        if !may_acquire(actor, goal) { return None; }
        transition_demand(rules, obs, actor, goal).map(|(key, draw)| (index, key, draw))
    }).collect();
    if requests.is_empty() && commands.is_empty() { return; }
    let mut capacity = capture_capacity(rules, obs, census, Some(out));
    let mut denied = std::collections::BTreeSet::new();
    for (actor, key, draw) in requests {
        let recovery = capacity.recovery_available && recovery_yard(rules, obs, key);
        if !capacity.reserve(key, draw, recovery) {
            denied.insert(actor);
            log::debug!("auto play: resource_power_transition_wait tick={} actor={actor} effect={key:?} demand={draw} remaining={}",
                obs.tick(), capacity.remaining);
        }
    }
    out.review_retain_orders(|order| !denied.contains(&order.actor));
    let mut rejected = std::collections::BTreeSet::new();
    for (index, key, draw) in commands {
        let recovery = capacity.recovery_available && recovery_yard(rules, obs, key);
        if !capacity.reserve(key, draw, recovery) { rejected.insert(index); }
    }
    let mut index = 0;
    out.commands.retain(|_| {
        let keep = !rejected.contains(&index);
        index += 1;
        keep
    });
}

/// Building Power is always accounted. A mobile type's authored Power
/// participates only when the rules enable native Phobos UnitPowerDrain.
/// Keep the existing queue-head forecast; no speculative extra unit count.
fn production_power(rules: &RuleSet, ty: &ObjectType) -> i32 {
    if ty.category == ObjectCategory::Building
        || crate::sim::power_system::unit_power_enabled(rules) { ty.power } else { 0 }
}

/// L2's house-wide electricity capacity, reconstructed from the authoritative
/// live observation and already committed native production. A frame-local
/// proposal consumes capacity, but is not a live building or an admission.
/// No separate persistent ledger: native receipts and the next observation
/// replace this projection instead of carrying provisional demand twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PowerPool {
    pub(super) live_output: i32,
    pub(super) live_drain: i32,
    pub(super) committed_output: i32,
    pub(super) committed_drain: i32,
    pub(super) proposed_drain: i32,
    pub(super) pending_output_loss: i32,
    pub(super) proposed_output_loss: i32,
}

impl PowerPool {
    pub(super) fn read(rules: &RuleSet, obs: &Observation<'_>, census: &Census) -> Self {
        Self {
            live_output: obs.power_output(),
            live_drain: obs.power_drain(),
            committed_output: planned_output(rules, obs, census),
            committed_drain: planned_drain(rules, obs, census),
            proposed_drain: 0,
            pending_output_loss: census.pending_output_losses.values().copied()
                .fold(0i32, i32::saturating_add),
            proposed_output_loss: 0,
        }
    }

    /// Read proposals from the same Outbox that owns the queue requests.
    /// New generators do not count as capacity yet: only native committed
    /// production provides a projected output, and only the live meter
    /// provides operational power. Do not turn a proposed queue into output.
    pub(super) fn with_proposals(mut self, rules: &RuleSet, obs: &Observation<'_>,
        out: &crate::sim::control::brain::Outbox) -> Self {
        self.proposed_drain = out.intents.iter().filter_map(|intent| match intent {
            crate::sim::control::intent::Intent::QueueProduction { type_id } =>
                obs.object_type(rules, *type_id).map(|ty| production_power(rules, ty).saturating_neg().max(0)),
            _ => None,
        }).fold(0i32, i32::saturating_add);
        use crate::sim::{command::Command, control::intent::Intent};
        // Both input forms reach the same native recipient. A sale or pack
        // repeated in both forms, or already Selling, is one loss at most.
        let retiring: std::collections::BTreeSet<_> = out.intents.iter().filter_map(|intent| match intent {
            Intent::SellBuilding { entity_id } | Intent::UndeployBuilding { entity_id } => Some(*entity_id),
            _ => None,
        }).chain(out.commands.iter().filter_map(|command| match command {
            Command::SellBuilding { entity_id } | Command::UndeployBuilding { entity_id } => Some(*entity_id),
            _ => None,
        })).collect();
        self.proposed_output_loss = retiring.into_iter()
            .filter(|&id| !obs.own_structure_retiring(rules, id))
            .map(|id| obs.own_structure_output_at_risk(rules, id))
            .fold(0i32, i32::saturating_add);
        self
    }

    fn output_loss(self) -> i32 {
        // Rated loss may exceed current health-scaled generation; don't
        // subtract it from an unrelated queued plant's future supply.
        self.pending_output_loss.saturating_add(self.proposed_output_loss)
            .min(self.live_output.max(0))
    }

    fn effective_output(self) -> i32 {
        self.committed_output.saturating_sub(self.output_loss())
    }

    /// The real live meter stays intact for diagnostics. This is capacity
    /// still spendable once already planned retirements are accounted for.
    fn available_live(self) -> i32 {
        self.live_balance().saturating_sub(self.output_loss())
    }

    fn projected_drain(self, power: i32) -> i32 {
        self.committed_drain.saturating_add(self.proposed_drain)
            .saturating_add(power.saturating_neg().max(0))
    }

    pub(super) fn deficit(self, power: i32) -> i32 {
        self.projected_drain(power).saturating_sub(self.effective_output())
    }

    pub(super) fn reserve_short(self) -> bool {
        projected_power_shortfall(self.effective_output(), self.projected_drain(0))
    }

    pub(super) fn consumer_breaks_reserve(self, power: i32) -> bool {
        // A zero-draw purchase need not charge an unrelated proposal; existing
        // commitments still constrain every new positive demand.
        power < 0 && projected_power_shortfall(
            self.effective_output(), self.projected_drain(power))
    }

    pub(super) fn live_balance(self) -> i32 {
        self.live_output.saturating_sub(self.live_drain)
    }
}

/// How much generation the plan is short of, including native commitments.
/// Preserve the existing policy: a generator already in production can cover
/// future demand, but its estimated output is never the live power meter.
pub(super) fn power_deficit(
    rules: &RuleSet,
    obs: &Observation<'_>,
    census: &Census,
    about_to_draw: i32,
) -> i32 {
    PowerPool::read(rules, obs, census).deficit(about_to_draw)
}

/// Discretionary retirement may not create a predicted outage. Emergency
/// evacuation/sale stays with its existing owner and is not vetoed here.
/// No positive credit is taken for the undeployed result or removed drain.
pub(super) fn can_release_structure(rules: &RuleSet, obs: &Observation<'_>,
    census: &Census, out: &crate::sim::control::brain::Outbox, actor: u64) -> bool {
    let loss = obs.own_structure_output_at_risk(rules, actor);
    if loss == 0 || obs.own_structure_retiring(rules, actor) { return true; }
    let pool = PowerPool::read(rules, obs, census).with_proposals(rules, obs, out);
    let live = pool.available_live().saturating_sub(transition_total(&census.power_transitions));
    loss <= live.min(pool.deficit(0).saturating_neg())
}

pub(super) fn power_short(rules: &RuleSet, obs: &Observation<'_>, census: &Census) -> bool {
    !obs.power_blackout_active() && power_deficit(rules, obs, census, 0) > 0
}

/// Keep enough spare generation for newly completed defenses and damaged
/// plants, rather than building a tower until the entire base browns out.
/// This is the existing policy, not a new global gate.
fn desired_power_reserve(drain: i32) -> i32 {
    120.max(drain.max(0) / 4)
}

/// Predict the draw of structures already queued/finished but not yet placed.
/// The house's live meter includes *standing* buildings, not an unplaced
/// defense waiting in the sidebar; ignoring that draw allows the next tower
/// to brown out the base as soon as both are placed.
pub(super) fn planned_drain(
    rules: &RuleSet, obs: &Observation<'_>, census: &Census,
) -> i32 {
    let mut draw = obs.power_drain();
    for line in &census.lines {
        if let Some(ty) = line.product.or(line.ready).and_then(|id| obs.object_type(rules, id)) {
            draw = draw.saturating_add(production_power(rules, ty).saturating_neg().max(0));
        }
    }
    draw.saturating_add(transition_total(&census.power_transitions))
        .saturating_add(transition_total(&census.task_power_transitions))
}

/// A new power consumer may not eat the emergency reserve. This check is
/// intentionally independent of wallet size: a poor house must save for
/// power before a tower, not build the tower first and discover an outage.
pub(super) fn consumer_breaks_reserve(
    rules: &RuleSet, obs: &Observation<'_>, census: &Census, power: i32,
) -> bool {
    if power >= 0 { return false; }
    PowerPool::read(rules, obs, census).consumer_breaks_reserve(power)
}

fn projected_power_shortfall(output: i32, drain: i32) -> bool {
    output.saturating_sub(drain) < desired_power_reserve(drain)
}

pub(super) fn needs_power_reserve(
    rules: &RuleSet, obs: &Observation<'_>, census: &Census, free: i32,
) -> bool {
    !obs.power_blackout_active() && census.refineries > 0 && census.harvesters >= 2
        && free >= 2_500 && obs.power_drain() > 0
        && PowerPool::read(rules, obs, census).reserve_short()
}

/// Remaining rated output of a building under construction; its current
/// health-scaled output is already in the native house meter.
pub(super) fn future_plant_output(ty: &ObjectType, health: i32) -> i32 {
    let expected_now = i64::from(ty.power)
        .saturating_mul(i64::from(health.max(0))) / i64::from(ty.strength.max(1));
    let future = i64::from(ty.power).saturating_sub(expected_now).max(0);
    i32::try_from(future).unwrap_or(i32::MAX)
}

/// Predict generation once currently commissioned plants finish construction
/// and the already queued plants are placed. The native meter supplies live
/// output; finished but damaged/EMP-disabled generators must never be treated
/// as undamaged simply because their nominal `Power=` is high. Only actual
/// construction progress and queued generators add future production.
pub(super) fn planned_output(rules: &RuleSet, obs: &Observation<'_>, census: &Census) -> i32 {
    // Start with the *real* meter: a damaged, EMP-disabled or drained plant
    // must not be counted at full nameplate output merely because it exists.
    // Upgrades and rules modifiers already included in the meter are retained.
    // The current Census already read every own structure once. Only an
    // unrefreshed/manual fixture needs the exact original observation scan.
    let construction_output = census.future_construction_output.unwrap_or_else(||
        obs.own_entities().filter_map(|entity| {
            let ty = obs.object_type(rules, entity.type_id)?;
            (ty.category == ObjectCategory::Building && ty.power > 0
                && entity.mission.known() != Some(crate::sim::mission::MissionType::Selling)
                && obs.building_under_construction(entity.entity_id))
                .then(|| future_plant_output(ty, entity.health))
        }).fold(0i32, i32::saturating_add));
    let mut output = obs.power_output().saturating_add(construction_output);
    // Finished but unplaced, and factory lines that have not finished: they
    // supply nothing now but are commitments already bought and paid for.
    for line in &census.lines {
        if let Some(ty) = line.product.or(line.ready).and_then(|id| obs.object_type(rules, id)) {
            output = output.saturating_add(production_power(rules, ty).max(0));
        }
    }
    output
}

fn open(
    gate: Gate,
    rules: &RuleSet,
    obs: &Observation<'_>,
    census: &Census,
    budget: &Budget,
) -> bool {
    // Once a built refinery has been destroyed, stop investing in radar,
    // factories and defenses until there is a way to earn again. This only
    // narrows nonessential gates, and the recovery path above can still buy
    // the prerequisite plant and the refinery itself.
    if (census.refineries == 0 || census.harvesters == 0)
        && !census.alternate_income
        && !matches!(gate, Gate::Always)
    {
        return false;
    }
    match gate {
        Gate::Always => true,
        Gate::HarvestersServed => census.refineries>0&&census.harvesters>0
            &&census.harvesters_served(),
        Gate::Free(credits) => budget.free >= credits,
        Gate::Surplus => {
            budget.free >= super::economy::SURPLUS_CREDITS
                || budget
                    .income
                    .is_some_and(|rate| rate >= super::economy::SURPLUS_INCOME_PER_MINUTE)
        }
        Gate::CanReplace => build::can_replace_units(rules, obs, census),
        Gate::StrategicStrike=>obs.super_weapons()
            && census.yards>0&&census.refineries>0&&census.harvesters>0
            && (budget.free>0||budget.income.is_some_and(|rate|rate>0)),
        // The wallet, and only the wallet: a house that waits to have an army
        // before it unlocks the tree is a house that pays for the whole army
        // with the opening's tech level. `build_next` already refuses a
        // structure the wallet cannot cover, and the threshold here is the
        // cheapest thing the stage buys
        // ([`super::economy::TECH_START_CREDITS`]): the
        // stage is decided there, and what it still needs is held back from
        // the lines rather than waited for.
        // Tech belongs before the second factory: a ten-unit prerequisite
        // kept even a solvent opening on low-tier troops for too long.
        // Preserve the first refinery, miner and a modest protective screen;
        // large starting credits can unlock the lab even earlier.
        Gate::Tech => budget.free >= super::economy::TECH_START_CREDITS
            && tech_force_ready(census, budget.free),
    }
}

/// Cash-rich starts should unlock the tree after a small screen; a normal
/// 10K game must keep one working miner and enough bodies to defend it.
fn tech_force_ready(census: &Census, free: i32) -> bool {
    (census.refineries >= 1 && census.harvesters >= 1 || census.alternate_income)
        && (census.fighters >= 6 || (free >= 6_000 && census.fighters >= 3))
}

/// How many of `item` the house has.
fn owned(rules: &RuleSet, obs: &Observation<'_>, census: &Census, item: Item) -> usize {
    match item {
        Item::Power => build::owned_core(rules,obs,census,&rules.build_power_types,crate::rules::prerequisite::PrerequisiteGroup::Power),
        Item::Refinery => census.refineries,
        Item::Purifier => build::count_ore_purifiers(rules, obs),
        Item::IndustrialPlant => build::count_industrial_plants(rules, obs),
        Item::RobotControl => build::count_robot_centres(rules, obs),
        Item::SpySatellite => build::count_spy_satellites(rules, obs),
        Item::CloningVats => build::count_cloning_vats(rules, obs),
        Item::Barracks => build::owned_core(rules,obs,census,&rules.build_barracks_types,crate::rules::prerequisite::PrerequisiteGroup::Barracks),
        Item::Weapons => build::owned_core(rules,obs,census,&rules.build_weapons_types,crate::rules::prerequisite::PrerequisiteGroup::Factory),
        Item::Defense => build::defenses(rules, obs, census),
        Item::Radar => build::owned_core(rules,obs,census,&rules.build_radar_types,
            crate::rules::prerequisite::PrerequisiteGroup::Radar),
        Item::Tech => build::owned_core(rules,obs,census,&rules.build_tech_types,crate::rules::prerequisite::PrerequisiteGroup::Tech),
        Item::Shipyard => obs.own_entities().filter(|entity| {
            obs.object_type(rules, entity.type_id).is_some_and(|ty|
                ty.category == ObjectCategory::Building
                    && ty.factory_type() == Some(FactoryType::UnitType)
                    && (ty.naval || rules.shipyard_types.iter().any(|name| name == &ty.id)))
        }).count(),
        // Count airfields as capacity, not as the boolean presence of an
        // aircraft queue. A second airfield expands native plane slots.
        Item::Aircraft => obs.own_entities().filter(|entity| {
            obs.object_type(rules, entity.type_id).is_some_and(|ty|
                ty.category == ObjectCategory::Building
                    && ty.factory_type() == Some(FactoryType::AircraftType))
        }).count(),
        // The support building is the yard maker's own prerequisite list, so
        // whether one is wanted is that list's answer, not a count's.
        Item::Support => 0,
        // Each depot provides another simultaneous repair bay.
        Item::Repair => census.repair_sites.len(),
        Item::Superweapon => build::superweapons(rules, obs, census),
        Item::SupportSuperweapon => build::count_strategic_facilities(rules, obs),
    }
}

fn pick_available<'r>(
    rules: &'r RuleSet,
    obs: &Observation<'_>,
    census: &Census,
    item: Item,
    available:&impl Fn(&ObjectType,InternedId)->bool,
) -> Option<(&'r ObjectType, InternedId)> {
    use crate::rules::prerequisite::PrerequisiteGroup as Group;
    // Named lists are preferences; native prerequisite group members are
    // alternative providers. Native CanBuild and producer selection still rule.
    let core=match item {
        Item::Power=>Some((&rules.build_power_types,Group::Power)),
        Item::Refinery=>Some((&rules.build_refinery_types,Group::Proc)),
        Item::Barracks=>Some((&rules.build_barracks_types,Group::Barracks)),
        Item::Weapons=>Some((&rules.build_weapons_types,Group::Factory)),
        Item::Radar=>Some((&rules.build_radar_types,Group::Radar)),
        Item::Tech=>Some((&rules.build_tech_types,Group::Tech)),
        _=>None,
    };
    if let Some((names,group))=core {
        // Preserve the existing support-granting lab preference if it is
        // actually usable. Alternate providers remain eligible on failure.
        if item==Item::Tech {
            if let Some(choice)=build::tech_building(rules,obs).filter(|(ty,id)|
                obs.can_build(rules,ty,true)==crate::sim::production::CanBuild::Yes
                    &&obs.has_producer(rules,ty)&&available(ty,*id)) {return Some(choice);}
        }
        return build::available_core(rules,obs,names,group,available);
    }
    let native=|ty:&ObjectType,id:InternedId|
        obs.can_build(rules,ty,true)==crate::sim::production::CanBuild::Yes
        &&obs.has_producer(rules,ty)&&available(ty,id);
    let choice=match item {
        Item::Purifier => build::ore_purifier_building(rules, obs),
        Item::IndustrialPlant => build::industrial_plant_building(rules, obs),
        Item::RobotControl => build::robot_control_building(rules, obs),
        Item::SpySatellite => build::spy_satellite_building(rules, obs),
        Item::CloningVats => build::cloning_vats_building(rules, obs),
        Item::Defense => build::defense_building(rules, obs, census),
        // The lab that authorises a power the house will actually fire.
        Item::Shipyard => {
            if census.refineries < 2 || census.harvesters < 2 { None }
            else { build::naval_factory_where(rules,obs,available) }
        },
        // line_factory returns None as soon as one aircraft plant is owned;
        // the surplus step needs the same legal category even with one built.
        Item::Aircraft => build::line_factory(rules, obs, census, ProductionCategory::Aircraft)
            .filter(|(ty,id)|native(ty,*id))
            .or_else(|| build::class_types(rules, obs, ObjectCategory::Building)
                .find(|(ty,id)| ty.factory_type()==Some(FactoryType::AircraftType)&&native(ty,*id))),
        Item::Support => expand::yard_maker_support(rules, obs, census),
        Item::Repair => build::unit_repair_building(rules, obs),
        Item::Superweapon => build::strategic_building_where(rules,obs,true,&native),
        Item::SupportSuperweapon => build::strategic_building_where(rules,obs,false,&native),
        _=>None, // core providers were handled above
    };
    choice.filter(|(ty,id)|native(ty,*id)).or_else(||{
        // Failed first candidates cannot hide another real provider. No
        // generic tech-level relaxation, fabricated role or hidden income.
        let role=|ty:&ObjectType|match item{
            Item::Purifier=>ty.ore_purifier,
            Item::IndustrialPlant=>ty.factory_plant,
            Item::CloningVats=>ty.cloning,
            Item::SpySatellite=>ty.spy_sat,
            Item::Repair=>ty.unit_repair,
            Item::RobotControl=>ty.powers_unit.as_deref().is_some_and(|name|
                rules.object(name).is_some_and(|unit|unit.powered_unit&&build::house_owns(rules,obs,unit))),
            _=>false,
        };
        if !matches!(item,Item::Purifier|Item::IndustrialPlant|Item::CloningVats
            |Item::SpySatellite|Item::Repair|Item::RobotControl){return None;}
        build::class_types(rules,obs,ObjectCategory::Building)
            .filter(|(ty,id)|role(ty)&&native(ty,*id))
            .min_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id))
    })
}

#[cfg(all(test, tests_sim_p_s))]
mod naval_plan_tests {
    use super::*;

    #[test]
    fn a_naval_yard_waits_until_after_the_basic_tech_and_repair_chain() {
        let lab = STEPS.iter().position(|step| step.item == Item::Tech).unwrap();
        let repair = STEPS.iter().position(|step| step.item == Item::Repair).unwrap();
        let navy = STEPS.iter().position(|step| step.item == Item::Shipyard).unwrap();
        assert!(navy > lab && navy > repair);
        assert!(matches!(STEPS[navy].gate, Gate::Free(6_000)));
        assert_eq!(STEPS[navy].want, 1);
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn runtime_simplification_04_queue_respects_native_unit_power_switch() {
        let make = |switch: &str| RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            &format!("[General]\nUnitPowerDrain={switch}\n[InfantryTypes]\n0=WORKER\n\
                [BuildingTypes]\n0=SITE\n[WORKER]\nStrength=100\nPower=-25\n\
                [SITE]\nStrength=200\nFoundation=1x1\nPower=-30\n")))
            .expect("synthetic unit power rules");
        let off = make("no");
        let on = make("yes");
        assert_eq!(production_power(&off, off.object("WORKER").unwrap()), 0);
        assert_eq!(production_power(&on, on.object("WORKER").unwrap()), -25);
        assert_eq!(production_power(&off, off.object("SITE").unwrap()), -30);
        assert_eq!(production_power(&on, on.object("SITE").unwrap()), -30);
    }

    #[test]
    fn runtime_simplification_04_unbacked_tasks_do_not_bypass_live_capacity() {
        let native = PowerTransitions::from([(PowerTransition::Acquire(1), 10)]);
        let pool = PowerPool {
            live_output: 100, live_drain: 20, committed_output: 500,
            committed_drain: 30, proposed_drain: 0,
            pending_output_loss: 0, proposed_output_loss: 0,
        };
        let tasks = PowerTransitions::from([
            (PowerTransition::Acquire(2), 40),
            (PowerTransition::Acquire(3), 40),
        ]);
        let mut capacity = TransitionCapacity::new(pool, &native);
        capacity.reserve_tasks(&tasks, |_| false);
        assert_eq!(capacity.remaining, 30);
        assert!(capacity.reserve(PowerTransition::Acquire(2), 40, false));
        assert_eq!(capacity.remaining, 30, "backed task is not charged twice");
        assert!(!capacity.reserve(PowerTransition::Acquire(3), 40, false),
            "a desired task is not a grant when live capacity is insufficient");
        // A new proposal can use the remaining unpromised capacity, not the
        // generation of a future plant.
        assert!(capacity.reserve(PowerTransition::Deploy(4), 30, false));
        let loss = PowerPool { pending_output_loss: 40, ..pool };
        let mut capacity = TransitionCapacity::new(loss, &native);
        capacity.reserve_tasks(&tasks, |_| false);
        assert_eq!(capacity.remaining, 30);
        assert!(!capacity.reserve(PowerTransition::Acquire(2), 40, false));
    }

    #[test]
    fn runtime_simplification_04_task_power_follows_durable_owner_and_deduplicates() {
        use crate::sim::control::Goal;
        use super::super::{AssistBrain, tasks::JobKind};
        let rules = transition_fixture_rules();
        let mut sim = crate::sim::arena_fixture::rival_arena_known(&rules, 0xA174);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Americans");
        let eng = sim.spawn_object("ENG", "Americans", 4, 4, 255, &rules).unwrap();
        let eng2 = sim.spawn_object("ENG", "Americans", 5, 4, 255, &rules).unwrap();
        let site = sim.spawn_object("SITE", "Russians", 12, 12, 255, &rules).unwrap();
        let heavy = sim.spawn_object("HEAVY", "Russians", 16, 12, 255, &rules).unwrap();
        let obs = Observation::new(&sim, owner);
        let now = obs.tick();
        let mut brain = AssistBrain::new(0xA174);
        let key = PowerTransition::Acquire(site);
        brain.tracked.tasks.claim(now, eng, JobKind::Engineer, Some(site),
            Some((12, 12)), (4, 4));
        brain.specialist_waypoints.insert(eng2, (site, (9, 8), (5, 4), now, now + 900));
        observe_task_power(&mut brain, &rules, &obs);
        assert_eq!(brain.census.task_power_transitions, PowerTransitions::from([(key, 30)]));
        assert_eq!(planned_drain(&rules, &obs, &brain.census), obs.power_drain() + 30);

        let replacement = Goal::Capture { target: heavy };
        brain.tracked.tasks.claim_requested(now, eng, JobKind::Engineer, Some(heavy),
            Some((16, 12)), (4, 4), replacement);
        brain.specialist_waypoints.clear();
        observe_task_power(&mut brain, &rules, &obs);
        assert_eq!(brain.census.task_power_transitions, PowerTransitions::from([(key, 30)]),
            "an unadmitted replacement cannot acquire an additional resource");
        brain.tracked.tasks.settle_request(now, eng, replacement, false);
        brain.census.power_transitions.insert(key, 30);
        observe_task_power(&mut brain, &rules, &obs);
        assert!(brain.census.task_power_transitions.is_empty(), "native supersedes task forecast");
        brain.census.power_transitions.clear();
        brain.tracked.tasks.release(eng);
        observe_task_power(&mut brain, &rules, &obs);
        assert!(brain.census.task_power_transitions.is_empty());
    }

    #[test]
    fn runtime_simplification_04_retirement_loss_is_counted_once_and_never_spends_future_output() {
        use crate::sim::{command::Command, control::{Goal, brain::Outbox, intent::{Intent, Order}},
            mission::{MissionId, MissionType}};
        let rules = transition_fixture_rules();
        let mut sim = crate::sim::arena_fixture::rival_arena_known(&rules, 0xA175);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Americans");
        let plant = sim.spawn_object("PLANT", "Americans", 9, 9, 255, &rules).unwrap();
        let eng = sim.spawn_object("ENG", "Americans", 4, 4, 255, &rules).unwrap();
        let site = sim.spawn_object("SITE", "Russians", 14, 12, 255, &rules).unwrap();
        let upgrade = sim.interner().get("UPGGEN").unwrap();
        sim.entity_mut_for_test(plant).unwrap().set_building_upgrades_for_test(1,
            [Some(upgrade), None, None]);
        let grid = sim.power_states_mut_for_test().entry(owner).or_default();
        grid.set_total_output_for_test(140);
        grid.set_total_drain_for_test(70);
        let mut out = Outbox::default();
        out.intent(Intent::SellBuilding { entity_id: plant });
        out.command(Command::UndeployBuilding { entity_id: plant });
        let roles = crate::rules::unit_role::RoleTable::build(&rules);
        let mut census = Census::default();
        {
            let obs = Observation::new(&sim, owner);
            census.refresh(&roles, &rules, &obs);
            assert_eq!(obs.own_structure_output_at_risk(&rules, plant), 100);
            assert!(!can_release_structure(&rules, &obs, &census, &Outbox::default(), plant));
            let pool = PowerPool::read(&rules, &obs, &census).with_proposals(&rules, &obs, &out);
            assert_eq!(pool.live_balance(), 70);
            assert_eq!(pool.proposed_output_loss, 100);
            assert_eq!(pool.available_live(), -30);
            let capture = Order { actor: eng, goal: Goal::Capture { target: site } };
            out.orders.push(capture);
            allocate_power_transitions(&rules, &obs, &census, &mut out);
            assert!(out.orders.is_empty(), "retirement consumes capacity before acquisition");
            assert_eq!(out.intents.len(), 1, "resource allocation never cancels emergency sale");
            assert_eq!(out.commands.len(), 1);
            let mut without_sale = Outbox::default();
            without_sale.orders.push(capture);
            allocate_power_transitions(&rules, &obs, &census, &mut without_sale);
            assert_eq!(without_sale.orders, vec![capture]);
        }
        sim.entities_mut_for_test().mission_mut_for_test(plant).unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Selling), 0);
        let obs = Observation::new(&sim, owner);
        census.refresh(&roles, &rules, &obs);
        assert_eq!(census.pending_output_losses.get(&plant), Some(&100));
        let pool = PowerPool::read(&rules, &obs, &census).with_proposals(&rules, &obs, &out);
        assert_eq!(pool.pending_output_loss, 100);
        assert_eq!(pool.proposed_output_loss, 0);
        assert_eq!(pool.available_live(), -30);
        let forecast = PowerPool { pending_output_loss: 200, committed_output: 300, ..pool };
        assert_eq!(forecast.effective_output(), 160, "unrelated queued generation remains projected");
    }

    #[test]
    fn runtime_simplification_03_transitions_share_live_and_projected_capacity() {
        let committed = PowerTransitions::from([(PowerTransition::Acquire(17), 60)]);
        let pool = PowerPool {
            live_output: 160, live_drain: 40, committed_output: 500,
            committed_drain: 100, proposed_drain: 0,
            pending_output_loss: 0, proposed_output_loss: 0,
        };
        let mut capacity = TransitionCapacity::new(pool, &committed);
        assert_eq!(capacity.remaining, 60, "future plants are not live electricity");
        assert!(capacity.reserve(PowerTransition::Acquire(17), 60, false));
        assert_eq!(capacity.remaining, 60, "same target costs only once");
        assert!(capacity.reserve(PowerTransition::Acquire(18), 50, false));
        assert!(!capacity.reserve(PowerTransition::Deploy(14), 11, false));
        assert_eq!(capacity.remaining, 10);
        assert!(capacity.reserve(PowerTransition::Deploy(14), 10, false));
        assert_eq!(capacity.remaining, 0);
        assert!(!capacity.reserve(PowerTransition::Acquire(19), 1, false));
        let constrained = PowerPool { proposed_drain: 390, ..pool };
        assert_eq!(TransitionCapacity::new(constrained, &committed).remaining, 10,
            "queued production has first claim on projected capacity");
    }

    #[test]
    fn runtime_simplification_03_recovery_exception_is_bounded_and_not_capacity() {
        let pool = PowerPool {
            live_output: 0, live_drain: 20, committed_output: 0,
            committed_drain: 20, proposed_drain: 0,
            pending_output_loss: 0, proposed_output_loss: 0,
        };
        let mut capacity = TransitionCapacity::new(pool, &PowerTransitions::new());
        assert!(!capacity.reserve(PowerTransition::Acquire(1), 40, false));
        capacity.recovery_available = true;
        assert!(capacity.reserve(PowerTransition::Acquire(1), 40, true));
        assert_eq!(capacity.remaining, -60);
        assert!(!capacity.reserve(PowerTransition::Acquire(2), 40, true));
        assert!(capacity.reserve(PowerTransition::Acquire(1), 40, false));
        assert!(capacity.reserve(PowerTransition::Acquire(3), 0, false));
    }

    fn transition_fixture_rules() -> RuleSet {
        RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[General]\nEngineerCaptureLevel=1.0\n[InfantryTypes]\n0=ENG\n1=CTRL\n\
             [VehicleTypes]\n0=MAKER\n[BuildingTypes]\n0=SITE\n1=HEAVY\n2=TOWER\n3=UPG\n4=PLANT\n5=UPGGEN\n\
             [ENG]\nStrength=100\nSpeed=4\nSight=5\nEngineer=yes\nArmor=none\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [CTRL]\nStrength=100\nSpeed=4\nSight=5\nPrimary=Control\nArmor=none\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [Control]\nDamage=1\nROF=20\nRange=6\nWarhead=ControlWH\nProjectile=Bullet\n\
             [ControlWH]\nMindControl=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [Bullet]\nAG=yes\nAA=no\nInviso=yes\n\
             [MAKER]\nStrength=200\nSpeed=4\nSight=5\nDeploysInto=TOWER\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [SITE]\nStrength=500\nFoundation=2x2\nCapturable=yes\nRepairable=yes\nPower=-30\nUpgrades=3\n\
             [HEAVY]\nStrength=500\nFoundation=2x2\nCapturable=yes\nRepairable=yes\nPower=-70\n\
             [TOWER]\nStrength=200\nFoundation=1x1\nPower=-40\n\
             [UPG]\nStrength=100\nPower=-15\nPowersUpBuilding=SITE\n\
             [PLANT]\nStrength=500\nFoundation=2x2\nPower=80\nUpgrades=3\n\
             [UPGGEN]\nStrength=100\nPower=20\nPowersUpBuilding=PLANT\n"
        )).expect("synthetic transition rules")
    }

    #[test]
    fn runtime_simplification_03_observed_power_effects_allocate_only_surviving_winners() {
        use crate::sim::{control::{Goal, brain::Outbox, intent::Order}, command::Command};
        let rules = transition_fixture_rules();
        let mut sim = crate::sim::arena_fixture::rival_arena_known(&rules, 0xA173);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Americans");
        let eng = sim.spawn_object("ENG", "Americans", 4, 4, 255, &rules).unwrap();
        let eng2 = sim.spawn_object("ENG", "Americans", 5, 4, 255, &rules).unwrap();
        let control = sim.spawn_object("CTRL", "Americans", 6, 4, 255, &rules).unwrap();
        let maker = sim.spawn_object("MAKER", "Americans", 5, 7, 255, &rules).unwrap();
        let site = sim.spawn_object("SITE", "Russians", 12, 12, 255, &rules).unwrap();
        let heavy = sim.spawn_object("HEAVY", "Russians", 16, 12, 255, &rules).unwrap();
        let upgrade = sim.interner().get("UPG").unwrap();
        sim.entity_mut_for_test(site).unwrap().set_building_upgrades_for_test(1,
            [Some(upgrade), None, None]);
        let grid = sim.power_states_mut_for_test().entry(owner).or_default();
        grid.set_total_output_for_test(100);
        grid.set_total_drain_for_test(10);
        {
            let obs = Observation::new(&sim, owner);
            assert_eq!(obs.observed_structure_demand(&rules, site), Some(45));
            assert_eq!(transition_demand(&rules, &obs, eng, Goal::Capture { target: site }),
                Some((PowerTransition::Acquire(site), 45)));
            assert_eq!(transition_demand(&rules, &obs, control, Goal::Attack { target: site }),
                Some((PowerTransition::Acquire(site), 45)));
            assert_eq!(transition_demand(&rules, &obs, maker, Goal::Deploy),
                Some((PowerTransition::Deploy(maker), 40)));
            assert_eq!(transition_demand(&rules, &obs, eng, Goal::Attack { target: site }), None);
            let mut census = Census::default();
            census.yards = 1; // disable the launch/recovery exception
            let mut out = Outbox::default();
            let first = Order { actor: eng, goal: Goal::Capture { target: site } };
            let second = Order { actor: eng2, goal: Goal::Capture { target: heavy } };
            let same = Order { actor: control, goal: Goal::Attack { target: site } };
            out.orders.extend([first, second, same]);
            out.command(Command::DeployMcv { entity_id: maker });
            allocate_power_transitions(&rules, &obs, &census, &mut out);
            assert_eq!(out.orders, vec![first, same]);
            assert_eq!(out.commands.len(), 1, "45 + 40 fits, the 70-draw request does not");
            assert!(census.power_transitions.is_empty(), "no provisional write into native facts");
            let mut next = Outbox::default();
            next.orders.push(second);
            allocate_power_transitions(&rules, &obs, &census, &mut next);
            assert_eq!(next.orders, vec![second], "removed proposals never retain capacity");
        }
        sim.entity_mut_for_test(maker).unwrap().seldom.mcv_deploy_pending.set_for_test(true);
        let obs = Observation::new(&sim, owner);
        let roles = crate::rules::unit_role::RoleTable::build(&rules);
        let mut census = Census::default();
        census.refresh(&roles, &rules, &obs);
        assert_eq!(census.power_transitions.get(&PowerTransition::Deploy(maker)), Some(&40));
        assert_eq!(planned_drain(&rules, &obs, &census), obs.power_drain().saturating_add(40));
    }

    #[test]
    fn runtime_simplification_03_shrouded_structure_is_not_power_evidence() {
        let rules = transition_fixture_rules();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA174);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Americans");
        let site = sim.spawn_object("HEAVY", "Russians", 22, 22, 255, &rules).unwrap();
        let obs = Observation::new(&sim, owner);
        assert!(obs.current_contact(&rules, site).is_none());
        assert_eq!(obs.observed_structure_demand(&rules, site), None);
    }

    #[test]
    fn runtime_simplification_capacity_pool_counts_existing_and_same_frame_commitments_once() {
        let pool = PowerPool {
            live_output: 250, live_drain: 80,
            committed_output: 350, committed_drain: 100,
            proposed_drain: 80,
            pending_output_loss: 0, proposed_output_loss: 0,
        };
        assert_eq!(pool.live_balance(), 170);
        assert_eq!(pool.deficit(-40), -130);
        assert!(!pool.consumer_breaks_reserve(-40));
        let next = PowerPool { proposed_drain: 120, ..pool };
        assert!(next.consumer_breaks_reserve(-40));
        assert!(!next.consumer_breaks_reserve(0));
        assert_eq!(next.live_balance(), pool.live_balance());
        assert_eq!(next.deficit(-40), -90);
    }

    #[test]
    fn runtime_simplification_capacity_pool_projection_does_not_change_live_grid() {
        let pool = PowerPool {
            live_output: 80, live_drain: 100,
            committed_output: 280, committed_drain: 100,
            proposed_drain: 20,
            pending_output_loss: 0, proposed_output_loss: 0,
        };
        assert_eq!(pool.live_balance(), -20);
        assert_eq!(pool.deficit(-20), -140);
        assert!(!pool.reserve_short());
        let no_generator = PowerPool { committed_output: 80, ..pool };
        assert_eq!(no_generator.deficit(-20), 60);
        assert!(no_generator.reserve_short());
    }

    #[test]
    fn runtime_simplification_native_line_and_proposals_are_separate() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules()
        else { return; };
        let mut sim = crate::sim::world::Simulation::new();
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Americans");
        let pending = sim.interner().get("GAPILE").expect("consumer type");
        let plant = sim.interner().get("GAPOWR").expect("generator type");
        let defense = sim.interner().get("NASAM").expect("independent consumer type");
        let draw = rules.object("GAPILE").expect("consumer").power.saturating_neg();
        let defense_draw = rules.object("NASAM").expect("defense consumer").power.saturating_neg();
        assert!(draw > 0 && defense_draw > 0);
        let obs = Observation::new(&sim, owner);
        let mut census = Census::default();
        let line = &mut census.lines[crate::sim::strategy::assist::census::LINE_BUILDING];
        line.product = Some(pending);
        line.ready = Some(pending);
        let base = PowerPool::read(&rules, &obs, &census);
        assert_eq!(base.committed_drain, base.live_drain.saturating_add(draw));
        let mut out = crate::sim::control::brain::Outbox::default();
        use crate::sim::control::intent::Intent;
        out.intent(Intent::QueueProduction { type_id: plant });
        let with_plant = base.with_proposals(&rules, &obs, &out);
        assert_eq!(with_plant, base, "a proposal is not generator capacity");
        out.intent(Intent::QueueProduction { type_id: defense });
        let projected = base.with_proposals(&rules, &obs, &out);
        assert_eq!(projected.proposed_drain, defense_draw);
        assert_eq!(projected.committed_drain, base.committed_drain);
        assert_eq!(projected.deficit(0), base.deficit(0).saturating_add(defense_draw));
        out.intents.clear();
        assert_eq!(projected.with_proposals(&rules, &obs, &out), base,
            "withdrawn requests leave no stale reservation");
    }

    #[test]
    fn tech_unlocks_before_a_second_factory_with_three_rich_or_six_normal_fighters() {
        let mut census = Census::default();
        census.refineries = 1;
        census.harvesters = 1;
        census.fighters = 3;
        assert!(!tech_force_ready(&census, 5_999));
        assert!(tech_force_ready(&census, 6_000));
        census.fighters = 6;
        assert!(tech_force_ready(&census, 2_000));
        census.harvesters = 0;
        assert!(!tech_force_ready(&census, 100_000));
        let lab = STEPS.iter().position(|step| step.item == Item::Tech)
            .expect("tech step exists");
        let second_factory = STEPS.iter().position(|step|
            step.item == Item::Weapons && step.want > 1)
            .expect("extra factory step exists");
        assert!(lab < second_factory);
    }

    #[test]
    fn tower_quota_tracks_operational_income_not_just_war_size() {
        let step = STEPS.iter().find(|step| step.item == Item::Defense)
            .expect("a defense step exists");
        let mut census = Census::default();
        assert_eq!(want(step, &census), 0);
        census.refineries = 1;
        census.harvesters = 1;
        assert_eq!(want(step, &census), 2);
        census.refineries = 3;
        assert_eq!(want(step, &census), step.want);
        census.harvesters = 0;
        assert_eq!(want(step, &census), 0);
    }

    use crate::sim::world::Simulation;

    /// The retail rival arena: real object types, from the repository's own
    /// `ini/` snapshot, so this holds without a retail install.
    fn arena(seed: u64) -> Option<(Simulation, RuleSet)> {
        let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules()?;
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, seed);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        Some((sim, rules))
    }

    #[test]
    fn surplus_extra_support_capacity_waits_for_a_real_workload() {
        let mut census = Census::default();
        let repair = STEPS.iter().find(|step|
            step.item == Item::Repair && step.want == 2).expect("second repair step");
        let airport = STEPS.iter().find(|step|
            step.item == Item::Aircraft && step.want == 2).expect("second airfield step");
        assert_eq!(want(repair, &census), 1);
        assert_eq!(want(airport, &census), 1);
        census.refineries=2;
        census.tiers[super::super::census::Slot::Vehicle.index()][0]=20;
        census.tiers[super::super::census::Slot::Aircraft.index()][0]=3;
        assert_eq!(want(repair,&census),1);
        assert_eq!(want(airport,&census),1);
        census.investment.repair=3;
        census.investment.aircraft=4;
        assert_eq!(want(repair,&census),3);
        assert_eq!(want(airport,&census),4);
    }

    #[test]
    fn same_frame_queues_cannot_commit_one_wallet_twice() {
        let mut budget = Budget { committed: 0, free: 1_000, income: None };
        assert!(budget.try_commit(800), "first factory may use the wallet");
        assert!(!budget.try_commit(800), "second factory may not reuse the same 800");
        assert_eq!(budget.free, 200);
        assert_eq!(budget.committed, 800);
        assert!(budget.try_commit(200));
        assert!(!budget.try_commit(1));
    }

    /// Two samples ten seconds apart, ten credits earned in between: that is
    /// sixty a minute. The wallet alone would have read it as nothing — the
    /// ten credits went straight back out to the line that was building.
    #[test]
    fn the_meter_reads_income_the_wallet_does_not_show() {
        let mut meter = IncomeMeter::new();
        // 0 s: 1000 in the wallet, 0 paid out.
        meter.sample(0, 1_000);
        assert_eq!(meter.per_minute(), None, "one sample is not a rate");
        // 10 s: the wallet is unchanged, but 100 has been spent, so the house
        // earned 100.
        meter.sample(150, 1_100);
        assert_eq!(meter.per_minute(), Some(600));
    }

    /// A window older than a minute is dropped: a rate from a base that no
    /// longer stands is not the house's income now.
    #[test]
    fn the_meter_forgets_more_than_a_minute() {
        let mut meter = IncomeMeter::new();
        meter.sample(0, 0);
        meter.sample(2_000, 2_000);
        let rate = meter.per_minute().expect("a rate");
        assert!(
            rate < 1_000,
            "the oldest sample is gone, so the rate is over the last minute at most: {rate}"
        );
    }

    /// What a line has been promised is spent already: a build starts owing
    /// its `Cost_Of` and pays it down as it steps, so the wallet still holds
    /// money a decision may not spend a second time.
    #[test]
    fn a_promised_build_is_money_the_wallet_may_not_spend_again() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        let census = Census::default();
        let plant = sim.interner().get("GAPOWR").expect("the plant's id");
        let refinery = sim.interner().get("GAREFN").expect("refinery id");
        let refinery_cost = Observation::new(&sim, owner).cost_of(&rules,rules.object("GAREFN").unwrap());
        let registry = sim.production_mut_for_test().factories_mut_for_test();
        registry.test_enqueue_kernel(owner, ProductionCategory::Building, plant, 0, 800);
        registry.test_enqueue_kernel(owner, ProductionCategory::Building, refinery, 1, refinery_cost);
        registry.test_factory_mut(owner, ProductionCategory::Building).unwrap().set_balance_for_test(123);
        let obs = Observation::new(&sim, owner);
        let budget = budget(&rules, &obs, &census, None);
        assert_eq!(budget.committed, 123 + refinery_cost);
        assert_eq!(budget.free, obs.credits().saturating_sub(budget.committed));
    }

    fn ledger(rules: &RuleSet, sim: &Simulation, owner: InternedId) -> Census {
        let mut census = Census::default();
        census.refresh(
            &crate::rules::unit_role::RoleTable::build(rules),
            rules,
            &Observation::new(sim, owner),
        );
        census
    }

    /// A base that has what the opening asks for and nothing spare: the second
    /// war factory is not open to it, because the gate that buys throughput
    /// answers a surplus and this house has none.
    fn opening_base(seed: u64) -> Option<(Simulation, RuleSet, InternedId)> {
        let (mut sim, rules) = arena(seed)?;
        let owner = sim.interner.intern("Americans");
        for (name, cell) in [
            ("GACNST", (16u16, 16u16)),
            ("GAPOWR", (12, 16)),
            ("GAREFN", (20, 20)),
            ("GAPILE", (24, 24)),
            ("GAWEAP", (28, 28)),
        ] {
            sim.spawn_object(name, "Americans", cell.0, cell.1, 255, &rules)
                .unwrap_or_else(|| panic!("{name}"));
        }
        sim.houses
            .get_mut(&owner)
            .expect("the house")
            .economy_mut()
            .set_credits_for_test(2_000);
        Some((sim, rules, owner))
    }

    /// A gate that opens on the wallet closes again as soon as the wallet is
    /// spent. The list is therefore not asked afresh every frame: the entry it
    /// decided on is held, and answered even though its own gate has shut —
    /// that is the house saving for what it chose instead of spending the
    /// savings on whichever entry a flickering gate answers next.
    /// A plant the yard is already paying for is output the base has, so the
    /// shortage it covers is covered: the deficit is what makes one plant one
    /// plant.

    /// A `UnitRepair=` shed is what makes a hurt vehicle a unit again, and the
    /// retreat has been clicking one since B1b. Without a step it only arrived
    /// as the yard maker's prerequisite, late and by accident — the report of
    /// a base with damaged tanks and no depot at all.
    #[test]
    fn the_service_depot_is_a_step_and_comes_before_the_towers() {
        let repair = STEPS
            .iter()
            .position(|step| step.item == Item::Repair)
            .expect("a repair depot is a step");
        let towers = STEPS
            .iter()
            .position(|step| step.item == Item::Defense)
            .expect("the towers are a step");
        assert!(repair < towers, "repair {repair} before towers {towers}");
        assert_eq!(STEPS[repair].want, 1, "one shed repairs a whole army");
        assert_eq!(STEPS[repair].gate, Gate::CanReplace);
    }

    #[test]
    fn a_strategic_strike_is_an_option_before_luxury_infrastructure() {
        let strike = STEPS.iter().position(|step| step.item == Item::Superweapon)
            .expect("one superweapon step");
        let luxuries = STEPS.iter().position(|step| step.item == Item::CloningVats)
            .expect("cloning step");
        let repair = STEPS.iter().position(|step| step.item == Item::Repair)
            .expect("service depot");
        assert!(repair < strike && strike < luxuries);
        assert_eq!(STEPS[strike].gate, Gate::StrategicStrike);
    }

    /// The second bay is income, and the towers and the extra lines are not:
    /// a house that reaches the midgame on one bay earns a third of what its
    /// harvesters could unload, which is the "no miners, no money" report.
    #[test]
    fn the_second_bay_comes_before_the_towers_and_the_extra_lines() {
        let bays = STEPS
            .iter()
            .rposition(|step| step.item == Item::Refinery)
            .expect("the extra bays are a step");
        let towers = STEPS
            .iter()
            .position(|step| step.item == Item::Defense)
            .expect("the towers are a step");
        let factories = STEPS
            .iter()
            .position(|step| step.item == Item::Weapons && step.want == 3)
            .expect("the extra factories are a step");
        assert!(bays < towers, "bays {bays} before towers {towers}");
        assert!(bays < factories, "bays {bays} before factories {factories}");
    }

    /// And the step answers with the type that carries the key, not with a
    /// name: a mod's depot is the same building.
    #[test]
    fn the_repair_step_answers_with_a_unit_repair_building() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        sim.spawn_object("GACNST", "Americans", 16, 16, 255, &rules)
            .expect("a yard");
        sim.spawn_object("GAPOWR", "Americans", 20, 16, 255, &rules)
            .expect("a power plant");
        sim.spawn_object("GAWEAP", "Americans", 24, 16, 255, &rules)
            .expect("a war factory");
        sim.spawn_object("GAPILE", "Americans", 16, 24, 255, &rules)
            .expect("a barracks");
        let census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let (ty, _) = pick_available(&rules, &obs, &census, Item::Repair, &|_, _| true)
            .expect("a depot the base can build");
        assert!(ty.unit_repair, "the step answers UnitRepair=: {}", ty.id);
    }

    #[test]
    fn a_plant_on_the_way_is_the_output_the_base_already_has() {
        let Some((mut sim, rules)) = arena(0xA17) else {
            return;
        };
        let owner = sim.interner.intern("Americans");
        let obs = Observation::new(&sim, owner);
        let mut census = Census::default();
        // A bare base: no output, no draw, nothing short.
        assert_eq!(
            power_deficit(&rules, &obs, &census, 0),
            0,
            "nothing to power"
        );
        // A lab about to be started: its own -100 is a plant the base needs now.
        assert!(
            power_deficit(&rules, &obs, &census, -100) > 0,
            "the lab draws before it stands"
        );
        // And a plant finished and waiting for a cell is output it has.
        let plant = sim.interner().get("GAPOWR").expect("the power plant type");
        census.lines[crate::sim::strategy::assist::census::LINE_BUILDING].ready = Some(plant);
        assert!(
            power_deficit(&rules, &obs, &census, -100) <= 0,
            "the waiting plant covers the lab"
        );
    }

    #[test]
    fn queued_consumers_count_against_the_power_meter_before_placement() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else { return; };
        let mut sim = crate::sim::world::Simulation::new();
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.interner.intern("Americans");
        let pending = sim.interner().get("GAPILE").expect("the barracks type");
        let draw = rules.object("GAPILE").expect("the barracks")
            .power.saturating_neg().max(0);
        assert!(draw > 0, "the retail barracks consumes electricity");
        let obs = Observation::new(&sim, owner);
        let mut census = Census::default();
        assert_eq!(planned_drain(&rules, &obs, &census), obs.power_drain());
        let line = &mut census.lines[crate::sim::strategy::assist::census::LINE_BUILDING];
        line.product = Some(pending);
        line.ready = Some(pending);
        assert_eq!(planned_drain(&rules, &obs, &census),
            obs.power_drain().saturating_add(draw));
    }

    #[test]
    fn a_timed_blackout_does_not_make_the_planner_buy_replacement_generation() {
        let rules = RuleSet::empty_for_test();
        let mut sim = crate::sim::world::Simulation::new();
        let owner = sim.interner.intern("Americans");
        let power = sim.power_states_mut_for_test().entry(owner).or_default();
        power.set_total_drain_for_test(200);
        assert!(power_short(rules, &Observation::new(&sim, owner), &Census::default()));
        sim.power_states_mut_for_test().entry(owner).or_default().start_blackout(0, 75);
        let obs = Observation::new(&sim, owner);
        assert_eq!(obs.power_balance(), -200);
        assert!(!power_short(rules, &obs, &Census::default()));
    }

    /// The index in [`STEPS`] of the entry wanting `count` of `item`.
    fn step_of(item: Item, count: usize) -> usize {
        STEPS
            .iter()
            .position(|step| step.item == item && step.want == count)
            .expect("the list has that entry")
    }

    #[test]
    fn a_held_entry_answers_even_when_its_gate_has_closed() {
        let Some((sim, rules, owner)) = opening_base(0xA17) else {
            return;
        };
        let mut census=ledger(&rules,&sim,owner);
        let obs=Observation::new(&sim,owner);
        let budget=budget(&rules,&obs,&census,None);
        assert!(
            answer(&rules,&obs,&census,&budget,None)
                .is_none_or(|chosen|chosen.item!=Item::Weapons),
            "a poor house with one war factory does not start another"
        );
        let second_factory=step_of(Item::Weapons,3);
        assert!(answer(&rules,&obs,&census,&budget,Some(second_factory))
            .is_none_or(|choice|choice.step!=Some(second_factory)));
        census.investment.weapons=2;
        let held = answer(&rules, &obs, &census, &budget, Some(second_factory))
            .expect("the hold answers the entry the house was saving for");
        assert_eq!(held.step, Some(second_factory), "the second war factory");
    }

    /// And a hold is a promise to save for something, not a promise to wait for
    /// something that already stands: an entry that is no longer short falls
    /// through to the list.
    #[test]
    fn a_hold_on_something_that_now_stands_falls_through() {
        let Some((sim, rules, owner)) = opening_base(0xA17) else {
            return;
        };
        let census = ledger(&rules, &sim, owner);
        let obs = Observation::new(&sim, owner);
        let budget = budget(&rules, &obs, &census, None);
        let first_barracks = step_of(Item::Barracks, 1);
        assert!(
            answer(&rules, &obs, &census, &budget, Some(first_barracks))
                .is_none_or(|chosen| chosen.step != Some(first_barracks)),
            "the barracks stands, and the house is done with it"
        );
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v14_power_reserve_tests {
    use super::*;
    #[test]
    fn extra_generation_tracks_an_operational_defense_grid() {
        assert_eq!(desired_power_reserve(0), 120);
        assert_eq!(desired_power_reserve(400), 120);
        assert_eq!(desired_power_reserve(1000), 250);
        assert_eq!(desired_power_reserve(2400), 600);
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v15_support_steps_tests {
    use super::*;

    #[test]
    fn rule_driven_support_plants_keep_their_build_list_entries() {
        assert!(STEPS.iter().any(|step| step.item == Item::SupportSuperweapon
            && step.want == 2 && step.gate == Gate::StrategicStrike));
        for item in [Item::Purifier, Item::IndustrialPlant,
                     Item::CloningVats, Item::RobotControl] {
            assert!(STEPS.iter().any(|step| step.item == item
                && step.want == 1 && step.gate == Gate::Surplus));
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod v17_power_tests {
    use super::*;

    #[test]
    fn a_new_tower_must_not_consume_the_emergency_reserve() {
        assert!(!projected_power_shortfall(1_000, 700));
        assert!(projected_power_shortfall(1_000, 840));
        assert!(projected_power_shortfall(1_000, 1_100));
        assert!(!projected_power_shortfall(1_500, 1_100));
    }

}
