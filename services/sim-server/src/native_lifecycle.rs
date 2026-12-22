// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12I exclusive native lifecycle authority. A partitioned canonical map
//! can publish a real full-world production/construction turn, even when its
//! footprint crosses cuts. This is deliberately NOT independent House/AI
//! execution or a distributed building store. 12I.2 can take custody from
//! committed 12H.5 cohorts after a bounded shared-owner equality gate.
//! One Simulation advances; parked workers do not acquire new authority.
use std::{collections::{BTreeMap,BTreeSet},sync::Arc};
use vera20k_core::{map::entities::EntityCategory,rules::ruleset::RuleSet,
    sim::{command::{Command,CommandEnvelope},world::{Simulation,FrameEffects,TickLane,StableIdLane,SimSoundEvent,
        lifecycle::LifecycleOutput,native_numeric::{NativeNumericBootstrap,NativeNumericReceipt},
        native_lifecycle::{NativeLifecycleSnapshot,NativeLifecycleEntity,NativeHandoffSharedState},
        native_global::NativeGlobalSnapshot,
        native_region_phase::NativeRegionPhaseReceipt,
        native_region_combat::NativeRegionCombatReceipt,
        native_region_effects::NativeRegionEffectsReceipt,
        native_map::{NativeMapFrame,NativeMapOccupant}}}};
use crate::{native_map_partition::{NativeMapPartition,Publication},numeric_authority::{NumericAuthority,GrantRow},
    world_ownership::WorldOwnership,native_cohort::NativeCohortCoordinator,
    native_global::{NativeGlobalAuthority,NativeGlobalPublication}};

type Coord=(u16,u16);

/// Actual native ordered list entry, not a reconstructed rectangular
/// foundation. Canonical region owns the Cell; exclusive actor owner is 0.
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct FoundationMember {
    pub coord:Coord,
    pub cell_owner:u16,
    pub ordinal:usize,
    pub occupant:NativeMapOccupant,
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct BuildingFootprint {
    pub actor_owner:u16,
    pub members:Vec<FoundationMember>,
    pub owners:BTreeSet<u16>,
}

type Footprints=BTreeMap<u64,BuildingFootprint>;

fn footprints(snapshot:&NativeLifecycleSnapshot,frame:&NativeMapFrame,map:&NativeMapPartition)
    ->Result<Footprints,String>
{
    if snapshot.tick!=frame.tick{return Err("lifecycle and map census clocks differ".into());}
    let mut result:Footprints=snapshot.entities.iter().filter(|(_,e)|e.category==EntityCategory::Structure)
        .map(|(&id,_)|(id,BuildingFootprint{actor_owner:snapshot.lane.owner(),members:Vec::new(),owners:BTreeSet::new()})).collect();
    let mut visit=|coord:Coord,owner:Option<u16>,occupants:&[NativeMapOccupant],air:Option<u64>| {
        let mut seen=BTreeSet::new();
        for (ordinal,&occupant) in occupants.iter().enumerate(){
            let actor=snapshot.entities.get(&occupant.stable_id).ok_or("Cell names no actual native entity")?;
            if occupant.building!=(actor.category==EntityCategory::Structure)||actor.limbo
                || !seen.insert((occupant.stable_id,occupant.layer as u8)){
                return Err("Cell has duplicate, limbo or mismatched native member".into());
            }
            if occupant.building {
                let owner=owner.ok_or("building footprint occupies unowned fringe Cell")?;
                let row=result.get_mut(&actor.id).ok_or("missing native building footprint")?;
                row.members.push(FoundationMember{coord,cell_owner:owner,ordinal,occupant});
                row.owners.insert(owner);
            }
        }
        if let Some(id)=air {
            if snapshot.entities.get(&id).is_none_or(|actor|actor.limbo){
                return Err("air slot names missing or limbo actor".into());
            }
        }
        Ok::<(),String>(())
    };
    for cell in &frame.cells{
        let owner=map.owned_at(cell.coord()).ok_or("unknown real Cell in lifecycle observation")?.0;
        visit(cell.coord(),Some(owner),&cell.occupants,cell.air_slot)?;
    }
    for cell in &frame.globals.fringe{visit(cell.coord,None,&cell.occupants,cell.air_slot)?;}
    Ok(result)
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct LifecycleDelta {
    /// Native identities first visible at this committed boundary; not an
    /// ordered log of constructors. In-frame allocate+retire IDs are burned.
    pub born:Vec<u64>,
    pub retired:Vec<u64>,
    pub entity_changes:Vec<(NativeLifecycleEntity,NativeLifecycleEntity)>,
    pub footprint_changes:Vec<u64>,
    pub numeric_born:Vec<i32>,
    pub numeric_retired:Vec<i32>,
    pub stable_ordinals_spent:u64,
    pub numeric_ids_spent:u32,
}

fn validate_initial(snapshot:&NativeLifecycleSnapshot,boot:NativeNumericBootstrap)->Result<(),String>{
    if snapshot.tick!=0||snapshot.lane!=StableIdLane::new(0,1).ok_or("missing exclusive lane")?
        || boot.lanes!=1||snapshot.numeric.grant!=boot.fence(0)
        || snapshot.numeric.consumed_through!=boot.reserved_through||snapshot.next_ordinal==0 {
        return Err("12I exclusive authority requires sealed single-world tick-0 bootstrap".into());
    }
    for &id in snapshot.registry.keys(){
        let (lane,ordinal)=StableIdLane::decode(1,id).ok_or("invalid initial stable identity")?;
        if lane!=snapshot.lane||ordinal>=snapshot.next_ordinal{return Err("unissued initial stable identity".into());}
    }
    if snapshot.numeric_objects.keys().any(|&id|id<=0||id as u32>boot.reserved_through){
        return Err("initial native numeric ID outside startup fence".into());
    }
    Ok(())
}

/// Validation against the actual allocator receipts, not guessed increments
/// or observed entity count. Newly visible IDs MUST be in the current newly
/// spent intervals, so an old identity cannot resurrect even if it was born
/// and retired between observations. Existing factory-held IDs stay intact.
fn delta(before:&NativeLifecycleSnapshot,after:&NativeLifecycleSnapshot,grant:&GrantRow,
    prior_footprints:&Footprints,next_footprints:&Footprints)->Result<LifecycleDelta,String>
{
    let issued:NativeNumericReceipt=grant.after;
    if before.tick.checked_add(1)!=Some(after.tick)||before.lane!=after.lane
        || before.numeric!=grant.before||grant.lane!=before.lane.owner()
        || issued.grant!=after.numeric.grant||after.numeric.consumed_through<issued.consumed_through
        || after.numeric.consumed_through>issued.grant.end||after.next_ordinal<before.next_ordinal {
        return Err("native lifecycle receipt has invalid frame or allocator".into());
    }
    let numeric_ids_spent=after.numeric.consumed_through-issued.consumed_through;
    if numeric_ids_spent>grant.demand{return Err("native constructors exceeded declared turn demand".into());}
    let stable_ordinals_spent=after.next_ordinal-before.next_ordinal;
    let mut born=Vec::new();let mut retired=Vec::new();let mut entity_changes=Vec::new();
    let mut numeric_born=Vec::new();let mut numeric_retired=Vec::new();
    for (&id,&kind) in &after.registry{
        let (lane,ordinal)=StableIdLane::decode(after.lane.count(),id).ok_or("non-authority stable identity")?;
        if lane==after.lane && ordinal>=after.next_ordinal{return Err("unissued stable identity after native turn".into());}
        if let Some(&old)=before.registry.get(&id){
            // The native particle store can detach a child without recreating
            // it. Other unknown registry transitions need an explicit contract.
            if old!=kind && !matches!((old,kind),
                ("ParticleSystemStore.children","ParticleSystemStore.detached")){
                return Err("live stable identity changed native registry class".into());
            }
        }else{
            if lane!=after.lane||ordinal<before.next_ordinal {
                return Err("foreign, retired or previously unobserved stable identity reappeared".into());
            }
            born.push(id);
        }
    }
    for &id in before.registry.keys(){if !after.registry.contains_key(&id){retired.push(id);}}
    for (&id,&kind) in &after.numeric_objects{
        if id<=0{return Err("invalid native numeric identity".into());}
        if let Some(&old)=before.numeric_objects.get(&id){
            if old!=kind{return Err("native numeric identity changed registry kind".into());}
        }else{
            if id as u32<=issued.consumed_through||id as u32>after.numeric.consumed_through {
                return Err("new native numeric identity outside actually spent grant".into());
            }
            numeric_born.push(id);
        }
    }
    for &id in before.numeric_objects.keys(){if !after.numeric_objects.contains_key(&id){numeric_retired.push(id);}}
    for (&id,actor) in &after.entities{
        if let Some(old)=before.entities.get(&id){
            if old.numeric_id!=actor.numeric_id{return Err("retained actor changed native numeric identity".into());}
            if old!=actor{entity_changes.push((old.clone(),actor.clone()));}
        }else if born.binary_search(&id).is_err()||numeric_born.binary_search(&actor.numeric_id).is_err(){
            return Err("new actor is not a newly allocated stable/numeric pair".into());
        }
    }
    let footprint_changes=prior_footprints.keys().chain(next_footprints.keys()).copied().collect::<BTreeSet<_>>()
        .into_iter().filter(|id|prior_footprints.get(id)!=next_footprints.get(id)).collect();
    Ok(LifecycleDelta{born,retired,entity_changes,footprint_changes,numeric_born,numeric_retired,
        stable_ordinals_spent,numeric_ids_spent})
}

/// Publication is delivered only after all identity, factory and native map
/// receipts validate. Native output order is preserved, not synthesized.
#[derive(Debug)]
pub struct LifecyclePublication {
    pub tick:u64,
    pub delta:LifecycleDelta,
    pub map:Publication,
    pub effects:Vec<LifecycleOutput>,
    /// Native notifications, including actual alliance announcements. Kept
    /// in producer order and delivered only with the committed global frame.
    pub sound_events:Vec<SimSoundEvent>,
    pub admitted_commands:Vec<CommandEnvelope>,
    pub global:NativeGlobalPublication,
    /// Present only for the requested regional native object pass. The
    /// completed receipt is published with the same lifecycle/global frontier.
    pub regional_phase:Option<NativeRegionPhaseReceipt>,
    /// Actual native firing/flight decisions and ordered impact/receiver
    /// observations. Never a replay queue or a second damage authority.
    pub regional_combat:Option<NativeRegionCombatReceipt>,
    /// Global stages, real region effect decisions and committed owner hashes.
    pub regional_effects:Option<NativeRegionEffectsPublication>,
}

/// Read-only native state-hash attribution at the same published frontier.
/// Not a replacement serialization, transfer, or replay of global owners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeGlobalEffectsSnapshot {
    pub tick:u64,
    pub binary_frame:u32,
    pub owner_digests:BTreeMap<&'static str,u64>,
}

#[derive(Debug)]
pub struct NativeRegionEffectsPublication {
    pub audit:NativeRegionEffectsReceipt,
    pub snapshot:Arc<NativeGlobalEffectsSnapshot>,
}

/// Committed canonical Cell projection, never the mutable Fog owner.
/// Absent viewer planes and out-of-plane cells are not invented as shroud.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRegionVision {
    pub tick:u64,
    pub region:u16,
    pub cells:Vec<Coord>,
    pub viewers:Vec<NativeViewerVision>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeViewerVision {
    pub viewer:vera20k_core::sim::intern::InternedId,
    /// Same order as cells: bit 0 revealed, 1 visible, 2 enemy Gap cover,
    /// 3 friendly Gap fog. None means outside this viewer's plane.
    pub flags:Vec<Option<u8>>,
}

/// Actual native no-commit completion, not a published frontier.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(crate) struct NativeUncommittedEnd {
    pub tick:u64,
    pub state_hash:u64,
    pub score_finalized:bool,
}

pub struct NativeLifecycleAuthority {
    simulation:Simulation,
    rules:RuleSet,
    numeric:NumericAuthority,
    map:NativeMapPartition,
    snapshot:NativeLifecycleSnapshot,
    footprints:Footprints,
    global:NativeGlobalAuthority,
    poisoned:bool,
    uncommitted_end:Option<NativeUncommittedEnd>,
    // The original creation lanes never disappear. Only lane zero runs,
    // and the parked worlds retain their exact actual native cursors/clocks.
    parked:Vec<Simulation>,
    parked_snapshots:Vec<NativeLifecycleSnapshot>,
    parked_shared:Option<NativeHandoffSharedState>,
    parked_global:Option<NativeGlobalSnapshot>,
    handoff_frontier:Option<u64>,
}

