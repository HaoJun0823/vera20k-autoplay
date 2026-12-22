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
        world::{Simulation,FrameEffects,native_foot::{NativeFootFrame,NativeFootState},
            native_map::{NativeMapCell,NativeMapFrame,NativeOccupancyJournal,NativeNavigationInput},
            native_residency::{NativeRelationshipGraph,NativeRelationshipRow,NativeRelocationReport,NativeRelocationError}}},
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
    // Geometric plans bind the exact ordered command batch. Explicit reach
    // plans remain a low-level fixture oracle with caller-supplied scope.
    commands:Option<Vec<CommandEnvelope>>,
    // Native Foot observations are independent of lane placement. A valid
    // zero-turn relocation preserves them; a same-frontier retask does not.
    planned_feet:Option<BTreeMap<u64,NativeFootState>>,
    related:bool,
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

fn valid_foot_membership(state:&NativeFootState,allow_suspended:bool)->bool {
    state.category.is_foot() && !state.pending_delete && !state.on_bridge
        && state.tube.is_none() && state.layer==MovementLayer::Ground
        && ((state.live && !state.limbo && state.logic && state.display_entries==1)
            || (allow_suspended && !state.live && state.limbo && !state.logic && state.display_entries==0))
}

/// Complete local census, including the non-spatial members of a live
/// component. Limbo's retained world/cell coordinates are not authority.
fn local_relationship_closure(owner:u16,feet:&NativeFootFrame,rows:&[NativeRelationshipRow])
    ->Result<(),String>
{
    let assignments:BTreeMap<_,_>=feet.states.iter().map(|state|(state.id,owner)).collect();
    let graph=NativeRelationshipGraph::build(rows)?;
    graph.validate_assignments(&assignments)?;
    if rows.iter().flat_map(|row|&row.references).any(|edge|edge.target_kind.as_deref()!=Some("Entity")) {
        return Err("native relationship target is not resolved in the local entity registry".into());
    }
    let live:BTreeSet<_>=feet.states.iter().filter(|state|state.live && !state.limbo).map(|state|state.id).collect();
    if graph.components().iter().any(|component|!component.iter().any(|id|live.contains(id))) {
        return Err("local reference component has no active geographical anchor".into());
    }
    Ok(())
}

/// Ticket is tied to one coordinator/frontier and one actual native actor
/// inventory. No new objects or retirements are permitted in this fixture.
pub struct CohortTicket {
    turn:Arc<()>,
    plan:CohortPlan,
    session:u64,
    actors:BTreeMap<u64,(u16,i32)>,
    live:BTreeSet<u64>,
    relationships:BTreeMap<u16,Vec<NativeRelationshipRow>>,
    foot_frames:BTreeMap<u16,NativeFootFrame>,
    commands:Option<BTreeMap<u16,Vec<CommandEnvelope>>>,
    navigation:BTreeMap<u16,NativeNavigationInput>,
    world_hashes:BTreeMap<u16,u64>,
    worker_dummy:BTreeMap<u16,[u64;8]>,
    planning_tokens:BTreeMap<u16,Vec<u64>>,
}

/// Constructed only by running the native worker wrapper; not accepted from
/// a client or a fabricated after-the-fact movement DTO.
pub struct CohortReport {
    turn:Arc<()>,
    owner:u16,
    session:u64,
    map:NativeMapFrame,
    feet:NativeFootFrame,
    relationships:Vec<NativeRelationshipRow>,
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
    sim.federation_residency_registry_gate()?;
    if sim.federation_requires_global_turn(){
        return Err("native movement worker requires 12J global rendezvous".into());
    }
    if ticket.relationships.get(&lane)!=Some(&sim.federation_relationship_rows()?){
        return Err("native relationship graph changed after admission".into());
    }
    if ticket.commands.as_ref().is_some_and(|by_lane|
        by_lane.get(&lane).map(Vec::as_slice).unwrap_or(&[])!=commands){
        return Err("native commands differ from issued geometric plan".into());
    }
    let expected:BTreeSet<_>=ticket.actors.iter().filter_map(|(&id,&(owner,_))|(owner==lane).then_some(id)).collect();
    let actual=sim.federation_capture_native_foot()?;
    if ticket.foot_frames.get(&lane).is_none_or(|prior|
        prior.actors!=actual.actors || prior.states!=actual.states || prior.tick!=actual.tick)
        || actual.actors.iter().map(|&(id,_)|id).collect::<BTreeSet<_>>()!=expected{
        return Err("native cohort residency changed after admission".into());
    }
    // Only the fixture's ordinary Move commands are accepted. No late
    // implicit worker selection, gameplay filtering or fallback command.
    for cmd in commands{
        if ticket.plan.frontier.checked_add(1)!=Some(cmd.execute_tick){
            return Err("native fixture cannot retain a deferred Move command".into());
        }
        match &cmd.payload{
            Command::Move{entity_id,..} if expected.contains(entity_id) && ticket.live.contains(entity_id)=>{},
            _=>return Err("unrouted or non-movement command in native cohort fixture".into()),
        }
    }
    let (_,journal)=sim.federation_advance_occupancy_audited_frame(commands,rules,tick_ms,
        &mut FrameEffects::default())?;
    if !navigation.unchanged(&sim.federation_native_navigation_input()?){
        return Err("native navigation was mutated during static-map turn".into());
    }
    sim.federation_residency_registry_gate()?;
    if sim.federation_requires_global_turn(){
        return Err("executed movement worker entered global native scope; cannot publish".into());
    }
    if ticket.planning_tokens.get(&lane)!=Some(&sim.federation_idle_planning_tokens()?) {
        return Err("executed movement worker changed native planning token order or membership".into());
    }
    let relationships=sim.federation_relationship_rows()?;
    let map=sim.federation_capture_native_map()?;
    let feet=sim.federation_capture_native_foot()?;
    local_relationship_closure(lane,&feet,&relationships)?;
    let dummy=sim.effective_shared_cell_dummy().state_words();
    Ok(CohortReport{turn:ticket.turn.clone(),owner:lane,session:receipt.grant.session,map,feet,relationships,journal,dummy})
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
    session:Option<u64>,
    dummy:Option<[u64;8]>,
    static_navigation:Option<NativeNavigationInput>,
    planning_order:Option<Vec<u64>>,
}

