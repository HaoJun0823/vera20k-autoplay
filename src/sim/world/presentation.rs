// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Capture the world needed between consecutive simulation ticks.
//! Only the previous picture gives up storage. Gameplay keeps ownership
//! of its object store, schedules and pathfinding state throughout.

use super::{ObjectSubstrate, Simulation, WorldMap};
use crate::sim::intern::InternedId;
use crate::sim::parallel::{alongside, drop_on_pool};
use crate::sim::trigger_runtime::TriggerRuntime;
use std::mem::take;

impl Simulation {
    /// Client state for drawing while the live world ticks elsewhere.
    /// The frame owns actor draw records. Gameplay-only actors, scheduling,
    /// pathfinding, AI observations and trigger indexes stay in the simulation.
    ///
    /// Reuse the last picture's grids, terrain objects and interner, updating
    /// only changed entries. The viewer has a private fog plane, fallback
    /// cell and random stream. See docs/en/sim-thread.md.
    pub fn presentation_copy(&mut self, viewer: Option<InternedId>, reuse: Option<Self>) -> Self {
        let (old_fog, mut interner, mut terrain_objects, map, cells) =
            reuse.map_or_else(Default::default, |mut old| {
                let storage = (
                    take(&mut old.fog),
                    take(&mut old.interner),
                    take(&mut old.terrain_objects),
                    old.map.take_picture_grids(),
                    old.substrate.take_picture_cells(),
                );
                drop_on_pool(old);
                storage
            });

        // Fork the caller's query identity here, before delegating cell sync.
        let dummy = self.map.shared_cell_dummy.fork_query_identity();
        let objects = || self.substrate.presentation_copy(cells);
        let terrain = || self.map.presentation_copy(map, dummy);
        let stores = || {
            self.interner.sync_into(&mut interner);
            self.terrain_objects.sync_into(&mut terrain_objects);
            (
                self.houses.presentation_copy(),
                self.production.clone(),
                self.fog.presentation_copy(viewer, old_fog),
            )
        };
        // Build directly in the caller's frame. Explicit fields make a
        // new simulation subsystem choose whether the client needs it.
        let mut picture = None;
        let capture = || {
            picture = Some(Self {
                interner: Default::default(),
                type_tech_levels: self.type_tech_levels.clone(),
                building_upgrade_art_names: self.building_upgrade_art_names.clone(),
                voxel_type_damage: self.voxel_type_damage.clone(),
                rule_handles: self.rule_handles,
                production: Default::default(),
                terrain_objects: Default::default(),
                ore_growth_config: self.ore_growth_config.clone(),
                ore_growth_state: self.ore_growth_state.clone(),
                session: self.session.clone(),
                debug_tools: self.debug_tools.clone(),
                frame_profiling: self.frame_profiling,
                frame_profile: self.frame_profile.clone(),
                local_tactical_view: self.local_tactical_view,
                object_placement_scope: self.object_placement_scope.clone(),
                buildup_bypass: self.buildup_bypass,
                reflected_warhead: self.reflected_warhead.clone(),
                #[cfg(feature = "region-authority")]
                federation_impacts: None,
                #[cfg(feature = "region-authority")]
                federation_global_rules: false,
                ares_made_up_rules: self.ares_made_up_rules.clone(),
                scenario_rng: self.scenario_rng.clone(),
                main_rng: self.main_rng.clone(),
                mapgen_rng: self.mapgen_rng.clone(),
                native_unique_ids: self.native_unique_ids.clone(),
                authored_tiberium_value_total: self.authored_tiberium_value_total,
                post_load_particle_system_constructed: self
                    .post_load_particle_system_constructed
                    .clone(),
                native_map_tubes: self.native_map_tubes.clone(),
                load_objects: self.load_objects.clone(),
                fog: Default::default(),
                house_alliances: Default::default(),
                substrate: ObjectSubstrate::new(),
                lifecycle_outputs: self.lifecycle_outputs.clone(),
                unit_voice_visit_interest: self.unit_voice_visit_interest.clone(),
                mission_spawned_entities: self.mission_spawned_entities,
                navigation_requests: self.navigation_requests.clone(),
                ownership_changed_since_output: self.ownership_changed_since_output,
                frame_overlay_updates: self.frame_overlay_updates.clone(),
                frame_overlay_removals: self.frame_overlay_removals.clone(),
                terminal_score_snapshot: self.terminal_score_snapshot.clone(),
                lifecycle_test_events: Default::default(),
                receiver_fixture: self.receiver_fixture.clone(),
                trigger_effects: self.trigger_effects.clone(),
                revision: self.revision,
                frame_step_trace: Default::default(),
                house_ai_activation_order_test_trace: Default::default(),
                sound_events: self.sound_events.clone(),
                lighting_sources: self.lighting_sources.clone(),
                fire_events: self.fire_events.clone(),
                combat_light_requests: self.combat_light_requests.clone(),
                screen_shake_updates: self.screen_shake_updates.clone(),
                projectiles: self.projectiles.clone(),
                warhead_anim_runtime: self.warhead_anim_runtime.clone(),
                waves: self.waves.clone(),
                active_wave_links: self.active_wave_links.clone(),
                object_custom_sounds: self.object_custom_sounds.clone(),
                bale_events: self.bale_events.clone(),
                bunker_wall_events: self.bunker_wall_events.clone(),
                team_script_vm: Default::default(),
                auto_death_objects: self.auto_death_objects.clone(),
                houses: Default::default(),
                movement_pass_cache: Default::default(),
                reveal_viewers: Default::default(),
                civilian_house_memo: self.civilian_house_memo.clone(),
                approach_threat_memos: self.approach_threat_memos.clone(),
                approach_batch: self.approach_batch.clone(),
                pass_scratch: self.pass_scratch.clone(),
                fire_answers: self.fire_answers.clone(),
                commander_profiles: self.commander_profiles.clone(),
                commander_driver: self.commander_driver.clone(),
                team_driver: self.team_driver,
                ext_driver: self.ext_driver.clone(),
                expiry_listeners: super::expiry_listeners::ExpiryListeners::detached(),
                path_batch: None,
                idle_sleep: self.idle_sleep.clone(),
                scan_batch: None,
                effect_anims: self.effect_anims.clone(),
                turn_streams: self.turn_streams,
                map: WorldMap::new(),
                radiation: self.radiation.clone(),
                bombs: self.bombs.clone(),
                kamikaze: self.kamikaze.clone(),
                disk_lasers: self.disk_lasers.clone(),
                playfield_bounds: self.playfield_bounds,
                playfield_size_height: self.playfield_size_height,
                playfield_revision: self.playfield_revision,
                bridge_explosions: self.bridge_explosions.clone(),
                metallic_debris: self.metallic_debris.clone(),
                dirty_cells: self.dirty_cells.clone(),
                power_states: self.power_states.clone(),
                super_weapons: self.super_weapons.clone(),
                lightning_storm: self.lightning_storm.clone(),
                psychic_dominator: self.psychic_dominator.clone(),
                unit_deliveries: self.unit_deliveries.clone(),
                ares_chrono_warps: self.ares_chrono_warps.clone(),
                ares_firestorm: self.ares_firestorm.clone(),
                ares_tunnels: self.ares_tunnels.clone(),
                ion_blasts: self.ion_blasts.clone(),
                alpha_shapes: self.alpha_shapes.clone(),
                terrain_speed_config: self.terrain_speed_config.clone(),
                input_delay_ticks: self.input_delay_ticks,
                quit_requested: self.quit_requested,
                executed_exit_owner: self.executed_exit_owner,
                departed_senders: self.departed_senders.clone(),
                connection_lost: self.connection_lost,
                frame_sync_checksum: self.frame_sync_checksum.clone(),
                state_hash_interval: self.state_hash_interval,
                pending_commands: self.pending_commands.clone(),
                local_commands: self.local_commands.clone(),
                dispatch_reserved_slots: self.dispatch_reserved_slots.clone(),
                frame_command_admissions: self.frame_command_admissions.clone(),
                frame_continuation: self.frame_continuation.clone(),
                planning: self.planning.clone(),
                replaying_recorded_commands: self.replaying_recorded_commands,
                trigger_runtime: TriggerRuntime::detached(),
                ext_modules: self.ext_modules.clone(),
            })
        };

        let (substrate, (map, ((houses, production, fog), ()))) = alongside(objects, || {
            alongside(terrain, || alongside(stores, capture))
        });
        let mut picture = picture.expect("the caller built the frame");
        picture.substrate = substrate;
        picture.map = map;
        picture.houses = houses;
        picture.production = production;
        picture.fog = fog;
        picture.house_alliances = self.house_alliances.detached(&self.interner, &interner);
        picture.interner = interner;
        picture.terrain_objects = terrain_objects;
        picture
    }
}

