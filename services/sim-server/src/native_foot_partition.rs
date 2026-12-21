// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12G single-frontier Foot residency projection and 12F Cell publication.
//! Each observed Foot has exactly one region/global residency. This is the
//! coordinator's admission model, not a runnable region Simulation. Its
//! native custody callback must validate and restore the stock oracle before
//! any new map/Foot frontier becomes visible.
use std::collections::{BTreeMap, BTreeSet};
use vera20k_core::sim::{
    movement::locomotor::MovementLayer,
    world::{native_foot::{NativeFootFrame,NativeFootState}, native_map::{NativeMapFrame, NativeMapOccupant}},
};
use crate::{native_map_partition::{CellLookup,NativeMapPartition,PublishedCell,VersionedCell}, world_ownership::WorldOwnership};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Residence {
    Region(u16),
    // Deliberately unresolved relation-owner; not a deleted actor.
    Suspended,
    // Live actor not anchored at an allocated real Cell (e.g. flying out).
    Outside,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Membership {
    pub coord: (u16, u16),
    pub cell_owner: Option<u16>,
    pub ordinal: usize,
    pub layer: MovementLayer,
    pub sub_cell: Option<u8>,
    pub building: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FootRecord {
    pub state: NativeFootState,
    pub residence: Residence,
    pub memberships: Vec<Membership>,
    pub air_slots: Vec<((u16,u16), Option<u16>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionedFoot {
    pub revision: u64,
    pub route_epoch: u64,
    pub row: FootRecord,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteChange {
    pub id: u64,
    pub from: Option<Residence>,
    pub to: Option<Residence>,
    pub old_epoch: Option<u64>,
    pub new_epoch: Option<u64>,
}
impl RouteChange {
    pub fn is_crossing(self) -> bool {
        matches!((self.from,self.to), (Some(Residence::Region(a)),Some(Residence::Region(b))) if a!=b)
    }
}

#[derive(Debug)]
struct FootStore {
    index: BTreeMap<u64, Residence>,
    regions: Vec<BTreeMap<u64, VersionedFoot>>,
    global: BTreeMap<u64, VersionedFoot>,
}

impl FootStore {
    fn empty(owners: usize) -> Self {
        Self {index:BTreeMap::new(), regions:(0..owners).map(|_|BTreeMap::new()).collect(), global:BTreeMap::new()}
    }
    fn get(&self,id:u64)->Option<&VersionedFoot>{
        match *self.index.get(&id)? {
            Residence::Region(owner)=>self.regions.get(usize::from(owner))?.get(&id),
            Residence::Suspended|Residence::Outside=>self.global.get(&id),
        }
    }
    fn insert(&mut self,row:VersionedFoot)->Result<(),String>{
        let id=row.row.state.id;
        let place=row.row.residence;
        if self.index.contains_key(&id){return Err("duplicate Foot residence".into());}
        let store=match place {
            Residence::Region(owner)=>self.regions.get_mut(usize::from(owner)).ok_or("invalid Foot owner")?,
            Residence::Suspended|Residence::Outside=>&mut self.global,
        };
        if store.contains_key(&id){return Err("duplicate Foot storage row".into());}
        store.insert(id,row);
        self.index.insert(id,place);
        Ok(())
    }
}

// Use physical world anchor, not fixed-stride aliases of a raw CellStruct.
// A real native Cell query can alias; an aircraft's outside position is not
// thereby an actor on the opposite side of the map.
fn residence(state:&NativeFootState,map:&NativeMapPartition)->Residence{
    if !state.live || state.limbo { Residence::Suspended }
    else { state.physical_anchor().and_then(|coord|map.owned_at(coord)).map_or(Residence::Outside,|(owner,_)|Residence::Region(owner)) }
}

fn project(observation:&NativeFootFrame,frame:&NativeMapFrame,map:&NativeMapPartition)
    -> Result<BTreeMap<u64,FootRecord>,String>
{
    if observation.tick!=frame.tick || observation.actors.windows(2).any(|p|p[0].0>=p[1].0)
        || observation.actors.first().is_some_and(|p|p.0==0) {
        return Err("Foot and Cell observations do not share a valid frontier/census".into());
    }
    let expected=observation.actors.iter().filter(|(_,category)|category.is_foot());
    if !expected.map(|&(id,category)|(id,category)).eq(observation.states.iter().map(|s|(s.id,s.category))){
        return Err("native Foot census and rows differ".into());
    }
    let mut rows=BTreeMap::new();
    let mut prior=None;
    for state in observation.states.iter().cloned() {
        if state.id==0 || prior.is_some_and(|id|id>=state.id) || !state.category.is_foot()
            || state.house.index() as usize>=frame.globals.dictionary.len()
            || state.type_ref.index() as usize>=frame.globals.dictionary.len()
        {return Err("invalid or unordered native Foot observation".into());}
        prior=Some(state.id);
        let place=residence(&state,map);
        rows.insert(state.id,FootRecord{state,residence:place,memberships:Vec::new(),air_slots:Vec::new()});
    }
    let mut attach=|coord,cell_owner,occupants:&[NativeMapOccupant],air_slot:Option<u64>|{
        for (ordinal,o) in occupants.iter().enumerate(){
            if let Some(row)=rows.get_mut(&o.stable_id){
                row.memberships.push(Membership{coord,cell_owner,ordinal,layer:o.layer,sub_cell:o.sub_cell,building:o.building});
            }
        }
        if let Some(id)=air_slot {
            if let Some(row)=rows.get_mut(&id){row.air_slots.push((coord,cell_owner));}
        }
    };
    for cell in &frame.cells {
        let coord=cell.coord();
        let owner=map.owned_at(coord).ok_or("unowned real Cell membership")?.0;
        attach(coord,Some(owner),&cell.occupants,cell.air_slot);
    }
    for f in &frame.globals.fringe{attach(f.coord,None,&f.occupants,f.air_slot);}
    Ok(rows)
}

struct FootPlan {
    next: FootStore,
    retired: Vec<u64>,
    changes: Vec<RouteChange>,
    crossings: Vec<u64>,
}

fn prepare(store:&FootStore,retired:&BTreeSet<u64>,present:&BTreeSet<u64>,observed:BTreeMap<u64,FootRecord>)
    ->Result<FootPlan,String>
{
    if !retired.is_disjoint(present){return Err("retired native Foot identity reappeared in source census".into());}
    let mut next=FootStore::empty(store.regions.len());
    let mut changes=Vec::new();
    let mut crossings=Vec::new();
    let mut removals=Vec::new();
    for (id,row) in observed {
        if retired.contains(&id){return Err(format!("retired Foot stable ID reappeared: {id}"));}
        let place=row.residence;
        let old=store.get(id);
        if let Some(previous)=old {
            if previous.row.state.numeric_id!=row.state.numeric_id {
                return Err(format!("native numeric identity changed for stable Foot {id}"));
            }
        }
        let changed=old.is_none_or(|previous|previous.row.residence!=place);
        let epoch=match old {
            None=>0,
            Some(v) if changed=>v.route_epoch.checked_add(1).ok_or("Foot route epoch exhausted")?,
            Some(v)=>v.route_epoch,
        };
        let revision=match old{
            None=>0,
            Some(v) if v.row!=row=>v.revision.checked_add(1).ok_or("Foot revision exhausted")?,
            Some(v)=>v.revision,
        };
        if changed {
            let delta=RouteChange{id,from:old.map(|v|v.row.residence),to:Some(place),
                old_epoch:old.map(|v|v.route_epoch),new_epoch:Some(epoch)};
            if delta.is_crossing(){crossings.push(id);}
            changes.push(delta);
        }
        next.insert(VersionedFoot{revision,route_epoch:epoch,row})?;
    }
    for &id in store.index.keys(){
        if !next.index.contains_key(&id){
            let old=store.get(id).ok_or("Foot directory points to missing row")?;
            if !present.contains(&id){removals.push(id);}
            changes.push(RouteChange{id,from:Some(old.row.residence),to:None,old_epoch:Some(old.route_epoch),new_epoch:None});
        }
    }
    changes.sort_unstable_by_key(|d|d.id);
    Ok(FootPlan{next,retired:removals,changes,crossings})
}

/// Command/turn routing fence for future independent native owner execution.
/// The worker must retain the route and map read versions it used. A successful
/// validation is only admission of those dependencies, not a movement result
/// or proof that all native readers have been intercepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FootTurnTicket {
    pub id:u64,
    pub owner:u16,
    pub frontier:u64,
    pub route_epoch:u64,
    pub foot_revision:u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadRoute { Owned,Halo,Remote }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellReadReceipt {
    pub raw:(i16,i16),
    pub owner:u16,
    pub index:usize,
    pub revision:u64,
    pub route:ReadRoute,
}

#[derive(Debug)]
pub struct FootPublication {
    pub tick:u64,
    pub changes:Vec<RouteChange>,
    pub crossings:Vec<u64>,
    pub cell_changes:usize,
    pub halo_writes:usize,
    pub cell_publications:Vec<PublishedCell>,
}

/// The map and route stores have a single publication boundary. No caller
/// can separately advance one of them. Observations are full stock oracle
/// snapshots for correctness; production writers need an incremental journal.
pub struct NativeFootPartition {
    map:NativeMapPartition,
    store:FootStore,
    retired:BTreeSet<u64>,
}

impl NativeFootPartition {
    pub fn bootstrap(layout:WorldOwnership,halo:u16,frame:&NativeMapFrame,observation:&NativeFootFrame)->Result<Self,String>{
        let map=NativeMapPartition::bootstrap(layout,halo,frame)?;
        let store=FootStore::empty(map.regions().len());
        let retired=BTreeSet::new();
        let present=observation.actors.iter().map(|a|a.0).collect();
        let plan=prepare(&store,&retired,&present,project(observation,frame,&map)?)?;
        Ok(Self{map,store:plan.next,retired})
    }
    pub fn frontier(&self)->u64{self.map.frontier()}
    pub fn rows(&self)->impl Iterator<Item=&VersionedFoot>{
        self.store.index.keys().map(|&id|self.store.get(id).expect("admitted Foot directory"))
    }
    pub fn row(&self,id:u64)->Option<&VersionedFoot>{self.store.get(id)}
    pub fn map(&self)->&NativeMapPartition{&self.map}

    pub fn turn_ticket(&self,id:u64,owner:u16)->Result<FootTurnTicket,String>{
        let row=self.row(id).ok_or("native Foot is not resident")?;
        if row.row.residence!=Residence::Region(owner) || row.row.state.pending_delete {
            return Err("native Foot no longer admitted to this owner".into());
        }
        Ok(FootTurnTicket{id,owner,frontier:self.frontier(),route_epoch:row.route_epoch,foot_revision:row.revision})
    }

    fn check_ticket(&self,ticket:FootTurnTicket)->Result<(),String>{
        if self.turn_ticket(ticket.id,ticket.owner)?!=ticket{
            return Err("stale Foot movement ticket".into());
        }
        Ok(())
    }

    /// Coordinator-side resolver for read dependencies; a remote real Cell
    /// returns its unique owner and revision, not Clear or a fake seam wall.
    /// Dummy writes/read side effects need their own ordered global authority,
    /// so fail explicitly here rather than simulate a per-region Dummy.
    pub fn read_for_turn(&self,ticket:FootTurnTicket,raw:(i16,i16))
        ->Result<(&VersionedCell,CellReadReceipt),String>
    {
        self.check_ticket(ticket)?;
        let region=self.map.regions().get(usize::from(ticket.owner)).ok_or("invalid ticket owner")?;
        let (owner,cell,route)=match region.lookup(raw){
            CellLookup::Owned(cell)=>(ticket.owner,cell,ReadRoute::Owned),
            CellLookup::Halo{owner,cell}=>(owner,cell,ReadRoute::Halo),
            CellLookup::Remote{owner,coord}=>{
                let (actual,cell)=self.map.owned_at(coord).ok_or("remote read lost owner")?;
                if owner!=actual{return Err("remote Cell routed to wrong owner".into());}
                (owner,cell,ReadRoute::Remote)
            },
            CellLookup::GlobalDummy=>return Err("global Dummy requires ordered native operation".into()),
        };
        Ok((cell,CellReadReceipt{raw,owner,index:cell.value.storage_index,revision:cell.revision,route}))
    }

    /// Reject an old owner, frontier, actor revision, or foreign Cell read
    /// receipt before a future writer is allowed to attempt a native commit.
    pub fn validate_turn_reads(&self,ticket:FootTurnTicket,reads:&[CellReadReceipt])->Result<(),String>{
        self.check_ticket(ticket)?;
        for receipt in reads{
            if self.read_for_turn(ticket,receipt.raw)?.1!=*receipt{
                return Err("stale or foreign native Cell read receipt".into());
            }
        }
        Ok(())
    }

    /// Strict +1 frontier: skipping ticks would hide crossings/re-entries.
    /// The custody callback may borrow the stock Simulation, but is required
    /// to restore it (including identity/membership/RNG) before returning.
    pub fn publish(&mut self,frame:&NativeMapFrame,observation:&NativeFootFrame,
        audit:impl FnOnce(&[u64])->Result<(),String>)->Result<FootPublication,String>
    {
        if self.frontier().checked_add(1)!=Some(frame.tick){
            return Err("Foot publication requires next committed frame".into());
        }
        let batch=self.map.prepare_observation(frame)?;
        let present=observation.actors.iter().map(|a|a.0).collect();
        let plan=prepare(&self.store,&self.retired,&present,project(observation,frame,&self.map)?)?;
        audit(&plan.crossings)?;
        // Map publish performs its own complete preflight. No Foot mutation
        // has occurred, so rejection leaves both previous frontiers intact.
        let publication=self.map.publish(batch)?;
        let cell_changes=publication.cells.len();
        let halo_writes=publication.cells.iter().map(|c|c.halo_writes).sum();
        self.store=plan.next;
        self.retired.extend(plan.retired);
        Ok(FootPublication{tick:frame.tick,changes:plan.changes,crossings:plan.crossings,cell_changes,halo_writes,cell_publications:publication.cells})
    }

    pub fn verify(&self,frame:&NativeMapFrame,observation:&NativeFootFrame)->Result<(),String>{
        self.map.verify_observation(frame)?;
        let rows=project(observation,frame,&self.map)?;
        if rows.len()!=self.store.index.len() ||
            self.store.regions.iter().map(BTreeMap::len).sum::<usize>()+self.store.global.len()!=rows.len()
            || rows.iter().any(|(&id,row)|self.store.get(id).is_none_or(|found|&found.row!=row))
        {return Err("Foot residency or membership differs from native observation".into());}
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vera20k_core::{
        map::entities::EntityCategory, rules::locomotor_type::LocomotorKind,
        sim::{entity_store::HotRow, intern::InternedId},
    };

    fn row(id:u64,place:Residence,cell:(u16,u16))->FootRecord{
        FootRecord{state:NativeFootState{id,numeric_id:id as i32,house:InternedId::from_index(0),
            type_ref:InternedId::from_index(1),category:EntityCategory::Infantry,active_locomotor:Some(LocomotorKind::Walk),
            cell,world:(i32::from(cell.0)*256,i32::from(cell.1)*256,0),stored_level:0,exact_z:None,
            subcell_bits:(0,0),live:place!=Residence::Suspended,limbo:place==Residence::Suspended,on_bridge:false,
            layer:MovementLayer::Ground,logic:true,display_entries:1,occupation_enabled:true,pending_delete:false,
            tube:None,nav:None,hot:HotRow::default(),motion_state:String::new()},
            residence:place,memberships:Vec::new(),air_slots:Vec::new()}
    }
    fn prep(store:&FootStore,rows:Vec<FootRecord>)->FootPlan{
        let present=rows.iter().map(|r|r.state.id).collect();
        prepare(store,&BTreeSet::new(),&present,rows.into_iter().map(|r|(r.state.id,r)).collect()).unwrap()
    }
    #[test]
    fn direct_diagonal_and_long_jump_transfer_without_gate(){
        let boot=prep(&FootStore::empty(16),vec![row(1,Residence::Region(0),(1,1)),row(2,Residence::Region(15),(20,20))]);
        let next=prep(&boot.next,vec![row(1,Residence::Region(15),(20,20)),row(2,Residence::Region(0),(2,2))]);
        assert_eq!(next.crossings,vec![1,2]);
        assert_eq!(next.next.get(1).unwrap().route_epoch,1);
        assert_eq!(next.next.get(1).unwrap().revision,1);
        assert!(!next.next.regions[0].contains_key(&1));
        assert!(next.next.regions[15].contains_key(&1));
        // Previous snapshot still intact until commit.
        assert!(boot.next.regions[0].contains_key(&1));
    }
    #[test]
    fn suspended_and_outside_are_not_crossings_or_deletions(){
        let boot=prep(&FootStore::empty(2),vec![row(7,Residence::Region(0),(1,1))]);
        let hidden=prep(&boot.next,vec![row(7,Residence::Suspended,(1,1))]);
        assert!(hidden.crossings.is_empty() && hidden.retired.is_empty());
        let outside=prep(&hidden.next,vec![row(7,Residence::Outside,(500,500))]);
        assert!(outside.crossings.is_empty() && outside.next.global.contains_key(&7));
        let returned=prep(&outside.next,vec![row(7,Residence::Region(1),(10,10))]);
        assert_eq!(returned.next.get(7).unwrap().route_epoch,3);
        assert!(returned.crossings.is_empty());
    }
    #[test]
    fn stale_identity_and_retired_id_are_fail_closed(){
        let boot=prep(&FootStore::empty(2),vec![row(1,Residence::Region(0),(1,1))]);
        let mut changed=row(1,Residence::Region(1),(9,9));changed.state.numeric_id=22;
        assert!(prepare(&boot.next,&BTreeSet::new(),&BTreeSet::from([1]),BTreeMap::from([(1,changed)])).is_err());
        let removed=prep(&boot.next,vec![]);
        assert_eq!(removed.retired,vec![1]);
        assert!(prepare(&removed.next,&BTreeSet::from([1]),&BTreeSet::from([1]),BTreeMap::from([(1,row(1,Residence::Region(1),(9,9)))])).is_err());
        assert_eq!(boot.next.get(1).unwrap().route_epoch,0);
    }
    #[test]
    fn map_and_foot_frontier_are_atomic_and_foreign_owner_ticket_is_fenced(){
        use vera20k_core::{map::{map_file::MapCell,resolved_terrain::ResolvedTerrainGrid,
            rmg::{RmgOptions,emit::empty_map_file}},sim::world::Simulation};
        use crate::world_ownership::CellRect;
        let mut authored=empty_map_file(&RmgOptions::default(),4,4);
        authored.cells=(0..8).flat_map(|y|(0..8).map(move|x|MapCell{
            rx:x,ry:y,tile_index:0,sub_tile:0,z:0,legacy_ice_byte:0})).collect();
        let mut sim=Simulation::with_seed(9);
        sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::build(&authored,None,None,None,None,false,0));
        sim.intern("FOOT_TEST_HOUSE");
        sim.intern("FOOT_TEST_TYPE");
        let mut frame=sim.federation_capture_native_map().unwrap();
        let layout=WorldOwnership::new(CellRect{x0:0,y0:0,x1:i32::from(frame.width),y1:i32::from(frame.height)},2,2).unwrap();
        let mut observed=NativeFootFrame{tick:0,actors:vec![(1,EntityCategory::Infantry)],
            states:vec![row(1,Residence::Region(0),(3,3)).state]};
        let mut part=NativeFootPartition::bootstrap(layout,1,&frame,&observed).unwrap();
        let ticket=part.turn_ticket(1,0).unwrap();
        let halo=part.read_for_turn(ticket,(4,4)).unwrap().1;
        let remote=part.read_for_turn(ticket,(6,6)).unwrap().1;
        assert_eq!(halo.route,ReadRoute::Halo);
        assert_eq!(remote.route,ReadRoute::Remote);
        assert!(part.read_for_turn(ticket,(-1,-1)).is_err());
        assert!(part.validate_turn_reads(ticket,&[halo,remote]).is_ok());
        let mut wrong=remote;wrong.revision+=1;
        assert!(part.validate_turn_reads(ticket,&[wrong]).is_err());
        frame.tick=1;observed.tick=1;
        // Retained cell stays on the old owner; physical sub-cell position
        // has entered the diagonal owner before all object-list links change.
        let mut moved=row(1,Residence::Region(3),(4,4)).state;
        moved.cell=(3,3);
        moved.subcell_bits=(256*65536,256*65536);
        assert_eq!(moved.physical_anchor(),Some((4,4)));
        observed.states[0]=moved;
        frame.cells.iter_mut().find(|c|c.coord()==(4,4)).unwrap().raw_ground.0=4;
        assert!(part.publish(&frame,&observed,|ids|{assert_eq!(ids,&[1]);Err("injected custody refusal".into())}).is_err());
        assert_eq!(part.frontier(),0);
        assert_eq!(part.map().owned_at((4,4)).unwrap().1.value.raw_ground.0,0);
        assert!(part.validate_turn_reads(ticket,&[halo]).is_ok());
        let committed=part.publish(&frame,&observed,|ids|{assert_eq!(ids,&[1]);Ok(())}).unwrap();
        assert_eq!((committed.crossings.len(),committed.cell_changes,committed.halo_writes),(1,1,3));
        part.verify(&frame,&observed).unwrap();
        assert!(part.validate_turn_reads(ticket,&[]).is_err());
        assert!(part.turn_ticket(1,0).is_err());
        let new_ticket=part.turn_ticket(1,3).unwrap();
        assert_eq!((new_ticket.frontier,new_ticket.route_epoch),(1,1));
    }

    #[test]
    fn local_motion_updates_revision_not_route_epoch(){
        let boot=prep(&FootStore::empty(2),vec![row(1,Residence::Region(0),(1,1))]);
        let next=prep(&boot.next,vec![row(1,Residence::Region(0),(1,2))]);
        assert!(next.changes.is_empty());
        assert_eq!((next.next.get(1).unwrap().revision,next.next.get(1).unwrap().route_epoch),(1,0));
        let unchanged=prep(&next.next,vec![row(1,Residence::Region(0),(1,2))]);
        assert_eq!(unchanged.next.get(1).unwrap().revision,1);
    }
}
