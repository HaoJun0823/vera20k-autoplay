// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12G.3: exclusive execution cohorts for a bounded native movement fixture.
//! Cell ownership does not change: when regions may interact, their native
//! actors must be co-resident on a deterministic leader before execution.
//! We never install dangling foreign Cell-list pointers or overwrite a
//! neighbour's raw byte after the fact. A failed *executed* frame is terminal.
//! Full Cell snapshots below are correctness oracles, not the production fast
//! path. There is no general AI/combat/House/global scheduler yet.

use std::{collections::{BTreeMap,BTreeSet},sync::Arc};
use vera20k_core::{
    rules::ruleset::RuleSet,
    sim::{command::{Command,CommandEnvelope},movement::locomotor::MovementLayer,
        world::{Simulation,FrameEffects,native_foot::NativeFootFrame,
            native_map::{NativeMapCell,NativeMapFrame,NativeOccupancyJournal,NativeNavigationInput}}},
};
use crate::native_map_partition::{NativeMapPartition,MapBatch,CellPatch,Publication};

type Coord=(u16,u16);

/// Possible *dynamic* Cell dependencies, supplied before any worker runs.
/// Terrain/path/zone values are verified read-only global inputs for this
/// fixture. Unknown dynamic reach conservatively joins every region.
#[derive(Debug)]
pub enum DynamicReach {
    Cells(Vec<Coord>),
    /// A conservative region-level envelope, not a per-Cell list.
    Owners(Vec<u16>),
    Unknown,
}

#[derive(Debug,Clone)]
pub struct CohortPlan {
    identity:Arc<()>,
    frontier:u64,
    globals_revision:u64,
    leaders:Vec<u16>,
}

impl CohortPlan {
    pub fn leader(&self,owner:u16)->Option<u16>{self.leaders.get(usize::from(owner)).copied()}
    pub fn cohort_count(&self)->usize{self.leaders.iter().copied().collect::<BTreeSet<_>>().len()}
}

fn root(parent:&[u16],mut x:u16)->u16{
    while parent[usize::from(x)]!=x{x=parent[usize::from(x)];}
    x
}

fn join(parent:&mut [u16],a:u16,b:u16){
    let (a,b)=(root(parent,a),root(parent,b));
    if a!=b {parent[usize::from(a.max(b))]=a.min(b);}
}

fn static_equal(a:&NativeMapCell,b:&NativeMapCell)->bool{
    // The static certificate covers real native terrain, reduced PathGrid
    // rows, all native nonbridge zones, overlay, smudge, retained bridge
    // flags, tube index, hidden/air and base reservations. Only raw/list are
    // allowed to vary in the movement fixture.
    let mut v=a.clone();
    v.raw_ground=b.raw_ground;
    v.raw_deck=b.raw_deck;
    v.occupants=b.occupants.clone();
    &v==b
}

fn dynamic_equal(a:&NativeMapCell,b:&NativeMapCell)->bool {
    a.raw_ground==b.raw_ground && a.raw_deck==b.raw_deck && a.occupants==b.occupants
}

fn empty(cell:&NativeMapCell)->bool{
    cell.raw_ground==(0,None) && cell.raw_deck==(0,None) && cell.occupants.is_empty()
}

fn unsupported(cell:&NativeMapCell)->bool {
    cell.hidden_count!=0 || cell.air_slot.is_some() || cell.base_reservation_mask!=0
        || cell.occupants.iter().any(|o|o.building || o.layer!=MovementLayer::Ground)
}

/// Ticket is tied to one coordinator/frontier and one actual native actor
/// inventory. No new objects or retirements are permitted in this fixture.
pub struct CohortTicket {
    turn:Arc<()>,
    plan:CohortPlan,
    session:u64,
    actors:BTreeMap<u64,(u16,i32)>,
    navigation:BTreeMap<u16,NativeNavigationInput>,
    world_hashes:BTreeMap<u16,u64>,
    worker_dummy:BTreeMap<u16,[u64;8]>,
}

/// Constructed only by running the native worker wrapper; not accepted from
/// a client or a fabricated after-the-fact movement DTO.
pub struct CohortReport {
    turn:Arc<()>,
    owner:u16,
    session:u64,
    map:NativeMapFrame,
    feet:NativeFootFrame,
    journal:NativeOccupancyJournal,
    dummy:[u64;8],
}

impl CohortReport {
    pub fn owner(&self)->u16{self.owner}
    pub fn feet(&self)->&NativeFootFrame{&self.feet}
    pub fn observed_writes(&self)->usize{self.journal.access.writes.len()}
}

