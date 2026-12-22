// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12F committed native map projection. Read the existing stock authorities
//! directly; never reconstruct a map from authored INI, re-run its constructors,
//! normalize away a slope/deck, or stamp the global Dummy during extraction.
//! These records are not a runnable WorldMap, native path search, or save file.

use std::collections::{BTreeMap,BTreeSet};
use crate::map::{
    cell_index::CellGrid,
    resolved_terrain::{DynamicTerrainCellState, ResolvedTerrainCell, TerrainTileAnimation},
    tube_facts::{TubeFact, TubeId},
};
use crate::rules::locomotor_type::MovementZone;
use crate::sim::{
    intern::InternedId,
    movement::locomotor::MovementLayer,
    overlay_grid::OverlayCell,
    pathfinding::PathCell,
    sim_geo::BridgeEndpointRecord,
    smudge_grid::SmudgeCell,
};
use super::Simulation;

/// Local EntityStore slot hints never cross a region boundary. Preserve real
/// ordered object-list entries, including building/infantry and deck facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeMapOccupant {
    pub stable_id: u64,
    pub layer: MovementLayer,
    pub sub_cell: Option<u8>,
    pub building: bool,
}

/// Sparse output of the actual instrumented native occupancy writers. A
/// retained raw byte is not reconstructed from the list or from Foot position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeOccupancyValue {
    pub coord:(u16,u16),
    pub raw_ground:(u8,Option<InternedId>),
    pub raw_deck:(u8,Option<InternedId>),
    pub occupants:Vec<NativeMapOccupant>,
}

pub struct NativeOccupancyJournal {
    pub access:crate::sim::occupancy::NativeCellAccess,
    pub writes:Vec<NativeOccupancyValue>,
}

impl Simulation {
    /// Selective actual native read, without scanning terrain or changing Dummy.
    pub fn federation_capture_occupancy_values(&self,coords:impl IntoIterator<Item=(u16,u16)>)
        -> Result<Vec<NativeOccupancyValue>,String>
    {
        let terrain=self.map.resolved_terrain.as_ref().ok_or("missing native terrain")?;
        coords.into_iter().map(|(x,y)| {
            let index=terrain.index(x,y).ok_or("occupancy journal outside real Cell")?;
            if i16::try_from(x).ok().zip(i16::try_from(y).ok())
                .and_then(|(x,y)|terrain.native_fixed_cell_index(x,y))!=Some(index) {
                return Err("occupancy journal unknown/aliased Cell".into());
            }
            let (raw_ground,raw_deck)=self.substrate.raw_cell_occupation.occupants_both_at_xy(x,y);
            let occupants=self.substrate.occupancy.get(x,y).into_iter().flat_map(|c|c.iter())
                .map(|o|NativeMapOccupant{stable_id:o.entity_id,layer:o.layer,
                    sub_cell:o.sub_cell,building:o.is_building}).collect();
            Ok(NativeOccupancyValue{coord:(x,y),raw_ground,raw_deck,occupants})
        }).collect()
    }