impl NativeCohortCoordinator {
    pub fn new(map:NativeMapPartition)->Self{
        Self{map,identity:Arc::new(()),in_flight:false,poisoned:false,identities:None,session:None,dummy:None,static_navigation:None,planning_order:None}
    }
    pub fn map(&self)->&NativeMapPartition{&self.map}
    pub(crate) fn plan_exclusive_lifecycle(&self)->Result<CohortPlan,String>{
        let reach:Vec<_>=(0..self.map.regions().len()).map(|_|DynamicReach::Unknown).collect();
        let mut plan=self.plan(&reach)?;
        plan.related=true;
        Ok(plan)
    }
    pub(crate) fn into_lifecycle_map(self)->NativeMapPartition{
        assert!(!self.in_flight&&!self.poisoned,"only committed cohorts may transfer map authority");
        self.map
    }
    /// Reissue plan/ticket identity at a zero-turn reversal, but retain the
    /// census, session, Dummy and navigation authorities already certified
    /// at the same frontier. Never accept a fresh startup identity ledger.
    pub(crate) fn resume_lifecycle_map(map:NativeMapPartition,identities:BTreeMap<u64,i32>,
        session:u64,dummy:[u64;8],navigation:NativeNavigationInput,planning_order:Vec<u64>)->Self{
        Self{map,identity:Arc::new(()),in_flight:false,poisoned:false,
            identities:Some(identities),session:Some(session),dummy:Some(dummy),static_navigation:Some(navigation),planning_order:Some(planning_order)}
    }
    pub(crate) fn certify_planning_order(&self, workers:&[&Simulation])->Result<Vec<u64>,String>{
        Simulation::federation_certify_idle_planning_order(workers,self.planning_order.as_deref())
    }
    /// Pin the single-source constructor order before a fixture moves tokens
    /// outside the coordinator. Real relocation always carries a certificate;
    /// a fixture migration must establish the same proof first.
    #[cfg(test)]
    pub(crate) fn pin_planning_order_for_test(&mut self,workers:&[&Simulation])->Result<Vec<u64>,String>{
        let order=Simulation::federation_certify_idle_planning_order(workers,None)?;
        self.planning_order=Some(order.clone());
        Ok(order)
    }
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
            globals_revision:self.map.globals_revision(),leaders,commands:None,planned_feet:None,related:false})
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
        self.plan_ground_fixture_inner(workers,commands,guard,false)
    }

    fn plan_ground_fixture_inner(&self,workers:&[&Simulation],commands:&[CommandEnvelope],guard:u16,
        related:bool)->Result<CohortPlan,String>
    {
        use vera20k_core::{rules::locomotor_type::LocomotorKind,sim::components::NavTargetRef};
        use crate::world_ownership::CellRect;
        if workers.len()!=self.map.regions().len() || guard>32{
            return Err("invalid ground fixture planning inputs".into());
        }
        let mut goals=BTreeMap::<u64,Vec<Coord>>::new();
        let mut unknown=false;
        for command in commands{
            if self.map.frontier().checked_add(1)!=Some(command.execute_tick){
                return Err("geometric fixture accepts only next-frame commands".into());
            }
            match &command.payload{
                Command::Move{entity_id,target_rx,target_ry}=>{
                    goals.entry(*entity_id).or_default().push((*target_rx,*target_ry));
                }
                _=>return Err("geometric fixture accepts only Move commands".into()),
            }
        }
        let mut reach:Vec<BTreeSet<u16>>=(0..workers.len()).map(|_|BTreeSet::new()).collect();
        let mut lanes=BTreeSet::new();
        let mut planned_feet=BTreeMap::new();
        for sim in workers{
            let lane=sim.federation_numeric_receipt()?.grant.lane;
            if usize::from(lane)>=workers.len() || !lanes.insert(lane)
                || sim.session().tick()!=self.map.frontier(){
                return Err("ground fixture planner requires all current native workers".into());
            }
            let frame=sim.federation_capture_native_foot()?;
            unknown|=frame.actors.len()!=frame.states.len();
            for actor in frame.states{
                if planned_feet.insert(actor.id,actor.clone()).is_some(){
                    return Err("duplicate native actor in reach planner".into());
                }
                // Limbo retains stale coordinates, not an independent geographic
                // home. Only the reference-aware planner may ignore them, and
                // it must prove the component has a live anchor below.
                if related && actor.limbo && !actor.live {
                    if !valid_foot_membership(&actor,true) || goals.contains_key(&actor.id) {
                        return Err("suspended relationship member has invalid membership or Move intent".into());
                    }
                    continue;
                }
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
        if !goals.is_empty(){return Err("Move intent lacks a planned resident actor".into());}
        let intents:Vec<_>=reach.into_iter().map(|owners|if unknown{DynamicReach::Unknown}
            else{DynamicReach::Owners(owners.into_iter().collect())}).collect();
        let mut plan=self.plan(&intents)?;
        plan.commands=Some(commands.to_vec());
        plan.planned_feet=Some(planned_feet);
        plan.related=related;
        Ok(plan)
    }

    /// Reference-aware extension to the geometric fixture planner. Every
    /// linked component's live physical homes must execute in the same
    /// cohort, even when the edge is only inbound or not spatially nearby.
    /// Unresolved/global edges are a gate, never silently removed.
    pub fn plan_related_fixture(&self,workers:&[&Simulation],commands:&[CommandEnvelope],guard:u16)
        -> Result<CohortPlan,String>
    {
        let mut plan=self.plan_ground_fixture_inner(workers,commands,guard,true)?;
        let (graph,homes)=self.relationship_layout(workers)?;
        for component in graph.components() {
            let mut home=component.iter().filter_map(|id|homes[id]);
            let first=home.next().ok_or("reference component has no active geographical anchor")?;
            for other in home { join(&mut plan.leaders,first,other); }
        }
        let leaders=(0..plan.leaders.len() as u16)
            .map(|owner|root(&plan.leaders,owner)).collect();
        plan.leaders=leaders;
        Ok(plan)
    }

    fn relationship_layout(&self,workers:&[&Simulation])
        -> Result<(NativeRelationshipGraph,BTreeMap<u64,Option<u16>>),String>
    {
        let mut rows=Vec::new();
        let mut homes=BTreeMap::new();
        for sim in workers {
            sim.federation_residency_registry_gate()?;
            rows.extend(sim.federation_relationship_rows()?);
            let frame=sim.federation_capture_native_foot()?;
            if frame.states.len()!=frame.actors.len() {
                return Err("fixture relationship layout cannot assign non-Foot objects".into());
            }
            for state in frame.states {
                if !valid_foot_membership(&state,true) {return Err("invalid relationship Foot membership".into());}
                let home=if state.live && !state.limbo {
                    let coord=state.physical_anchor().ok_or("live actor lacks physical anchor")?;
                    Some(self.map.owned_at(coord).ok_or("live actor has no geographical owner")?.0)
                } else if state.limbo {None}
                else {return Err("unsupported unanchored relationship member".into());};
                if homes.insert(state.id,home).is_some() {
                    return Err("duplicate geographical relationship actor".into());
                }
            }
        }
        let graph=NativeRelationshipGraph::build(&rows)?;
        if rows.iter().map(|r|r.id).collect::<BTreeSet<_>>()!=homes.keys().copied().collect() {
            return Err("relationship census does not match Foot inventory".into());
        }
        if !graph.blockers().is_empty() {
            return Err(format!("relationship planner blocked: {}",graph.blockers().join("; ")));
        }
        Ok((graph,homes))
    }

    /// Automatic physical co-location and separation, before issuing a
    /// native turn. No authority frontier advances during relocation.
    /// A new plan may split an old cohort if every remaining object/Cell
    /// dependency is independently assignable. Multi-source admission uses
    /// the actual complete native state, not shadow actors.
    pub fn rebalance_related_fixture(&mut self,plan:&CohortPlan,workers:&mut [&mut Simulation])
        -> Result<NativeRelocationReport,String>
    {
        self.validate_plan(plan)?;
        if self.in_flight || workers.len()!=plan.leaders.len() {
            return Err("relocation requires all workers before admission".into());
        }
        let (graph,homes)={
            let views:Vec<&Simulation>=workers.iter().map(|sim|&**sim).collect();
            self.relationship_layout(&views)?
        };
        if !plan.related && homes.values().any(Option::is_none) {
            return Err("suspended rows require a reference-aware plan".into());
        }
        for command in plan.commands.iter().flatten() {
            let Command::Move{entity_id,..}=&command.payload else {
                return Err("non-Move command in relocation plan".into());
            };
            if !homes.get(entity_id).is_some_and(Option::is_some) {
                return Err("relocation plan names missing or suspended actor".into());
            }
        }
        let mut assignments=BTreeMap::new();
        for component in graph.components() {
            let destinations:BTreeSet<_>=component.iter().filter_map(|id|homes[id])
                .filter_map(|home|plan.leader(home)).collect();
            if destinations.len()!=1 {
                return Err("reference component is split or unanchored in cohort plan".into());
            }
            let target=*destinations.first().expect("one planned target");
            for &id in component {assignments.insert(id,target);}
        }
        graph.validate_assignments(&assignments)?;
        // Compare the complete actual dynamic plane against the previous
        // canonical frontier, regardless of physical worker placement. The
        // new Cell leader certificate is bound to the plan BEFORE movement.
        let mut dynamic=BTreeSet::new();
        let mut cell_leaders=BTreeMap::new();
        let mut foot_census=BTreeMap::new();
        let mut identities=BTreeMap::new();
        let mut numbers=BTreeSet::new();
        let mut session=self.session;
        let mut navigation=self.static_navigation.clone();
        let mut dummy=self.dummy;
        for (lane,sim) in workers.iter().enumerate() {
            let receipt=sim.federation_numeric_receipt()?;
            if sim.session().tick()!=plan.frontier || usize::from(receipt.grant.lane)!=lane
                || session.is_some_and(|prior|prior!=receipt.grant.session) {
                return Err("relocation workers not at the issued session/frontier/lane".into());
            }
            session=Some(receipt.grant.session);
            let input=sim.federation_native_navigation_input()?;
            if navigation.as_ref().is_some_and(|prior|!input.same_navigation(prior)) {
                return Err("relocation worker PathGrid or Zone hierarchy differs".into());
            }
            navigation=Some(input);
            if plan.leader(receipt.grant.lane)==Some(receipt.grant.lane) {
                let observed=sim.effective_shared_cell_dummy().state_words();
                if dummy.is_some_and(|prior|prior!=observed) {
                    return Err("relocation would activate a stale global Dummy".into());
                }
                dummy=Some(observed);
            }
            let feet=sim.federation_capture_native_foot()?;
            for state in &feet.states {
                if state.numeric_id<=0 || !numbers.insert(state.numeric_id)
                    || identities.insert(state.id,state.numeric_id).is_some()
                    || foot_census.insert(state.id,state.clone()).is_some() {
                    return Err("duplicate native actor before relocation".into());
                }
            }
            let frame=sim.federation_capture_native_map()?;
            Self::verify_cell_references(&frame,&feet)?;
            self.static_certificate(&frame)?;
            for cell in &frame.cells {
                let (home,prior)=self.map.owned_at(cell.coord()).ok_or("unknown native Cell")?;
                cell_leaders.insert(cell.coord(),plan.leader(home).ok_or("missing Cell leader")?);
                if !empty(cell) && (!dynamic.insert(cell.coord()) || !dynamic_equal(cell,&prior.value)) {
                    return Err("relocation input differs from committed Cell plane".into());
                }
            }
        }
        for (&coord,_) in &cell_leaders {
            let (_,prior)=self.map.owned_at(coord).expect("known canonical Cell");
            if !empty(&prior.value) && !dynamic.contains(&coord) {
                return Err("relocation input lost committed Cell occupancy".into());
            }
        }
        if self.identities.as_ref().is_some_and(|prior|prior!=&identities) {
            return Err("relocation input identity census differs from committed frontier".into());
        }
        if plan.planned_feet.as_ref().is_some_and(|prior|prior!=&foot_census) {
            return Err("native Foot changed after geometric planning".into());
        }
        let result=Simulation::federation_relocate_related_foot_with_planning_order(
            workers,&assignments,Some(&cell_leaders),self.planning_order.as_deref());
        // The lower layer preflights ordinary errors. If it ever detects an
        // invariant failure after commit, never publish or execute a retry.
        if matches!(&result,Err(NativeRelocationError::Terminal(_))) {self.poisoned=true;}
        let report=result.map_err(|error|error.to_string())?;
        // Only a successful relocation establishes these initial invariants;
        // an ordinary rejected attempt must not pin a different session.
        self.identities=Some(identities);
        self.session=session;
        if self.static_navigation.is_none(){self.static_navigation=navigation;}
        self.dummy=dummy;
        self.planning_order=Some(report.planning_tokens.clone());
        Ok(report)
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
            if actor.0!=state.id || actor.1!=state.category || !valid_foot_membership(state,plan.related)
                || plan.leader(owner)!=Some(owner)
            {return Err("unsupported native cohort actor".into());}
            if state.live {
                let coord=state.physical_anchor().ok_or("Foot left native map")?;
                let (home,_)=self.map.owned_at(coord).ok_or("Foot has no Cell owner")?;
                if plan.leader(home)!=Some(owner){return Err("Foot escaped cohort".into());}
            }
            if rows.insert(state.id,(owner,state.numeric_id)).is_some()
                || state.numeric_id<=0 || !numeric.insert(state.numeric_id){
                return Err("Foot escaped cohort or has duplicate identity".into());
            }
        }
        Ok(rows)
    }

    fn verify_cell_references(frame:&NativeMapFrame,feet:&NativeFootFrame)->Result<(),String>{
        let live:BTreeSet<_>=feet.states.iter().filter(|state|state.live && !state.limbo).map(|state|state.id).collect();
        if frame.cells.iter().flat_map(|c|&c.occupants).any(|o|!live.contains(&o.stable_id)){
            return Err("Cell list would name a foreign or suspended native actor".into());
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
        let planning_order=self.certify_planning_order(workers)?;
        let mut planning_tokens=BTreeMap::new();
        let mut lanes=BTreeSet::new();
        let mut actors=BTreeMap::new();
        let mut numbers=BTreeSet::new();
        let mut session=self.session;
        let mut live=BTreeSet::new();
        let mut relationships=BTreeMap::new();
        let mut foot_frames=BTreeMap::new();
        let mut navigation=BTreeMap::<u16,NativeNavigationInput>::new();
        let mut world_hashes=BTreeMap::new();
        let mut worker_dummy=BTreeMap::new();
        let mut dummy=self.dummy;
        for sim in workers{
            let receipt=sim.federation_numeric_receipt()?;
            let owner=receipt.grant.lane;
            if plan.leader(owner).is_none() || !lanes.insert(owner)
                || session.is_some_and(|s|s!=receipt.grant.session)
                || sim.session().tick()!=plan.frontier{
                return Err("native cohort worker session, clock or registry mismatch".into());
            }
            session=Some(receipt.grant.session);
            sim.federation_residency_registry_gate()?;
            if sim.federation_requires_global_turn(){
                return Err("independent native House execution is forbidden; use 12J global rendezvous".into());
            }
            let input=sim.federation_native_navigation_input()?;
            if self.static_navigation.as_ref().is_some_and(|prior|!input.same_navigation(prior))
                || navigation.values().next().is_some_and(|prior|!input.same_navigation(prior)){
                return Err("worker native PathGrid or Zone hierarchy differs".into());
            }
            navigation.insert(owner,input);
            world_hashes.insert(owner,sim.state_hash());
            planning_tokens.insert(owner,sim.federation_idle_planning_tokens()?);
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
            Self::verify_cell_references(&frame,&feet)?;
            let rows=sim.federation_relationship_rows()?;
            local_relationship_closure(owner,&feet,&rows)?;
            relationships.insert(owner,rows);
            live.extend(feet.states.iter().filter(|state|state.live).map(|state|state.id));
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
            foot_frames.insert(owner,feet);
        }
        if let Some(planned)=&plan.planned_feet {
            if planned.len()!=actors.len() || foot_frames.values().flat_map(|frame|&frame.states)
                .any(|state|planned.get(&state.id)!=Some(state)) {
                return Err("native Foot changed after geometric planning".into());
            }
        }
        let session=session.ok_or("empty native cohort")?;
        let identities:BTreeMap<_,_>=actors.iter().map(|(&id,&(_,numeric))|(id,numeric)).collect();
        if self.identities.as_ref().is_some_and(|old|old!=&identities){
            return Err("native cohort identity inventory changed between frontiers".into());
        }
        let commands=plan.commands.as_ref().map(|commands|{
            let mut by_lane=BTreeMap::<u16,Vec<CommandEnvelope>>::new();
            for command in commands {
                let Command::Move{entity_id,..}=&command.payload else {
                    return Err("non-Move command in geometric cohort plan".to_string());
                };
                let (lane,_)=actors.get(entity_id).ok_or("planned Move has no resident actor")?;
                if !live.contains(entity_id){return Err("planned Move names suspended actor".into());}
                by_lane.entry(*lane).or_default().push(command.clone());
            }
            Ok(by_lane)
        }).transpose()?;
        self.identities=Some(identities);
        self.session=Some(session);
        if self.static_navigation.is_none(){self.static_navigation=navigation.values().next().cloned();}
        self.dummy=dummy;
        self.planning_order=Some(planning_order);
        self.in_flight=true;
        Ok(CohortTicket{turn:Arc::new(()),plan,session,actors,live,relationships,foot_frames,commands,navigation,world_hashes,worker_dummy,planning_tokens})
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
            let CohortReport{turn,owner,session,map,feet,relationships,journal,dummy:after_dummy}=report;
            if !Arc::ptr_eq(&turn,&ticket.turn) || session!=ticket.session || ticket.plan.leader(owner).is_none()
                || !lanes.insert(owner) || map.tick!=next || feet.tick!=next{
                return Err("stale, duplicate or wrong native cohort receipt".into());
            }
            self.static_certificate(&map)?;
            let local=self.actor_inventory(&ticket.plan,owner,&feet)?;
            Self::verify_cell_references(&map,&feet)?;
            local_relationship_closure(owner,&feet,&relationships)?;
            // Life/limbo transitions are a later lifecycle-authority gate.
            if feet.states.iter().any(|state|state.live!=ticket.live.contains(&state.id)) {
                return Err("native cohort changed actor liveness during movement-only turn".into());
            }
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

    #[test]
    fn related_cohorts_merge_then_split_actual_workers_without_tick_publication(){
        let (mut a,rules,_,left,right,boot)=bootstrap_at((6,8),(26,24));
        let mut c=coordinator(&a,2,1);
        let mut b=receiver(&a,&rules,boot);
        let split=c.plan_related_fixture(&[&a,&b],&[],2).unwrap();
        assert_eq!(split.leaders,vec![0,1]);
        let report=c.rebalance_related_fixture(&split,&mut [&mut a,&mut b]).unwrap();
        assert_eq!(report.moved,vec![(right,0,1)]);
        // Only the remote row points to the first. The relationship closure
        // must be undirected, and not dependent on worker enumeration order.
        b.entities_mut_for_test().get_mut_for_test(right).unwrap().attach_tether(left);
        let merge=c.plan_related_fixture(&[&a,&b],&[],2).unwrap();
        assert_eq!(merge.leaders,vec![0,0]);
        let report=c.rebalance_related_fixture(&merge,&mut [&mut a,&mut b]).unwrap();
        assert_eq!(report.moved,vec![(right,1,0)]);
        assert!(b.entities().get(right).is_none());
        a.entities_mut_for_test().get_mut_for_test(right).unwrap().release_tether();
        let split=c.plan_related_fixture(&[&a,&b],&[],2).unwrap();
        assert_eq!(split.leaders,vec![0,1]);
        let report=c.rebalance_related_fixture(&split,&mut [&mut a,&mut b]).unwrap();
        assert_eq!(report.moved,vec![(right,0,1)]);
        assert_eq!(a.session().tick(),0);
        assert_eq!(b.session().tick(),0);
        assert_eq!(c.map().frontier(),0);
        assert!(c.admit(split,&[&a,&b]).is_ok());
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

    #[test]
    fn suspended_relationship_follows_live_anchor_without_leasing_stale_location(){
        let (mut a,rules,house,left,right,boot)=bootstrap_at((6,8),(26,24));
        let _=a.techno_limbo_with_rules(left,&rules);
        let mut c=coordinator(&a,2,1);
        let mut b=receiver(&a,&rules,boot);
        assert!(c.plan_related_fixture(&[&a,&b],&[],2).is_err(),"unanchored suspended row");
        a.entities_mut_for_test().get_mut_for_test(left).unwrap().attach_tether(right);
        let cmd=CommandEnvelope::new(house,1,Command::Move{entity_id:left,target_rx:8,target_ry:8});
        assert!(c.plan_related_fixture(&[&a,&b],&[cmd],2).is_err(),"direct Move of suspended row");
        let plan=c.plan_related_fixture(&[&a,&b],&[],2).unwrap();
        assert_eq!(plan.leaders,vec![0,1],"stale suspended position joined unrelated region");
        let before=a.federation_capture_native_foot().unwrap().states;
        let moved=c.rebalance_related_fixture(&plan,&mut [&mut a,&mut b]).unwrap();
        assert_eq!(moved.moved,vec![(left,0,1),(right,0,1)]);
        assert_eq!(b.federation_capture_native_foot().unwrap().states,before);
        assert!(!b.in_logic_vector(left));
        let ticket=c.admit(plan,&[&a,&b]).unwrap();
        assert!(!ticket.live.contains(&left));
        assert_eq!(ticket.actors[&left].0,1);
        let ra=advance_worker(&ticket,&mut a,&rules,&[],33).unwrap();
        let rb=advance_worker(&ticket,&mut b,&rules,&[],33).unwrap();
        assert!(rb.feet.states.iter().any(|s|s.id==left && s.limbo && !s.live));
        c.commit(ticket,vec![ra,rb]).unwrap();
        assert_eq!(c.map().frontier(),1);
    }

    #[test]
    fn queued_input_and_preflight_census_mismatch_reject_before_relocation(){
        let (mut a,rules,house,left,right,boot)=bootstrap_at((6,8),(26,24));
        let mut c=coordinator(&a,2,1);
        let mut b=receiver(&a,&rules,boot);
        let plan=c.plan_related_fixture(&[&a,&b],&[],2).unwrap();
        // A stale coordinator census must be rejected before any native move.
        let expected=a.federation_capture_native_foot().unwrap();
        c.identities=Some(expected.states.iter().map(|s|(s.id,s.numeric_id+1)).collect());
        assert!(c.rebalance_related_fixture(&plan,&mut [&mut a,&mut b]).is_err());
        assert_eq!(a.federation_capture_native_foot().unwrap().states,expected.states);
        assert!(b.entities().is_empty());
        assert!(!c.poisoned());
        c.identities=None;
        let mut stale=plan.clone();
        stale.planned_feet.as_mut().unwrap().get_mut(&right).unwrap().cell=(31,31);
        assert!(c.rebalance_related_fixture(&stale,&mut [&mut a,&mut b]).is_err());
        assert!(b.entities().is_empty());
        assert_eq!(a.federation_capture_native_foot().unwrap().states,expected.states);
        a.queue_command(CommandEnvelope::new(house,5,Command::Move{entity_id:right,target_rx:27,target_ry:24}));
        assert!(a.federation_residency_registry_gate().is_err());
        assert!(c.rebalance_related_fixture(&plan,&mut [&mut a,&mut b]).is_err());
        assert!(a.entities().get(left).is_some() && a.entities().get(right).is_some());
        assert!(b.entities().is_empty());
        assert_eq!(c.map().frontier(),0);
        assert!(!c.poisoned());
    }

    /// Same actual native entry, same geographic cuts and same command
    /// schedule for both dispatch modes. Neither report may be an empty
    /// follower; both workers must make audited writes and move their Foot.
    fn two_active(parallel:bool)->Vec<Observation>{
        let (mut a,rules,house,left,right,boot)=bootstrap_at((6,8),(26,24));
        let mut c=coordinator(&a,2,1);
        let mut b=receiver(&a,&rules,boot);
        let mut history=Vec::new();
        let mut writes=[0usize;2];
        for tick in 1..=90 {
            let (ca,cb)=if tick==1 {
                (vec![CommandEnvelope::new(house,tick,Command::Move{entity_id:left,target_rx:9,target_ry:8})],
                 vec![CommandEnvelope::new(house,tick,Command::Move{entity_id:right,target_rx:29,target_ry:24})])
            } else { (vec![],vec![]) };
            let commands:Vec<_>=ca.iter().chain(&cb).cloned().collect();
            let plan=c.plan_related_fixture(&[&a,&b],&commands,2).unwrap();
            assert_eq!(plan.leaders,vec![0,1],"local routes joined at tick {tick}");
            let relocated=c.rebalance_related_fixture(&plan,&mut [&mut a,&mut b]).unwrap();
            if tick==1 {assert_eq!(relocated.moved,vec![(right,0,1)]);}
            else {assert!(relocated.moved.is_empty());}
            let ticket=c.admit(plan,&[&a,&b]).unwrap();
            if tick==1 {
                // Matching stable ID is not enough: a late replacement of
                // the planned destination or removal of a command is invalid.
                let changed=CommandEnvelope::new(house,1,Command::Move{entity_id:left,target_rx:26,target_ry:24});
                let hash=a.state_hash();
                assert!(advance_worker(&ticket,&mut a,&rules,&[changed],33).is_err());
                assert!(advance_worker(&ticket,&mut a,&rules,&[],33).is_err());
                assert_eq!(a.session().tick(),0);
                assert_eq!(a.state_hash(),hash);
            }
            let (ra,rb)=if parallel {
                let (a,b,rules,ticket)=(&mut a,&mut b,&rules,&ticket);
                std::thread::scope(|scope| {
                    let ha=scope.spawn(||advance_worker(ticket,a,rules,&ca,33));
                    let hb=scope.spawn(||advance_worker(ticket,b,rules,&cb,33));
                    (ha.join().unwrap().unwrap(),hb.join().unwrap().unwrap())
                })
            } else {
                (advance_worker(&ticket,&mut a,&rules,&ca,33).unwrap(),
                 advance_worker(&ticket,&mut b,&rules,&cb,33).unwrap())
            };
            assert_eq!(ra.feet.states.iter().map(|s|s.id).collect::<Vec<_>>(),vec![left]);
            assert_eq!(rb.feet.states.iter().map(|s|s.id).collect::<Vec<_>>(),vec![right]);
            writes[0]+=ra.observed_writes();
            writes[1]+=rb.observed_writes();
            let mut feet=ra.feet.states.clone();
            feet.extend(rb.feet.states.iter().cloned());
            feet.sort_by_key(|s|s.id);
            c.commit(ticket,vec![ra,rb]).unwrap();
            assert_eq!(c.map().frontier(),tick);
            // Independently assemble the canonical observational plane from
            // the two actual worlds' disjoint leases, including raw/list.
            let mut combined=a.federation_capture_native_map().unwrap();
            let remote=b.federation_capture_native_map().unwrap();
            for (cell,other) in combined.cells.iter_mut().zip(remote.cells) {
                assert_eq!(cell.coord(),other.coord());
                if c.map().owned_at(cell.coord()).unwrap().0==1 {
                    assert!(empty(cell));
                    *cell=other;
                } else {assert!(empty(&other));}
            }
            c.map().verify_observation(&combined).unwrap();
            history.push(Observation{feet,cells:occupation(&combined)});
        }
        assert!(writes.iter().all(|&count|count>0),"one cohort never wrote to real Cells");
        let last=&history.last().unwrap().feet;
        assert!(last.iter().any(|s|s.id==left && s.physical_anchor()!=Some((6,8))));
        assert!(last.iter().any(|s|s.id==right && s.physical_anchor()!=Some((26,24))));
        history
    }

    #[test]
    fn native_cohort_two_active_workers_match_serial_parallel_and_single_world_control(){
        let serial=two_active(false);
        assert_eq!(serial,two_active(true));
        let (mut sim,rules,house,left,right,_)=bootstrap_at((6,8),(26,24));
        for (i,expected) in serial.iter().enumerate(){
            let commands=if i==0 {vec![
                CommandEnvelope::new(house,1,Command::Move{entity_id:left,target_rx:9,target_ry:8}),
                CommandEnvelope::new(house,1,Command::Move{entity_id:right,target_rx:29,target_ry:24}),
            ]}else{vec![]};
            sim.advance_app_frame(&commands,&rules,33,vera20k_core::sim::world::TickLane::Ordinary,
                &mut FrameEffects::default()).unwrap();
            let actual=sim.federation_capture_native_foot().unwrap();
            assert_eq!(actual.states.len(),expected.feet.len());
            assert_eq!(occupation(&sim.federation_capture_native_map().unwrap()),expected.cells,
                "first dual-active raw/list divergence at tick {}",i+1);
            for (a,b) in actual.states.iter().zip(&expected.feet){
                assert_eq!((a.id,a.numeric_id,a.world,a.nav),(b.id,b.numeric_id,b.world,b.nav),
                    "first dual-active pose/route divergence at tick {}",i+1);
            }
        }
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
        coordinator.pin_planning_order_for_test(&[&a,&b]).unwrap();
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
        let relocated=coordinator.rebalance_related_fixture(&plan,&mut [&mut a,&mut b]).unwrap();
        assert_eq!(relocated.moved,vec![(right,1,0)]);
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
        for fault in 0..4 {
        let (mut a,rules,_,_,_,boot)=bootstrap_at((14,8),(18,8));
        let mut c=coordinator(&a,2,1);
        let mut b=receiver(&a,&rules,boot);
        let plan=c.plan(&all_reach()).unwrap();
        let another=coordinator(&a,2,1);
        assert!(c.admit(another.plan(&all_reach()).unwrap(),&[&a,&b]).is_err());
        let ticket=c.admit(plan,&[&a,&b]).unwrap();
        let mut ra=advance_worker(&ticket,&mut a,&rules,&[],33).unwrap();
        let mut rb=advance_worker(&ticket,&mut b,&rules,&[],33).unwrap();
        // Fault injection after real native advancement. A follower has no
        // writable scope; a receipt from a different ticket cannot substitute.
        match fault{
            0=>rb.map.tick+=1,
            1=>{rb.journal.access.writes.insert((14,8));},
            2=>rb.turn=Arc::new(()),
            _=>{ra.relationships.pop();},
        }
        assert!(c.commit(ticket,vec![ra,rb]).is_err());
        assert_eq!(c.map().frontier(),0);
        assert!(c.poisoned());
        assert_eq!((a.session().tick(),b.session().tick()),(1,1));
        assert!(c.plan(&all_reach()).is_err());
        }
    }
}