/// Serial/parallel callers can use the exact same ticket and this same native
/// worker entry. Each Simulation remains independently owned by its OS worker.
/// The coordinator receives reports only at the frame barrier.
pub fn advance_worker(ticket:&CohortTicket,sim:&mut Simulation,rules:&RuleSet,
    commands:&[CommandEnvelope],tick_ms:u32)->Result<CohortReport,String>
{
    let receipt=sim.federation_numeric_receipt()?;
    let lane=receipt.grant.lane;
    if receipt.grant.session!=ticket.session || sim.session().tick()!=ticket.plan.frontier
        || ticket.plan.leader(lane).is_none(){
        return Err("native cohort worker is not at issued session/frontier".into());
    }
    if ticket.world_hashes.get(&lane)!=Some(&sim.state_hash())
        || ticket.worker_dummy.get(&lane)!=Some(&sim.effective_shared_cell_dummy().state_words()){
        return Err("native worker changed after cohort admission".into());
    }
    let navigation=ticket.navigation.get(&lane).ok_or("missing native navigation lease")?;
    if !navigation.unchanged(&sim.federation_native_navigation_input()?){
        return Err("worker native navigation changed after ticket admission".into());
    }
    let expected:BTreeSet<_>=ticket.actors.iter().filter_map(|(&id,&(owner,_))|(owner==lane).then_some(id)).collect();
    let actual=sim.federation_capture_native_foot()?;
    if actual.actors.iter().map(|&(id,_)|id).collect::<BTreeSet<_>>()!=expected{
        return Err("native cohort residency changed after admission".into());
    }
    // Only the fixture's ordinary Move commands are accepted. No late
    // implicit worker selection, gameplay filtering or fallback command.
    for cmd in commands{
        match &cmd.payload{
            Command::Move{entity_id,..} if expected.contains(entity_id)=>{},
            _=>return Err("unrouted or non-movement command in native cohort fixture".into()),
        }
    }
    let (_,journal)=sim.federation_advance_occupancy_audited_frame(commands,rules,tick_ms,
        &mut FrameEffects::default())?;
    if !navigation.unchanged(&sim.federation_native_navigation_input()?){
        return Err("native navigation was mutated during static-map turn".into());
    }
    if sim.federation_identity_inventory()?.values().any(|&kind|kind!="EntityStore"){
        return Err("native worker created unsupported registry object".into());
    }
    let map=sim.federation_capture_native_map()?;
    let feet=sim.federation_capture_native_foot()?;
    let dummy=sim.effective_shared_cell_dummy().state_words();
    Ok(CohortReport{turn:ticket.turn.clone(),owner:lane,session:receipt.grant.session,map,feet,journal,dummy})
}

/// Owns the only committed map frontier. A native frame cannot be rewound
/// just because its audit failed: stop the experiment rather than retrying
/// advanced worlds or exposing a partly published map.
pub struct NativeCohortCoordinator {
    map:NativeMapPartition,
    identity:Arc<()>,
    in_flight:bool,
    poisoned:bool,
    identities:Option<BTreeMap<u64,i32>>,
    dummy:Option<[u64;8]>,
    static_navigation:Option<NativeNavigationInput>,
}

impl NativeCohortCoordinator {
    pub fn new(map:NativeMapPartition)->Self{
        Self{map,identity:Arc::new(()),in_flight:false,poisoned:false,identities:None,dummy:None,static_navigation:None}
    }
    pub fn map(&self)->&NativeMapPartition{&self.map}
    pub fn poisoned(&self)->bool{self.poisoned}
    /// Explicit failure from a worker/channel after admission.
    pub fn abort(&mut self){self.in_flight=false;self.poisoned=true;}

    /// Union every region whose dynamic Cells may be accessed by another.
    /// This is conservative by design. A chain joins transitively and the
    /// minimum original owner is the canonical execution leader.
    pub fn plan(&self,reach:&[DynamicReach])->Result<CohortPlan,String>{
        if self.poisoned || self.in_flight || reach.len()!=self.map.regions().len(){
            return Err("cannot plan native cohort at this frontier".into());
        }
        let n=u16::try_from(reach.len()).map_err(|_|"too many native owners")?;
        let mut parent:Vec<_>=(0..n).collect();
        for (owner,intent) in reach.iter().enumerate(){
            let owner=owner as u16;
            match intent {
                DynamicReach::Unknown=>for other in 0..n{join(&mut parent,owner,other);},
                DynamicReach::Cells(cells)=>for &coord in cells{
                    let (remote,_)=self.map.owned_at(coord).ok_or("cohort intent names unallocated Cell")?;
                    join(&mut parent,owner,remote);
                },
                DynamicReach::Owners(owners)=>for &remote in owners{
                    if remote>=n{return Err("cohort intent names unknown region".into());}
                    join(&mut parent,owner,remote);
                },
            }
        }
        let leaders=(0..n).map(|owner|root(&parent,owner)).collect();
        Ok(CohortPlan{identity:self.identity.clone(),frontier:self.map.frontier(),
            globals_revision:self.map.globals_revision(),leaders})
    }

