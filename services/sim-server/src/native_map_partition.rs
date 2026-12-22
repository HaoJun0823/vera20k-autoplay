// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12F region-owned native Cell storage. Dense local lookup, sparse halo
//! replicas, immutable shared allocation geometry and one nonlocal registry.
//! No cropped map loaders, writable replica, or per-query cross-worker lock.
//! This is a committed-state projection; existing Simulation readers are not
//! switched to it until native query/placement publication is implemented.

use std::{collections::BTreeMap, sync::Arc};
use vera20k_core::{
    map::cell_index::CellGrid,
    sim::world::native_map::{NativeMapCell, NativeMapFrame, NativeMapGlobals, NativeOccupancyValue},
};
use crate::world_ownership::{CellRect, WorldOwnership};

type Coord = (u16,u16);
const MISSING: u32 = u32::MAX;

fn valid_handles(cell:&NativeMapCell,names:usize)->bool{
    let overlay=cell.overlay.unwrap_or_default();
    [cell.raw_ground.1,cell.raw_deck.1,overlay.wall_owner,overlay.rubble_building_type]
        .into_iter().flatten().all(|id|(id.index() as usize)<names)
}

#[derive(Debug)]
struct Geometry {
    layout: WorldOwnership,
    width:u16,
    height:u16,
    addressing:CellGrid,
    halo:u16,
    allocated:Vec<bool>,
}

impl Geometry {
    fn index(&self, (x,y):Coord)->Option<usize>{
        (x<self.width && y<self.height).then_some(usize::from(y)*usize::from(self.width)+usize::from(x))
    }

    fn canonical(&self, raw:(i16,i16))->Option<Coord>{
        let cell=self.addressing.canonical_coord(i32::from(raw.0),i32::from(raw.1))?;
        self.index(cell).filter(|&i| self.allocated[i])?;
        Some(cell)
    }

    fn validate_globals(&self,globals:&NativeMapGlobals)->Result<(),String>{
        let n=globals.dictionary.len();
        let mut last=None;
        for f in &globals.fringe{
            let overlay=f.overlay.unwrap_or_default();
            if self.index(f.coord).is_some_and(|i|self.allocated[i])
                || last.is_some_and(|old|old>=f.coord)
                || [f.raw_ground.1,f.raw_deck.1,overlay.wall_owner,overlay.rubble_building_type]
                    .into_iter().flatten().any(|id|id.index() as usize>=n)
            {return Err("invalid native map fringe or dictionary handle".into());}
            last=Some(f.coord);
        }
        Ok(())
    }

    fn owner(&self, (x,y):Coord)->Option<u16>{
        self.layout.cell_owner(i32::from(x),i32::from(y))
    }