/// Ingress common to existing exclusive frames and the automatic 12J
/// rendezvous. Reject malformed/stale requests BEFORE moving any native row.
fn validate_global_ingress(simulation:&Simulation,frontier:u64,commands:&[CommandEnvelope],tick_ms:u32,numeric_demand:u32)
    ->Result<(),String>{
    let next=frontier.checked_add(1).ok_or("native global clock exhausted")?;
    if tick_ms==0||numeric_demand==0{return Err("invalid native global frame budget".into());}
    for command in commands {
        if command.execute_tick!=next||simulation.houses().get(&command.owner).is_none()
            || !matches!(&command.payload,Command::QueueProduction{..}|Command::SuspendProduction{..}
                |Command::CancelProductionByType{..}|Command::PlaceReadyBuilding{..}
                |Command::PlaceProducedMobile{..}|Command::DeployMcv{..}|Command::SellBuilding{..}
                |Command::Move{..}|Command::Ally{..}|Command::Attack{..}|Command::ForceAttackCell{..}
                |Command::LaunchSuperWeapon{..}){
            return Err("unsupported, deferred or unowned lifecycle/global command".into());
        }
        if command.payload.interned_ids().any(|id|simulation.interner().try_resolve(id).is_none()){
            return Err("global command names an unknown interned type".into());
        }
        if let Command::Ally{house_index}=&command.payload{
            let other=usize::try_from(*house_index).ok()
                .and_then(|index|simulation.houses().order().get(index).copied());
            if other.is_none()||other==Some(command.owner){
                return Err("global diplomacy command names an invalid/self House index".into());
            }
        }
    }
    Ok(())
}

impl NativeLifecycleAuthority {
    /// Exclusively take custody of the entire actual Simulation and rules.
    /// Map region count is independent of creation lane count in this mode.
    pub fn bootstrap(mut simulation:Simulation,rules:RuleSet,boot:NativeNumericBootstrap,
        layout:WorldOwnership,halo:u16)->Result<Self,String>
    {
        let numeric=NumericAuthority::new(boot)?;
        let before=simulation.federation_capture_native_lifecycle()?;
        validate_initial(&before,boot)?;
        // The wrapped Simulation must not share a mutable process Dummy with
        // another world. Adopt its exact native state, not a fresh empty Cell.
        let private=vera20k_core::map::resolved_terrain::SharedCellDummy::default();
        private.adopt_prepared_load_state(&simulation.effective_shared_cell_dummy());
        simulation.bind_shared_cell_dummy(private);
        let snapshot=simulation.federation_capture_native_lifecycle()?;
        if snapshot!=before{return Err("exclusive Dummy binding changed native lifecycle state".into());}
        let frame=simulation.federation_capture_native_map()?;
        let map=NativeMapPartition::bootstrap(layout,halo,&frame)?;
        map.verify_observation(&frame)?;
        let footprints=footprints(&snapshot,&frame,&map)?;
        let global=NativeGlobalAuthority::new(simulation.federation_capture_native_global()?,map.regions().len())?;
        Ok(Self{simulation,rules,numeric,map,snapshot,footprints,global,poisoned:false,uncommitted_end:None,
            parked:Vec::new(),parked_snapshots:Vec::new(),parked_shared:None,parked_global:None,handoff_frontier:None})
    }
    pub fn map(&self)->&NativeMapPartition{&self.map}
    pub fn snapshot(&self)->&NativeLifecycleSnapshot{&self.snapshot}

    /// Take an immutable, on-demand projection at the current committed
    /// frontier. No per-frame full-map fanout, discovery or sight refresh.
    /// Internal authority view: not a client authorization boundary.
    pub fn vision_for_region(&self,region:u16,frontier:u64)->Option<Arc<NativeRegionVision>> {
        if self.poisoned || self.map.frontier()!=frontier || self.snapshot.tick!=frontier
            || self.simulation.session().tick()!=frontier { return None; }
        let map=self.map.regions().get(usize::from(region))?;
        if map.owner()!=region { return None; }
        let cells:Vec<_>=map.owned().map(|cell|cell.value.coord()).collect();
        let viewers=self.simulation.fog().by_owner().iter().map(|(&viewer,plane)| {
            let flags=cells.iter().map(|&(x,y)| {
                if x>=plane.width() || y>=plane.height() { return None; }
                Some(u8::from(plane.is_revealed(x,y)) |
                    (u8::from(plane.is_visible(x,y)) << 1) |
                    (u8::from(plane.is_gap_covered(x,y)) << 2) |
                    (u8::from(plane.is_gap_fog(x,y)) << 3))
            }).collect();
            NativeViewerVision{viewer,flags}
        }).collect();
        Some(Arc::new(NativeRegionVision{tick:frontier,region,cells,viewers}))
    }
    pub fn global_snapshot(&self)->&NativeGlobalSnapshot{self.global.committed()}
    pub fn global_for_region(&self,region:u16,frontier:u64)->Option<Arc<NativeGlobalSnapshot>>{
        self.global.for_region(region,frontier)
    }
    pub fn building_footprint(&self,id:u64)->Option<&BuildingFootprint>{self.footprints.get(&id)}
    pub fn poisoned(&self)->bool{self.poisoned}

    // 12N trusted, read-only diagnostics. They cannot mutate the writer or
    // turn a poisoned speculative world into a published frame.
    pub(crate) fn acceptance_inputs(&self)->(&Simulation,&RuleSet){
        (&self.simulation,&self.rules)
    }

    pub(crate) fn durable_runtime_inputs(&self)->(u64,u64,bool){
        (self.rules.simulation_config_hash(),self.rules.file_inputs_hash(),
            self.simulation.federation_regional_movement_available())
    }
    pub(crate) fn durable_numeric_high_water(&self)->u32{self.numeric.high_water()}
    pub(crate) fn uncommitted_end(&self)->Option<NativeUncommittedEnd>{self.uncommitted_end}

    /// Admission-only: reserve a future frame without executing or mutating
    /// the native receiver. Native action admission still occurs in the frame.
    pub(crate) fn validate_server_order(&self,command:&CommandEnvelope,tick_ms:u32,numeric_demand:u32)
        ->Result<(),String>{
        if self.poisoned || command.execute_tick<=self.snapshot.tick{
            return Err("native server order is stale or authority is terminal".into());
        }
        validate_global_ingress(&self.simulation,command.execute_tick-1,
            std::slice::from_ref(command),tick_ms,numeric_demand)
    }
    pub fn parked_snapshots(&self)->&[NativeLifecycleSnapshot]{&self.parked_snapshots}

    fn verify_parked(&self)->Result<(),String>{
        if self.parked.len()!=self.parked_snapshots.len()
            || self.parked.len()+1!=usize::from(self.snapshot.lane.count()){
            return Err("exclusive authority lost an original creation lane".into());
        }
        for (sim,prior) in self.parked.iter().zip(&self.parked_snapshots){
            if sim.federation_capture_native_lifecycle()?!=*prior
                ||self.parked_shared.as_ref()!=Some(&sim.federation_handoff_shared_state()?)
                ||self.parked_global.as_ref()!=Some(&sim.federation_capture_native_global()?) {
                return Err("parked native lane changed during exclusive custody".into());
            }
        }
        Ok(())
    }

    /// Bounded fixture command ingress; no future routing, command rewrites,
    /// synthetic payment, guessed construction or direct debug spawning.
    /// Numeric demand is a conservative caller-supplied bound for the entire
    /// turn (including native automatic constructors), not a proven universal
    /// limit. Exceeding it is terminal. Only the existing native frame owns
    /// factory and lifecycle decisions. Once grants are installed, any error
    /// or unwind leaves this authority sticky-poisoned; no frame replay.
    pub fn advance(&mut self,commands:&[CommandEnvelope],tick_ms:u32,numeric_demand:u32)
        ->Result<LifecyclePublication,String>
    {
        self.advance_inner(commands,tick_ms,numeric_demand,false)
    }

    /// Opt into native regional actor admission and Foot decision scheduling. All state writes
    /// still use the original single-writer native frame and commit order.
    pub fn advance_regional(&mut self,commands:&[CommandEnvelope],tick_ms:u32,numeric_demand:u32)
        ->Result<LifecyclePublication,String>
    {
        self.advance_inner(commands,tick_ms,numeric_demand,true)
    }

    fn advance_inner(&mut self,commands:&[CommandEnvelope],tick_ms:u32,numeric_demand:u32,regional:bool)
        ->Result<LifecyclePublication,String>
    {
        if self.poisoned{return Err("native lifecycle authority is terminal".into());}
        if regional&&!self.simulation.federation_regional_movement_available(){
            return Err("regional movement requires native separate turn streams and no sleep-check diagnostics".into());
        }
        if let Err(reason)=self.verify_parked(){self.poisoned=true;return Err(reason);}
        let frontier=self.map.frontier();
        let next=frontier.checked_add(1).ok_or("native lifecycle clock exhausted")?;
        if tick_ms==0||numeric_demand==0||self.snapshot.tick!=frontier
            || self.simulation.session().tick()!=frontier
            || self.simulation.federation_numeric_receipt()?!=self.snapshot.numeric
            || self.simulation.state_hash()!=self.snapshot.state_hash
            || self.simulation.federation_capture_native_global()?!=*self.global.committed()
            || self.simulation.effective_shared_cell_dummy().state_words()!=self.snapshot.shared_dummy {
            return Err("native lifecycle admission has invalid clock or budget".into());
        }
        validate_global_ingress(&self.simulation,frontier,commands,tick_ms,numeric_demand)?;
        // An ordinary numeric admission Err is preflight-only. A panic in
        // installation may have changed the cursor: keep the sticky poison.
        self.poisoned=true;
        let parked_receipts:Vec<_>=self.parked_snapshots.iter().map(|s|s.numeric).collect();
        let grant=match self.numeric.admit_exclusive(frontier,&mut self.simulation,&parked_receipts,numeric_demand) {
            Ok(grant)=>grant,
            Err(reason)=>{self.poisoned=false;return Err(reason);}
        };
        let mut audit=Vec::new();
        let mut region_audit=Vec::new();
        let mut combat_audit=Vec::new();
        let mut effect_audit=Vec::new();
        let start_binary_frame=self.simulation.session().binary_frame();
        let mut output={
            let mut observe=|event|audit.push(event);
            let mut observe_region=|event|region_audit.push(event);
            let mut observe_combat=|event|combat_audit.push(event);
            let mut observe_effect=|event|effect_audit.push(event);
            // Use the canonical map's actual allocated Cell addressing, not
            // a worker's lane, destination, halo, or artificial local origin.
            let map=&self.map;
            let owner=|rx:u16,ry:u16|map.canonical_owner((rx as i16,ry as i16)).map(|(_,owner)|owner);
            let effects=FrameEffects::default().with_federation_global_audit(&mut observe);
            let mut effects=if regional{
                effects.with_federation_region_phase(&owner,&mut observe_region)
                    .with_federation_combat_audit(&mut observe_combat)
                    .with_federation_effect_audit(&mut observe_effect)
            }else{effects};
            self.simulation.advance_app_frame(commands,&self.rules,tick_ms,TickLane::Ordinary,
                &mut effects).map_err(|e|format!("native lifecycle turn: {e:?}"))?
        };
        // The original master frame explicitly returns a terminal hash
        // without advancing the clock on natural match / quit endings.
        // Keep the owner poisoned: the native state is NOT at a published
        // boundary. A durable host may record this exact terminal receipt.
        if !output.network_waiting&&!output.outcome_waiting&&!output.trigger_movie_waiting
            &&output.network_failure.is_none()&&!output.tick.frame_committed
            &&!self.simulation.has_suspended_frame()&&self.simulation.session().tick()==frontier
            &&output.tick.tick==frontier {
            if let Some(state_hash)=output.tick.state_hash{
                self.uncommitted_end=Some(NativeUncommittedEnd{tick:frontier,state_hash,
                    score_finalized:output.tick.terminal_score_finalized});
            }
        }
        if output.network_waiting||output.outcome_waiting||output.trigger_movie_waiting||output.network_failure.is_some()
            || !output.tick.frame_committed||self.simulation.has_suspended_frame()
            || self.simulation.session().tick()!=next{
            return Err("native lifecycle turn did not complete; authority is terminal".into());
        }
        let (snapshot,effect_digests)=if regional{
            let (snapshot,digests)=self.simulation.federation_capture_native_lifecycle_with_effect_digests()?;
            (snapshot,Some(digests))
        }else{(self.simulation.federation_capture_native_lifecycle()?,None)};
        let frame=self.simulation.federation_capture_native_map()?;
        let footprints=footprints(&snapshot,&frame,&self.map)?;
        self.verify_parked()?;
        let delta=delta(&self.snapshot,&snapshot,&grant,&self.footprints,&footprints)?;
        let batch=self.map.prepare_observation(&frame)?;
        if batch.to!=next{return Err("native lifecycle publication skipped frontier".into());}
        let global=self.global.prepare(self.simulation.federation_capture_native_global()?,audit)?;
        let regional_phase=if regional{
            Some(NativeRegionPhaseReceipt::from_events(&region_audit,self.map.regions().len())?)
        }else{None};
        let regional_combat=if let Some(phase)=regional_phase.as_ref(){
            Some(NativeRegionCombatReceipt::from_events(combat_audit,self.map.regions().len(),
                phase.movement.candidates)?)
        }else{None};
        let regional_effects=if regional {
            let audit=NativeRegionEffectsReceipt::from_events(effect_audit,self.map.regions().len(),
                frontier,start_binary_frame)?;
            let owner_digests=effect_digests.ok_or("missing committed native effect owner digests")?;
            Some(NativeRegionEffectsPublication{audit,snapshot:Arc::new(NativeGlobalEffectsSnapshot{
                tick:next,binary_frame:self.simulation.session().binary_frame(),owner_digests})})
        }else{None};
        let admitted_commands=output.take_admitted_commands();
        // NativeMapPartition::publish preflights ALL Cell and Halo writes.
        // No fallible operations after it publishes. The entity/factory/map
        // projections and their outputs become visible at the same frontier.
        let map=self.map.publish(batch)?;
        self.snapshot=snapshot;
        self.footprints=footprints;
        self.global=global.authority;
        self.poisoned=false;
        Ok(LifecyclePublication{tick:next,delta,map,effects:output.lifecycle_outputs,
            sound_events:output.sound_events,admitted_commands,global:global.publication,regional_phase,regional_combat,regional_effects})
    }
}