    /// Heuristic PRE-selection for the unarmed flat Drive/Walk fixture.
    /// Include physical and retained Cell, current native NavCom and every
    /// new Move destination. Padding covers nearby interaction candidates.
    /// This is NOT a proof of path reach (native paths can detour arbitrarily);
    /// unexpected native read/write scope is still rejected, never replayed.
    /// Unknown locomotor/object targets conservatively coalesce all owners.
    pub fn plan_ground_fixture(&self,workers:&[&Simulation],commands:&[CommandEnvelope],guard:u16)
        ->Result<CohortPlan,String>
    {
        use vera20k_core::{rules::locomotor_type::LocomotorKind,sim::components::NavTargetRef};
        use crate::world_ownership::CellRect;
        if workers.len()!=self.map.regions().len() || guard>32{
            return Err("invalid ground fixture planning inputs".into());
        }
        let mut goals=BTreeMap::<u64,Vec<Coord>>::new();
        let mut unknown=false;
        for command in commands{
            match &command.payload{
                Command::Move{entity_id,target_rx,target_ry}=>{
                    goals.entry(*entity_id).or_default().push((*target_rx,*target_ry));
                }
                _=>unknown=true,
            }
        }
        let mut reach:Vec<BTreeSet<u16>>=(0..workers.len()).map(|_|BTreeSet::new()).collect();
        let mut lanes=BTreeSet::new();
        let mut seen=BTreeSet::new();
        for sim in workers{
            let lane=sim.federation_numeric_receipt()?.grant.lane;
            if usize::from(lane)>=workers.len() || !lanes.insert(lane)
                || sim.session().tick()!=self.map.frontier(){
                return Err("ground fixture planner requires all current native workers".into());
            }
            let frame=sim.federation_capture_native_foot()?;
            unknown|=frame.actors.len()!=frame.states.len();
            for actor in frame.states{
                if !seen.insert(actor.id){return Err("duplicate native actor in reach planner".into());}
                let Some(coord)=actor.physical_anchor() else{unknown=true;continue;};
                let Some((owner,_))=self.map.owned_at(coord) else{unknown=true;continue;};
                if actor.limbo || !actor.live || actor.tube.is_some() || actor.on_bridge
                    || actor.layer!=MovementLayer::Ground
                    || !matches!(actor.active_locomotor,Some(LocomotorKind::Drive|LocomotorKind::Walk)){
                    unknown=true;
                }
                let mut points=vec![coord,actor.cell];
                match actor.nav{
                    Some(NavTargetRef::Cell{rx,ry})=>points.push((rx,ry)),
                    Some(NavTargetRef::Object{..})=>unknown=true,
                    None=>{},
                }
                points.extend(goals.remove(&actor.id).unwrap_or_default());
                if points.iter().any(|p|self.map.owned_at(*p).is_none()){unknown=true;continue;}
                let g=i32::from(guard);
                let rect=CellRect{
                    x0:i32::from(points.iter().map(|p|p.0).min().unwrap())-g,
                    y0:i32::from(points.iter().map(|p|p.1).min().unwrap())-g,
                    x1:i32::from(points.iter().map(|p|p.0).max().unwrap())+g+1,
                    y1:i32::from(points.iter().map(|p|p.1).max().unwrap())+g+1,
                };
                // Geographic residency determines the *desired* cohort.
                // The actual actor may still reside on a different worker;
                // admission requires the caller to perform that handoff.
                for region in self.map.regions(){
                    if rect.intersection(region.rect()).is_some(){
                        reach[usize::from(owner)].insert(region.owner());
                    }
                }
            }
        }
        unknown|=!goals.is_empty();
        let intents:Vec<_>=reach.into_iter().map(|owners|if unknown{DynamicReach::Unknown}
            else{DynamicReach::Owners(owners.into_iter().collect())}).collect();
        self.plan(&intents)
    }

    fn validate_plan(&self,plan:&CohortPlan)->Result<(),String>{
        if !Arc::ptr_eq(&self.identity,&plan.identity) || self.poisoned
            || plan.frontier!=self.map.frontier() || plan.globals_revision!=self.map.globals_revision(){
            return Err("stale/foreign native cohort plan".into());
        }
        Ok(())
    }