    /// Execute the normal native frame with the instrumented occupancy paths
    /// enabled. This is a speculative native turn: the caller must not publish
    /// its world if admission fails. This journal does NOT cover all native
    /// path/zone/terrain/hidden/air/global reads and writers.
    pub fn federation_advance_occupancy_audited_frame(&mut self,
        commands:&[crate::sim::command::CommandEnvelope],rules:&crate::rules::ruleset::RuleSet,
        tick_ms:u32,effects:&mut super::FrameEffects<'_>)
        -> Result<(super::SimFrameOutput,NativeOccupancyJournal),String>
    {
        let audit=crate::sim::occupancy::NativeCellAudit::default();
        let dummy_before=self.effective_shared_cell_dummy().state_words();
        let unsupported_before=self.substrate.hidden_occupation.entry_count()!=0
            || self.substrate.air_slots.entry_count()!=0;
        self.substrate.raw_cell_occupation.federation_set_cell_audit(Some(audit.clone()));
        self.substrate.occupancy.federation_set_cell_audit(Some(audit.clone()));
        let result=self.advance_app_frame(commands,rules,tick_ms,super::TickLane::Ordinary,effects);
        self.substrate.raw_cell_occupation.federation_set_cell_audit(None);
        self.substrate.occupancy.federation_set_cell_audit(None);
        let output=result.map_err(|e|format!("native audited frame: {e:?}"))?;
        if self.has_suspended_frame() {return Err("native audited frame suspended".into());}
        let mut access=std::sync::Arc::try_unwrap(audit).map_err(|_|"native occupancy audit escaped frame")?
            .into_inner().map_err(|_|"native occupancy audit poisoned")?;
        // These state planes do not yet have a native reader/writer contract.
        // Refuse the raw-only publication on any evidence of their use.
        access.incomplete |= unsupported_before || self.substrate.hidden_occupation.entry_count()!=0
            || self.substrate.air_slots.entry_count()!=0;
        access.dummy |= dummy_before!=self.effective_shared_cell_dummy().state_words();
        let writes=self.federation_capture_occupancy_values(access.writes.iter().copied())?;
        Ok((output,NativeOccupancyJournal{access,writes}))
    }
}

/// Actual native shared navigation input. Hold the immutable PathGrid Arc
/// that the native locomotors read; verify terrain/Zone mutators do not
/// advance during the bounded static-map turn. Zone history is the stock
/// deterministic digest plus exact per-Cell data checked by the coordinator.
#[derive(Clone)]
pub struct NativeNavigationInput {
    terrain_epoch:(u64,u64),
    overlay_epoch:Option<u64>,
    path:Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    zone_revision:Option<(u64,u64)>,
    zone_history:Option<u64>,
}
impl NativeNavigationInput {
    /// Distinct worker-local revisions need not match at bootstrap; the
    /// actual immutable path data and retained hierarchy history must match.
    pub fn same_navigation(&self,other:&Self)->bool{
        self.path==other.path && self.zone_history==other.zone_history
    }
    /// Strict worker-local guard. Replacing the shared immutable PathGrid
    /// while executing a leased turn is not admitted even with equal rows.
    pub fn unchanged(&self,other:&Self)->bool{
        self.terrain_epoch==other.terrain_epoch && self.overlay_epoch==other.overlay_epoch
            && self.zone_revision==other.zone_revision && self.zone_history==other.zone_history
            && match (&self.path,&other.path){
                (Some(a),Some(b))=>std::sync::Arc::ptr_eq(a,b),
                (None,None)=>true,
                _=>false,
            }
    }
}
impl Simulation {
    pub fn federation_native_navigation_input(&self)->Result<NativeNavigationInput,String>{
        use std::hash::Hasher;
        let terrain=self.resolved_terrain().ok_or("native navigation requires terrain")?;
        let zone=self.zone_grid();
        let zone_history=zone.map(|grid|{
            let mut h=std::collections::hash_map::DefaultHasher::new();
            grid.fold_navigation_history(&mut h);
            h.finish()
        });
        Ok(NativeNavigationInput{
            terrain_epoch:(terrain.mutation_epoch(),terrain.cells_writes()),
            overlay_epoch:self.overlay_grid().map(|grid|grid.mutation_epoch()),
            path:self.path_grid_snapshot(),
            zone_revision:zone.map(|grid|grid.map_revision()),zone_history,
        })
    }
}

/// Full resolved Cell record plus current map-owned value planes. Distinguish
/// an absent grid (None) from an empty cell (Some(default)). Raw occupancy is
/// not inferred from the occupant list: native Mark/Clear has its own bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeMapCell {
    pub storage_index: usize,
    pub terrain: ResolvedTerrainCell,
    pub overlay: Option<OverlayCell>,
    pub smudge: Option<SmudgeCell>,
    pub retained_bridge_flags: Option<u16>,
    pub dynamic_terrain: Option<DynamicTerrainCellState>,
    pub raw_tube_index: i16,
    pub raw_ground: (u8, Option<InternedId>),
    pub raw_deck: (u8, Option<InternedId>),
    pub occupants: Vec<NativeMapOccupant>,
    pub hidden_count:u32,
    pub air_slot:Option<u64>,
    pub base_reservation_mask:u128,
    pub path: Option<PathCell>,
    /// Reduced Normal movement-zone labels (ground/deck), NOT native GetZoneID on a high bridge.
    /// An absent grid stays None; a present grid must contain the Normal row.
    pub reduced_zones: Option<(u32, u32)>,
    /// Native nonbridge movement-zone rows in original matrix order. Missing
    /// entries remain None; never convert them to a locally reachable zone.
    pub native_nonbridge_zones: Option<[Option<u32>; 13]>,
}