/// Minimal draw-only actor projection. This is not a gameplay spawn, and
/// never installs a LogicVector entry, production/AI, damage, or occupancy.
#[cfg(feature = "region-authority")]
pub struct FederationDrawActor<'a> {
    pub id:u64,pub type_name:&'a str,pub owner:InternedId,
    pub xy:[i32;2],pub height:i32,pub level:u8,pub facing:u8,
    pub health:i32,pub selected:bool,
}

#[cfg(feature = "region-authority")]
impl Simulation {
    /// Called once by the isolated graphical bootstrap, before displaying
    /// any authoritative pictures. Keep static terrain and its display
    /// registrations, discard all local actors and their dynamic effects.
    pub fn federation_reset_draw_world(&mut self) {
        let terrain:Vec<_>=self.substrate.display.members_in_order()
            .filter(|(_,id)|self.terrain_objects.objects().contains_key(id)).collect();
        self.substrate=ObjectSubstrate::new();
        for (layer,id) in terrain{Self::submit_object_display(&mut self.substrate,id,layer);}
        self.production=Default::default();
        if let Some(viewer)=self.session.current_house(){
            self.fog.federation_reset_picture_fog(viewer);
        }
    }
    pub fn federation_remove_draw_actor(&mut self,id:u64) {
        self.substrate.display.remove(id);
        self.substrate.entities.remove(id);
    }
    pub fn federation_update_draw_fog(&mut self,viewer:InternedId,old:&[(u16,u16,bool)],new:&[(u16,u16,bool)]){
        self.fog.federation_update_picture_fog(viewer,old,new);
    }
    pub fn federation_set_draw_cash(&mut self,owner:InternedId,cash:i32) {
        if let Some(h)=self.houses.get_mut(&owner){
            let change=cash.wrapping_sub(h.economy().credits());
            h.economy_mut().add_credits(change);
        }
    }
    /// Update only visible presentation overlay bytes, never authority terrain.
    pub fn federation_draw_overlay(&mut self,x:u16,y:u16,kind:Option<u16>,data:u8){
        let Some(grid)=self.map.overlay_grid.as_mut()else{return;};
        if x>=grid.width()||y>=grid.height(){return;}
        let old=grid.cell(x,y);
        if old.overlay_id==kind&&(kind.is_none()||old.overlay_data==data){return;}
        if let Some(kind)=kind{grid.place_overlay(x,y,kind,data);}else{grid.clear_overlay(x,y);}
    }
    pub fn federation_move_draw_actor(&mut self,id:u64,xyz:[i32;3]){
        if let Some(entity)=self.substrate.entities.get_mut(id){
            entity.position.put_location(crate::sim::components::DriveCoord{x:xyz[0],y:xyz[1],z:xyz[2]});
        }
    }
    pub fn federation_select_draw_actor(&mut self,id:u64,selected:bool) {
        self.substrate.entities.set_selected_without_waking(id,selected);
    }
    /// Native renderer uses the ordinary type/asset lookup and depth order.
    /// Only the picture's actor components are installed; no native AI or
    /// ObjectClass lifecycle callback is invoked.
    pub fn federation_upsert_draw_actor(&mut self,a:FederationDrawActor<'_>,rules:&crate::rules::ruleset::RuleSet)->bool {
        use crate::sim::game_entity::{GameEntity,ActorInit};
        use super::world_spawn::SpawnIdentity;
        use crate::sim::entity_store::HotStatus;
        use vera20k_sim_world::sim::world::{lifecycle_state::ObjectLifecycle,playfield_membership_state::PlayfieldMembership};
        let Some(ty)=rules.object(a.type_name)else{return false;};
        let Some(handle)=rules.type_handle(a.type_name)else{return false;};
        if a.id==0||self.terrain_objects.objects().contains_key(&a.id)||a.health<=0{return false;}
        let x=a.xy[0].div_euclid(256);let y=a.xy[1].div_euclid(256);
        let (Ok(x),Ok(y))=(u16::try_from(x),u16::try_from(y))else{return false;};
        let type_ref=self.interner.intern(a.type_name);
        let (mut entity,mut hot)=GameEntity::construct(ActorInit{
            identity:SpawnIdentity::issue(a.id,0,0),cell:(x,y),z:a.level,facing:a.facing,
            owner:a.owner,type_ref,category:ty.category.into(),health:crate::sim::combat::Health::new(a.health),
            veterancy:0,vision_range:0,is_voxel:rules.object_has_loaded_voxel(handle),frame:self.session.binary_frame(),
        });
        entity.position.put_location(crate::sim::components::DriveCoord{x:a.xy[0],y:a.xy[1],z:a.height});
        let mut life=ObjectLifecycle::default();life.leave_limbo();life.admit_mark_down();
        let mut member=PlayfieldMembership::default();member.enter();
        *hot.status_mut()=HotStatus::from_parts(life,Default::default(),member,Default::default(),Default::default(),false);
        hot.inherit_selection(a.selected);
        self.substrate.entities.insert_with_hot(entity,hot);
        Self::submit_entity_display(&self.interner,&mut self.substrate,&self.map.resolved_terrain,a.id,rules,None);
        true
    }
}