    fn static_certificate(&self,frame:&NativeMapFrame)->Result<(),String>{
        self.map.validate_observation(frame)?;
        if &frame.globals!=self.map.globals() || !frame.globals.fringe.is_empty()
            || !frame.globals.tubes.is_empty(){
            return Err("cohort requires common unchanged native global map inputs".into());
        }
        for cell in &frame.cells{
            let (_,prior)=self.map.owned_at(cell.coord()).ok_or("native cohort unknown Cell")?;
            if unsupported(cell) || unsupported(&prior.value) || !static_equal(cell,&prior.value){
                return Err(format!("native cohort static map changed at {:?}",cell.coord()));
            }
        }
        Ok(())
    }

    fn actor_inventory(&self,plan:&CohortPlan,owner:u16,feet:&NativeFootFrame)
        ->Result<BTreeMap<u64,(u16,i32)>,String>
    {
        let mut rows=BTreeMap::new();
        let mut numeric=BTreeSet::new();
        if feet.actors.len()!=feet.states.len(){
            return Err("native cohort fixture cannot omit a non-Foot actor".into());
        }
        for (actor,state) in feet.actors.iter().zip(&feet.states){
            if actor.0!=state.id || actor.1!=state.category || !state.category.is_foot()
                || state.pending_delete || !state.live || state.limbo || !state.logic
                || state.display_entries!=1 || state.layer!=MovementLayer::Ground
                || state.on_bridge || state.tube.is_some()
            {return Err("unsupported native cohort actor".into());}
            let coord=state.physical_anchor().ok_or("Foot left native map")?;
            let (home,_)=self.map.owned_at(coord).ok_or("Foot has no Cell owner")?;
            if plan.leader(home)!=Some(owner) || rows.insert(state.id,(owner,state.numeric_id)).is_some()
                || state.numeric_id<=0 || !numeric.insert(state.numeric_id){
                return Err("Foot escaped cohort or has duplicate identity".into());
            }
        }
        Ok(rows)
    }

    fn verify_cell_references(frame:&NativeMapFrame,actors:&BTreeMap<u64,(u16,i32)>)->Result<(),String>{
        if frame.cells.iter().flat_map(|c|&c.occupants).any(|o|!actors.contains_key(&o.stable_id)){
            return Err("foreign Cell list would require a dangling native actor".into());
        }
        Ok(())
    }

    /// Caller has already co-located the actual native rows according to the
    /// plan (before any frame advances). Verify the *real* installed map
    /// inputs and residency. The full-plane check is a fixture oracle, not a
    /// per-frame production design. Static terrain/path/zone may be read
    /// anywhere in the shared geometry; foreign dynamic lists never fabricated.
    pub fn admit(&mut self,plan:CohortPlan,workers:&[&Simulation])->Result<CohortTicket,String>{
        self.validate_plan(&plan)?;
        if self.in_flight || workers.len()!=plan.leaders.len(){
            return Err("missing native cohort workers".into());
        }
        let mut lanes=BTreeSet::new();
        let mut actors=BTreeMap::new();
        let mut numbers=BTreeSet::new();
        let mut session=None;
        let mut navigation=BTreeMap::<u16,NativeNavigationInput>::new();
        let mut world_hashes=BTreeMap::new();
        let mut worker_dummy=BTreeMap::new();
        let mut dummy=self.dummy;
        for sim in workers{
            let receipt=sim.federation_numeric_receipt()?;
            let owner=receipt.grant.lane;
            if plan.leader(owner).is_none() || !lanes.insert(owner)
                || session.is_some_and(|s|s!=receipt.grant.session)
                || sim.session().tick()!=plan.frontier
                || sim.federation_identity_inventory()?.values().any(|&kind|kind!="EntityStore"){
                return Err("native cohort worker session, clock or registry mismatch".into());
            }
            session=Some(receipt.grant.session);
            let input=sim.federation_native_navigation_input()?;
            if self.static_navigation.as_ref().is_some_and(|prior|!input.same_navigation(prior))
                || navigation.values().next().is_some_and(|prior|!input.same_navigation(prior)){
                return Err("worker native PathGrid or Zone hierarchy differs".into());
            }
            navigation.insert(owner,input);
            world_hashes.insert(owner,sim.state_hash());
            let observed=sim.effective_shared_cell_dummy().state_words();
            worker_dummy.insert(owner,observed);
            if plan.leader(owner)==Some(owner){
                if dummy.is_some_and(|old|old!=observed){
                    return Err("active native cohort has stale global Dummy".into());
                }
                dummy=Some(observed);
            }
            let frame=sim.federation_capture_native_map()?;
            let feet=sim.federation_capture_native_foot()?;
            self.static_certificate(&frame)?;
            let local=self.actor_inventory(&plan,owner,&feet)?;
            Self::verify_cell_references(&frame,&local)?;
            for cell in &frame.cells{
                let (home,prior)=self.map.owned_at(cell.coord()).unwrap();
                if plan.leader(home)==Some(owner){
                    if !dynamic_equal(cell,&prior.value){return Err("native cohort input not materialized".into());}
                }else if !empty(cell){return Err("foreign dynamic Cell in worker before turn".into());}
            }
            for (id,row) in local{
                if !numbers.insert(row.1) || actors.insert(id,row).is_some(){
                    return Err("duplicate native actor across cohort workers".into());
                }
            }
        }
        let session=session.ok_or("empty native cohort")?;
        let identities:BTreeMap<_,_>=actors.iter().map(|(&id,&(_,numeric))|(id,numeric)).collect();
        if self.identities.as_ref().is_some_and(|old|old!=&identities){
            return Err("native cohort identity inventory changed between frontiers".into());
        }
        self.identities=Some(identities);
        if self.static_navigation.is_none(){self.static_navigation=navigation.values().next().cloned();}
        self.dummy=dummy;
        self.in_flight=true;
        Ok(CohortTicket{turn:Arc::new(()),plan,session,actors,navigation,world_hashes,worker_dummy})
    }