impl NativeMapCell {
    pub fn coord(&self) -> (u16, u16) { (self.terrain.rx, self.terrain.ry) }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeMapTube {
    pub fact: TubeFact,
    pub numeric_id: Option<i32>,
}

/// Sparse map-plane values with no allocated real CellClass. Keep them in
/// the single global map snapshot, not in a fictitious owner cell or Dummy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeMapFringe {
    pub coord:(u16,u16),
    pub overlay:Option<OverlayCell>,
    pub smudge:Option<SmudgeCell>,
    pub raw_ground:(u8,Option<InternedId>),
    pub raw_deck:(u8,Option<InternedId>),
    pub occupants:Vec<NativeMapOccupant>,
    pub hidden_count:u32,
    pub air_slot:Option<u64>,
    pub base_reservation_mask:u128,
}

/// Nonlocal read dependencies. The coordinator may replace this immutable
/// snapshot at a committed frontier. No worker constructs/renumbers tubes,
/// independently rebuilds the bridge graph, or fires a terrain animation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeMapGlobals {
    pub tubes: Vec<NativeMapTube>,
    pub bridge_endpoints: Vec<BridgeEndpointRecord>,
    pub tile_animations: Vec<TerrainTileAnimation>,
    pub waypoints: Vec<(u32, (i16, i16))>,
    pub dictionary: Vec<String>,
    pub fringe:Vec<NativeMapFringe>,
}

#[derive(Debug)]
pub struct NativeMapFrame {
    pub tick: u64,
    pub width: u16,
    pub height: u16,
    pub addressing: CellGrid,
    pub cells: Vec<NativeMapCell>,
    pub globals: NativeMapGlobals,
}

const NATIVE_ZONE_ROWS: [MovementZone; 13] = [
    MovementZone::Normal, MovementZone::Crusher, MovementZone::Destroyer,
    MovementZone::AmphibiousDestroyer, MovementZone::AmphibiousCrusher, MovementZone::Amphibious,
    MovementZone::Subterranean, MovementZone::Infantry, MovementZone::InfantryDestroyer,
    MovementZone::Fly, MovementZone::Water, MovementZone::WaterBeach, MovementZone::CrusherAll,
];