/// The actual existing cohort worlds, their rules, and the original session
/// ledger. These may be used by the existing 12H.5 executor only while the
/// bridge is in movement mode. Custody is moved, never cloned/rebootstrapped.
pub struct NativeMovementCustody {
    pub coordinator:NativeCohortCoordinator,
    pub workers:Vec<Simulation>,
    pub rules:RuleSet,
    pub numeric:NumericAuthority,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum LifecycleMode { Movement, Exclusive, Terminal }

enum BridgeMode {
    Movement(NativeMovementCustody),
    Exclusive(NativeLifecycleAuthority),
}

pub struct NativeLifecycleBridge {
    mode:Option<BridgeMode>,
    terminal:bool,
}

struct HandoffProof {
    snapshots:Vec<NativeLifecycleSnapshot>,
    shared:NativeHandoffSharedState,
    global:NativeGlobalSnapshot,
    entities:BTreeMap<u64,NativeLifecycleEntity>,
    registry:BTreeMap<u64,&'static str>,
    numeric_objects:BTreeMap<i32,&'static str>,
    ledger:NumericAuthority,
    planning_tokens:Vec<u64>,
}

/// Shared nonactor identities must be identical replicas; actor identities
/// are unique across all actual residents. Creation lane is independent of
/// the current worker. Stable and numeric cursor proofs are checked before
/// any row or Cell is moved.
fn handoff_proof(c:&NativeMovementCustody)->Result<HandoffProof,String>{
    let frontier=c.coordinator.map().frontier();
    let lanes=u16::try_from(c.workers.len()).map_err(|_|"too many lifecycle lanes")?;
    if lanes==0 || c.workers.len()!=c.coordinator.map().regions().len(){
        return Err("handoff requires all original movement workers".into());
    }
    let snapshots=c.workers.iter().enumerate().map(|(index,sim)|{
        let s=sim.federation_capture_native_lifecycle()?;
        if s.tick!=frontier||s.lane!=StableIdLane::new(index as u16,lanes).ok_or("invalid creation lane")?
            ||s.next_ordinal==0||!s.factories.is_empty(){
            return Err("handoff requires committed original creation lanes and no active Factory".into());
        }
        Ok::<_,String>(s)
    }).collect::<Result<Vec<_>,String>>()?;
    let planning_tokens=c.coordinator.certify_planning_order(&c.workers.iter().collect::<Vec<_>>())?;
    let shared=c.workers[0].federation_handoff_shared_state()?;
    let global=c.workers[0].federation_capture_native_global()?;
    for (index,sim) in c.workers.iter().enumerate().skip(1){
        let candidate=sim.federation_handoff_shared_state()?;
        if candidate!=shared||sim.federation_capture_native_global()?!=global {
            let owner=shared.owners.iter().find(|(name,digest)|candidate.owners.get(*name)!=Some(*digest))
                .map(|(&name,_)|name).unwrap_or("exact global House/session/production/teams/power/alliance/RNG/queue/Dummy");
            return Err(format!("handoff shared owner {owner} diverged on lane {index}; 12J reconciliation required"));
        }
    }
    let receipts:Vec<_>=snapshots.iter().map(|s|s.numeric).collect();
    let ledger=c.numeric.at_handoff(frontier,&receipts)?;
    let nonactors=|s:&NativeLifecycleSnapshot|s.numeric_objects.iter().filter(|(_,kind)|**kind!="actor")
        .map(|(&id,&kind)|(id,kind)).collect::<BTreeMap<_,_>>();
    let shared_numeric=nonactors(&snapshots[0]);
    let mut numeric_objects=shared_numeric.clone();
    if numeric_objects.keys().any(|&id|!ledger.visible_id_proven(id)){
        return Err("handoff shared native numeric ID lacks grant proof".into());
    }
    let mut entities=BTreeMap::new();
    let mut registry=BTreeMap::new();
    for s in &snapshots {
        if nonactors(s)!=shared_numeric||s.registry.len()!=s.entities.len(){
            return Err("handoff shared numeric census or actor registry differs".into());
        }
        for (&id,&kind) in &s.registry{
            let (origin,ordinal)=StableIdLane::decode(lanes,id).ok_or("invalid handoff stable identity")?;
            if kind!="EntityStore"||ordinal>=snapshots[usize::from(origin.owner())].next_ordinal
                || registry.insert(id,kind).is_some(){
                return Err("handoff stable identity missing creation proof or duplicated".into());
            }
        }
        for (&id,actor) in &s.entities{
            if !ledger.visible_id_proven(actor.numeric_id)
                || numeric_objects.insert(actor.numeric_id,"actor").is_some()
                || entities.insert(id,actor.clone()).is_some(){
                return Err("handoff actor has duplicate or unproven identity".into());
            }
        }
    }
    Ok(HandoffProof{snapshots,shared,global,entities,registry,numeric_objects,ledger,planning_tokens})
}

impl NativeLifecycleBridge {
    pub fn new(custody:NativeMovementCustody)->Self{
        Self{mode:Some(BridgeMode::Movement(custody)),terminal:false}
    }
    pub fn mode(&self)->LifecycleMode{
        if self.terminal{return LifecycleMode::Terminal;}
        match self.mode.as_ref(){
            Some(BridgeMode::Movement(c)) if !c.coordinator.poisoned()=>LifecycleMode::Movement,
            Some(BridgeMode::Exclusive(a)) if !a.poisoned()=>LifecycleMode::Exclusive,
            _=>LifecycleMode::Terminal,
        }
    }
    pub fn map(&self)->&NativeMapPartition{
        match self.mode.as_ref().expect("bridge retains its committed custody"){
            BridgeMode::Movement(c)=>c.coordinator.map(),
            BridgeMode::Exclusive(a)=>a.map(),
        }
    }
    /// Reuse the already implemented 12H.5 plan/admit/execute/publish API;
    /// no alternate worker scheduler, command rewrite, or cloned frame.
    pub fn movement_mut(&mut self)->Option<&mut NativeMovementCustody>{
        if self.mode()!=LifecycleMode::Movement{return None;}
        match self.mode.as_mut(){Some(BridgeMode::Movement(c))=>Some(c),_=>None}
    }
    pub fn exclusive(&self)->Option<&NativeLifecycleAuthority>{
        match self.mode.as_ref(){Some(BridgeMode::Exclusive(a))=>Some(a),_=>None}
    }

    /// No clock or map revision advances. The existing related-Foot barrier
    /// relocates actual native rows, managers, order and Cells to leader 0.
    /// Refuse divergent shared owners before mutation. Failure after the
    /// relocation commits is terminal, with the old map still published.
    pub fn enter_exclusive(&mut self)->Result<(),String>{
        if self.mode()!=LifecycleMode::Movement{return Err("handoff requires committed movement custody".into());}
        let Some(BridgeMode::Movement(c))=self.mode.as_mut() else {unreachable!()};
        let plan=c.coordinator.plan_exclusive_lifecycle()?;
        let proof=handoff_proof(c)?;
        self.terminal=true; // sticky on unwind as well as a failed post-check.
        let report=c.coordinator.rebalance_related_fixture(&plan,
            &mut c.workers.iter_mut().collect::<Vec<_>>());
        if let Err(reason)=report {
            self.terminal=c.coordinator.poisoned();
            return Err(reason);
        }
        let validation=(||{
            let after=c.workers.iter().enumerate().map(|(index,sim)|{
                let snapshot=sim.federation_capture_native_lifecycle()?;
                let prior=&proof.snapshots[index];
                if snapshot.tick!=prior.tick||snapshot.lane!=prior.lane
                    ||snapshot.next_ordinal!=prior.next_ordinal||snapshot.numeric!=prior.numeric
                    ||sim.federation_handoff_shared_state()?!=proof.shared
                    ||sim.federation_capture_native_global()?!=proof.global {
                    return Err("coalescence changed clock, cursor or retained shared owner".into());
                }
                let expected_tokens=if index==0 {proof.planning_tokens.as_slice()} else {&[]};
                if sim.federation_idle_planning_tokens()?.as_slice()!=expected_tokens {
                    return Err("coalescence changed native planning token order or ownership".into());
                }
                if index==0{
                    if snapshot.entities!=proof.entities||snapshot.registry!=proof.registry
                        ||snapshot.numeric_objects!=proof.numeric_objects{
                        return Err("coalescence did not retain complete actor/numeric census".into());
                    }
                    c.coordinator.map().verify_observation(&sim.federation_capture_native_map()?)?;
                }else if !snapshot.entities.is_empty()||!snapshot.registry.is_empty()
                    ||snapshot.numeric_objects!=prior.numeric_objects.iter().filter(|(_,kind)|**kind!="actor")
                        .map(|(&id,&kind)|(id,kind)).collect::<BTreeMap<_,_>>()
                    ||sim.federation_capture_native_map()?.cells.iter().any(|cell|
                        cell.raw_ground!=(0,None)||cell.raw_deck!=(0,None)||!cell.occupants.is_empty()){
                    return Err("coalescence left dynamic native ownership on parked lane".into());
                }
                Ok(snapshot)
            }).collect::<Result<Vec<_>,String>>()?;
            // Isolate leader from any process-wide Dummy alias, preserving
            // its real state. No parked copy can be used by the active world.
            let private=vera20k_core::map::resolved_terrain::SharedCellDummy::default();
            private.adopt_prepared_load_state(&c.workers[0].effective_shared_cell_dummy());
            c.workers[0].bind_shared_cell_dummy(private);
            let snapshot=c.workers[0].federation_capture_native_lifecycle()?;
            if snapshot!=after[0]{return Err("handoff Dummy isolation changed native state".into());}
            let frame=c.workers[0].federation_capture_native_map()?;
            c.coordinator.map().verify_observation(&frame)?;
            let footprints=footprints(&snapshot,&frame,c.coordinator.map())?;
            let global=NativeGlobalAuthority::new(c.workers[0].federation_capture_native_global()?,
                c.coordinator.map().regions().len())?;
            Ok::<_,String>((snapshot,after.into_iter().skip(1).collect::<Vec<_>>(),footprints,global))
        })();
        let (snapshot,parked_snapshots,footprints,global)=match validation{
            Ok(v)=>v,
            Err(reason)=>{c.coordinator.abort();return Err(reason);}
        };
        let Some(BridgeMode::Movement(NativeMovementCustody{coordinator,mut workers,rules,..}))=self.mode.take()
            else{unreachable!()};
        let map=coordinator.into_lifecycle_map();
        let handoff_frontier=Some(map.frontier());
        let simulation=workers.remove(0);
        self.mode=Some(BridgeMode::Exclusive(NativeLifecycleAuthority{
            simulation,rules,numeric:proof.ledger,map,snapshot,footprints,global,poisoned:false,uncommitted_end:None,
            parked:workers,parked_snapshots,parked_shared:Some(proof.shared),parked_global:Some(proof.global),handoff_frontier,
        }));
        self.terminal=false;
        Ok(())
    }

