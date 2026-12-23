//! Own the CLI's match and adapt requests to the headless engine APIs.

use std::{collections::BTreeMap, path::PathBuf};

use super::observe::{ArtCatalog, ArtEntry, ArtKind, ArtPalette, DrawPose, Effect, EffectKind, EffectLayer, MAX_ART_ENTRIES, MAX_EFFECTS, OverlayLayer, OverlayDraw, OverlayKind, MAX_OVERLAY_DRAWS};
use crate::map::entities::EntityCategory;

use crate::headless_scenario;
use crate::rules::object_type::ObjectCategory;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseOutcomeKind;
use crate::sim::intern::InternedId;
use crate::sim::production::{
    ProductionCategory, build_options_for_owner, placement_preview_for_owner_with_overlays,
    power_balance_for_owner,
};
use crate::sim::runtime::SimRuntime;
use crate::sim::world::{FrameEffects, Simulation, TickLane};
use crate::skirmish_launch::{AiDifficulty, LaunchCountry};
use crate::util::fixed_math::SIM_TICK_HZ;

use super::command::{Order, Request};
use super::observe::{
    BuildOption, Event, Factory, FinishReason, House, Object, Observation, ObserverFrame, ObserverObject, ObserverProjection, ObserverVisual, SCHEMA,
};

const MAX_STEP: u32 = 4096;
const FACTORY_CATEGORIES: [ProductionCategory; 6] = [
    ProductionCategory::Building,
    ProductionCategory::Defense,
    ProductionCategory::Infantry,
    ProductionCategory::Vehicle,
    ProductionCategory::Aircraft,
    ProductionCategory::Ship,
];

pub struct SessionOptions {
    pub retail_dir: PathBuf,
    pub map: String,
    pub seed: u32,
    pub opponents: Vec<(LaunchCountry, AiDifficulty)>,
    pub max_ticks: Option<u64>,
    /// The local player watches the computer houses play each other, as the
    /// Skirmish page's Observer does: it needs two opponents or more.
    pub spectate: bool,
    /// Bot seats (RFC 0001 6j): (opponent index in `opponents`, a bot file
    /// in the Bots folder, `bot_files::bots_dir`).
    pub bots: Vec<(usize, String)>,
}

/// Frozen, locally supplied desktop Skirmish configuration.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfiguredLaunch {
    pub session: crate::skirmish_launch::SkirmishLaunchSession,
    pub personal_rules: crate::rules::personal_rules::PersonalRules,
    pub map_sha256: String,
}

