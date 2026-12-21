// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Native Foot observations at a committed frontier. No type-name allowlist,
//! cell snapping, command rewriting, or reconstructed locomotor. The actual
//! cold record and HotRow are moved through native_residency, not this DTO.
use crate::{
    map::entities::EntityCategory,
    rules::locomotor_type::LocomotorKind,
    sim::{components::NavTargetRef, entity_store::HotRow, intern::InternedId,
        movement::{locomotor::MovementLayer, ground_pose::position_world_coord}},
};
use super::Simulation;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeFootState {
    pub id: u64,
    pub numeric_id: i32,
    pub house: InternedId,
    pub type_ref: InternedId,
    pub category: EntityCategory,
    pub active_locomotor: Option<LocomotorKind>,
    pub cell: (u16, u16),
    pub world: (i32, i32, i32),
    pub stored_level: u8,
    pub exact_z: Option<i32>,
    pub subcell_bits: (i32, i32),
    pub live: bool,
    pub limbo: bool,
    pub on_bridge: bool,
    pub layer: MovementLayer,
    pub logic: bool,
    pub display_entries: usize,
    pub occupation_enabled: bool,
    pub pending_delete: bool,
    pub tube: Option<(u16, u8)>,
    pub nav: Option<NavTargetRef>,
    pub hot: HotRow,
    // Exact native Debug observations for diagnostic comparison. This is not
    // a migration wire format or authoritative engine state hash.
    pub motion_state: String,
}

impl NativeFootState {
    /// The physical world position can cross a cut before a retained Cell or
    /// object-list link changes. Do not use a fixed-stride Cell alias or the
    /// navigation head/tube exit for ownership of the physical Foot.
    pub fn physical_anchor(&self)->Option<(u16,u16)>{
        Some((u16::try_from(self.world.0.div_euclid(256)).ok()?,
              u16::try_from(self.world.1.div_euclid(256)).ok()?))
    }
}

#[derive(Debug, Clone)]
pub struct NativeFootFrame {
    pub tick: u64,
    /// Complete native EntityStore class census, including Structures. A Foot
    /// disappearing from the projection is not necessarily object retirement.
    pub actors: Vec<(u64, EntityCategory)>,
    pub states: Vec<NativeFootState>,
}

impl Simulation {
    pub fn federation_capture_native_foot(&self) -> Result<NativeFootFrame, String> {
        if self.frame_continuation.is_some() || self.object_placement_scope_active() {
            return Err("Foot observation requires a committed native frontier".into());
        }
        let mut display = std::collections::BTreeMap::<u64, usize>::new();
        for (_, id) in self.substrate.display.members_in_order() {
            *display.entry(id).or_default() += 1;
        }
        let mut result = Vec::new();
        let mut actors = Vec::new();
        for (id, actor) in self.substrate.entities.iter_sorted() {
            actors.push((id,actor.category()));
            if !actor.category().is_foot() { continue; }
            let hot = self.substrate.entities.hot_of(id).ok_or("native Foot HotRow absent")?;
            let p = &actor.position;
            let coord = position_world_coord(p);
            result.push(NativeFootState {
                id, numeric_id: actor.native_unique_id(), house: actor.owner(),
                type_ref: actor.type_ref(), category: actor.category(),
                active_locomotor: actor.locomotor.as_ref().map(|l| l.active_kind()),
                cell: (p.rx(), p.ry()), world: (coord.x, coord.y, coord.z),
                stored_level: p.z(), exact_z: p.exact_z_leptons(),
                subcell_bits: (p.sub_x().to_bits(), p.sub_y().to_bits()),
                live: self.substrate.entities.is_live_on_map(id),
                limbo: self.substrate.entities.in_limbo(id),
                on_bridge: self.substrate.entities.on_bridge(id),
                layer: actor.movement_layer_or_ground(),
                logic: self.in_logic_vector(id),
                display_entries: display.get(&id).copied().unwrap_or(0),
                occupation_enabled: self.substrate.entities.foot_occupation_enabled(id),
                pending_delete: self.substrate.pending_delete.contains_object(&id),
                tube: actor.active_tube().map(|tube|(tube.tube_id().0, tube.cursor())),
                nav: actor.navigation.nav_com(),
                hot,
                motion_state: format!("{:?}|{:?}|{:?}|{:?}",
                    actor.locomotor, actor.navigation, actor.foot_speed, actor.active_tube()),
            });
        }
        if result.windows(2).any(|pair| pair[0].id >= pair[1].id) {
            return Err("native Foot inventory not sorted and unique".into());
        }
        Ok(NativeFootFrame {tick:self.session().tick(),actors,states:result})
    }
}