    /// Request a complete global turn (including empty input: native AI may
    /// still act). From Movement, acquire the 12H.5 coalescence barrier
    /// first. From Exclusive, continue the original writer and ledger.
    /// The ordinary worker entry cannot run a parallel House copy while
    /// this bridge owns the worlds.
    pub fn advance_global_turn(&mut self,commands:&[CommandEnvelope],tick_ms:u32,numeric_demand:u32)
        ->Result<LifecyclePublication,String>{
        match self.mode(){
            LifecycleMode::Movement=>{
                let Some(BridgeMode::Movement(c))=self.mode.as_ref() else{unreachable!()};
                let leader=c.workers.first().ok_or("global rendezvous has no native leader")?;
                validate_global_ingress(leader,c.coordinator.map().frontier(),commands,tick_ms,numeric_demand)?;
                self.enter_exclusive()?;
            }
            LifecycleMode::Exclusive=>{},
            LifecycleMode::Terminal=>return Err("global rendezvous is terminal".into()),
        }
        self.advance_exclusive(commands,tick_ms,numeric_demand)
    }

    /// Acquire the same 12J authority before executing regional computation.
    /// Unsupported native RNG/diagnostic mode is rejected before ownership
    /// moves, grants are issued, or any global/region frame is executed.
    pub fn advance_regional_global_turn(&mut self,commands:&[CommandEnvelope],tick_ms:u32,numeric_demand:u32)
        ->Result<LifecyclePublication,String>{
        match self.mode(){
            LifecycleMode::Movement=>{
                let Some(BridgeMode::Movement(c))=self.mode.as_ref() else{unreachable!()};
                let leader=c.workers.first().ok_or("regional rendezvous has no native leader")?;
                if !leader.federation_regional_movement_available(){
                    return Err("regional movement requires native separate turn streams and no sleep-check diagnostics".into());
                }
                validate_global_ingress(leader,c.coordinator.map().frontier(),commands,tick_ms,numeric_demand)?;
                self.enter_exclusive()?;
            }
            LifecycleMode::Exclusive=>{},
            LifecycleMode::Terminal=>return Err("regional rendezvous is terminal".into()),
        }
        let Some(BridgeMode::Exclusive(a))=self.mode.as_mut() else{unreachable!()};
        a.advance_regional(commands,tick_ms,numeric_demand)
    }

    pub fn advance_exclusive(&mut self,commands:&[CommandEnvelope],tick_ms:u32,numeric_demand:u32)
        ->Result<LifecyclePublication,String>{
        if self.mode()!=LifecycleMode::Exclusive{return Err("native lifecycle bridge has no active exclusive authority".into());}
        let Some(BridgeMode::Exclusive(a))=self.mode.as_mut() else{unreachable!()};
        a.advance(commands,tick_ms,numeric_demand)
    }