    /// All frames have already run. Validate every receipt before touching
    /// the committed map. A leader may change a follower's canonical Cell
    /// only within the pre-issued exclusive cohort. Other groups' cells
    /// must remain empty locally; no cross-group writes or incomplete reads.
    /// A whole-map group uses its one authoritative native execution, so
    /// an unbounded read/Dummy lookup cannot observe a rival active world.
    pub fn commit(&mut self,ticket:CohortTicket,reports:Vec<CohortReport>)->Result<Publication,String>{
        let result=self.prepare(&ticket,reports).and_then(|(batch,dummy)|{
            let publication=self.map.publish(batch)?;
            self.dummy=dummy;
            Ok(publication)
        });
        self.in_flight=false;
        if result.is_err(){self.poisoned=true;}
        result
    }

    fn prepare(&self,ticket:&CohortTicket,reports:Vec<CohortReport>)->Result<(MapBatch,Option<[u64;8]>),String>{
        self.validate_plan(&ticket.plan)?;
        if !self.in_flight || reports.len()!=ticket.plan.leaders.len(){
            return Err("native cohort receipts missing".into());
        }
        let next=ticket.plan.frontier.checked_add(1).ok_or("native cohort clock overflow")?;
        let whole=ticket.plan.cohort_count()==1;
        let mut lanes=BTreeSet::new();
        let mut actors=BTreeMap::new();
        let mut numbers=BTreeSet::new();
        let mut patches=Vec::new();
        let mut dummy=self.dummy;
        for report in reports{
            let CohortReport{turn,owner,session,map,feet,journal,dummy:after_dummy}=report;
            if !Arc::ptr_eq(&turn,&ticket.turn) || session!=ticket.session || ticket.plan.leader(owner).is_none()
                || !lanes.insert(owner) || map.tick!=next || feet.tick!=next{
                return Err("stale, duplicate or wrong native cohort receipt".into());
            }
            self.static_certificate(&map)?;
            let local=self.actor_inventory(&ticket.plan,owner,&feet)?;
            Self::verify_cell_references(&map,&local)?;
            if journal.access.blocker_pairs.iter().any(|(a,b)|!local.contains_key(a)||!local.contains_key(b)){
                return Err("native blocker receipt references foreign actor".into());
            }
            for (id,row) in local{
                if !numbers.insert(row.1) || actors.insert(id,row).is_some(){
                    return Err("duplicate native actor in committed cohort".into());
                }
            }
            let leader=ticket.plan.leader(owner)==Some(owner);
            if leader {
                if whole {dummy=Some(after_dummy);}
                else if dummy!=Some(after_dummy){return Err("global Dummy changed in parallel cohort".into());}
            }
            if leader && !whole && (journal.access.incomplete || journal.access.dummy){
                return Err("unknown dynamic native read requires whole-map/cohort execution".into());
            }
            let leased=|coord:Coord|self.map.owned_at(coord).is_some_and(|(home,_)|ticket.plan.leader(home)==Some(owner));
            if journal.access.writes.iter().copied().any(|coord|!leased(coord))
                || (leader && !whole && journal.access.reads.iter().copied().any(|coord|!leased(coord))){
                return Err("native access escaped pre-issued exclusive cohort".into());
            }
            let mut actual_writes=BTreeMap::new();
            for value in journal.writes{
                if !journal.access.writes.contains(&value.coord) || actual_writes.insert(value.coord,value).is_some(){
                    return Err("duplicate or unjournaled native Cell write".into());
                }
            }
            if actual_writes.len()!=journal.access.writes.len(){
                return Err("missing native occupancy result".into());
            }
            for cell in map.cells{
                let coord=cell.coord();
                let (home,prior)=self.map.owned_at(coord).unwrap();
                if let Some(write)=actual_writes.remove(&coord){
                    if write.raw_ground!=cell.raw_ground || write.raw_deck!=cell.raw_deck
                        || write.occupants!=cell.occupants {
                        return Err("native journal disagrees with actual after-frame Cell".into());
                    }
                }
                if ticket.plan.leader(home)!=Some(owner){
                    if !empty(&cell){return Err("worker published foreign dynamic occupancy".into());}
                    continue;
                }
                if !dynamic_equal(&cell,&prior.value){
                    if !journal.access.writes.contains(&coord){
                        return Err("actual native mutation missing from journal".into());
                    }
                    patches.push(CellPatch{owner:home,expected_revision:prior.revision,next:cell});
                }
            }
            if !actual_writes.is_empty(){return Err("native journal contains nonallocated Cell".into());}
        }
        if actors!=ticket.actors{return Err("native cohort unexpectedly created, removed or reassigned an actor".into());}
        patches.sort_by_key(|p|p.next.storage_index);
        Ok((MapBatch{from:ticket.plan.frontier,to:next,
            expected_globals_revision:ticket.plan.globals_revision,globals:None,patches},dummy))
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::world_ownership::{CellRect,WorldOwnership};
    use vera20k_core::sim::world::native_residency::native_worker_tests::{bootstrap_at,receiver,move_foot};

    fn coordinator(a:&Simulation,cols:u16,rows:u16)->NativeCohortCoordinator{
        let frame=a.federation_capture_native_map().unwrap();
        let layout=WorldOwnership::new(CellRect{x0:0,y0:0,x1:i32::from(frame.width),y1:i32::from(frame.height)},cols,rows).unwrap();
        NativeCohortCoordinator::new(NativeMapPartition::bootstrap(layout,2,&frame).unwrap())
    }

    #[test]
    fn cohort_planner_deterministically_joins_transitive_seams_and_preserves_other_workers(){
        let (sim,_,_,_,_,_)=bootstrap_at((14,8),(18,8));
        let c=coordinator(&sim,2,2);
        let plan=c.plan(&[
            DynamicReach::Cells(vec![(17,8)]),
            DynamicReach::Cells(vec![]),
            DynamicReach::Cells(vec![(17,8)]),
            DynamicReach::Cells(vec![]),
        ]).unwrap();
        assert_eq!(plan.leaders,vec![0,0,0,3]);
        assert_eq!(plan.cohort_count(),2);
        let whole=c.plan(&[DynamicReach::Cells(vec![]),DynamicReach::Unknown,
            DynamicReach::Cells(vec![]),DynamicReach::Cells(vec![])]).unwrap();
        assert_eq!(whole.leaders,vec![0,0,0,0]);
        assert!(c.plan(&[DynamicReach::Unknown]).is_err());
        assert!(c.plan(&[DynamicReach::Cells(vec![(65535,0)]),
            DynamicReach::Cells(vec![]),DynamicReach::Cells(vec![]),DynamicReach::Cells(vec![])]).is_err());
    }

    #[test]
    fn native_fixture_ground_planner_separates_local_routes_before_merging_crossing(){
        let (mut a,rules,house,left,right,boot)=bootstrap_at((6,8),(26,24));
        let c=coordinator(&a,2,1);
        let mut b=receiver(&a,&rules,boot);
        move_foot(&mut a,&mut b,right).unwrap();
        let local=[
            CommandEnvelope::new(house,1,Command::Move{entity_id:left,target_rx:9,target_ry:8}),
            CommandEnvelope::new(house,1,Command::Move{entity_id:right,target_rx:29,target_ry:24}),
        ];
        assert_eq!(c.plan_ground_fixture(&[&a,&b],&local,2).unwrap().leaders,vec![0,1]);
        let cross=[
            CommandEnvelope::new(house,1,Command::Move{entity_id:left,target_rx:26,target_ry:24}),
        ];
        assert_eq!(c.plan_ground_fixture(&[&a,&b],&cross,2).unwrap().leaders,vec![0,0]);
    }

    fn all_reach()->[DynamicReach;2]{
        [DynamicReach::Cells(vec![(16,8)]),DynamicReach::Cells(vec![(15,8)])]
    }

    #[derive(Debug,PartialEq,Eq)]
    struct Observation{
        feet:Vec<vera20k_core::sim::world::native_foot::NativeFootState>,
        cells:Vec<vera20k_core::sim::world::native_map::NativeOccupancyValue>,
    }
    fn occupation(frame:&NativeMapFrame)->Vec<vera20k_core::sim::world::native_map::NativeOccupancyValue>{
        frame.cells.iter().filter(|c|!empty(c)).map(|c|
            vera20k_core::sim::world::native_map::NativeOccupancyValue{
                coord:c.coord(),raw_ground:c.raw_ground,raw_deck:c.raw_deck,occupants:c.occupants.clone()
            }).collect()
    }

    /// The two workers really own distinct native worlds before the seam
    /// cohort is admitted. At-risk actors must join native ordered lists on
    /// leader 0 (no foreign ghosts). Two opposed ordinary move orders enter
    /// original pathing and collision, then both worlds reach the barrier.
    fn opposed(parallel:bool)->Vec<Observation>{
        use std::sync::{Mutex,mpsc};
        let (mut a,rules,house,left,right,boot)=bootstrap_at((14,8),(18,8));
        let mut coordinator=coordinator(&a,2,1);
        let mut b=receiver(&a,&rules,boot);
        move_foot(&mut a,&mut b,right).unwrap();
        // A tagged seam intent cannot be admitted while its actor is still
        // on another worker. Rejection happens before native execution.
        let crossing_commands=[
            CommandEnvelope::new(house,1,Command::Move{entity_id:left,target_rx:18,target_ry:8}),
            CommandEnvelope::new(house,1,Command::Move{entity_id:right,target_rx:14,target_ry:8}),
        ];
        let plan=coordinator.plan_ground_fixture(&[&a,&b],&crossing_commands,2).unwrap();
        assert_eq!(plan.leaders,vec![0,0]);
        assert!(coordinator.admit(plan.clone(),&[&a,&b]).is_err());
        assert_eq!(a.session().tick(),0);
        assert_eq!(b.session().tick(),0);
        move_foot(&mut b,&mut a,right).unwrap();
        assert!(b.entities().get(right).is_none());
        assert!(a.entities().get(right).is_some());
        let a=Mutex::new(a);
        let b=Mutex::new(b);
        let mut history=Vec::new();
        let mut contacts=BTreeSet::new();
        let mut written=0usize;
        std::thread::scope(|scope|{
            let (txa,rxa)=mpsc::channel::<(Arc<CohortTicket>,Vec<CommandEnvelope>)>();
            let (txb,rxb)=mpsc::channel::<(Arc<CohortTicket>,Vec<CommandEnvelope>)>();
            let (outa,ina)=mpsc::channel();
            let (outb,inb)=mpsc::channel();
            let (aw,bw)=(&a,&b);
            let rr=&rules;
            scope.spawn(move||while let Ok((ticket,commands))=rxa.recv(){
                let report=advance_worker(&ticket,&mut aw.lock().unwrap(),rr,&commands,33);
                drop(ticket);
                assert!(outa.send(report).is_ok());
            });
            scope.spawn(move||while let Ok((ticket,commands))=rxb.recv(){
                let report=advance_worker(&ticket,&mut bw.lock().unwrap(),rr,&commands,33);
                drop(ticket);
                assert!(outb.send(report).is_ok());
            });
            for tick in 1..=180{
                let plan=coordinator.plan(&all_reach()).unwrap();
                let ticket={
                    let (a,b)=(a.lock().unwrap(),b.lock().unwrap());
                    Arc::new(coordinator.admit(plan,&[&*a,&*b]).unwrap())
                };
                let ca=match tick{
                    1=>vec![CommandEnvelope::new(house,1,Command::Move{entity_id:left,target_rx:18,target_ry:8}),
                        CommandEnvelope::new(house,1,Command::Move{entity_id:right,target_rx:14,target_ry:8})],
                    90=>vec![CommandEnvelope::new(house,90,Command::Move{entity_id:left,target_rx:16,target_ry:8}),
                        CommandEnvelope::new(house,90,Command::Move{entity_id:right,target_rx:16,target_ry:8})],
                    _=>vec![],
                };
                assert!(txa.send((ticket.clone(),ca)).is_ok());
                let ra=if parallel{
                    assert!(txb.send((ticket.clone(),vec![])).is_ok());
                    ina.recv().unwrap().unwrap()
                }else{
                    let ra=ina.recv().unwrap().unwrap();
                    assert!(txb.send((ticket.clone(),vec![])).is_ok());
                    ra
                };
                let rb=inb.recv().unwrap().unwrap();
                assert!(rb.feet().states.is_empty());
                contacts.extend(ra.journal.access.blocker_pairs.iter().copied());
                written+=ra.observed_writes();
                let mut states=ra.feet().states.clone();
                states.sort_by_key(|s|s.id);
                assert_eq!(states.len(),2);
                let ticket=Arc::try_unwrap(ticket).unwrap_or_else(|_|panic!("native ticket leaked"));
                coordinator.commit(ticket,vec![ra,rb]).unwrap();
                assert_eq!(coordinator.map().frontier(),tick);
                // The authoritative map equals the actual leader's native
                // Cell state, not a post-hoc mix of two conflicting raw bytes.
                let actual=a.lock().unwrap().federation_capture_native_map().unwrap();
                coordinator.map().verify_observation(&actual).unwrap();
                history.push(Observation{feet:states,cells:occupation(&actual)});
            }
            drop(txa);drop(txb);
        });
        assert!(written>0,"no actual native occupancy writes");
        assert!(contacts.contains(&(left,right)) || contacts.contains(&(right,left)),
            "no real native blocker examination across initial region ownership");
        assert!(history.iter().any(|frame|frame.feet.iter().any(|s|s.id==left && s.physical_anchor()!=Some((14,8)))));
        assert!(history.iter().any(|frame|frame.feet.iter().any(|s|s.id==right && s.physical_anchor()!=Some((18,8)))));
        history
    }

    #[test]
    fn native_cohort_opposed_moves_match_serial_parallel_and_single_world_control(){
        let serial=opposed(false);
        assert_eq!(serial,opposed(true),"execution dispatch order changed actual native Foot state");
        let (mut sim,rules,house,left,right,_)=bootstrap_at((14,8),(18,8));
        for (i,expected) in serial.iter().enumerate(){
            let commands=match i+1{
                1=>vec![CommandEnvelope::new(house,1,Command::Move{entity_id:left,target_rx:18,target_ry:8}),
                    CommandEnvelope::new(house,1,Command::Move{entity_id:right,target_rx:14,target_ry:8})],
                90=>vec![CommandEnvelope::new(house,90,Command::Move{entity_id:left,target_rx:16,target_ry:8}),
                    CommandEnvelope::new(house,90,Command::Move{entity_id:right,target_rx:16,target_ry:8})],
                _=>vec![],
            };
            let _=sim.advance_app_frame(&commands,&rules,33,vera20k_core::sim::world::TickLane::Ordinary,
                &mut FrameEffects::default()).expect("single native control frame");
            let actual=sim.federation_capture_native_foot().unwrap();
            assert_eq!(actual.states.len(),expected.feet.len());
            assert_eq!(occupation(&sim.federation_capture_native_map().unwrap()),expected.cells,
                "first native raw/list divergence at tick {}",i+1);
            for (a,b) in actual.states.iter().zip(&expected.feet){
                assert_eq!((a.id,a.numeric_id,a.world,a.nav),(b.id,b.numeric_id,b.world,b.nav),
                    "first native pose/route divergence at tick {}",i+1);
            }
        }
    }

    #[test]
    fn native_cohort_late_receipt_failure_poisoned_without_partial_publication(){
        for fault in 0..3 {
        let (mut a,rules,_,_,_,boot)=bootstrap_at((14,8),(18,8));
        let mut c=coordinator(&a,2,1);
        let mut b=receiver(&a,&rules,boot);
        let plan=c.plan(&all_reach()).unwrap();
        let another=coordinator(&a,2,1);
        assert!(c.admit(another.plan(&all_reach()).unwrap(),&[&a,&b]).is_err());
        let ticket=c.admit(plan,&[&a,&b]).unwrap();
        let ra=advance_worker(&ticket,&mut a,&rules,&[],33).unwrap();
        let mut rb=advance_worker(&ticket,&mut b,&rules,&[],33).unwrap();
        // Fault injection after real native advancement. A follower has no
        // writable scope; a receipt from a different ticket cannot substitute.
        match fault{
            0=>rb.map.tick+=1,
            1=>{rb.journal.access.writes.insert((14,8));},
            _=>rb.turn=Arc::new(()),
        }
        assert!(c.commit(ticket,vec![ra,rb]).is_err());
        assert_eq!(c.map().frontier(),0);
        assert!(c.poisoned());
        assert_eq!((a.session().tick(),b.session().tick()),(1,1));
        assert!(c.plan(&all_reach()).is_err());
        }
    }
}