impl Simulation {
    pub fn federation_capture_native_map(&self) -> Result<NativeMapFrame, String> {
        if self.frame_continuation.is_some() || self.object_placement_scope_active() {
            return Err("map extraction requires a committed native boundary".into());
        }
        let terrain = self.resolved_terrain().ok_or("missing resolved native terrain")?;
        let width = terrain.width();
        let height = terrain.height();
        if width == 0 || height == 0 || width > terrain.cell_grid().side() || height > terrain.cell_grid().side() {
            return Err("invalid native map storage dimensions".into());
        }
        let overlays = self.overlay_grid();
        let smudges = self.smudge_grid();
        let paths = self.path_grid();
        let zones = self.zone_grid();
        let reduced_zone_row = zones.map(|g| g.map_for(MovementZone::Normal)
            .ok_or("native ZoneGrid missing Normal movement row")).transpose()?;
        // Do not silently synthesize missing cells if the current projections
        // have incompatible dimensions. A missing optional plane stays missing.
        if overlays.is_some_and(|g| (g.width(), g.height()) != (width, height))
            || smudges.is_some_and(|g| (g.width(), g.height()) != (width, height))
            || paths.is_some_and(|g| (g.width(), g.height()) != (width, height))
        { return Err("native map plane dimensions differ".into()); }
        let reservations:BTreeMap<_,_>=self.base_reservations().entries().map(|(x,y,mask)|((x,y),mask)).collect();
        let occupants_at=|x,y| self.substrate.occupancy.get(x,y).into_iter().flat_map(|c|c.iter())
            .map(|o|NativeMapOccupant {stable_id:o.entity_id,layer:o.layer,
                sub_cell:o.sub_cell,building:o.is_building}).collect::<Vec<_>>();
        let mut cells = Vec::new();
        for cell in terrain.iter() {
            let (x,y) = (cell.rx,cell.ry);
            let index = terrain.index(x,y).ok_or("allocated terrain without storage identity")?;
            if terrain.native_fixed_cell_index(x as i16,y as i16) != Some(index) {
                return Err("allocated cell does not resolve to its native storage identity".into());
            }
            let (raw_ground,raw_deck) = self.substrate.raw_cell_occupation.occupants_both_at_xy(x,y);
            let occupants=occupants_at(x,y);
            let native_nonbridge_zones = zones.map(|grid| NATIVE_ZONE_ROWS.map(|row|
                grid.get_zone_id_nonbridge_native((i32::from(x),i32::from(y)),row)));
            cells.push(NativeMapCell {
                storage_index:index, terrain:cell.clone(),
                overlay:overlays.map(|g|*g.cell(x,y)), smudge:smudges.map(|g|*g.cell(x,y)),
                retained_bridge_flags:self.real_cell_bridge_flags_0x1180().federation_flags_at(index),
                dynamic_terrain:self.dynamic_terrain_cells().get(&(x,y)).cloned(),
                // Known real cell: raw_tube_index cannot enter the Dummy branch.
                raw_tube_index:terrain.raw_tube_index_at_native_coord((x,y)),
                raw_ground,raw_deck,occupants,
                hidden_count:self.substrate.hidden_occupation.count(x,y),
                air_slot:self.air_slots().holder(x,y),
                base_reservation_mask:reservations.get(&(x,y)).copied().unwrap_or(0),
                path:paths.and_then(|g|g.cell(x,y)).copied(),
                reduced_zones:reduced_zone_row.map(|row|(row.zone_at(x,y,MovementLayer::Ground),row.zone_at(x,y,MovementLayer::Bridge))),
                native_nonbridge_zones,
            });
        }
        if cells.is_empty() { return Err("native map has no allocated cells".into()); }
        if cells.windows(2).any(|w|w[0].storage_index>=w[1].storage_index) {
            return Err("native terrain iterated duplicate or unordered storage IDs".into());
        }
        let tubes = terrain.tube_facts().iter().enumerate().map(|(i,fact)| {
            let id = u16::try_from(i).map_err(|_|"native tube registry exceeds TubeId")?;
            Ok(NativeMapTube {fact:fact.clone(),numeric_id:terrain.tube_native_id(TubeId(id))})
        }).collect::<Result<Vec<_>,&str>>()?;
        // Raw maps can retain values at coordinates not backed by a real
        // CellClass. They must not be silently dropped or treated as real.
        let mut fringe_coords=BTreeSet::new();
        let mut add=|x,y|{if terrain.index(x,y).is_none(){fringe_coords.insert((x,y));}};
        for (x,y,_,_,_,_) in self.substrate.raw_cell_occupation.entries(){add(x,y);}
        for (x,y,_) in self.substrate.hidden_occupation.entries(){add(x,y);}
        for (x,y,_) in self.air_slots().entries(){add(x,y);}
        for &(x,y) in reservations.keys(){add(x,y);}
        for layer in [MovementLayer::Ground,MovementLayer::Bridge,MovementLayer::Air,MovementLayer::Underground]{
            for (x,y) in self.substrate.occupancy.occupied_cells_on_layer(layer){add(x,y);}
        }
        for y in 0..height{for x in 0..width{
            if terrain.index(x,y).is_none() && (overlays.is_some_and(|g|*g.cell(x,y)!=OverlayCell::default())
                || smudges.is_some_and(|g|*g.cell(x,y)!=SmudgeCell::default())) { add(x,y); }
        }}
        if self.dynamic_terrain_cells().iter().any(|(&(x,y),_)|terrain.index(x,y).is_none()){
            return Err("dynamic terrain state refers to an unallocated CellClass".into());
        }
        let fringe=fringe_coords.into_iter().map(|(x,y)|{
            let (raw_ground,raw_deck)=self.substrate.raw_cell_occupation.occupants_both_at_xy(x,y);
            NativeMapFringe{coord:(x,y),overlay:overlays.map(|g|*g.cell(x,y)),smudge:smudges.map(|g|*g.cell(x,y)),
                raw_ground,raw_deck,occupants:occupants_at(x,y),
                hidden_count:self.substrate.hidden_occupation.count(x,y),air_slot:self.air_slots().holder(x,y),
                base_reservation_mask:reservations.get(&(x,y)).copied().unwrap_or(0)}
        }).collect();
        let globals = NativeMapGlobals {
            tubes, bridge_endpoints:self.bridge_state().map(|g|g.endpoint_records().to_vec()).unwrap_or_default(),
            tile_animations:terrain.tile_animations().to_vec(),
            waypoints:self.session().federation_waypoints().collect(),
            dictionary:super::native_namespace::NativeDictionary::from_interner(self.interner())?.names().to_vec(),
            fringe,
        };
        Ok(NativeMapFrame {tick:self.session().tick(), width,height,addressing:terrain.cell_grid(),cells,globals})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{map::resolved_terrain::test_retail_clear_grid,
        sim::{overlay_grid::OverlayGrid,smudge_grid::SmudgeGrid,occupancy::RawCellKey}};

    #[test]
    fn native_map_reduced_zones_use_normal_row_and_preserve_missing_grid() {
        use crate::sim::pathfinding::{PathGrid, zone_map::ZoneGrid};
        let terrain = test_retail_clear_grid(4, 4);
        let path = PathGrid::from_resolved_terrain(&terrain);
        let zones = ZoneGrid::build_with_terrain(&path, &terrain, &[], 4, 4);
        let mut sim = Simulation::with_seed(7);
        sim.install_resolved_terrain_for_new_map(terrain);
        sim.map.zone_grid = None;
        let absent = sim.federation_capture_native_map().unwrap();
        assert!(absent.cells.iter().all(|cell| cell.reduced_zones.is_none()));
        sim.map.zone_grid = Some(zones);
        let row = sim.map.zone_grid.as_ref().unwrap()
            .map_for(MovementZone::Normal).unwrap();
        let captured = sim.federation_capture_native_map().unwrap();
        assert!(!captured.cells.is_empty());
        for cell in captured.cells {
            let (x, y) = cell.coord();
            assert_eq!(cell.reduced_zones, Some((
                row.zone_at(x, y, MovementLayer::Ground),
                row.zone_at(x, y, MovementLayer::Bridge),
            )));
        }
    }

    #[test]
    fn captures_real_sparse_map_planes_without_dummy_stamp_or_slot_reconstruction(){
        let mut terrain=test_retail_clear_grid(4,4);
        terrain.test_set_native_allocated_cells(&[(1,1),(2,1),(2,2)]);
        let mut sim=Simulation::with_seed(7);
        sim.install_resolved_terrain_for_new_map(terrain);
        let house=sim.intern("MAP_TEST");
        let mut overlays=OverlayGrid::new(4,4);
        overlays.place_owned_wall(2,1,7,0x13,house);
        sim.map.overlay_grid=Some(overlays);
        let mut smudges=SmudgeGrid::new(4,4);
        smudges.test_force_set(2,1,SmudgeCell{type_id:Some(2),frame_offset:3});
        sim.map.smudge_grid=Some(smudges);
        sim.substrate.raw_cell_occupation.write_occupant(RawCellKey::Real(2,1),
            MovementLayer::Ground,4,Some(house),true);
        sim.substrate.raw_cell_occupation.mark_deck(2,1,16);
        // Non-real raw storage is a single global fringe entry, not an extra
        // real Cell or a duplicated local Dummy.
        sim.substrate.raw_cell_occupation.mark_ground(0,0,8);
        let before=sim.state_hash();
        let dummy=sim.resolved_terrain().unwrap().shared_cell_dummy().snapshot();
        let frame=sim.federation_capture_native_map().unwrap();
        assert_eq!(frame.cells.len(),3);
        let cell=frame.cells.iter().find(|c|c.coord()==(2,1)).unwrap();
        assert_eq!(cell.storage_index,6);
        assert_eq!(cell.overlay.unwrap().wall_owner,Some(house));
        assert_eq!(cell.overlay.unwrap().overlay_data,0x13);
        assert_eq!(cell.smudge.unwrap().frame_offset,3);
        assert_eq!(cell.raw_ground,(4,Some(house)));
        assert_eq!(cell.raw_deck,(16,None));
        assert!(cell.occupants.is_empty()); // bytes are not inferred from rows
        assert_eq!(frame.globals.fringe.len(),1);
        assert_eq!(frame.globals.fringe[0].coord,(0,0));
        assert_eq!(frame.globals.fringe[0].raw_ground.0,8);
        assert_eq!(sim.state_hash(),before);
        assert_eq!(sim.resolved_terrain().unwrap().shared_cell_dummy().snapshot(),dummy);
        sim.map.overlay_grid.as_mut().unwrap().set_overlay_data(2,1,0x23);
        sim.substrate.raw_cell_occupation.clear_deck(2,1,16);
        let next=sim.federation_capture_native_map().unwrap();
        let changed=next.cells.iter().find(|c|c.coord()==(2,1)).unwrap();
        assert_eq!(changed.overlay.unwrap().overlay_data,0x23);
        assert_eq!(changed.raw_deck.0,0);
        assert_ne!(changed,cell);
    }
}