    /// Only zero-turn reversal is proven here. After any exclusive native
    /// frame, parked House/RNG/session inputs are stale even if no actor was
    /// born. Never set their clocks forward, replay the frame, or copy the
    /// leader's globals without the 12J ownership/reconciliation contract.
    pub fn resume_movement(&mut self)->Result<(),String>{
        if self.mode()!=LifecycleMode::Exclusive{return Err("resume requires healthy exclusive custody".into());}
        let Some(BridgeMode::Exclusive(a))=self.mode.as_ref() else{unreachable!()};
        if a.handoff_frontier!=Some(a.map.frontier()){
            return Err("exclusive frontier advanced; read-only global publication is not native worker catch-up or a regional single-writer phase contract".into());
        }
        let proof=(||{
            a.verify_parked()?;
            if a.simulation.federation_capture_native_lifecycle()?!=a.snapshot
                ||a.simulation.federation_capture_native_global()?!=*a.global.committed()
                ||a.parked_shared.as_ref()!=Some(&a.simulation.federation_handoff_shared_state()?) {
                return Err("exclusive leader changed since zero-turn handoff".into());
            }
            a.map.verify_observation(&a.simulation.federation_capture_native_map()?)?;
            a.simulation.federation_native_navigation_input()
        })();
        let navigation=match proof{
            Ok(navigation)=>navigation,
            Err(reason)=>{self.terminal=true;return Err(reason);}
        };
        let planning_order=a.simulation.federation_idle_planning_tokens()?;
        let identities=a.snapshot.entities.iter().map(|(&id,actor)|(id,actor.numeric_id)).collect();
        let session=a.snapshot.numeric.grant.session;
        let dummy=a.snapshot.shared_dummy;
        let Some(BridgeMode::Exclusive(NativeLifecycleAuthority{simulation,rules,numeric,map,parked,..}))=self.mode.take()
            else{unreachable!()};
        let mut workers=Vec::with_capacity(parked.len()+1);
        workers.push(simulation);workers.extend(parked);
        // Fresh ticket identity invalidates every plan from prior custody;
        // canonical Cell revisions and halos remain in the same map.
        self.mode=Some(BridgeMode::Movement(NativeMovementCustody{
            coordinator:NativeCohortCoordinator::resume_lifecycle_map(map,identities,session,dummy,navigation,planning_order),workers,rules,numeric,
        }));
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::world_ownership::CellRect;
    use vera20k_core::{rules::ini_parser::IniFile,sim::{intern::InternedId,house_state::HouseState,
        world::native_namespace::{NativeDictionary,NativeNamespacePlan}}};

    use crate::native_cohort::{advance_worker,CohortPlan};
    use vera20k_core::sim::world::native_residency::native_worker_tests::{bootstrap_at,receiver};

    fn movement_fixture()->(NativeLifecycleBridge,InternedId,u64,u64){
        let (a,rules,house,left,right,boot)=bootstrap_at((6,8),(26,24));
        (movement_fixture_from(a,rules,right,boot),house,left,right)
    }

    fn movement_fixture_from(mut a:Simulation,rules:RuleSet,right:u64,boot:NativeNumericBootstrap)->NativeLifecycleBridge{
        // Shared startup evidence is established BEFORE the first movement
        // barrier, not repaired by copying globals during a live handoff.
        a.take_lifecycle_outputs_for_test();
        let mut b=receiver(&a,&rules,boot);
        if a.federation_capture_native_global().unwrap().team_driver_attached{
            vera20k_core::headless_scenario::attach_sim_drivers(&mut b);
        }
        b.set_playfield_bounds_for_test(a.playfield_bounds());
        b.set_playfield_size_height_for_test(a.playfield_size_height());
        *b.scenario_rng_mut_for_test()=a.scenario_rng().clone();
        *b.main_rng_mut_for_test()=a.main_rng().clone();
        *b.mapgen_rng_mut_for_test()=a.mapgen_rng().clone();
        *b.fog_mut_for_test()=a.fog().clone();
        let frame=a.federation_capture_native_map().unwrap();
        let layout=WorldOwnership::new(CellRect{x0:0,y0:0,x1:i32::from(frame.width),y1:i32::from(frame.height)},2,1).unwrap();
        let mut coordinator=NativeCohortCoordinator::new(NativeMapPartition::bootstrap(layout,2,&frame).unwrap());
        let split=coordinator.plan_related_fixture(&[&a,&b],&[],2).unwrap();
        assert_eq!(split.cohort_count(),2);
        assert_eq!(coordinator.rebalance_related_fixture(&split,&mut [&mut a,&mut b]).unwrap().moved,
            vec![(right,0,1)]);
        let custody=NativeMovementCustody{coordinator,workers:vec![a,b],rules,numeric:NumericAuthority::new(boot).unwrap()};
        NativeLifecycleBridge::new(custody)
    }

    fn refs(c:&NativeMovementCustody)->Vec<&Simulation>{c.workers.iter().collect()}

    fn movement_plan(c:&NativeMovementCustody,commands:&[CommandEnvelope])->CohortPlan{
        c.coordinator.plan_related_fixture(&refs(c),commands,2).unwrap()
    }

    #[test]
    fn native_lifecycle_handoff_coalesces_actual_split_workers_and_parks_original_cursors(){
        let (mut bridge,house,left,right)=movement_fixture();
        let proof=handoff_proof(bridge.movement_mut().unwrap()).unwrap();
        let revision=bridge.map().globals_revision();
        let seam=bridge.map().owned_at((26,24)).unwrap().1.clone();
        bridge.enter_exclusive().unwrap();
        assert_eq!(bridge.mode(),LifecycleMode::Exclusive);
        assert!(bridge.movement_mut().is_none());
        let a=bridge.exclusive().unwrap();
        assert_eq!(a.snapshot().entities,proof.entities);
        assert_eq!(a.snapshot().numeric_objects,proof.numeric_objects);
        assert_eq!(a.snapshot().next_ordinal,proof.snapshots[0].next_ordinal);
        assert_eq!(a.parked_snapshots()[0].next_ordinal,proof.snapshots[1].next_ordinal);
        assert_eq!(a.parked_snapshots()[0].numeric,proof.snapshots[1].numeric);
        assert!(a.parked_snapshots()[0].entities.is_empty());
        assert_eq!(bridge.map().frontier(),0);
        assert_eq!(bridge.map().globals_revision(),revision);
        assert_eq!(bridge.map().owned_at((26,24)).unwrap().1,&seam);
        let parked=a.parked_snapshots().to_vec();
        let cmd=CommandEnvelope::new(house,1,Command::Move{entity_id:right,target_rx:24,target_ry:24});
        let out=bridge.advance_exclusive(&[cmd],33,64).unwrap();
        assert_eq!(out.tick,1);
        assert_eq!(bridge.exclusive().unwrap().parked_snapshots(),parked.as_slice());
        assert!(bridge.exclusive().unwrap().snapshot().entities.contains_key(&left));
        assert!(bridge.resume_movement().is_err(),"parked clocks must not be fabricated");
        assert_eq!(bridge.mode(),LifecycleMode::Exclusive);
        assert_eq!(bridge.advance_exclusive(&[],33,64).unwrap().tick,2);
        assert_map(bridge.exclusive().unwrap());
    }

    #[test]
    fn native_lifecycle_zero_turn_resume_invalidates_old_plans_and_executes_native_cohort(){
        let (mut bridge,house,left,right)=movement_fixture();
        let old=movement_plan(bridge.movement_mut().unwrap(),&[]);
        bridge.enter_exclusive().unwrap();
        bridge.resume_movement().unwrap();
        assert_eq!(bridge.mode(),LifecycleMode::Movement);
        let c=bridge.movement_mut().unwrap();
        assert!(c.coordinator.rebalance_related_fixture(&old,&mut c.workers.iter_mut().collect::<Vec<_>>()).is_err());
        let commands=[
            CommandEnvelope::new(house,1,Command::Move{entity_id:left,target_rx:9,target_ry:8}),
            CommandEnvelope::new(house,1,Command::Move{entity_id:right,target_rx:29,target_ry:24}),
        ];
        let plan=movement_plan(c,&commands);
        assert_eq!(plan.cohort_count(),2);
        c.coordinator.rebalance_related_fixture(&plan,&mut c.workers.iter_mut().collect::<Vec<_>>()).unwrap();
        let views:Vec<_>=c.workers.iter().collect();
        let ticket=c.coordinator.admit(plan,&views).unwrap();
        let reports=c.workers.iter_mut().zip(commands.iter()).map(|(sim,cmd)|
            advance_worker(&ticket,sim,&c.rules,std::slice::from_ref(cmd),33).unwrap()).collect();
        c.coordinator.commit(ticket,reports).unwrap();
        assert_eq!(c.coordinator.map().frontier(),1);
        assert!(c.workers[0].entities().get(left).is_some());
        assert!(c.workers[1].entities().get(right).is_some());
    }

    #[test]
    fn native_lifecycle_handoff_house_divergence_rejected_before_any_relocation(){
        let (mut bridge,house,_,right)=movement_fixture();
        let c=bridge.movement_mut().unwrap();
        c.workers[1].houses_mut_for_test().get_mut(&house).unwrap().economy_mut().add_credits(17);
        let prior=c.workers.iter().map(|w|w.federation_capture_native_lifecycle().unwrap()).collect::<Vec<_>>();
        let rejection=bridge.enter_exclusive().unwrap_err();
        assert!(rejection.contains("shared owner"),"{rejection}");
        assert_eq!(bridge.mode(),LifecycleMode::Movement);
        let c=bridge.movement_mut().unwrap();
        assert_eq!(c.coordinator.map().frontier(),0);
        assert!(c.workers[1].entities().get(right).is_some());
        assert_eq!(c.workers.iter().map(|w|w.federation_capture_native_lifecycle().unwrap()).collect::<Vec<_>>(),prior);
    }

    #[test]
    fn native_lifecycle_handoff_then_actual_native_structure_birth_uses_original_ledger(){
        let rules=lifecycle_rules();
        let mut a=Simulation::with_seed(17);
        a.bind_shared_cell_dummy(vera20k_core::map::resolved_terrain::SharedCellDummy::default());
        a.intern_rule_type_ids(&rules);
        let house=a.intern("Americans");
        let dictionary=NativeDictionary::from_interner(a.interner()).unwrap();
        a.federation_install_namespace(&NativeNamespacePlan{lane:StableIdLane::new(0,2).unwrap(),dictionary}).unwrap();
        vera20k_core::sim::arena_fixture::flat_arena(&mut a,&rules);
        a.register_house(HouseState::new(house,0,None,true,50_000,10));
        a.resolve_type_handles(&rules);
        let left=a.spawn_object("TESTM",house,6,8,0,&rules).unwrap();
        let right=a.spawn_object("TESTM",house,26,24,0,&rules).unwrap();
        let boot=a.federation_seal_numeric_bootstrap(48).unwrap();
        let mut bridge=movement_fixture_from(a,rules,right,boot);
        bridge.enter_exclusive().unwrap();
        let parked=bridge.exclusive().unwrap().parked_snapshots().to_vec();
        let next_ordinal=bridge.exclusive().unwrap().snapshot().next_ordinal;
        let mut publication=bridge.advance_exclusive(&[CommandEnvelope::new(house,1,Command::DeployMcv{entity_id:right})],33,256).unwrap();
        let mut born_structure=None;
        let mut retired=false;
        for _ in 0..300{
            retired|=publication.delta.retired.contains(&right);
            for &id in &publication.delta.born{
                let after=bridge.exclusive().unwrap().snapshot();
                if let Some(actor)=after.entities.get(&id).filter(|actor|actor.category==EntityCategory::Structure){
                    let (origin,ordinal)=StableIdLane::decode(2,id).unwrap();
                    assert_eq!(origin.owner(),0);
                    assert!(ordinal>=next_ordinal);
                    assert!(actor.numeric_id as u32>boot.reserved_through);
                    assert!(publication.delta.numeric_born.contains(&actor.numeric_id));
                    born_structure=Some(id);
                }
            }
            if retired&&born_structure.is_some(){break;}
            publication=bridge.advance_exclusive(&[],33,256).unwrap();
        }
        assert!(retired);
        let a=bridge.exclusive().unwrap();
        let structure=born_structure.expect("native lifecycle after handoff must create real structure");
        assert!(!a.building_footprint(structure).unwrap().members.is_empty());
        assert!(a.snapshot().entities.contains_key(&left));
        assert_eq!(a.parked_snapshots(),parked.as_slice());
        assert!(bridge.resume_movement().is_err());
        assert_map(bridge.exclusive().unwrap());
    }

    #[test]
    fn native_lifecycle_handoff_at_nonzero_committed_frontier_keeps_original_map(){
        // Identical empty lanes isolate actual advanced clocks and numeric
        // ledger continuity from the future nonidentical House merge problem.
        let rules=RuleSet::from_ini(&IniFile::from_str("[Clear]\nBuildable=yes\nTrack=100%\nWheel=100%\n")).unwrap();
        let mut a=Simulation::with_seed(41);
        a.bind_shared_cell_dummy(vera20k_core::map::resolved_terrain::SharedCellDummy::default());
        a.intern_rule_type_ids(&rules);
        let house=a.intern("FixtureHouse");
        let dictionary=NativeDictionary::from_interner(a.interner()).unwrap();
        a.federation_install_namespace(&NativeNamespacePlan{lane:StableIdLane::new(0,2).unwrap(),dictionary}).unwrap();
        vera20k_core::sim::arena_fixture::flat_arena(&mut a,&rules);
        a.register_house(HouseState::new(house,0,None,true,100,10));
        a.make_house_multiplay_passive(house);
        a.resolve_type_handles(&rules);
        let boot=a.federation_seal_numeric_bootstrap(47).unwrap();
        let mut b=receiver(&a,&rules,boot);
        b.set_playfield_bounds_for_test(a.playfield_bounds());
        b.set_playfield_size_height_for_test(a.playfield_size_height());
        *b.scenario_rng_mut_for_test()=a.scenario_rng().clone();
        *b.main_rng_mut_for_test()=a.main_rng().clone();
        *b.mapgen_rng_mut_for_test()=a.mapgen_rng().clone();
        *b.fog_mut_for_test()=a.fog().clone();
        let frame=a.federation_capture_native_map().unwrap();
        let layout=WorldOwnership::new(CellRect{x0:0,y0:0,x1:i32::from(frame.width),y1:i32::from(frame.height)},2,1).unwrap();
        let mut coordinator=NativeCohortCoordinator::new(NativeMapPartition::bootstrap(layout,2,&frame).unwrap());
        let mut numeric=NumericAuthority::new(boot).unwrap();
        numeric.admit(0,&mut [&mut a,&mut b],&[0,0]).unwrap();
        let plan=coordinator.plan_exclusive_lifecycle().unwrap();
        coordinator.rebalance_related_fixture(&plan,&mut [&mut a,&mut b]).unwrap();
        let ticket=coordinator.admit(plan,&[&a,&b]).unwrap();
        let reports=vec![advance_worker(&ticket,&mut a,&rules,&[],33).unwrap(),
            advance_worker(&ticket,&mut b,&rules,&[],33).unwrap()];
        coordinator.commit(ticket,reports).unwrap();
        let revision=coordinator.map().globals_revision();
        let mut bridge=NativeLifecycleBridge::new(NativeMovementCustody{coordinator,workers:vec![a,b],rules,numeric});
        bridge.enter_exclusive().unwrap();
        assert_eq!(bridge.map().frontier(),1);
        assert_eq!(bridge.map().globals_revision(),revision);
        assert_eq!(bridge.exclusive().unwrap().snapshot().tick,1);
        assert_eq!(bridge.exclusive().unwrap().parked_snapshots()[0].tick,1);
        assert_eq!(bridge.advance_exclusive(&[],33,32).unwrap().tick,2);
        assert_eq!(bridge.exclusive().unwrap().parked_snapshots()[0].tick,1);
    }

    #[test]
    fn native_lifecycle_delta_retains_foreign_creation_lane_but_cannot_birth_from_it(){
        // Use an actual handoff census, then inject a certified inherited
        // foreign identity and a forged subsequent birth at the delta boundary.
        let (mut bridge,_,left,_)=movement_fixture();
        bridge.enter_exclusive().unwrap();
        let mut before=bridge.exclusive().unwrap().snapshot().clone();
        let foreign=StableIdLane::new(1,2).unwrap().id_at(1).unwrap();
        let mut actor=before.entities.remove(&left).unwrap();actor.id=foreign;
        before.entities.insert(foreign,actor);
        let kind=before.registry.remove(&left).unwrap();before.registry.insert(foreign,kind);
        let mut after=before.clone();after.tick+=1;
        let grant=GrantRow{lane:0,demand:0,before:before.numeric,replacement:None,after:before.numeric};
        let empty=Footprints::new();
        assert!(delta(&before,&after,&grant,&empty,&empty).is_ok());
        let mut missing=before.clone();missing.registry.remove(&foreign);missing.entities.remove(&foreign);
        assert!(delta(&missing,&after,&grant,&empty,&empty).is_err());
    }

    // Four authored synthetic Houses: two human owners and two Original
    // Hard AI owners. Native driver attachment follows the actual headless
    // loader rather than substituting a simplified coordinator AI.
    fn global_fixture(lanes:u16)->(Simulation,RuleSet,[InternedId;4],u64,NativeNumericBootstrap){
        use vera20k_core::sim::{house_state::HouseDifficulty,scenario_session::ScenarioGameMode};
        let rules=lifecycle_rules();
        let mut a=Simulation::with_seed(17);
        a.bind_shared_cell_dummy(vera20k_core::map::resolved_terrain::SharedCellDummy::default());
        a.session_mut_for_test().set_game_mode(ScenarioGameMode::Skirmish);
        a.intern_rule_type_ids(&rules);
        let country=a.intern("Americans");
        let owners=[a.intern("FixtureA"),a.intern("FixtureB"),a.intern("FixtureC"),a.intern("FixtureD")];
        a.session_mut_for_test().set_current_house_for_test(Some(owners[0]));
        let dictionary=NativeDictionary::from_interner(a.interner()).unwrap();
        a.federation_install_namespace(&NativeNamespacePlan{lane:StableIdLane::new(0,lanes).unwrap(),dictionary}).unwrap();
        vera20k_core::sim::arena_fixture::flat_arena(&mut a,&rules);
        for (index,&owner) in owners.iter().enumerate(){
            let mut h=HouseState::new(owner,0,Some(country),index<2,10_000,10);
            if index>=2{
                h.set_difficulty_from_rules_for_test(HouseDifficulty::Hard,&rules.general,
                    rules.country_difficulty_biases("Americans"),a.session().rule_policy(),index as i32,0);
                h.restart_strategy_timer_for_test(0,0);
            }
            a.register_house(h);
        }
        vera20k_core::headless_scenario::attach_sim_drivers(&mut a);
        a.resolve_type_handles(&rules);
        let mut right=0;
        for (index,(rx,ry)) in [(6,8),(26,24),(7,24),(10,14)].into_iter().enumerate(){
            let actor=a.spawn_object("TESTM",owners[index],rx,ry,0,&rules).unwrap();
            if index==1{right=actor;}
        }
        // These authored MCVs are the actual BaseUnit tracked in the short
        // game elimination gate. The country belongs to a real noncivilian side.
        assert!(rules.general.base_unit_types.iter().any(|id|id=="TESTM"));
        assert!(rules.country_side_index("Americans").is_some());
        assert_ne!(rules.country_side_index("Americans"),rules.side_index("Civilian"));
        let boot=a.federation_seal_numeric_bootstrap(71).unwrap();
        (a,rules,owners,right,boot)
    }

    fn global_single()->(NativeLifecycleAuthority,[InternedId;4]){
        let (a,rules,owners,_,boot)=global_fixture(1);
        let frame=a.federation_capture_native_map().unwrap();
        let layout=WorldOwnership::new(CellRect{x0:0,y0:0,x1:i32::from(frame.width),y1:i32::from(frame.height)},2,1).unwrap();
        (NativeLifecycleAuthority::bootstrap(a,rules,boot,layout,2).unwrap(),owners)
    }

    pub(crate) fn regional_single()->(NativeLifecycleAuthority,[InternedId;4],u64,u64){
        let (mut a,rules,owners,right,boot)=global_fixture(1);
        a.separate_turn_streams(true);
        let left=a.federation_capture_native_lifecycle().unwrap().entities.values()
            .find(|actor|actor.owner==owners[0]).unwrap().id;
        let frame=a.federation_capture_native_map().unwrap();
        let layout=WorldOwnership::new(CellRect{x0:0,y0:0,x1:i32::from(frame.width),y1:i32::from(frame.height)},2,1).unwrap();
        (NativeLifecycleAuthority::bootstrap(a,rules,boot,layout,2).unwrap(),owners,left,right)
    }

    pub(crate) fn terminal_single()->NativeLifecycleAuthority{
        let (mut a,rules,_,_,boot)=global_fixture(1);
        a.separate_turn_streams(true);
        a.set_quit_requested_for_test(true);
        let frame=a.federation_capture_native_map().unwrap();
        let layout=WorldOwnership::new(CellRect{x0:0,y0:0,x1:i32::from(frame.width),y1:i32::from(frame.height)},2,1).unwrap();
        NativeLifecycleAuthority::bootstrap(a,rules,boot,layout,2).unwrap()
    }

    #[test]
    fn native_region_phase_matches_native_movement_and_one_global_writer(){
        let (mut actual,owners,left,right)=regional_single();
        let (mut expected,_,_,_)=regional_single();
        let mut active_regions=BTreeSet::new();
        let mut computed=0;
        for tick in 1..=24{
            let commands=if tick==1{
                vec![
                    CommandEnvelope::new(owners[0],tick,Command::Move{entity_id:left,target_rx:18,target_ry:8}),
                    CommandEnvelope::new(owners[1],tick,Command::Move{entity_id:right,target_rx:14,target_ry:24}),
                    CommandEnvelope::new(owners[0],tick,Command::Ally{house_index:1}),
                ]
            }else{vec![]};
            let a=actual.advance_regional(&commands,33,512).unwrap();
            let b=expected.advance(&commands,33,512).unwrap();
            let phase=a.regional_phase.as_ref().unwrap();
            if tick==1{
                assert!(phase.admission.logic_entries>=4);
                let admitted:BTreeSet<_>=phase.admission.batches.iter().filter_map(|b|b.owner).collect();
                assert_eq!(admitted,BTreeSet::from([0,1]));
            }
            let report=&phase.movement;
            for batch in &report.batches{
                if let Some(owner)=batch.owner{active_regions.insert(owner);}
            }
            computed+=report.candidates;
            assert!(b.regional_phase.is_none() && b.regional_combat.is_none() && b.regional_effects.is_none());
            assert!(a.regional_combat.is_some());
            let effects=a.regional_effects.as_ref().unwrap();
            assert_eq!(effects.audit.start_tick,tick-1);
            assert_eq!(effects.snapshot.tick,tick);
            assert_eq!(effects.audit.stages,vera20k_core::sim::world::native_region_effects::NativeEffectStage::ORDER);
            let reference:BTreeMap<_,_>=expected.simulation.state_hash_owners().into_iter().collect();
            for (owner,digest) in &effects.snapshot.owner_digests{
                assert_eq!(reference.get(owner),Some(digest));
            }
            assert!(effects.snapshot.owner_digests.contains_key("fog_alliances"));
            assert!(effects.snapshot.owner_digests.contains_key("super_weapons"));
            assert!(effects.snapshot.owner_digests.contains_key("map_objects"));
            assert_eq!(a.global.audit,b.global.audit);
            assert_eq!(a.global.snapshot,b.global.snapshot);
            assert_eq!(a.delta,b.delta);
            assert_eq!(a.admitted_commands,b.admitted_commands);
            assert_eq!(actual.snapshot(),expected.snapshot());
            assert_map(&actual);
            actual.map().verify_observation(&expected.simulation.federation_capture_native_map().unwrap()).unwrap();
        }
        assert!(computed>0,"fixture must exercise actual native movement decisions");
        assert_eq!(active_regions,BTreeSet::from([0,1]),"both canonical regions must perform actual work");
    }

    #[test]
    fn native_region_effects_vision_is_a_current_committed_canonical_projection(){
        let (mut actual,owners,left,_)=regional_single();
        let initial=actual.vision_for_region(0,0).unwrap();
        assert!(actual.vision_for_region(2,0).is_none());
        assert!(actual.vision_for_region(0,1).is_none());
        let first=actual.advance_regional(&[CommandEnvelope::new(owners[0],1,
            Command::Move{entity_id:left,target_rx:18,target_ry:8})],33,512).unwrap();
        let snapshot=first.regional_effects.unwrap().snapshot;
        let projections:Vec<_>=(0..2).map(|region|actual.vision_for_region(region,1).unwrap()).collect();
        let mut seen=BTreeSet::new();
        for projection in &projections {
            assert_eq!(projection.tick,1);
            for &(x,y) in &projection.cells {
                assert!(seen.insert((x,y)));
                assert_eq!(actual.map.owned_at((x,y)).unwrap().0,projection.region);
            }
            for viewer in &projection.viewers {
                let plane=actual.simulation.fog().by_owner().get(&viewer.viewer).unwrap();
                assert_eq!(viewer.flags.len(),projection.cells.len());
                for (&(x,y),&flags) in projection.cells.iter().zip(&viewer.flags) {
                    if x<plane.width() && y<plane.height() {
                        assert_eq!(flags,Some(u8::from(plane.is_revealed(x,y)) |
                            (u8::from(plane.is_visible(x,y))<<1) |
                            (u8::from(plane.is_gap_covered(x,y))<<2) |
                            (u8::from(plane.is_gap_fog(x,y))<<3)));
                    } else { assert_eq!(flags,None); }
                }
            }
        }
        assert_eq!(seen.len(),actual.map.regions().iter().map(|r|r.owned().count()).sum::<usize>());
        assert!(!projections[0].viewers.is_empty());
        assert!(actual.vision_for_region(0,0).is_none());
        actual.advance_regional(&[],33,512).unwrap();
        assert!(actual.vision_for_region(0,1).is_none());
        assert_eq!(initial.tick,0);
        assert_eq!(snapshot.tick,1);
        assert_eq!(projections[0].tick,1);
    }

    // Authored combat rules only: production attacks go through the actual
    // native command ingress, FireAt, BulletClass and Warhead receivers.
    fn combat_fixture()->(NativeLifecycleAuthority,[InternedId;2],[u64;4]){
        let ini=vera20k_core::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n[VehicleTypes]\n0=TESTG\n1=TESTV\n\
             [TESTG]\nStrength=600\nArmor=heavy\nSpeed=5\nROT=10\nTurret=yes\nPrimary=TESTW\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [TESTV]\nStrength=250\nArmor=heavy\nSpeed=5\nROT=5\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [Weapons]\n0=TESTW\n[TESTW]\nDamage=100\nROF=15\nRange=10\nProjectile=TESTP\nWarhead=TESTWH\nSpeed=40\n\
             [Projectiles]\n0=TESTP\n[TESTP]\nSpeed=40\n\
             [Warheads]\n0=TESTWH\n[TESTWH]\nCellSpread=1.5\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n");
        let rules=RuleSet::from_ini(&ini).unwrap();
        let mut sim=Simulation::with_seed(31);
        sim.bind_shared_cell_dummy(vera20k_core::map::resolved_terrain::SharedCellDummy::default());
        sim.separate_turn_streams(true);
        sim.intern_rule_type_ids(&rules);
        let country=sim.intern("Americans");
        let owners=[sim.intern("FixtureA"),sim.intern("FixtureB")];
        let dictionary=NativeDictionary::from_interner(sim.interner()).unwrap();
        sim.federation_install_namespace(&NativeNamespacePlan{lane:StableIdLane::new(0,1).unwrap(),dictionary}).unwrap();
        vera20k_core::sim::arena_fixture::flat_arena(&mut sim,&rules);
        for &owner in &owners{
            sim.register_house(HouseState::new(owner,0,Some(country),true,10_000,10));
        }
        sim.resolve_type_handles(&rules);
        let left=sim.spawn_object("TESTG",owners[0],12,16,0,&rules).unwrap();
        let right=sim.spawn_object("TESTG",owners[1],19,24,0,&rules).unwrap();
        let victim_right=sim.spawn_object("TESTV",owners[1],16,16,0,&rules).unwrap();
        let victim_left=sim.spawn_object("TESTV",owners[0],15,24,0,&rules).unwrap();
        // A second victim is on the opposite side of the actual center.
        sim.spawn_object("TESTV",owners[1],15,16,0,&rules).unwrap();
        let boot=sim.federation_seal_numeric_bootstrap(523).unwrap();
        let frame=sim.federation_capture_native_map().unwrap();
        let layout=WorldOwnership::new(CellRect{x0:0,y0:0,x1:i32::from(frame.width),y1:i32::from(frame.height)},2,1).unwrap();
        (NativeLifecycleAuthority::bootstrap(sim,rules,boot,layout,2).unwrap(),owners,[left,right,victim_right,victim_left])
    }

    #[test]
    fn native_region_combat_attack_and_area_damage_match_the_native_frame(){
        use vera20k_core::sim::world::native_region_combat::{NativeRegionCombatEvent,NativeDamageTarget};
        let (mut actual,owners,actors)=combat_fixture();
        let (mut control,other,ids)=combat_fixture();
        assert_eq!((owners,actors),(other,ids));
        let mut flights=0;
        let mut actual_receivers=0;
        let mut cross_impacts=0;
        let mut cross_receivers=0;
        let mut flight_owners=BTreeSet::new();
        for tick in 1..=100{
            let commands=if tick==1{
                vec![
                    CommandEnvelope::new(owners[0],tick,Command::ForceAttackCell{
                        attacker_id:actors[0],target_rx:16,target_ry:16}),
                    CommandEnvelope::new(owners[1],tick,Command::Attack{
                        attacker_id:actors[1],target_id:actors[3]}),
                ]
            }else{vec![]};
            let a=actual.advance_regional(&commands,33,1024).unwrap();
            let b=control.advance(&commands,33,1024).unwrap();
            assert_eq!(a.delta,b.delta);
            assert_eq!(a.admitted_commands,b.admitted_commands);
            assert_eq!(a.global.audit,b.global.audit);
            assert_eq!(a.global.snapshot,b.global.snapshot);
            assert_eq!(actual.snapshot(),control.snapshot());
            actual.map().verify_observation(&control.simulation.federation_capture_native_map().unwrap()).unwrap();
            let combat=a.regional_combat.as_ref().unwrap();
            assert!(b.regional_combat.is_none());
            cross_impacts+=combat.cross_region_impacts;
            cross_receivers+=combat.cross_region_receivers;
            for event in &combat.events{
                match event{
                    NativeRegionCombatEvent::FlightPlans(batch)=>{
                        flights+=batch.rows.len();
                        flight_owners.extend(batch.rows.iter().filter_map(|row|row.flight_owner));
                    }
                    NativeRegionCombatEvent::ReceiverBegin(route)
                        if matches!(route.target,NativeDamageTarget::Entity(_))=>actual_receivers+=1,
                    _=>{},
                }
            }
            if flights>0&&flight_owners.len()==2&&cross_impacts>0&&cross_receivers>0&&actual_receivers>0{
                break;
            }
        }
        assert!(flights>0 && actual_receivers>0,"real Bullet and receiver paths must execute");
        assert_eq!(flight_owners,BTreeSet::from([0,1]),"both canonical chunks must schedule real flights");
        assert!(cross_impacts>0 && cross_receivers>0,"must observe actual cross-cut launch/impact and splash receiver");
        assert_map(&actual);
    }

    #[test]
    fn native_region_phase_rejects_shared_rng_before_handoff(){
        let (a,rules,owners,right,boot)=global_fixture(2);
        let mut bridge=movement_fixture_from(a,rules,right,boot);
        for worker in &mut bridge.movement_mut().unwrap().workers{
            worker.separate_turn_streams(false);
        }
        let command=CommandEnvelope::new(owners[0],1,Command::Ally{house_index:1});
        assert!(bridge.advance_regional_global_turn(&[command],33,512).is_err());
        assert_eq!(bridge.mode(),LifecycleMode::Movement);
        assert_eq!(bridge.map().frontier(),0);
        assert!(bridge.movement_mut().unwrap().workers[1].entities().get(right).is_some());
    }

    #[test]
    fn native_region_phase_bridge_parks_native_workers(){
        let (a,rules,owners,right,boot)=global_fixture(2);
        let mut bridge=movement_fixture_from(a,rules,right,boot);
        for worker in &mut bridge.movement_mut().unwrap().workers{
            worker.separate_turn_streams(true);
        }
        let out=bridge.advance_regional_global_turn(&[
            CommandEnvelope::new(owners[0],1,Command::Ally{house_index:1}),
        ],33,512).unwrap();
        assert!(out.regional_phase.is_some());
        assert_eq!(out.global.snapshot.tick,1);
        let authority=bridge.exclusive().unwrap();
        assert_eq!(authority.parked_snapshots()[0].tick,0);
        assert_eq!(authority.parked[0].federation_capture_native_global().unwrap().tick,0);
        assert!(bridge.resume_movement().is_err());
        assert_eq!(bridge.advance_regional_global_turn(&[],33,512).unwrap().tick,2);
    }

    #[test]
    fn native_global_hard_ai_and_diplomacy_match_direct_native_frame(){
        use vera20k_core::{rules::vera_ai::AiProfile,sim::{house_state::HouseDifficulty,
            world::native_global::NativeGlobalAuditEvent}};
        let (mut authority,owners)=global_single();
        let (control,other)=global_single();
        assert_eq!(owners,other);
        let NativeLifecycleAuthority{simulation:mut direct,rules,numeric:mut ids,..}=control;
        let frozen=authority.global_for_region(1,0).unwrap();
        let mut strategies=BTreeSet::new();
        let mut saw_directed_alliance=false;
        for tick in 1..=4 {
            let batch=match tick{
                1=>vec![CommandEnvelope::new(owners[0],tick,Command::Ally{house_index:1})],
                2=>vec![CommandEnvelope::new(owners[1],tick,Command::Ally{house_index:0})],
                3=>vec![CommandEnvelope::new(owners[0],tick,Command::Ally{house_index:1})],
                _=>vec![],
            };
            let actual=authority.advance(&batch,33,512).unwrap();
            ids.admit(tick-1,&mut [&mut direct],&[512]).unwrap();
            let mut expected_audit=Vec::new();
            let mut expected={
                let mut tap=|event|expected_audit.push(event);
                let mut effects=FrameEffects::default().with_federation_global_audit(&mut tap);
                direct.advance_app_frame(&batch,&rules,33,TickLane::Ordinary,&mut effects).unwrap()
            };
            assert!(expected.tick.frame_committed);
            assert_eq!(actual.admitted_commands,expected.take_admitted_commands());
            assert_eq!(actual.global.audit,expected_audit);
            let driver_visits:Vec<_>=actual.global.audit.iter().filter_map(|event|match event{
                NativeGlobalAuditEvent::TeamDriverVisited{owner,..}=>Some(*owner),_=>None,
            }).collect();
            assert_eq!(driver_visits,owners.to_vec());
            assert_eq!(&*actual.global.snapshot,&direct.federation_capture_native_global().unwrap());
            assert_eq!(authority.snapshot(),&direct.federation_capture_native_lifecycle().unwrap());
            assert_eq!(authority.map().frontier(),tick);
            for event in &actual.global.audit{
                if let NativeGlobalAuditEvent::StrategyCompleted{owner,difficulty,profile,..}=event{
                    assert_eq!((*difficulty,*profile),(HouseDifficulty::Hard,AiProfile::Original));
                    assert!(owners[2..].contains(owner));
                    strategies.insert(*owner);
                }
            }
            if tick==1{
                saw_directed_alliance=actual.global.delta.alliances_added.contains(&(owners[0],owners[1]));
                assert!(!actual.global.snapshot.alliances.contains(&(owners[1],owners[0])));
            }
            let a=authority.global_for_region(0,tick).unwrap();
            let b=authority.global_for_region(1,tick).unwrap();
            assert!(Arc::ptr_eq(&a,&b)&&Arc::ptr_eq(&a,&actual.global.snapshot));
            assert!(authority.global_for_region(1,tick-1).is_none());
            assert!(authority.global_for_region(2,tick).is_none());
        }
        assert!(saw_directed_alliance,"the native ALLY ingress must create an actual directional edge");
        assert_eq!(strategies,BTreeSet::from([owners[2],owners[3]]),"both Original Hard strategies actually ran");
        assert!(authority.global_snapshot().team_driver_attached);
        assert_eq!(frozen.tick,0,"an old reader cannot mutate or advance its published value");
        assert_map(&authority);
    }

    #[test]
    fn native_global_rendezvous_parks_workers_and_publishes_one_actual_house_turn(){
        use vera20k_core::sim::world::native_global::NativeGlobalAuditEvent;
        let (a,rules,owners,right,boot)=global_fixture(2);
        let mut bridge=movement_fixture_from(a,rules,right,boot);
        {
            let c=bridge.movement_mut().unwrap();
            let plan=movement_plan(c,&[]);
            let views:Vec<_>=c.workers.iter().collect();
            assert!(c.coordinator.admit(plan,&views).is_err(),"12H may not run independent copies of Original Hard House AI");
            assert_eq!(c.coordinator.map().frontier(),0);
            assert!(!c.coordinator.poisoned());
        }
        let invalid=CommandEnvelope::new(owners[0],1,Command::Ally{house_index:99});
        assert!(bridge.advance_global_turn(&[invalid],33,256).is_err());
        assert_eq!(bridge.mode(),LifecycleMode::Movement);
        assert!(bridge.movement_mut().unwrap().workers[1].entities().get(right).is_some());
        let actual=bridge.advance_global_turn(&[CommandEnvelope::new(owners[0],1,Command::Ally{house_index:1})],33,512).unwrap();
        assert_eq!(bridge.mode(),LifecycleMode::Exclusive);
        let a=bridge.exclusive().unwrap();
        assert_eq!(a.map().frontier(),actual.global.snapshot.tick);
        assert_eq!(a.parked_snapshots()[0].tick,0);
        assert_eq!(a.parked[0].federation_capture_native_global().unwrap().tick,0);
        let visits:Vec<_>=actual.global.audit.iter().filter_map(|e|match e{
            NativeGlobalAuditEvent::HouseCompleted{owner,..}=>Some(*owner),
            _=>None,
        }).collect();
        assert_eq!(visits,owners.to_vec());
        let view=a.global_for_region(1,1).unwrap();
        assert!(Arc::ptr_eq(&view,&actual.global.snapshot));
        assert!(view.alliances.contains(&(owners[0],owners[1])));
        assert!(!a.parked[0].federation_capture_native_global().unwrap().alliances.contains(&(owners[0],owners[1])));
        assert!(bridge.resume_movement().is_err(),"region projection is not a native global state installation");
        assert_eq!(bridge.mode(),LifecycleMode::Exclusive);
        assert_eq!(bridge.advance_global_turn(&[],33,512).unwrap().global.snapshot.tick,2);
    }

    #[test]
    fn native_global_rejects_missing_duplicate_stale_and_foreign_house_receipts(){
        use vera20k_core::sim::world::native_global::NativeGlobalAuditEvent;
        let (mut authority,_)=global_single();
        let before=authority.global_snapshot().clone();
        let old=NativeGlobalAuthority::new(before.clone(),2).unwrap();
        let actual=authority.advance(&[],33,512).unwrap().global;
        let after=(*actual.snapshot).clone();
        assert!(old.prepare(after.clone(),actual.audit.clone()).is_ok());
        let mut missing=actual.audit.clone();missing.pop();
        assert!(old.prepare(after.clone(),missing).is_err());
        let mut dup=actual.audit.clone();let first=dup[0].clone();dup.insert(0,first);
        assert!(old.prepare(after.clone(),dup).is_err());
        let mut forged=actual.audit.clone();
        for event in &mut forged{
            if let NativeGlobalAuditEvent::HouseCompleted{index,..}=event{*index+=1;break;}
        }
        assert!(old.prepare(after.clone(),forged).is_err());
        let mut changed_roster=after.clone();changed_roster.houses.swap(0,1);
        assert!(old.prepare(changed_roster,actual.audit.clone()).is_err());
        let mut stale=after.clone();stale.tick=before.tick;
        assert!(old.prepare(stale,actual.audit).is_err());
        assert_eq!(old.committed(),&before);
        assert_eq!(old.for_region(0,0).unwrap().tick,0);
    }

    #[test]
    fn native_global_factory_wallet_debit_is_single_native_observation(){
        let (mut authority,house,product,_,_)=fixture();
        let (control,control_house,control_product,_,_)=fixture();
        assert_eq!((house,product),(control_house,control_product));
        let NativeLifecycleAuthority{simulation:mut direct,rules,numeric:mut ids,..}=control;
        let mut saw_payment=false;
        for tick in 1..=300{
            let commands=if tick==1{vec![CommandEnvelope::new(house,tick,Command::QueueProduction{type_id:product})]}else{vec![]};
            let before=authority.global_snapshot().houses[0].clone();
            let actual=authority.advance(&commands,33,256).unwrap();
            ids.admit(tick-1,&mut [&mut direct],&[256]).unwrap();
            direct.advance_app_frame(&commands,&rules,33,TickLane::Ordinary,&mut FrameEffects::default()).unwrap();
            assert_eq!(&*actual.global.snapshot,&direct.federation_capture_native_global().unwrap());
            let after=&actual.global.snapshot.houses[0];
            if after.cash<before.cash{
                let change=actual.global.delta.wallet_changes.iter().find(|change|change.owner==house).unwrap();
                assert_eq!(change.before,[before.cash,before.available,before.spent]);
                assert_eq!(change.after,[after.cash,after.available,after.spent]);
                assert_eq!(actual.global.delta.wallet_changes.len(),1);
                assert!(Arc::ptr_eq(&actual.global.snapshot,&authority.global_for_region(1,tick).unwrap()));
                saw_payment=true;
                break;
            }
        }
        assert!(saw_payment,"native factory must debit the actual sole House wallet");
    }

    #[test]
    fn native_global_invalid_diplomacy_does_not_advance_or_publish(){
        let (mut authority,owners)=global_single();
        let prior=authority.global_for_region(0,0).unwrap();
        for command in [
            CommandEnvelope::new(owners[0],1,Command::Ally{house_index:-1}),
            CommandEnvelope::new(owners[0],1,Command::Ally{house_index:0}),
            CommandEnvelope::new(owners[0],2,Command::Ally{house_index:1}),
        ]{
            assert!(authority.advance(&[command],33,256).is_err());
            assert!(!authority.poisoned());
            assert_eq!(authority.map().frontier(),0);
            assert!(Arc::ptr_eq(&prior,&authority.global_for_region(0,0).unwrap()));
        }
    }

    // Original fixture types and authored flat geometry, no retail assets or
    // test-side construction of EntityStore/Factory rows. All runtime changes
    // below are real native ingress through an ordinary frame.
    fn lifecycle_rules()->RuleSet{
        let rules_ini=vera20k_core::sim::arena_fixture::clear_ground_ini(
            "[General]\nBaseUnit=TESTM\n[Countries]\n0=Americans\n[Sides]\nAllied=Americans\n[Americans]\nSide=Allied\n[BuildingTypes]\n0=TESTY\n1=TESTB\n2=TESTF\n\
             [VehicleTypes]\n0=TESTM\n\
             [TESTY]\nStrength=1000\nCost=100\nOwner=Americans\nTechLevel=1\n\
             Factory=BuildingType\nConstructionYard=yes\nAdjacent=8\n\
             [TESTB]\nStrength=500\nCost=10\nOwner=Americans\nTechLevel=1\nAdjacent=8\nPower=100\n\
             [TESTF]\nStrength=1000\nCost=100\nOwner=Americans\nTechLevel=1\nFactory=UnitType\nWeaponsFactory=yes\nExitCoord=640,128,0\n\
             [TESTM]\nStrength=400\nCost=100\nSpeed=5\nOwner=Americans\nTechLevel=1\n\
             DeploysInto=TESTY\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n");
        let art=IniFile::from_str("[TESTY]\nFoundation=1x1\n[TESTB]\nFoundation=2x2\n[TESTF]\nFoundation=2x2\n");
        let mut rules=RuleSet::from_ini_with_fixed_art_for_test(&rules_ini,&art).unwrap();
        // External SHP data is deliberately absent in this fixture. Supply
        // the same asset-catalog construction control used by native sale tests.
        rules.set_buildup_control_for_test("TESTB",[0,25,2]);
        assert!(rules.has_buildup("TESTB"));
        rules
    }

    fn fixture()->(NativeLifecycleAuthority,InternedId,InternedId,u64,u64){
        let rules=lifecycle_rules();
        let mut sim=Simulation::with_seed(61);
        sim.bind_shared_cell_dummy(vera20k_core::map::resolved_terrain::SharedCellDummy::default());
        sim.intern_rule_type_ids(&rules);
        let house=sim.intern("Americans");
        let product=sim.intern("TESTB");
        let dictionary=NativeDictionary::from_interner(sim.interner()).unwrap();
        sim.federation_install_namespace(&NativeNamespacePlan{lane:StableIdLane::new(0,1).unwrap(),dictionary}).unwrap();
        vera20k_core::sim::arena_fixture::flat_arena(&mut sim,&rules);
        sim.register_house(HouseState::new(house,0,None,true,50_000,10));
        sim.resolve_type_handles(&rules);
        sim.spawn_object("TESTY",house,12,8,0,&rules).expect("native initial construction yard");
        sim.spawn_object("TESTF",house,6,10,0,&rules).expect("native initial vehicle factory");
        let building=sim.spawn_object("TESTB",house,15,14,0,&rules).expect("native seam building");
        let deployer=sim.spawn_object("TESTM",house,20,20,0,&rules).expect("native deployable Foot");
        assert!(sim.rebuild_dynamic_navigation(&rules));
        let boot=sim.federation_seal_numeric_bootstrap(301).unwrap();
        let frame=sim.federation_capture_native_map().unwrap();
        let layout=WorldOwnership::new(CellRect{x0:0,y0:0,x1:i32::from(frame.width),y1:i32::from(frame.height)},2,1).unwrap();
        let authority=NativeLifecycleAuthority::bootstrap(sim,rules,boot,layout,2).unwrap();
        (authority,house,product,building,deployer)
    }

    fn turn(a:&mut NativeLifecycleAuthority,house:InternedId,command:Command)->LifecyclePublication{
        let tick=a.map().frontier()+1;
        a.advance(&[CommandEnvelope::new(house,tick,command)],33,256).unwrap()
    }

    fn next(a:&mut NativeLifecycleAuthority)->LifecyclePublication{a.advance(&[],33,256).unwrap()}

    fn held(a:&NativeLifecycleAuthority,type_id:InternedId)->Option<u64>{
        a.snapshot().factories.iter().filter_map(|f|f.product).find_map(|(ty,id)|(ty==type_id).then_some(id))
    }

    fn assert_map(a:&NativeLifecycleAuthority){
        let map=a.simulation.federation_capture_native_map().unwrap();
        a.map().verify_observation(&map).unwrap();
        assert_eq!(a.snapshot(),&a.simulation.federation_capture_native_lifecycle().unwrap());
    }

    #[test]
    fn native_lifecycle_factory_begin_cancel_and_requeue_never_reuse_held_id(){
        let (mut a,house,product,_,_)=fixture();
        let start=turn(&mut a,house,Command::QueueProduction{type_id:product});
        let first=held(&a,product).expect("ordinary Begin created actual limbo product");
        let first_numeric=a.snapshot().entities[&first].numeric_id;
        assert!(start.delta.born.contains(&first)&&start.delta.numeric_born.contains(&first_numeric));
        assert!(a.snapshot().entities[&first].limbo&&!a.snapshot().entities[&first].live);
        assert!(a.building_footprint(first).unwrap().members.is_empty());
        assert!(a.simulation.federation_residency_registry_gate().is_err(),"12H must reject active Factory owner");
        let cancel=turn(&mut a,house,Command::CancelProductionByType{type_id:product,all:true});
        assert!(held(&a,product).is_none());
        let mut retired=cancel.delta.retired.contains(&first);
        for _ in 0..16 {
            if retired{break;}
            retired|=next(&mut a).delta.retired.contains(&first);
        }
        assert!(retired,"real factory cancel did not finalize held product");
        assert!(!a.snapshot().registry.contains_key(&first));
        let start=turn(&mut a,house,Command::QueueProduction{type_id:product});
        let second=held(&a,product).expect("native restart creates next product");
        assert_ne!(first,second);
        assert_ne!(first_numeric,a.snapshot().entities[&second].numeric_id);
        assert!(start.delta.born.contains(&second));
        assert_map(&a);
    }

    #[test]
    fn native_lifecycle_ready_product_keeps_identity_when_placed_across_cut(){
        let (mut a,house,product,_,_)=fixture();
        turn(&mut a,house,Command::QueueProduction{type_id:product});
        let id=held(&a,product).unwrap();
        let numeric=a.snapshot().entities[&id].numeric_id;
        for _ in 0..1000 {
            if a.snapshot().factories.iter().any(|f|f.product==Some((product,id)) && f.complete){break;}
            next(&mut a);
            assert_eq!(held(&a,product),Some(id),"production replaced its actual held object");
        }
        assert!(a.snapshot().factories.iter().any(|f|f.product==Some((product,id)) && f.complete));
        // A conflicting real footprint must remain untouched and the held
        // product must keep its identity across the refused attempt.
        let refused=turn(&mut a,house,Command::PlaceReadyBuilding{type_id:product,rx:15,ry:14});
        assert_eq!(held(&a,product),Some(id));
        assert!(a.snapshot().entities[&id].limbo);
        assert!(!refused.delta.born.contains(&id)&&!refused.delta.retired.contains(&id));
        assert!(a.building_footprint(id).unwrap().members.is_empty());
        let placed=turn(&mut a,house,Command::PlaceReadyBuilding{type_id:product,rx:15,ry:8});
        // No new identity for the first actual Unlimbo.
        assert!(!placed.delta.born.contains(&id)&&!placed.delta.retired.contains(&id));
        assert!(held(&a,product).is_none());
        assert_eq!(a.snapshot().entities[&id].numeric_id,numeric);
        assert!(a.snapshot().entities[&id].live&&!a.snapshot().entities[&id].limbo);
        let foundation=a.building_footprint(id).unwrap();
        assert_eq!(foundation.actor_owner,0);
        assert_eq!(foundation.owners,BTreeSet::from([0,1]));
        assert!(placed.delta.footprint_changes.contains(&id));
        assert_map(&a);
    }

    #[test]
    fn native_lifecycle_mobile_output_retains_begin_identity(){
        use vera20k_core::sim::production::ProductionCategory;
        let (mut a,house,_,_,_)=fixture();
        let ty=a.simulation.interner().get("TESTM").unwrap();
        let begin=turn(&mut a,house,Command::QueueProduction{type_id:ty});
        let id=held(&a,ty).expect("native vehicle Begin creates held actor");
        let numeric=a.snapshot().entities[&id].numeric_id;
        assert!(begin.delta.born.contains(&id));
        for _ in 0..1000 {
            let retained=a.snapshot().entities.get(&id)
                .expect("native vehicle was retired before successful factory output");
            if retained.live {break;}
            if let Some(f)=a.snapshot().factories.iter().find(|f|f.product==Some((ty,id))) {
                if f.complete {
                    turn(&mut a,house,Command::PlaceProducedMobile{category:ProductionCategory::Vehicle});
                    continue;
                }
            }
            next(&mut a);
            assert_eq!(a.snapshot().entities[&id].numeric_id,numeric);
        }
        assert!(held(&a,ty).is_none());
        assert!(a.snapshot().entities[&id].live);
        assert_eq!(a.snapshot().entities[&id].numeric_id,numeric);
        assert_map(&a);
    }

    #[test]
    fn native_lifecycle_sale_releases_both_cell_owners_before_id_retirement(){
        let (mut a,house,_,building,_)=fixture();
        let original=a.building_footprint(building).unwrap().clone();
        assert_eq!(original.owners,BTreeSet::from([0,1]));
        let sold=turn(&mut a,house,Command::SellBuilding{entity_id:building});
        let mut retired=sold.delta.retired.contains(&building);
        for _ in 0..300 {
            if retired{break;}
            retired|=next(&mut a).delta.retired.contains(&building);
        }
        assert!(retired,"native building sale did not finalize");
        assert!(a.building_footprint(building).is_none());
        for cell in original.members {
            assert!(!a.map().owned_at(cell.coord).unwrap().1.value.occupants.iter().any(|o|o.stable_id==building));
        }
        assert_map(&a);
    }

    #[test]
    fn native_lifecycle_deploy_uses_real_replacement_and_allocator_receipts(){
        let (mut a,house,_,_,deployer)=fixture();
        let initial=a.snapshot().entities[&deployer].clone();
        let mut report=turn(&mut a,house,Command::DeployMcv{entity_id:deployer});
        let mut structures=BTreeSet::new();
        let mut retired=false;
        for _ in 0..300 {
            retired|=report.delta.retired.contains(&deployer);
            for &id in &report.delta.born {
                if a.snapshot().entities.get(&id).is_some_and(|e|e.category==EntityCategory::Structure){structures.insert(id);}
            }
            if retired&&!structures.is_empty(){break;}
            report=next(&mut a);
        }
        assert!(retired&&!structures.is_empty(),"native deploy must finish actual replacement lifecycle");
        for id in structures {
            let actor=&a.snapshot().entities[&id];
            assert_ne!(actor.numeric_id,initial.numeric_id);
            assert!(!a.building_footprint(id).unwrap().members.is_empty());
        }
        assert_map(&a);
    }

    #[test]
    fn native_lifecycle_matches_direct_single_world_control(){
        let (mut a,house,product,_,_)=fixture();
        let (control,control_house,control_type,_,_)=fixture();
        assert_eq!((house,product),(control_house,control_type));
        // The control bypasses this module's lifecycle/map publisher and
        // advances the very same native engine, with identical numeric budget.
        let NativeLifecycleAuthority{simulation:mut direct,rules,numeric:mut ids,..}=control;
        for tick in 1..=20 {
            let commands=match tick {
                1=>vec![CommandEnvelope::new(house,tick,Command::QueueProduction{type_id:product})],
                8=>vec![CommandEnvelope::new(house,tick,Command::CancelProductionByType{type_id:product,all:true})],
                12=>vec![CommandEnvelope::new(house,tick,Command::QueueProduction{type_id:product})],
                _=>vec![],
            };
            let actual=a.advance(&commands,33,256).unwrap();
            ids.admit(tick-1,&mut [&mut direct],&[256]).unwrap();
            let mut expected=direct.advance_app_frame(&commands,&rules,33,TickLane::Ordinary,&mut FrameEffects::default()).unwrap();
            assert_eq!(actual.admitted_commands,expected.take_admitted_commands());
            assert_eq!(actual.effects,expected.lifecycle_outputs);
            assert_eq!(a.snapshot(),&direct.federation_capture_native_lifecycle().unwrap());
            a.map().verify_observation(&direct.federation_capture_native_map().unwrap()).unwrap();
        }
    }

    #[test]
    fn stale_input_and_forged_lifecycle_transition_reject_without_publication(){
        let (mut a,house,product,building,_)=fixture();
        let before=a.snapshot().clone();
        let cmd=CommandEnvelope::new(house,2,Command::QueueProduction{type_id:product});
        assert!(a.advance(&[cmd],33,256).is_err());
        assert_eq!(&before,a.snapshot());
        assert_eq!(a.map().frontier(),0);
        assert!(!a.poisoned());
        let mut after=before.clone();after.tick=1;
        let grant=GrantRow{lane:0,demand:256,before:before.numeric,replacement:None,after:before.numeric};
        // A retired stable ID below the next ordinal cannot reappear; the
        // rule holds even if a history table never saw the transient birth.
        let mut missing=before.clone();missing.registry.remove(&building);missing.entities.remove(&building);
        assert!(delta(&missing,&after,&grant,&a.footprints,&a.footprints).is_err());
        // A surviving stable actor cannot be relabeled with a different
        // native numeric ID, even if its registry/geometry did not change.
        after.entities.get_mut(&building).unwrap().numeric_id+=1;
        assert!(delta(&before,&after,&grant,&a.footprints,&a.footprints).is_err());
    }

    #[test]
    fn lifecycle_late_validation_failure_keeps_committed_directory_and_map(){
        let (mut a,house,product,building,_)=fixture();
        // Fault injection: stale committed actor pairing, not a new game
        // action. Actual native frame will run; publication must not occur.
        a.snapshot.entities.get_mut(&building).unwrap().numeric_id+=1;
        let previous=a.snapshot.clone();
        let previous_global=a.global_for_region(0,0).unwrap();
        let cmd=CommandEnvelope::new(house,1,Command::QueueProduction{type_id:product});
        assert!(a.advance(&[cmd],33,256).is_err());
        assert!(a.poisoned());
        assert_eq!(a.map().frontier(),0);
        assert_eq!(a.snapshot(),&previous);
        assert!(Arc::ptr_eq(&previous_global,&a.global_for_region(0,0).unwrap()));
        assert_eq!(a.global_snapshot().tick,0);
        assert_eq!(a.simulation.session().tick(),1);
        assert!(a.advance(&[],33,256).is_err());
    }
}