impl ConfiguredLaunch {
    pub fn validate(&self) -> Result<(), String> {
        let s = &self.session;
        if !crate::map::source::valid_source_sha256(&self.map_sha256) {
            return Err("invalid physical map digest".into());
        }
        if s.humans.len() != 1 || s.local_player_index != 0
            || !(1..=7).contains(&s.opponents.len())
            || s.ai_player_count != s.opponents.len() as i32
            || s.selected_map_file.as_ref().is_none_or(|m| m.is_empty())
            || !s.bot_seats().is_empty() || !s.mod_ai_slots.is_empty() {
            return Err("desktop instance requires one local seat, 1..7 native AI and a real map".into());
        }
        if s.local_player().is_observer() && s.opponents.len() < 2 {
            return Err("observer requires at least two native AI".into());
        }
        crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(s.clone())
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

pub struct Session {
    runtime: SimRuntime,
    house: InternedId,
    max_ticks: Option<u64>,
    spectate: bool,
    configured: bool,
    checkpoint_map_hash: Option<u64>,
    observer_remaps: BTreeMap<String, [[u8; 3]; 16]>,
    observer_overlay_cache: std::cell::RefCell<Option<((u64, u64), OverlayLayer)>>,
    observer_ground: std::cell::RefCell<Option<crate::map::watch_terrain::GroundTracker>>,
}

fn observer_art_index(
    entries: &mut Vec<ArtEntry>, ids: &mut BTreeMap<ArtEntry, u16>, entry: ArtEntry,
) -> Option<u16> {
    if !entry.valid() { return None; }
    if let Some(index) = ids.get(&entry) { return Some(*index); }
    if entries.len() >= MAX_ART_ENTRIES { return None; }
    let index = entries.len() as u16;
    ids.insert(entry.clone(), index);
    entries.push(entry);
    Some(index)
}

impl Session {
    pub fn start(options: SessionOptions) -> Result<(Self, Event), String> {
        let mut launch = headless_scenario::battle_session(&options.map, &options.opponents);
        if options.spectate {
            if options.opponents.len() < 2 {
                return Err("--spectate needs two opponents or more".into());
            }
            let local = &mut launch.humans[0];
            local.set_observer(true);
            local.slot.color_index = crate::rules::skirmish_colors::OBSERVER_PRIORITY;
        }
        let bots = options
            .bots
            .iter()
            .map(|(opponent, file)| {
                let seat = launch
                    .opponents
                    .get(*opponent)
                    .ok_or_else(|| format!("--bot {}: no such opponent", opponent + 1))?;
                Ok(crate::skirmish_launch::BotSeat {
                    raw_slot_index: seat.raw_slot_index,
                    file: file.clone(),
                    sha256: crate::bot_files::digest_of(file)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        launch.set_bot_seats(bots)?;
        Self::start_resolved(options, launch, None, None)
    }

    pub fn start_configured(options: SessionOptions, config: ConfiguredLaunch) -> Result<(Self, Event), String> {
        config.validate()?;
        if config.session.selected_map_file.as_deref() != Some(options.map.as_str())
            || config.session.local_player().is_observer() != options.spectate {
            return Err("configured launch does not match manifest".into());
        }
        Self::start_resolved(options, config.session, Some(config.personal_rules), Some(config.map_sha256))
    }

    fn start_resolved(
        options: SessionOptions,
        launch: crate::skirmish_launch::SkirmishLaunchSession,
        personal_rules: Option<crate::rules::personal_rules::PersonalRules>,
        map_sha256: Option<String>,
    ) -> Result<(Self, Event), String> {
        let slots = crate::sim::scenario_bootstrap::normalized_launch_slots(&launch);
        let configured = personal_rules.is_some();
        let loaded = if let Some(rules) = personal_rules {
            let mut descriptor = crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(launch)
                .map_err(|e| e.to_string())?;
            descriptor.set_personal_rules(rules);
            headless_scenario::load_with_launch(&options.retail_dir, &options.map, options.seed, descriptor)?
        } else {
            headless_scenario::load_session(&options.retail_dir, &options.map, options.seed, launch)?
        };
        if let Some(expected) = map_sha256 {
            if !loaded.source.is_authored() || !loaded.source.physical_identity()
                .is_some_and(|(_, sha)| sha.eq_ignore_ascii_case(&expected)) {
                return Err("configured physical map identity changed".into());
            }
        }
        let sim = loaded.sim();
        let house = sim
            .session()
            .current_house()
            .filter(|id| sim.houses().contains_key(id))
            .ok_or("skirmish did not load a local house")?;
        let map_hash = loaded.map.ini.content_hash();
        let mut session = Self::from_runtime(loaded.runtime, house, options.max_ticks);
        {
            // Read-only remaps are needed by the opt-in local authoritative demo as well.
            let rules = &session.runtime.resources.rules;
            let mut colors = BTreeMap::new();
            let neutral = crate::rules::color_scheme::scheme_entry_by_name(
                &rules.color_schemes, "LightGrey").and_then(|entry| u8::try_from(entry).ok()).unwrap_or(2);
            for name in ["neutral", "special"] { colors.insert(name.to_owned(), neutral); }
            for slot in slots {
                colors.insert(slot.owner_name.to_ascii_lowercase(),
                    rules.skirmish_colors().entry_for_priority(i32::from(slot.color_index)) as u8);
            }
            session.observer_remaps = colors.into_iter().map(|(name, index)| {
                let ramp = rules.house_color_ramps.ramp(crate::rules::house_colors::HouseColorIndex(index));
                (name, std::array::from_fn(|i| [ramp[i].r, ramp[i].g, ramp[i].b]))
            }).collect();
        }
        session.checkpoint_map_hash = Some(map_hash);
        session.spectate = options.spectate;
        session.configured = configured;
        let ready = Event::Ready {
            schema: SCHEMA,
            map: options.map,
            seed: options.seed,
            observation: session.observe(),
        };
        Ok((session, ready))
    }

    /// A session over a runtime the caller built, for a match loaded some
    /// other way and for tests that need no retail files.
    pub fn from_runtime(
        mut runtime: SimRuntime,
        house: InternedId,
        max_ticks: Option<u64>,
    ) -> Self {
        // Each observation hashes the state it reports (`observe`). The
        // periodic frame hashes feed replay logs and sync checks, which this
        // CLI does not produce, and a launch hashes every frame by default:
        // an interval no tick reaches skips them. A frame that ends the match
        // still hashes.
        runtime
            .simulation
            .hash_state_every(std::num::NonZeroU64::MAX);
        Self {
            runtime,
            house,
            max_ticks,
            spectate: false,
            configured: false,
            checkpoint_map_hash: None,
            observer_remaps: BTreeMap::new(),
            observer_overlay_cache: std::cell::RefCell::new(None),
            observer_ground: std::cell::RefCell::new(None),
        }
    }

    /// Private server checkpoint; only a real loaded Session has independent
    /// map identity. This does not invoke or modify ordinary player saves.
    pub fn capture_server_checkpoint(&self) -> Result<Vec<u8>, String> {
        let map_hash = self.checkpoint_map_hash.ok_or("checkpoint requires a real loaded map")?;
        self.sim().capture_server_checkpoint(map_hash, self.runtime.resources.rules.simulation_config_hash())
    }

    /// Install a detached, verified candidate over a fresh real Session.
    /// On error the original runtime is untouched.
    pub fn restore_server_checkpoint(&mut self, bytes: &[u8]) -> Result<(), String> {
        let map_hash = self.checkpoint_map_hash.ok_or("checkpoint requires a real loaded map")?;
        let resources = &self.runtime.resources;
        let terrain = resources.terrain_template.as_ref().ok_or("checkpoint requires a terrain template")?.clone();
        let restored = Simulation::restore_server_checkpoint(bytes, map_hash,
            self.sim(), &resources.rules, terrain, headless_scenario::sim_drivers())?;
        // Keep the same local CLI hashing cadence after replacing the world.
        self.runtime.simulation = restored;
        *self.observer_overlay_cache.get_mut() = None;
        *self.observer_ground.get_mut() = None;
        self.runtime.simulation.hash_state_every(std::num::NonZeroU64::MAX);
        Ok(())
    }

    /// Full logical cursor evidence, including Main which is not a lockstep
    /// hash input. Only the private server probe hashes this diagnostic.
    pub fn checkpoint_rng_receipt(&self) -> Vec<u8> {
        self.sim().server_checkpoint_rng_receipt()
    }

    pub fn native_frontier_tick(&self)->u64 {self.sim().session().tick()}

    pub(super) fn sim(&self) -> &Simulation {
        &self.runtime.simulation
    }

    #[cfg(test)]
    pub(super) fn sim_mut_for_test(&mut self) -> &mut Simulation {
        &mut self.runtime.simulation
    }

    pub fn eof(&self) -> Event {
        self.finish(FinishReason::Eof)
    }

    pub fn handle(&mut self, request: Request) -> Event {
        let result = match request {
            Request::State => {
                return Event::State {
                    observation: self.observe(),
                };
            }
            Request::BuildOptions => return self.build_options(),
            Request::Quit => return self.finish(FinishReason::Quit),
            Request::Tick { ticks } if (1..=MAX_STEP).contains(&ticks) => return self.step(ticks),
            Request::Tick { .. } => Err(format!("ticks must be in 1..={MAX_STEP}")),
            Request::Order { order } => self.queue(order),
            Request::Placement { type_name, x, y } => self.placement(&type_name, x, y),
            Request::Cell { x, y } => self.cell(x, y),
        };
        result.unwrap_or_else(|message| Event::Error {
            message,
            fatal: false,
        })
    }

    fn queue(&mut self, order: Order) -> Result<Event, String> {
        let order=match order {
            Order::NativeInput{commands}=>return self.queue_native_input(commands),
            other=>other,
        };
        let sim = self.sim();
        if sim.session().input_locked() {
            return Err("scenario input is locked".into());
        }
        if let Some(reason) = order.rejects() {
            return Err(reason.into());
        }
        for &id in order.actors() {
            if !sim.entities().get_with_hot(id).is_some_and(|(actor, hot)| {
                let status = hot.status();
                actor.owner() == self.house
                    && hot.is_alive()
                    && status.is_active()
                    && !status.in_limbo()
            }) {
                return Err(format!("object {id} is not an active local actor"));
            }
        }
        for &id in order.referenced() {
            if !sim
                .entities()
                .get_with_hot(id)
                .is_some_and(|(target, hot)| {
                    hot.is_alive()
                        && !hot.status().in_limbo()
                        && (target.owner() == self.house
                            || sim.fog().is_cell_visible(
                                self.house,
                                target.position.rx(),
                                target.position.ry(),
                            ))
                })
            {
                return Err(format!("object {id} is not a visible living object"));
            }
        }
        if let Some((x, y)) = order.cell() {
            self.terrain_cell(x, y)?;
        }
        let rules = &self.runtime.resources.rules;
        let payload = order.into_command(|name, super_weapon| {
            let known = if super_weapon {
                rules.super_weapon(name).is_some()
            } else {
                rules.object(name).is_some()
            };
            known
                .then(|| sim.interner().get(name))
                .flatten()
                .ok_or_else(|| format!("unknown order type {name:?}"))
        })?;
        let tick = sim.session().tick();
        // The simulation's issue boundary owns control-grant admission
        // (`Simulation::can_issue_local_command`, as the app's sender uses
        // it). The receiver rechecks the subjects against the live state;
        // the checks above only explain a refusal to the driver.
        if !sim.can_issue_local_command(&payload, rules) {
            return Err("the simulation refuses this order".into());
        }
        let envelope = match payload {
            Command::DeployMcv { entity_id } => {
                // D-key Event9 (0x00730AF0 → 0x004C76BC): the record is the
                // DEPLOY event itself. The receiver's weapons-factory cell
                // gate (0x004C778A..0x004C77DE) runs where native runs it.
                // The sender above checks the actor's ownership before
                // constructing the record.
                let record = sim
                    .encode_deploy_record(self.house, entity_id)
                    .ok_or("could not encode deploy event")?;
                CommandEnvelope::synchronized(record, tick)
            }
            payload => CommandEnvelope::new(self.house, tick, payload),
        };
        if !self.runtime.simulation.issue_local_command(envelope) {
            return Err("local command queue refused the order".into());
        }
        Ok(Event::Queued { tick })
    }

    fn queue_native_input(&mut self,commands:Vec<CommandEnvelope>)->Result<Event,String> {
        if !self.configured || self.spectate || commands.is_empty() || commands.len()>32 {
            return Err("native input requires a bounded configured active-seat batch".into());
        }
        let sim=self.sim();
        let rules=&self.runtime.resources.rules;
        let tick=sim.session().tick();
        // All commands are independently admitted against one settled
        // authority frontier, then submitted as one native FIFO batch.
        let commands=commands.into_iter().map(|c|sim.admit_dedicated_input(self.house,c,rules))
            .collect::<Result<Vec<_>,_>>()?;
        if !self.runtime.simulation.issue_local_commands(commands) {
            return Err("native authority queue refused the batch".into());
        }
        Ok(Event::Queued{tick})
    }

    fn step(&mut self, ticks: u32) -> Event {
        let tick = self.sim().session().tick();
        let remaining = self
            .max_ticks
            .map_or(u64::MAX, |limit| limit.saturating_sub(tick));
        let mut effects = FrameEffects::default();
        for _ in 0..u64::from(ticks).min(remaining) {
            let frame = match self.runtime.advance_frame(
                &[],
                1000 / SIM_TICK_HZ,
                TickLane::Ordinary,
                &mut effects,
            ) {
                Ok(frame) => frame,
                Err(error) => {
                    return Event::Error {
                        message: error.to_string(),
                        fatal: true,
                    };
                }
            };
            if frame.network_waiting || frame.network_failure.is_some() || frame.outcome_waiting {
                return Event::Error {
                    message: "headless skirmish suspended its frame".into(),
                    fatal: true,
                };
            }
            if !frame.tick.frame_committed {
                // A spectator's view holds the end of a match it took no
                // side in, not a defeat of its own.
                let outcome = (!self.spectate)
                    .then(|| self.sim().ready_outcome_for_owner(self.house))
                    .flatten();
                let reason = match outcome {
                    Some(outcome) => match outcome.kind {
                        HouseOutcomeKind::Victory => FinishReason::Victory,
                        HouseOutcomeKind::Defeat => FinishReason::Defeat,
                    },
                    None => FinishReason::MatchEnded,
                };
                return self.finish(reason);
            }
        }
        if self
            .max_ticks
            .is_some_and(|limit| self.sim().session().tick() >= limit)
        {
            return self.finish(FinishReason::TickLimit);
        }
        Event::State {
            observation: self.observe(),
        }
    }

    fn finish(&self, reason: FinishReason) -> Event {
        Event::Finished {
            reason,
            observation: self.observe(),
        }
    }

    fn build_options(&self) -> Event {
        let sim = self.sim();
        let names = sim.interner();
        let options = build_options_for_owner(
            sim,
            &self.runtime.resources.rules,
            names.resolve(self.house),
        )
        .into_iter()
        .filter(|option| option.enabled)
        .map(|option| BuildOption {
            type_name: names.resolve(option.type_id).to_owned(),
            category: option.queue_category,
            cost: option.cost,
        })
        .collect();
        Event::BuildOptions { options }
    }

    fn placement(&self, name: &str, x: u16, y: u16) -> Result<Event, String> {
        self.terrain_cell(x, y)?;
        let rules = &self.runtime.resources.rules;
        if !rules
            .object(name)
            .is_some_and(|object| object.category == ObjectCategory::Building)
        {
            return Err(format!("unknown building type {name:?}"));
        }
        let sim = self.sim();
        let preview = placement_preview_for_owner_with_overlays(
            sim,
            rules,
            sim.interner().resolve(self.house),
            name,
            x,
            y,
            Some(rules.overlay_registry()),
        )
        .ok_or("placement preview unavailable")?;
        Ok(Event::Placement {
            valid: preview.valid,
            in_build_area: preview.in_build_area,
            foundation_visible: preview.foundation_visible,
            reason: preview.reason.map(|reason| reason.label()),
        })
    }

    fn terrain_cell(
        &self,
        x: u16,
        y: u16,
    ) -> Result<&crate::map::resolved_terrain::ResolvedTerrainCell, String> {
        self.sim()
            .resolved_terrain()
            .and_then(|terrain| terrain.cell(x, y))
            .ok_or_else(|| format!("cell ({x}, {y}) is outside the map"))
    }

    fn cell(&self, x: u16, y: u16) -> Result<Event, String> {
        let cell = self.terrain_cell(x, y)?;
        let fog = self.sim().fog();
        let visible = fog.is_cell_visible(self.house, x, y);
        let revealed = fog.is_cell_revealed(self.house, x, y);
        Ok(Event::Cell {
            x,
            y,
            revealed,
            visible,
            level: revealed.then_some(cell.level),
            land_type: revealed.then_some(cell.land_type),
        })
    }

    fn observer_ground(&self) -> Option<crate::util::watch_terrain::GroundPatch> {
        let sim=self.sim();
        let live=sim.resolved_terrain()?;
        let mut tracker=self.observer_ground.borrow_mut();
        if tracker.is_none() {
            let template=self.runtime.resources.terrain_template.as_ref()?;
            let base=crate::map::watch_terrain::capture_ground_base(template)?;
            *tracker=Some(crate::map::watch_terrain::GroundTracker::new(base));
        }
        tracker.as_mut()?.project(live,sim.session().tick(),
            sim.dynamic_terrain_cells().iter().map(|(&cell,_)|cell))
    }

    /// Live stock terrain trees/spawners and smudge origins. Neither is
    /// baked in the C5 live ground surface. Stock art is resolved locally.
    fn observer_scenery(&self) -> super::observe::SceneryLayer {
        use super::observe::{SceneryLayer, SceneryDraw, SceneryKind, MAX_SCENERY_DRAWS};
        use crate::map::terrain::{iso_to_screen,TILE_WIDTH};
        let sim=self.sim();
        let rules=&self.runtime.resources.rules;
        let theater=sim.session().theater();
        let ext=crate::rules::theater::theater_extension(theater).unwrap_or("tem");
        let mut rows=Vec::new();
        let mut entries=Vec::new();
        let mut ids=BTreeMap::new();
        let mut omitted=0u32;
        for obj in sim.terrain_objects().objects().values() {
            if !obj.is_live() || obj.veinhole().is_some_and(|runtime|runtime.dead) { continue; }
            if rows.len()>=MAX_SCENERY_DRAWS { omitted+=1; continue; }
            let name=sim.interner().resolve(obj.type_ref());
            let Some(ty)=rules.terrain_object_type_case_insensitive(name) else {omitted+=1;continue;};
            let (file,palette,frame,lift)=if let Some(vein)=obj.veinhole() {
                (format!("VEINHOLE.{ext}"),ArtPalette::Unit,vein.shape_frame().max(0) as u32,
                    crate::sim::veinhole::VEINHOLE_DRAW_LIFT_PX as i32)
            } else {
                let Some(file)=rules.terrain_shape_filename(name) else {omitted+=1;continue;};
                if obj.crumbling_frame().is_some() || (rules.phobos() && ty.has_damaged_frames()) {
                    omitted+=1; continue; // non-stock Phobos frame logic is not projected
                }
                let frame=if ty.is_animated {
                    sim.terrain_objects().animations().get(&obj.stable_id())
                        .map_or(0,|a|a.current_frame()).max(0) as u32
                } else if obj.health()<2 {1} else {0};
                (file.to_owned(),if ty.spawns_tiberium {ArtPalette::Unit} else {ArtPalette::Theater},
                    frame,if ty.spawns_tiberium {16} else {0})
            };
            let entry=ArtEntry {kind:ArtKind::Shp,palette,names:vec![file],offset:[0,0]};
            let Some(art)=observer_art_index(&mut entries,&mut ids,entry) else {omitted+=1;continue;};
            let p=obj.world_coord();
            let (x,y)=crate::util::lepton::absolute_leptons_to_screen(p.x,p.y,p.z);
            rows.push(SceneryDraw {kind:SceneryKind::TerrainObject,id:obj.stable_id(),
                anchor:[x as i32,y as i32-lift],art,frame});
        }
        if let (Some(grid),Some(terrain))=(sim.smudge_grid(),sim.resolved_terrain()) {
            for (rx,ry,cell) in grid.iter_occupied() {
                // Native flat uniform-material footprint route; draw the
                // original frame once, not once for every covered cell.
                let Some(def)=cell.type_id.and_then(|id|rules.smudge_types.get(id))
                    else {omitted+=1;continue;};
                if cell.frame_offset!=0 {
                    // A missing origin / unequal elevation cannot use the
                    // collapsed flat footprint path. Count it explicitly.
                    let origin=def.encoded_cell_offset(cell.frame_offset).and_then(|(dx,dy)|
                        Some((u16::try_from(i32::from(rx)-dx).ok()?,
                              u16::try_from(i32::from(ry)-dy).ok()?)));
                    if origin.is_none_or(|(ox,oy)| {
                        let head=grid.cell(ox,oy);
                        head.type_id!=cell.type_id || head.frame_offset!=0
                            || terrain.cell(ox,oy).zip(terrain.cell(rx,ry)).is_none_or(|(a,b)|a.level!=b.level)
                    }) {omitted+=1;}
                    continue;
                }
                if rows.len()>=MAX_SCENERY_DRAWS {omitted+=1;continue;}
                let Some(t)=terrain.cell(rx,ry) else {omitted+=1;continue;};
                let image=def.image_name.as_deref().filter(|s|!s.is_empty()).unwrap_or(&def.name);
                let entry=ArtEntry {kind:ArtKind::Shp,palette:ArtPalette::Theater,
                    names:vec![format!("{}.{ext}",image.to_ascii_lowercase()),format!("{}.shp",image.to_ascii_lowercase()),
                        format!("{image}.{ext}"),format!("{image}.shp")],offset:[0,0]};
                let Some(art)=observer_art_index(&mut entries,&mut ids,entry) else {omitted+=1;continue;};
                let (x,y)=iso_to_screen(rx,ry,t.level);
                // Use a stable nonzero position key, separate from Terrain ids.
                let id=1+(u64::from(ry)<<16)+u64::from(rx);
                rows.push(SceneryDraw {kind:SceneryKind::Smudge,id,
                    anchor:[(x+TILE_WIDTH/2.) as i32,y as i32],art,frame:0});
            }
        }
        SceneryLayer {version:1,catalog:ArtCatalog {version:1,theater:theater.to_owned(),
            entries,remaps:BTreeMap::new()},rows,omitted}
    }

    /// Cached against both write counters; checkpoint restore invalidates it.
    /// Repeated publication of identical terrain does not rescan the map.
    fn observer_overlays(&self) -> Option<OverlayLayer> {
        use crate::map::terrain::{iso_to_screen, TILE_WIDTH, TILE_HEIGHT};
        use crate::map::bridge_facts::BRIDGE_FLAG_ANCHOR_SELF;
        use crate::rules::overlay_types::{is_bridge_overlay_index, is_high_bridge_index};
        let sim = self.sim();
        let grid = sim.overlay_grid()?;
        let terrain = sim.resolved_terrain()?;
        let key = (grid.cell_writes(), terrain.cells_writes());
        if let Some((_, cached)) = self.observer_overlay_cache.borrow().as_ref()
            .filter(|(cached_key, _)| *cached_key == key) {
            return Some(cached.clone());
        }
        let rules = &self.runtime.resources.rules;
        let registry = rules.overlay_registry();
        let theater = sim.session().theater();
        let ext = crate::rules::theater::theater_extension(theater).unwrap_or("tem");
        let mut entries = Vec::new();
        let mut ids = BTreeMap::new();
        // Indexed candidates are cached per displayed identity, not per cell.
        let mut candidates = BTreeMap::<u16, Vec<String>>::new();
        let mut layer = OverlayLayer {
            version: 1,
            catalog: ArtCatalog { version: 1, theater: theater.to_owned(),
                entries: Vec::new(), remaps: self.observer_remaps.clone() },
            occupied: 0, omitted: 0, ignored: 0,
            resource_cells: 0, resource_data_sum: 0, resource_signature: String::new(),
            bridge_cells: 0, bridge_signature: String::new(), rows: Vec::new(),
        };
        let mut resource_hash = 0xcbf29ce484222325u64;
        let mut bridge_hash = resource_hash;
        // Stable fingerprint of the actual raw cell state (not a gameplay hash).
        let mix = |hash: &mut u64, rx: u16, ry: u16, id: u16, data: u8| {
            for byte in rx.to_le_bytes().into_iter().chain(ry.to_le_bytes())
                .chain(id.to_le_bytes()).chain([data]) {
                *hash = (*hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            }
        };
        for (rx, ry, live) in grid.iter_occupied() {
            layer.occupied = layer.occupied.saturating_add(1);
            let Some(id) = live.overlay_id else { continue; };
            let Some(flags) = registry.flags(id) else { layer.omitted += 1; continue; };
            let Some(name) = registry.name(id) else { layer.omitted += 1; continue; };
            let high = is_high_bridge_index(id) || ["BRIDGE1", "BRIDGEB1", "BRIDGE2", "BRIDGEB2"]
                .iter().any(|candidate| name.eq_ignore_ascii_case(candidate));
            let bridge = high || is_bridge_overlay_index(id);
            let kind = if flags.tiberium { OverlayKind::Resource }
                else if bridge { OverlayKind::Bridge }
                else if flags.wall { OverlayKind::Wall }
                else if flags.is_rubble { OverlayKind::Rubble }
                else { OverlayKind::Other };
            if kind == OverlayKind::Resource {
                layer.resource_cells += 1;
                layer.resource_data_sum += u64::from(live.overlay_data);
                mix(&mut resource_hash, rx, ry, id, live.overlay_data);
            }
            if kind == OverlayKind::Bridge {
                layer.bridge_cells += 1;
                mix(&mut bridge_hash, rx, ry, id, live.overlay_data);
            }
            // Native body-return identities and non-anchor high bridge cells.
            if matches!(id, 0xA7 | 0xB2) {
                layer.ignored += 1; continue;
            }
            let Some(cell) = terrain.cell(rx, ry) else { layer.omitted += 1; continue; };
            let anchor = cell.bridge_facts.raw_flags & BRIDGE_FLAG_ANCHOR_SELF != 0;
            if high && !anchor { layer.ignored += 1; continue; }
            if layer.rows.len() >= MAX_OVERLAY_DRAWS { layer.omitted += 1; continue; }
            let display_id = if flags.tiberium {
                match registry.tiberium_display_overlay_id(&rules.tiberium_types, id, rx, ry, cell.slope_type) {
                    Ok(Some(display)) => display,
                    _ => { layer.omitted += 1; continue; }
                }
            } else { id };
            let mut frame = if flags.crate_type { 0 } else { u16::from(live.overlay_data) };
            if high && matches!(live.overlay_data, 0 | 9) {
                const LATIN: [u8; 16] = [0,1,2,3,3,2,1,0,2,3,0,1,1,0,3,2];
                frame += u16::from(LATIN[usize::from((ry & 3) * 4 + (rx & 3))]);
            }
            let (names, palette) = if flags.is_rubble {
                let Some(rubble) = live.rubble_building_type
                    .and_then(|ty| rules.building_rubble_art(sim.interner().resolve(ty)))
                    else { layer.ignored += 1; continue; };
                if rubble.picture.is_some() { layer.omitted += 1; continue; }
                frame = rubble.body_frame;
                (vec![rubble.shp.clone()], ArtPalette::Theater)
            } else {
                let names = candidates.entry(display_id).or_insert_with(||
                    registry.name(display_id).map_or_else(Vec::new, |name| registry.shp_candidates(name, ext, theater)));
                let palette = if flags.tiberium { ArtPalette::Resource }
                    else if flags.wall || flags.is_veins || flags.is_veinhole_monster { ArtPalette::Unit }
                    else { ArtPalette::Theater };
                (names.clone(), palette)
            };
            let entry = ArtEntry { kind: ArtKind::Shp, palette, names,
                offset: [0, if flags.is_rubble { 0 } else { flags.y_draw_offset() as i32 }] };
            let Some(art) = observer_art_index(&mut entries, &mut ids, entry) else {
                layer.omitted += 1; continue;
            };
            let z = if high { cell.high_bridge_art_base_level() } else { cell.level };
            let (x, y) = iso_to_screen(rx, ry, z);
            let lift = if anchor {
                if (9..=17).contains(&live.overlay_data) { -31 } else { -16 }
            } else if id == crate::sim::overlay_grid::RUBBLE_OVERLAY_INDEX { -15 } else { 0 };
            layer.rows.push(OverlayDraw {
                cell: [rx, ry], anchor: [(x + TILE_WIDTH / 2.) as i32, (y + TILE_HEIGHT / 2.) as i32 + lift],
                art, frame, kind,
                owner: if flags.wall && !flags.tiberium {
                    live.wall_owner.map(|owner| sim.interner().resolve(owner).to_owned())
                } else { None },
                raw_id: id, raw_data: live.overlay_data,
            });
        }
        layer.catalog.entries = entries;
        layer.resource_signature = format!("{resource_hash:016x}");
        layer.bridge_signature = format!("{bridge_hash:016x}");
        *self.observer_overlay_cache.borrow_mut() = Some((key, layer.clone()));
        Some(layer)
    }

    /// Capture a full read-only observer view at the current native boundary.
    /// The caller must authorize observers before sending this to the network;
    /// unlike the local CLI view this intentionally includes every live object.
    pub fn observer_frame(&self) -> ObserverFrame {
        self.observer_frame_with_art(self.spectate)
    }

    /// Full-view *trusted loopback* development client only. This bypasses fog
    /// for the visual witness, not native command admission or ownership.
    pub fn local_demo_frame(&self) -> ObserverFrame {
        self.observer_frame_with_art(true)
    }

    fn observer_frame_with_art(&self,present:bool) -> ObserverFrame {
        let sim = self.sim();
        let names = sim.interner();
        let rules = &self.runtime.resources.rules;
        let theater = sim.session().theater();
        let theater_ext = crate::rules::theater::theater_extension(theater).unwrap_or("tem");
        let mut entries = Vec::<ArtEntry>::new();
        let mut ids = BTreeMap::<ArtEntry, u16>::new();
        let objects = sim.entities().iter_with_hot()
            .filter(|(_, _, hot)| hot.is_alive() && !hot.status().in_limbo())
            .map(|(id, entity, hot)| {
                let p = entity.position;
                let visual = present.then(|| {
                    let z = p.exact_z_leptons().unwrap_or_else(||
                        i32::from(p.z() as i8) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS);
                    let (x, y) = crate::util::lepton::lepton_to_screen_exact_z(
                        p.rx(), p.ry(), p.sub_x(), p.sub_y(), z);
                    let facing = hot.body_facing().current(sim.session().binary_frame());
                    let mut hidden = false;
                    let draw = (|| -> Option<DrawPose> {
                        let object = names.object_type_in_category(
                            entity.type_ref(), entity.category().into(), rules)?;
                        hidden = object.invisible_in_game;
                        if hidden { return None; }
                        let art = rules.art().resolve_metadata_entry(&object.id, &object.image);
                        let image_id = rules.art().resolve_effective_image_id(&object.id, &object.image);
                        let mut offset = art.map_or([0, 0], |a| [a.x_draw_offset, a.y_draw_offset]);
                        let frame: u32;
                        let kind;
                        let mut candidates;
                        if entity.category() == EntityCategory::Structure {
                            kind = ArtKind::Shp;
                            // First-pass body anchor, not full tactical sub-layer depth.
                            offset[1] = offset[1].saturating_sub(15);
                            let buildup = art.and_then(|a| a.buildup.as_deref());
                            use crate::sim::building_art::BuildingImage;
                            candidates = match crate::sim::building_art::building_image(entity, buildup.is_some()) {
                                BuildingImage::Body => crate::rules::art_data::building_body_shp_candidates(
                                    Some(rules.art()), &object.image, &image_id, theater_ext, theater),
                                BuildingImage::Buildup => crate::rules::art_data::building_shp_names(
                                    buildup?, theater).to_vec(),
                                BuildingImage::Null => { hidden = true; return None; }
                            };
                            frame = u32::try_from(crate::sim::building_art::current_body_frame(
                                entity, hot.health(), hot.mission(), hot.stage().value(),
                                object, rules, sim.object_tech_level(object))).ok()?;
                        } else if entity.is_voxel() {
                            kind = ArtKind::Voxel;
                            candidates = vec![object.voxel_image_load().unwrap_or(&object.image).to_ascii_uppercase()];
                            frame = hot.body_frame_counter().get();
                        } else {
                            kind = ArtKind::Shp;
                            candidates = object.shp_image_loads().iter()
                                .flat_map(|load| load.shp_names(theater_ext, theater)).collect();
                            if candidates.is_empty() {
                                candidates = crate::rules::art_data::object_shp_candidates(
                                    Some(rules.art()), &image_id, theater_ext, theater);
                            }
                            if entity.category() == EntityCategory::Infantry {
                                let (doing, stage) = sim.entities().infantry_sprite_pose(id)?;
                                let selected = if doing == -1 {
                                    let water = sim.resolved_terrain().and_then(|t| t.cell(p.rx(), p.ry()))
                                        .is_some_and(|cell| cell.land_type == 2);
                                    if water && !hot.status().on_bridge() { 16 } else { 0 }
                                } else { doing };
                                let set = names.animation_sequence_in_category(
                                    entity.type_ref(), entity.category().into(), rules)?;
                                let record = set.infantry_action(selected)?;
                                frame = u32::try_from(crate::sim::animation::resolve_shp_frame(
                                    record, (facing >> 8) as u8, stage)).ok()?;
                            } else {
                                // SHP vehicles: basic facing; custom sequence layout is not claimed.
                                frame = u32::try_from(crate::sim::animation::shp_vehicle_facing_slot(
                                    8, facing, false, false)).ok()?;
                            }
                        }
                        candidates.dedup();
                        candidates.truncate(8);
                        let entry = ArtEntry { kind, palette: ArtPalette::Unit, names: candidates, offset };
                        let art = observer_art_index(&mut entries, &mut ids, entry)?;
                        let turret_facing = (kind == ArtKind::Voxel).then(||
                            entity.barrel_facing.as_ref().map_or(facing,
                                |barrel| barrel.current(sim.session().binary_frame())));
                        Some(DrawPose { art, frame, turret_facing })
                    })();
                    ObserverVisual {
                        draw, hidden,
                        world_x: x as i32,
                        world_y: y as i32,
                        owner_key: names.resolve(entity.owner()).to_owned(),
                        facing: hot.body_facing().current(sim.session().binary_frame()),
                    }
                });
                ObserverObject {
                    object: Object {
                        id,
                        type_name: names.resolve(entity.type_ref()).to_owned(),
                        owner: sim.house_display_name(entity.owner()).to_owned(),
                        category: entity.category(),
                        x: p.rx(),
                        y: p.ry(),
                        health: hot.health().current(),
                    },
                    visual,
                }
            })
            .collect();
        // Presentation snapshots of currently live effects, not gameplay events.
        // No synthetic interpolation or client-side effect lifetime.
        let effects = self.checkpoint_map_hash.filter(|_| present).map(|_| {
            let mut rows = Vec::new();
            let mut omitted = 0u32;
            for (id, coord) in sim.anim_absolute_coords() {
                let Some(anim) = sim.anim(id) else { continue; };
                if anim.runtime().inactive || anim.runtime().delay_remaining != 0
                    || anim.hidden_for(None) || anim.draw_runtime().special_hidden
                    || anim.is_presentation() { continue; }
                let ty = names.resolve(anim.type_id());
                let Some(config) = rules.art().anim_runtime_config(ty) else { continue; };
                if !config.art_body_read && config.raw_shp_frame_count.is_none() { continue; }
                let Some(frame) = u32::try_from(anim.runtime().current_frame.wrapping_add(config.start)).ok() else { continue; };
                if rows.len() >= MAX_EFFECTS { omitted = omitted.saturating_add(1); continue; }
                let mut candidates: Vec<String> = rules.art().anim_image_loads(ty)
                    .into_iter().flatten().flat_map(|load| load.shp_names(theater_ext, theater)).collect();
                if candidates.is_empty() {
                    let image = rules.art().resolve_anim_image_id(ty);
                    candidates = crate::rules::art_data::object_shp_candidates(
                        Some(rules.art()), &image, theater_ext, theater);
                }
                candidates.dedup(); candidates.truncate(8);
                let building = anim.is_building_anim();
                let entry = ArtEntry { kind: ArtKind::Shp,
                    palette: if building { ArtPalette::Unit } else { ArtPalette::Anim },
                    names: candidates, offset: [0, if building { -15 } else { 0 }] };
                let Some(art) = observer_art_index(&mut entries, &mut ids, entry) else {
                    omitted = omitted.saturating_add(1); continue;
                };
                let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
                let owner_key = if building {
                    anim.owner_house().or_else(|| anim.owner_entity().and_then(|id|
                        sim.entities().get(id).map(|entity| entity.owner())))
                        .map(|owner| names.resolve(owner).to_owned())
                } else { None };
                // Approximate sort: keep attached building pieces immediately
                // after their parent at its base, not the art's lifted anchor.
                let sort_y = anim.owner_entity().and_then(|id| sim.entities().get(id))
                    .filter(|_| building).map_or(y as i32, |entity| {
                        let p = entity.position;
                        let z = p.exact_z_leptons().unwrap_or_else(||
                            i32::from(p.z() as i8) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS);
                        crate::util::lepton::lepton_to_screen_exact_z(
                            p.rx(), p.ry(), p.sub_x(), p.sub_y(), z).1 as i32
                    });
                if id == 0 || ![x as i32, y as i32, sort_y].iter()
                    .all(|v| (-1_000_000..=1_000_000).contains(v)) {
                    omitted = omitted.saturating_add(1); continue;
                }
                rows.push(Effect { id, kind: EffectKind::Animation, world_x: x as i32,
                    world_y: y as i32, sort_y, owner_key, facing: 0,
                    draw: DrawPose { art, frame, turret_facing: None } });
            }
            for (&id, bullet) in sim.projectiles().iter() {
                if bullet.awaiting_anim() { continue; }
                let Some(kind) = bullet.payload().projectile_type().and_then(|ty| names.projectile_type(ty, rules)) else { continue; };
                if kind.inviso || kind.voxel { continue; }
                let Some(image) = kind.image.as_deref().filter(|image| !image.is_empty() && !image.eq_ignore_ascii_case("none")) else { continue; };
                if rows.len() >= MAX_EFFECTS { omitted = omitted.saturating_add(1); continue; }
                let mut candidates: Vec<String> = kind.image_loads.iter()
                    .flat_map(|load| load.shp_names(theater_ext, theater)).collect();
                if candidates.is_empty() {
                    candidates = crate::rules::art_data::object_shp_candidates(
                        Some(rules.art()), image, theater_ext, theater);
                }
                candidates.dedup(); candidates.truncate(8);
                let entry = ArtEntry { kind: ArtKind::Shp,
                    palette: if kind.anim_palette { ArtPalette::Anim } else { ArtPalette::Unit },
                    names: candidates, offset: [0, 0] };
                let Some(art) = observer_art_index(&mut entries, &mut ids, entry) else {
                    omitted = omitted.saturating_add(1); continue;
                };
                let frame = u32::from(crate::sim::projectile::projectile_shp_frame(
                    bullet, kind, sim.session().binary_frame(), rules.ares_form()));
                let pos = bullet.position();
                let (x, y) = crate::util::lepton::absolute_leptons_to_screen(pos.x, pos.y, pos.z);
                if id == 0 || ![x as i32, y as i32].iter()
                    .all(|v| (-1_000_000..=1_000_000).contains(v)) {
                    omitted = omitted.saturating_add(1); continue;
                }
                rows.push(Effect { id, kind: EffectKind::Projectile, world_x: x as i32,
                    world_y: y as i32, sort_y: y as i32,
                    owner_key: if kind.firers_palette && !kind.anim_palette {
                        bullet.firer_house().map(|owner| names.resolve(owner).to_owned())
                    } else { None },
                    facing: 0, draw: DrawPose { art, frame, turret_facing: None } });
            }
            EffectLayer { version: 1, omitted, rows }
        });
        let (map_width, map_height) = sim.resolved_terrain()
            .map_or((0, 0), |terrain| (terrain.width(), terrain.height()));
        ObserverFrame {
            tick: sim.session().tick(),
            binary_frame: sim.session().binary_frame(),
            map_width,
            map_height,
            projection: self.checkpoint_map_hash.filter(|_| present).map(|hash| ObserverProjection {
                version: 1,
                map: sim.session().map_name().to_owned(),
                map_hash: format!("{hash:016x}"),
                seed: sim.session().seed(),
                art: Some(ArtCatalog {
                    version: 1, theater: theater.to_owned(), entries,
                    remaps: self.observer_remaps.clone(),
                }),
                effects,
                overlays: self.observer_overlays(),
                ground: self.observer_ground(),
                scenery: Some(self.observer_scenery()),
            }),
            objects,
        }
    }

    fn observe(&self) -> Observation {
        let sim = self.sim();
        let names = sim.interner();
        let economy = sim.houses().get(&self.house).map(|house| house.economy());
        let (power_output, power_drain) = power_balance_for_owner(
            sim,
            &self.runtime.resources.rules,
            names.resolve(self.house),
        );
        let house = House {
            name: sim.house_display_name(self.house).to_owned(),
            credits: economy.map_or(0, |economy| economy.credits()),
            spent_credits: economy.map_or(0, |economy| economy.spent_credits()),
            power_output,
            power_drain,
        };
        let mut units = Vec::new();
        let mut contacts = Vec::new();
        for (id, entity, hot) in sim.entities().iter_with_hot() {
            if !hot.is_alive() || hot.status().in_limbo() {
                continue;
            }
            let (x, y) = (entity.position.rx(), entity.position.ry());
            let rows = if entity.owner() == self.house {
                &mut units
            } else if sim.fog().is_cell_visible(self.house, x, y) {
                &mut contacts
            } else {
                continue;
            };
            rows.push(Object {
                id,
                type_name: names.resolve(entity.type_ref()).to_owned(),
                owner: sim.house_display_name(entity.owner()).to_owned(),
                category: entity.category(),
                x,
                y,
                health: hot.health().current(),
            });
        }
        let registry = sim.production().factories();
        let factories = FACTORY_CATEGORIES
            .into_iter()
            .filter_map(|category| {
                let view = registry.view(self.house, category)?;
                let object = view.object?;
                Some(Factory {
                    category,
                    type_name: names.resolve(object.type_id).to_owned(),
                    progress: view.progress,
                    state: view.cameo_state(),
                    queue: view
                        .queue
                        .iter()
                        .map(|entry| names.resolve(entry.type_id).to_owned())
                        .collect(),
                })
            })
            .collect();
        let (map_width, map_height) = sim
            .resolved_terrain()
            .map_or((0, 0), |terrain| (terrain.width(), terrain.height()));
        Observation {
            tick: sim.session().tick(),
            binary_frame: sim.session().binary_frame(),
            state_hash: format!("{:016x}", sim.state_hash()),
            map_width,
            map_height,
            house,
            units,
            contacts,
            factories,
            build_options: if self.configured && !self.spectate {
                match self.build_options() {
                    Event::BuildOptions { options } => Some(options),
                    _ => None,
                }
            } else { None },
        }
    }
}

#[cfg(all(test, tests_play_cli))]
mod configured_tests {
    use super::*;

    #[test]
    fn configured_desktop_launch_retains_native_choices_and_map_identity() {
        let mut session = headless_scenario::battle_session("Dustbowl.mmx",
            &[(LaunchCountry::Russia,AiDifficulty::Easy)]);
        session.options.game_speed = 4;
        let cfg = ConfiguredLaunch { session, personal_rules: Default::default(), map_sha256: "a".repeat(64) };
        cfg.validate().unwrap();
        let bytes=serde_json::to_vec(&cfg).unwrap();
        let mut parsed:ConfiguredLaunch=serde_json::from_slice(&bytes).unwrap();
        parsed.validate().unwrap();
        assert_eq!(parsed.session, cfg.session);
        assert_eq!(parsed.personal_rules,cfg.personal_rules);
        parsed.map_sha256="bad".into();
        assert!(parsed.validate().is_err());
    }
}