    /// Exactly owners whose expanded tiles contain the coordinate. Query
    /// inverse via the existing footprint cut; no O(total owners) broadcast.
    fn subscribers(&self, coord:Coord, owner:u16)->Vec<u16>{
        let x=i32::from(coord.0);
        let y=i32::from(coord.1);
        let h=i32::from(self.halo);
        let bounds=self.layout.bounds();
        let rect=CellRect{x0:(x-h).max(bounds.x0),y0:(y-h).max(bounds.y0),
            x1:(x+h+1).min(bounds.x1),y1:(y+h+1).min(bounds.y1)};
        self.layout.footprint(rect).expect("admitted cell has valid subscriber rectangle")
            .into_iter().filter_map(|(i,_)|(i!=owner).then_some(i)).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionedCell {
    pub revision:u64,
    pub value:NativeMapCell,
}

#[derive(Debug)]
pub struct RegionMap {
    owner:u16,
    rect:CellRect,
    geometry:Arc<Geometry>,
    // A slot is a small index into packed real Cell rows, not a duplicated
    // full rectangular Cell record for every unallocated diamond corner.
    slots:Vec<u32>,
    owned:Vec<VersionedCell>,
    halo:BTreeMap<Coord,VersionedCell>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CellLookup<'a> {
    Owned(&'a VersionedCell),
    Halo {owner:u16,cell:&'a VersionedCell},
    /// Allocated but outside the admitted halo. Route the query, never
    /// interpret a missing local copy as clear/passable terrain.
    Remote {owner:u16,coord:Coord},
    /// Get_CellClass misses stamp a single global mutable Dummy. The
    /// coordinator must preserve that ordered operation, not clone a Dummy.
    GlobalDummy,
}

impl RegionMap {
    fn new(owner:u16,geometry:Arc<Geometry>)->Self{
        let rect=geometry.layout.tile(owner).expect("valid owner");
        let area=((rect.x1-rect.x0) as usize)*((rect.y1-rect.y0) as usize);
        Self {owner,rect,geometry,slots:vec![MISSING;area],owned:Vec::new(),halo:BTreeMap::new()}
    }

    fn local_index(&self,(x,y):Coord)->Option<usize>{
        let (x,y)=(i32::from(x),i32::from(y));
        self.rect.contains(x,y).then(||((y-self.rect.y0) as usize)*(self.rect.x1-self.rect.x0) as usize+(x-self.rect.x0) as usize)
    }

    fn own_slot(&self,coord:Coord)->Option<usize>{
        let slot=self.slots[self.local_index(coord)?];
        (slot!=MISSING).then_some(slot as usize)
    }

    fn insert(&mut self,cell:VersionedCell)->Result<(),String>{
        let index=self.local_index(cell.value.coord()).ok_or("cell outside owner tile")?;
        if self.slots[index]!=MISSING{return Err("duplicate owner cell".into());}
        let slot=u32::try_from(self.owned.len()).map_err(|_|"owner slot overflow")?;
        if slot==MISSING{return Err("owner slot sentinel exhausted".into());}
        self.slots[index]=slot;
        self.owned.push(cell);
        Ok(())
    }

    pub fn lookup(&self, raw:(i16,i16))->CellLookup<'_>{
        let Some(coord)=self.geometry.canonical(raw) else{return CellLookup::GlobalDummy;};
        let owner=self.geometry.owner(coord).expect("allocated cells have authority");
        if owner==self.owner {
            CellLookup::Owned(&self.owned[self.own_slot(coord).expect("owned allocation installed")])
        }else if let Some(cell)=self.halo.get(&coord){
            CellLookup::Halo {owner,cell}
        }else{
            CellLookup::Remote {owner,coord}
        }
    }

    pub fn owned(&self)->impl DoubleEndedIterator<Item=&VersionedCell>{self.owned.iter()}
    pub fn halo(&self)->impl Iterator<Item=(&Coord,&VersionedCell)>{self.halo.iter()}
    pub fn owner(&self)->u16{self.owner}
    pub fn rect(&self)->CellRect{self.rect}
}

#[derive(Debug)]
pub struct CellPatch {
    pub owner:u16,
    pub expected_revision:u64,
    pub next:NativeMapCell,
}

/// Prepared by a trusted native map publisher; no direct client writes.
/// The entire batch is preflighted before any shard or halo changes.
#[derive(Debug)]
pub struct MapBatch {
    pub from:u64,
    pub to:u64,
    pub expected_globals_revision:u64,
    pub globals:Option<NativeMapGlobals>,
    pub patches:Vec<CellPatch>,
}

/// A worker receives immutable, revisioned Cell values before native execution.
/// The ticket cannot be enlarged after the turn with an unobserved read.
#[derive(Debug)]
pub struct OccupancyTurn {
    owner: u16,
    frontier: u64,
    globals_revision: u64,
    installed: bool,
    inputs: BTreeMap<Coord, VersionedCell>,
}

impl OccupancyTurn {
    pub fn inputs(&self) -> &BTreeMap<Coord, VersionedCell> { &self.inputs }

    /// Verify actual worker-local native occupancy, not just a ticket DTO.
    /// A worker without the correct halo inputs cannot enter this turn.
    pub fn verify_installed_occupancy(&mut self, sim:&vera20k_core::sim::world::Simulation)
        -> Result<(),String>
    {
        self.installed=false;
        if sim.session().tick()!=self.frontier
            || sim.federation_numeric_receipt()?.grant.lane!=self.owner
        {return Err("worker not at ticket owner/frontier".into());}
        for value in sim.federation_capture_occupancy_values(self.inputs.keys().copied())? {
            let cell=&self.inputs[&value.coord].value;
            if value.raw_ground!=cell.raw_ground || value.raw_deck!=cell.raw_deck
                || value.occupants!=cell.occupants {
                return Err("worker native occupancy differs from admitted ticket".into());
            }
        }
        self.installed=true;
        Ok(())
    }
}

/// Only raw Mark/Clear and ordered Cell membership mutations are admitted here.
/// Path/zone, terrain, hidden/air and Dummy are separate authority contracts.
pub struct OccupancyTurnResult {
    pub ticket: OccupancyTurn,
    pub access: vera20k_core::sim::occupancy::NativeCellAccess,
    /// Final actual Cell values for touched writes, including unchanged writes.
    pub writes: Vec<NativeOccupancyValue>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedCell {
    pub owner:u16,
    pub index:usize,
    pub previous_revision:u64,
    pub revision:u64,
    pub halo_writes:usize,
}

#[derive(Debug)]
pub struct Publication {
    pub cells:Vec<PublishedCell>,
    pub globals_changed:bool,
}

#[derive(Debug)]
pub struct NativeMapPartition {
    geometry:Arc<Geometry>,
    regions:Vec<RegionMap>,
    frontier:u64,
    globals:Arc<NativeMapGlobals>,
    globals_revision:u64,
}

impl NativeMapPartition {
    pub fn bootstrap(layout:WorldOwnership,halo:u16,frame:&NativeMapFrame)->Result<Self,String>{
        if frame.tick!=0 || frame.width==0 || frame.height==0 || frame.cells.is_empty()
            || frame.addressing!=CellGrid::for_extent(frame.width,frame.height) || halo>32
        {return Err("invalid native map bootstrap".into());}
        let bounds=layout.bounds();
        if bounds.x1>i32::from(frame.addressing.side()) || bounds.y1>i32::from(frame.addressing.side()) {
            return Err("layout exceeds native fixed cell grid".into());
        }
        vera20k_core::sim::world::native_namespace::NativeDictionary::new(frame.globals.dictionary.clone())?;
        let mut geometry=Geometry{layout,width:frame.width,height:frame.height,addressing:frame.addressing,
            halo,allocated:vec![false;usize::from(frame.width)*usize::from(frame.height)]};
        let mut last=None;
        for cell in &frame.cells {
            let coord=cell.coord();
            let index=geometry.index(coord).ok_or("native cell outside storage extent")?;
            if index!=cell.storage_index || last.is_some_and(|old|old>=index) || geometry.allocated[index]
                || geometry.owner(coord).is_none() || !valid_handles(cell,frame.globals.dictionary.len())
            {return Err(format!("unowned, duplicate or noncanonical native cell at {coord:?}"));}
            geometry.allocated[index]=true;
            last=Some(index);
        }
        geometry.validate_globals(&frame.globals)?;
        let geometry=Arc::new(geometry);
        let mut regions:Vec<_>=(0..layout.count()).map(|owner|RegionMap::new(owner,geometry.clone())).collect();
        for cell in &frame.cells {
            let coord=cell.coord();
            let owner=geometry.owner(coord).ok_or("missing owner")?;
            let versioned=VersionedCell{revision:0,value:cell.clone()};
            for subscriber in geometry.subscribers(coord,owner) {
                if regions[usize::from(subscriber)].halo.insert(coord,versioned.clone()).is_some() {
                    return Err("duplicate halo cell".into());
                }
            }
            regions[usize::from(owner)].insert(versioned)?;
        }
        Ok(Self{geometry,regions,frontier:0,globals:Arc::new(frame.globals.clone()),globals_revision:0})
    }

    pub fn regions(&self)->&[RegionMap]{&self.regions}
    pub(crate) fn layout(&self)->WorldOwnership{self.geometry.layout}
    pub(crate) fn halo_width(&self)->u16{self.geometry.halo}
    pub fn frontier(&self)->u64{self.frontier}
    pub fn globals_revision(&self)->u64{self.globals_revision}
    pub fn globals(&self)->&NativeMapGlobals{&self.globals}
    pub fn global_snapshot(&self)->Arc<NativeMapGlobals>{self.globals.clone()}

    pub fn canonical_owner(&self,raw:(i16,i16))->Option<(Coord,u16)>{
        let coord=self.geometry.canonical(raw)?;
        Some((coord,self.geometry.owner(coord)?))
    }

    pub fn owned_at(&self,coord:Coord)->Option<(u16,&VersionedCell)>{
        let owner=self.geometry.owner(coord)?;
        let region=&self.regions[usize::from(owner)];
        Some((owner,&region.owned[region.own_slot(coord)?]))
    }

    pub(crate) fn validate_observation(&self,frame:&NativeMapFrame)->Result<(),String>{
        if frame.width!=self.geometry.width || frame.height!=self.geometry.height
            || frame.addressing!=self.geometry.addressing
            || frame.cells.len()!=self.geometry.allocated.iter().filter(|&&v|v).count()
        {return Err("native map allocation changed; repartition required".into());}
        let mut last=None;
        for cell in &frame.cells {
            let i=self.geometry.index(cell.coord()).ok_or("cell outside native storage")?;
            if i!=cell.storage_index || !self.geometry.allocated[i] || last.is_some_and(|old|old>=i) {
                return Err("invalid or changed native cell membership".into());
            }
            last=Some(i);
        }
        Ok(())
    }

    /// Issue a bounded native occupancy turn from owned or halo snapshots.
    /// Remote and shared Dummy must be scheduled by a different contract.
    pub fn issue_occupancy_turn(&self, owner: u16, coords: &[Coord])
        -> Result<OccupancyTurn, String>
    {
        let region = self.regions.get(usize::from(owner)).ok_or("invalid occupancy owner")?;
        let mut inputs = BTreeMap::new();
        for &coord in coords {
            let (x,y) = (i16::try_from(coord.0).map_err(|_|"invalid Cell x")?,
                         i16::try_from(coord.1).map_err(|_|"invalid Cell y")?);
            let cell = match region.lookup((x,y)) {
                CellLookup::Owned(cell) | CellLookup::Halo { cell, .. } => cell,
                _ => return Err("occupancy read outside admitted map/halo".into()),
            };
            if cell.value.coord() != coord || inputs.insert(coord,cell.clone()).is_some() {
                return Err("duplicate or aliased occupancy ticket coordinate".into());
            }
        }
        Ok(OccupancyTurn {owner,frontier:self.frontier,globals_revision:self.globals_revision,installed:false,inputs})
    }

    /// Strict simultaneous *occupancy-only* publication from real writer
    /// journals. Caller must separately certify that other map planes have
    /// no mutations. This is not authorization to publish a complete game
    /// frame. Reject a foreign write or read/write conflict;
    /// the caller must discard the speculative turns, not publish an advanced
    /// worker or silently execute them again. No halo ever becomes writable.
    pub fn publish_occupancy_turns(&mut self, turns: Vec<OccupancyTurnResult>)
        -> Result<Publication, String>
    {
        use std::collections::BTreeSet;
        let mut owners = BTreeSet::new();
        let mut readers = BTreeMap::<Coord,BTreeSet<u16>>::new();
        let mut writers = BTreeMap::<Coord,u16>::new();
        let mut patches = Vec::new();
        for result in turns {
            let OccupancyTurnResult {ticket,access,writes} = result;
            let owner=ticket.owner;
            if !ticket.installed || !owners.insert(owner) || ticket.frontier!=self.frontier
                || ticket.globals_revision!=self.globals_revision || access.dummy || access.incomplete
            { return Err("unadmitted/incomplete occupancy turn".into()); }
            for coord in access.reads.union(&access.writes) {
                let expected=ticket.inputs.get(coord).ok_or("native access outside turn ticket")?;
                let (_, current)=self.owned_at(*coord).ok_or("native access has no real Cell")?;
                if expected!=current { return Err("stale occupancy turn input".into()); }
            }
            for &coord in &access.reads { readers.entry(coord).or_default().insert(owner); }
            let mut supplied=BTreeSet::new();
            for write in writes {
                let coord=write.coord;
                if !access.writes.contains(&coord) || !supplied.insert(coord) {
                    return Err("unreported or repeated native occupancy write".into());
                }
                let (canonical,old)=self.owned_at(coord).ok_or("write has no real Cell")?;
                if canonical!=owner || writers.insert(coord,owner).is_some() {
                    return Err("native writer does not own Cell".into());
                }
                let mut next=old.value.clone();
                next.raw_ground=write.raw_ground;
                next.raw_deck=write.raw_deck;
                next.occupants=write.occupants;
                if next!=old.value {
                    patches.push(CellPatch{owner,expected_revision:old.revision,next});
                }
            }
            if supplied!=access.writes { return Err("missing native occupancy write result".into()); }
        }
        if owners.len()!=self.regions.len() { return Err("missing occupancy owner turn".into()); }
        for (coord,owner) in writers {
            if readers.get(&coord).is_some_and(|set|set.iter().any(|&reader|reader!=owner)) {
                return Err("cross-worker occupancy read/write conflict requires ordered replay".into());
            }
        }
        patches.sort_by_key(|p|p.next.storage_index);
        self.publish(MapBatch{from:self.frontier,to:self.frontier.checked_add(1).ok_or("frontier exhausted")?,
            expected_globals_revision:self.globals_revision,globals:None,patches})
    }

    /// Diagnostic full-state diff against an actual stock committed frame.
    /// Production workers must provide dirty patches from native writers;
    /// do not scan all cells or copy the whole map on every gameplay frame.
    pub fn prepare_observation(&self,frame:&NativeMapFrame)->Result<MapBatch,String>{
        self.validate_observation(frame)?;
        if frame.tick<=self.frontier{return Err("stale native map observation".into());}
        let mut patches=Vec::new();
        for cell in &frame.cells {
            let (owner,current)=self.owned_at(cell.coord()).ok_or("missing owner record")?;
            if current.value!=*cell {
                patches.push(CellPatch{owner,expected_revision:current.revision,next:cell.clone()});
            }
        }
        Ok(MapBatch {from:self.frontier,to:frame.tick,expected_globals_revision:self.globals_revision,
            globals:(self.globals.as_ref()!=&frame.globals).then(||frame.globals.clone()),patches})
    }

    /// In-process prepare/commit. Owners are exclusively borrowed throughout.
    /// Future threaded implementation needs equivalent per-owner prepare/ack
    /// and complete barrier publication. Skipping frontiers is allowed ONLY
    /// for bounded stock observation, not for executing independent turns.
    pub fn publish(&mut self,batch:MapBatch)->Result<Publication,String>{
        if batch.from!=self.frontier || batch.to<=batch.from || batch.expected_globals_revision!=self.globals_revision {
            return Err("stale native map frontier/global revision".into());
        }
        if batch.globals.as_ref().is_some_and(|g|g==self.globals.as_ref()) {
            return Err("redundant global map publication".into());
        }
        if let Some(globals)=batch.globals.as_ref() {
            if !globals.dictionary.starts_with(&self.globals.dictionary) {
                return Err("native map dictionary prefix changed".into());
            }
            vera20k_core::sim::world::native_namespace::NativeDictionary::new(globals.dictionary.clone())?;
            self.geometry.validate_globals(globals)?;
        }
        let names=batch.globals.as_ref().unwrap_or(self.globals.as_ref()).dictionary.len();
        let next_global_revision=if batch.globals.is_some(){self.globals_revision.checked_add(1).ok_or("global revision exhausted")?}
            else{self.globals_revision};
        let mut plan=Vec::with_capacity(batch.patches.len());
        let mut last=None;
        for patch in &batch.patches {
            let coord=patch.next.coord();
            let index=self.geometry.index(coord).ok_or("patch outside native storage")?;
            if index!=patch.next.storage_index || last.is_some_and(|old|old>=index) {
                return Err("duplicate, unordered or wrong native patch index".into());
            }
            last=Some(index);
            let (owner,current)=self.owned_at(coord).ok_or("patch targets unallocated cell")?;
            if owner!=patch.owner || current.revision!=patch.expected_revision || current.value==patch.next
                || !valid_handles(&patch.next,names) {
                return Err("foreign, stale or redundant native cell patch".into());
            }
            let revision=current.revision.checked_add(1).ok_or("cell revision exhausted")?;
            let subscribers=self.geometry.subscribers(coord,owner);
            for &subscriber in &subscribers {
                if self.regions[usize::from(subscriber)].halo.get(&coord)!=Some(current) {
                    return Err("stale/missing halo before publication".into());
                }
            }
            let halo_writes=subscribers.len();
            plan.push((subscribers,PublishedCell{owner,index,previous_revision:current.revision,
                revision,halo_writes}));
        }
        // No fallible admission operations below this point. In particular a
        // failed patch in a later owner cannot leave earlier halos updated.
        let mut cells=Vec::with_capacity(plan.len());
        for (patch,(subscribers,receipt)) in batch.patches.into_iter().zip(plan) {
            let coord=patch.next.coord();
            let new=VersionedCell{revision:receipt.revision,value:patch.next};
            for subscriber in subscribers {
                let replica=self.regions[usize::from(subscriber)].halo.get_mut(&coord)
                    .expect("preflighted halo exists");
                *replica=new.clone();
            }
            let region=&mut self.regions[usize::from(receipt.owner)];
            let slot=region.own_slot(coord).expect("preflighted owner cell exists");
            region.owned[slot]=new;
            cells.push(receipt);
        }
        let globals_changed=batch.globals.is_some();
        if let Some(globals)=batch.globals { self.globals=Arc::new(globals); }
        self.globals_revision=next_global_revision;
        self.frontier=batch.to;
        Ok(Publication{cells,globals_changed})
    }

    /// Compare complete typed Cell records against the source, not just
    /// counts or an approximate flat-map movement projection.
    pub fn verify_observation(&self,frame:&NativeMapFrame)->Result<(),String>{
        self.validate_observation(frame)?;
        if self.frontier!=frame.tick || self.globals.as_ref()!=&frame.globals {
            return Err("native map frontier/global snapshot differs".into());
        }
        let mut expected_halos=vec![0usize;self.regions.len()];
        for cell in &frame.cells {
            let coord=cell.coord();
            let (owner,owned)=self.owned_at(coord).ok_or("missing owner")?;
            if owned.value!=*cell{return Err("native owner differs from source".into());}
            for subscriber in self.geometry.subscribers(coord,owner) {
                if self.regions[usize::from(subscriber)].halo.get(&coord)!=Some(owned) {
                    return Err("native halo differs from owner".into());
                }
                expected_halos[usize::from(subscriber)]+=1;
            }
        }
        if self.regions.iter().zip(expected_halos).any(|(r,n)|r.halo.len()!=n)
            || self.regions.iter().map(|r|r.owned.len()).sum::<usize>()!=frame.cells.len()
        {return Err("native partition has surplus or missing records".into());}
        Ok(())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use vera20k_core::{
        map::{map_file::MapCell,resolved_terrain::ResolvedTerrainGrid,rmg::{RmgOptions,emit::empty_map_file}},
        sim::{overlay_grid::OverlayCell,world::Simulation},
    };

    fn fixture()->(WorldOwnership,NativeMapFrame){
        // Synthetic authored-cell fixture, resolved by the actual map builder
        // with no retail assets. No full stock semantic result is claimed.
        let mut map=empty_map_file(&RmgOptions::default(),4,4);
        map.cells=(0..8).flat_map(|y|(0..8).map(move|x|MapCell{
            rx:x,ry:y,tile_index:0,sub_tile:0,z:((x+y)%3) as u8,legacy_ice_byte:0})).collect();
        let terrain=ResolvedTerrainGrid::build(&map,None,None,None,None,false,0);
        let mut sim=Simulation::with_seed(4);
        sim.install_resolved_terrain_for_new_map(terrain);
        let mut frame=sim.federation_capture_native_map().unwrap();
        // Deliberate holes in the partition fixture, and real Cell dimensions.
        frame.cells.retain(|c|c.coord()!=(0,0)&&c.coord()!=(7,7));
        let layout=WorldOwnership::new(CellRect{x0:0,y0:0,x1:i32::from(frame.width),y1:i32::from(frame.height)},2,2).unwrap();
        (layout,frame)
    }

    #[test]
    fn native_dirty_turns_reject_halo_write_or_conflicting_reader_atomically() {
        use vera20k_core::sim::occupancy::NativeCellAccess;
        let (layout,frame)=fixture();
        let mut map=NativeMapPartition::bootstrap(layout,1,&frame).unwrap();
        for (foreign,conflict) in [(true,false),(false,true),(false,false)] {
            let mut turns=Vec::new();
            for owner in 0..4 {
                let mut ticket=map.issue_occupancy_turn(owner,&[(3,3)]).unwrap();
                // This synthetic commit unit test isolates admission logic.
                // It is not evidence of a native worker loading a halo.
                ticket.installed=true;
                let mut access=NativeCellAccess::default();
                let mut writes=Vec::new();
                if owner==(if foreign {1}else{0}) {
                    access.writes.insert((3,3));
                    let before=&ticket.inputs()[&(3,3)].value;
                    writes.push(NativeOccupancyValue{coord:(3,3),raw_ground:(4,None),
                        raw_deck:before.raw_deck,occupants:before.occupants.clone()});
                }
                if conflict && owner==1 { access.reads.insert((3,3)); }
                turns.push(OccupancyTurnResult{ticket,access,writes});
            }
            let result=map.publish_occupancy_turns(turns);
            if foreign || conflict {
                assert!(result.is_err());
                assert_eq!(map.frontier(),0);
                assert_eq!(map.owned_at((3,3)).unwrap().1.revision,0);
            } else {
                assert_eq!(result.unwrap().cells.len(),1);
                assert_eq!(map.frontier(),1);
            }
        }
    }

    #[test]
    fn native_owner_halo_and_packed_alias_preserve_cell_identity(){
        let (layout,frame)=fixture();
        let map=NativeMapPartition::bootstrap(layout,1,&frame).unwrap();
        map.verify_observation(&frame).unwrap();
        assert!(matches!(map.regions()[0].lookup((3,3)),CellLookup::Owned(_)));
        assert!(matches!(map.regions()[0].lookup((4,4)),CellLookup::Halo{owner:3,..}));
        assert!(matches!(map.regions()[0].lookup((6,6)),CellLookup::Remote{owner:3,..}));
        assert_eq!(map.regions()[0].lookup((4,4)),map.regions()[0].lookup((4-512,5)));
        assert_eq!(map.regions()[0].lookup((0,0)),CellLookup::GlobalDummy);
        assert_eq!(map.regions()[0].lookup((-1,-1)),CellLookup::GlobalDummy);
        let total:usize=map.regions().iter().map(|r|r.owned().count()).sum();
        assert_eq!(total,frame.cells.len());
    }

    #[test]
    fn atomic_cross_corner_update_and_global_snapshot(){
        let (layout,mut frame)=fixture();
        let mut map=NativeMapPartition::bootstrap(layout,1,&frame).unwrap();
        let snapshot=map.global_snapshot();
        let cell=frame.cells.iter_mut().find(|c|c.coord()==(4,4)).unwrap();
        cell.terrain.level=5;
        cell.overlay=Some(OverlayCell{overlay_id:Some(7),overlay_data:3,..Default::default()});
        cell.raw_deck.0=16;
        frame.tick=1;
        frame.globals.waypoints.push((1,(4,4)));
        let mut rejected=map.prepare_observation(&frame).unwrap();
        rejected.patches[0].expected_revision=9;
        assert!(map.publish(rejected).is_err());
        assert_eq!(map.frontier(),0);
        assert_eq!(map.globals_revision(),0);
        assert!(map.globals().waypoints.is_empty());
        assert_eq!(map.owned_at((4,4)).unwrap().1.revision,0);
        let result=map.publish(map.prepare_observation(&frame).unwrap()).unwrap();
        assert_eq!(result.cells.len(),1);
        assert_eq!(result.cells[0].halo_writes,3);
        assert!(result.globals_changed);
        assert!(snapshot.waypoints.is_empty()); // previous immutable snapshot
        assert_eq!(map.globals_revision(),1);
        map.verify_observation(&frame).unwrap();
        for i in 0..3 {
            assert!(matches!(map.regions()[i].lookup((4,4)),CellLookup::Halo{cell,..} if cell.revision==1 && cell.value.raw_deck.0==16));
        }
        assert!(map.prepare_observation(&frame).is_err());
    }

    #[test]
    fn late_invalid_patch_never_commits_earlier_shard(){
        let (layout,mut frame)=fixture();
        let mut map=NativeMapPartition::bootstrap(layout,1,&frame).unwrap();
        frame.tick=1;
        for c in &mut frame.cells {
            if [(2,2),(5,5)].contains(&c.coord()){c.raw_ground.0=4;}
        }
        let mut bad=map.prepare_observation(&frame).unwrap();
        assert_eq!(bad.patches.len(),2);
        bad.patches[1].owner=0;
        assert!(map.publish(bad).is_err());
        assert_eq!(map.frontier(),0);
        assert_eq!(map.owned_at((2,2)).unwrap().1.value.raw_ground.0,0);
        let batch=map.prepare_observation(&frame).unwrap();
        map.publish(batch).unwrap();
        map.verify_observation(&frame).unwrap();
        frame.tick=2;
        let no_change=map.prepare_observation(&frame).unwrap();
        assert!(no_change.patches.is_empty());
        assert!(map.publish(no_change).unwrap().cells.is_empty());
        map.verify_observation(&frame).unwrap();
        frame.cells.pop();
        frame.tick=3;
        assert!(map.prepare_observation(&frame).is_err());
    }
}
