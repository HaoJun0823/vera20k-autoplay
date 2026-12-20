// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 11E.6: two disposable native owner loops, one narrow actor, two
//! transactions (cancel then commit). The mock Node remains separate:
//! its logical seam/cell admission cannot safely admit native actors.
//! No waits for peer messages inside a native frame loop.
//! 11F.2–5: source-attributed proxy, native receipts, actual approach.
//! Optional foreign role tests local combat after transfer, not live seam combat.

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};
use std::time::Instant;
use vera20k_core::sim::command::{Command,CommandEnvelope};
use crate::identity::{Directory, Error as RouteError, HouseBindings, NativeKey, Transaction};
use crate::migration_transport::{CAPACITY, DRAIN_PER_LANE, Counters, SendStatus, send};

pub const MIN_FRAMES: u64 = 16;
pub const MAX_FRAMES: u64 = 1024;
const STALL_FRAMES: u64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Offer {
    // Unique inside this disposable session. Native stable IDs have only
    // regional meaning; source region + source ID identify the probe.
    tx: Transaction,
    snapshot: Snapshot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    Prepare(Offer),
    Abort(Offer),
    Activate(Offer),
    Finalize(Receipt, u64), // activation receipt, source retirement tick
}
impl Request {
    fn offer(self)->Offer {
        match self {Self::Prepare(o)|Self::Abort(o)|Self::Activate(o)=>o,Self::Finalize(r,_)=>r.offer}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Receipt {
    offer:Offer,
    native_id:u64,
    staged_tick:u64,
    active_tick:u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    Ready(Offer,u64),
    Cancelled(Offer,u64),
    Rejected(Offer,Option<u64>),
    Activated(Receipt),
    Finalized(Receipt,u64),
}
impl Reply {
    fn offer(self)->Offer {
        match self {Self::Ready(o,_)|Self::Cancelled(o,_)|Self::Rejected(o,_)=>o,Self::Activated(r)|Self::Finalized(r,_)=>r.offer}
    }
}

fn route_error(e:RouteError)->String {format!("native route contract: {e:?}")}

fn try_reply<T>(rx:&Receiver<T>)->Result<Option<T>,String> {
    match rx.try_recv() {
        Ok(value)=>Ok(Some(value)),
        Err(TryRecvError::Empty)=>Ok(None),
        Err(TryRecvError::Disconnected)=>Err("native async peer disconnected".into()),
    }
}

fn transmit<T>(tx:&SyncSender<T>, packet:T, stats:&mut Counters)->Result<bool,String> {
    match send(tx,packet,stats) {
        SendStatus::Sent=>Ok(true),
        SendStatus::Full=>Ok(false),
        SendStatus::Disconnected=>Err("native async peer disconnected".into()),
    }
}

struct Budget {
    frames:u64,
    limit:u64,
    deadline:Instant,
}
impl Budget {
    fn new(limit:u64)->Self {Self{frames:0,limit,deadline:Instant::now()+WAIT}}
    fn check(&self)->Result<(),String> {
        if self.frames>=self.limit || Instant::now()>=self.deadline {
            return Err(format!("native async probe exhausted local budget after {} frames",self.frames));
        }
        Ok(())
    }
    fn step(&mut self,runtime:&mut SimRuntime)->Result<(),String> {
        self.check()?;
        advance(runtime)?;
        self.frames+=1;
        Ok(())
    }
}

#[derive(Debug)]
struct SourceReport {
    snapshot:Snapshot,
    restored_id:u64,
    frozen_tick:u64,
    restored_tick:u64,
    retired_tick:u64,
    activation_ack_tick:u64,
    frames:u64,
    first_wait_frames:u64,
    stats:Counters,
    receipt:Receipt,
    route:crate::identity::Route,
    start:LocalCell,
    movement_frames:u64,
}

#[derive(Debug)]
struct DestinationReport {
    discarded_id:u64,
    frames:u64,
    before_poll_frames:u64,
    stats:Counters,
    receipt:Receipt,
    source_retired_tick:u64,
    finalized_tick:u64,
    combat:Option<CombatReceipt>,
}

/// Choose an adjacent native cell at startup; no relocation or path
/// teleport. The native Move command owns actual traversal and arrival.
pub(super) fn approach_cell(runtime:&SimRuntime,grid:Grid,gate:Candidate)->Result<Candidate,String> {
    for (dx,dy) in [(1,0),(0,1),(-1,0),(0,-1),(1,1),(-1,-1),(1,-1),(-1,1)] {
        let (Ok(x),Ok(y))=(u16::try_from(i32::from(gate.local.x)+dx),u16::try_from(i32::from(gate.local.y)+dy)) else {continue;};
        let local=LocalCell{x,y};
        if let Some(world)=grid.project(gate.region,local).filter(|_|accepts(runtime,local)) {
            return Ok(Candidate{local,world,..gate});
        }
    }
    Err("native approach has no free adjacent cell".into())
}

/// Verify authoritative route and actual native ownership immediately
/// before submitting this one local movement command. No future commands
/// are queued by the diagnostic during the ownership fence.
fn approach(runtime:&mut SimRuntime,directory:&Directory,route:crate::identity::Route,owner:InternedId,gate:Candidate,budget:&mut Budget)->Result<(),String> {
    let (current,cell)=directory.route_move(route.player,route.id,route.epoch,gate.world).map_err(route_error)?;
    let sim=&mut runtime.simulation;
    let id=current.native.local_id;
    if current!=route || current.native.region!=gate.region || cell!=gate.local
        || sim.session().current_house()!=Some(owner)
        || sim.entities().owner_of(id)!=Some(owner) || !sim.entities().is_live_on_map(id)
        || !sim.playfield_bounds().is_some_and(|b|b.contains_geometry_packed(i32::from(cell.x),i32::from(cell.y))) {
        return Err("native move owner/epoch/target check failed".into());
    }
    let command=Command::Move{entity_id:id,target_rx:cell.x,target_ry:cell.y};
    if !sim.can_issue_local_command(&command,&runtime.resources.rules)
        || !sim.issue_local_command(CommandEnvelope::new(owner,sim.session().tick(),command)) {
        return Err("native approach command refused".into());
    }
    loop {
        budget.step(runtime)?;
        let sim=&runtime.simulation;
        let actor=sim.entities().get(id).ok_or("approaching actor removed")?;
        if actor.owner()!=owner || !sim.entities().is_live_on_map(id) || sim.object_is_pending_delete(id) {
            return Err("approaching actor no longer available".into());
        }
        if (actor.position.rx(),actor.position.ry())==(cell.x,cell.y)
            && sim.entities().is_locomotor_resting(id)
            && sim.occupancy().contains_entity(cell.x,cell.y,id) {
            if sim.pending_command_snapshot().iter().any(|c|matches!(&c.payload,Command::Move{entity_id,..} if *entity_id==id)) {
                return Err("approach still has queued move at transfer boundary".into());
            }
            return Ok(());
        }
    }
}

fn source_loop(runtime:&mut SimRuntime,grid:Grid,gate:Candidate,destination:usize,bindings:HouseBindings,strength:i32,limit:u64,
    requests:SyncSender<Request>,replies:Receiver<Reply>,progress:&AtomicU64)
    ->Result<SourceReport,String> {
    let owner=runtime.simulation.session().current_house().ok_or("missing source house")?;
    let start=approach_cell(runtime,grid,gate)?;
    let id=spawn(runtime,start,strength)?;
    let mut budget=Budget::new(limit);
    let mut directory=Directory::new(bindings,1,1).map_err(route_error)?;
    let source_key=NativeKey{region:gate.region,local_id:id};
    let initial=directory.register(0,source_key).map_err(route_error)?;
    approach(runtime,&directory,initial,owner,gate,&mut budget)?;
    let movement_frames=budget.frames;
    let wanted=snapshot(runtime,owner,id)?;
    if wanted.health!=strength || wanted.rank!=0 {return Err("approach actor not full-health rookie".into());}
    let first=directory.begin(0,initial.id,initial.epoch,destination).map_err(route_error)?;
    freeze(runtime,owner,gate,id,wanted)?;
    let frozen_tick=runtime.simulation.session().tick();
    let mut request=Request::Prepare(Offer{tx:first,snapshot:wanted});
    let mut stats=Counters::default();
    let mut first_wait_frames=0;
    let mut restored_tick=None;
    let mut retired_tick=None;
    let mut activation_ack_tick=None;
    let mut staged_key=None;
    loop {
        budget.check()?;
        for _ in 0..DRAIN_PER_LANE {
            let Some(reply)=try_reply(&replies)? else {break;};
            stats.received=stats.received.saturating_add(1);
            let offer=request.offer();
            if reply.offer().snapshot!=wanted || reply.offer().tx.sequence>offer.tx.sequence {
                return Err("native async mismatched response".into());
            }
            if reply.offer().tx.sequence<offer.tx.sequence {continue;} // late first transaction
            if reply.offer()!=offer {return Err("native async mismatched transaction".into());}
            match (request,reply) {
                (Request::Prepare(o),Reply::Ready(ready,native_id)) if o.tx.sequence==1 && ready==o=>{
                    let key=NativeKey{region:destination,local_id:native_id};
                    directory.staged(o.tx,key).map_err(route_error)?;
                    staged_key=Some(key);
                    request=Request::Abort(o);
                }
                (Request::Prepare(o),Reply::Ready(ready,native_id)) if o.tx.sequence==2 && ready==o=>{
                    let key=NativeKey{region:destination,local_id:native_id};
                    directory.staged(o.tx,key).map_err(route_error)?;
                    directory.request_activation(o.tx).map_err(route_error)?;
                    staged_key=Some(key);
                    held_isolated(runtime,owner,gate,id,wanted)?;
                    // Do NOT destroy the source at Ready. The destination
                    // must prove successful native admission first.
                    request=Request::Activate(o);
                }
                (Request::Abort(_)|Request::Activate(_)|Request::Finalize(_,_),Reply::Ready(ready,native_id)) if ready==offer && staged_key==Some(NativeKey{region:destination,local_id:native_id})=>{},
                (Request::Activate(o),Reply::Activated(receipt)) if receipt.offer==o=>{
                    held_isolated(runtime,owner,gate,id,wanted)?;
                    if receipt.native_id==0 || receipt.staged_tick>=receipt.active_tick {
                        return Err("native async invalid activation receipt".into());
                    }
                    directory.activated(o.tx,NativeKey{region:destination,local_id:receipt.native_id}).map_err(route_error)?;
                    budget.check()?;
                    activation_ack_tick=Some(runtime.simulation.session().tick());
                    // Source remains hidden until this activation proof.
                    let retired=retire(runtime,gate,id,wanted,frozen_tick)?;
                    budget.frames+=1;
                    retired_tick=Some(retired.tick);
                    request=Request::Finalize(receipt,retired.tick);
                }
                (Request::Finalize(old,_),Reply::Activated(receipt)) if old==receipt=>{},
                (Request::Prepare(o)|Request::Activate(o),Reply::Rejected(rejected,discarded)) if o==rejected=>{
                    // Only an explicit pre-activation rejection can restore
                    // here; never infer failure from silence/disconnect.
                    if discarded.map(|local_id|NativeKey{region:destination,local_id})!=staged_key {return Err("native rejection reservation mismatch".into());}
                    reveal(runtime,owner,gate,id,wanted)?;
                    directory.rejected_and_restored(o.tx,discarded.map(|local_id|NativeKey{region:destination,local_id}),source_key).map_err(route_error)?;
                    return Err("native async admission rejected; source restored with same ID".into());
                }
                (Request::Abort(o),Reply::Cancelled(cancelled,native_id)) if o.tx.sequence==1 && cancelled==o=>{
                    if staged_key!=Some(NativeKey{region:destination,local_id:native_id}) {return Err("native cancellation reservation mismatch".into());}
                    reveal(runtime,owner,gate,id,wanted)?;
                    restored_tick=Some(runtime.simulation.session().tick());
                    let restored=directory.rejected_and_restored(o.tx,Some(NativeKey{region:destination,local_id:native_id}),source_key).map_err(route_error)?;
                    if directory.route(0,initial.id,0)!=Err(RouteError::WrongEpoch) {return Err("old generation survived rollback".into());}
                    let tx=directory.begin(0,restored.id,restored.epoch,destination).map_err(route_error)?;
                    freeze(runtime,owner,gate,id,wanted)?;
                    staged_key=None;
                    request=Request::Prepare(Offer{tx,snapshot:wanted});
                }
                (Request::Finalize(old,tick),Reply::Finalized(receipt,confirmed_tick))
                    if receipt==old && confirmed_tick==tick=>{
                    let restored_tick=restored_tick.ok_or("native source never restored")?;
                    let retired_tick=retired_tick.ok_or("native source never retired")?;
                    let activation_ack_tick=activation_ack_tick.ok_or("native source never received activation proof")?;
                    if runtime.simulation.entities().get(id).is_some()
                        || runtime.simulation.in_logic_vector(id) {
                        return Err("source actor present after commit".into());
                    }
                    let route=directory.finalized(receipt.offer.tx,NativeKey{region:destination,local_id:receipt.native_id},source_key).map_err(route_error)?;
                    if route.id!=initial.id || route.epoch!=2 || directory.route(0,route.id,1)!=Err(RouteError::WrongEpoch) {
                        return Err("native commit identity/epoch mismatch".into());
                    }
                    return Ok(SourceReport{route,start:start.local,movement_frames,snapshot:wanted,restored_id:id,frozen_tick,
                        restored_tick,retired_tick,activation_ack_tick,frames:budget.frames,first_wait_frames,stats,receipt});
                }
                _=>return Err("native async unexpected reply for current phase".into()),
            }
        }
        if !matches!(request,Request::Finalize(_,_)) && directory.route(0,initial.id,request.offer().tx.epoch)!=Err(RouteError::Busy) {
            return Err("migration source route no longer fenced".into());
        }
        // A terminal rejection or final ACK may have been queued between
        // the last poll and destination dropping its request receiver.
        // Let the next reply poll decide disconnect; no implicit thaw.
        let _=send(&requests,request,&mut stats);
        // Every loop executes a real ordinary native frame regardless of
        // queue capacity or whether the peer answered. No tick matching.
        budget.step(runtime)?;
        if !matches!(request,Request::Finalize(_,_)) {held_isolated(runtime,owner,gate,id,wanted)?;}
        if matches!(request,Request::Prepare(o) if o.tx.sequence==1) {
            first_wait_frames+=1;
            progress.store(first_wait_frames,Ordering::Release);
        }
    }
}

fn verify_arrived(runtime:&SimRuntime,owner:InternedId,id:u64,wanted:Snapshot)->Result<(),String> {
    same_payload(runtime,owner,id,wanted)?;
    let sim=&runtime.simulation;
    if !sim.entities().is_active(id) || !sim.entities().is_live_on_map(id)
        || !sim.in_logic_vector(id) || sim.object_is_pending_delete(id) {
        return Err("native async destination not live after frame".into());
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
pub struct CombatReceipt {
    pub attacker:u64,
    pub target:u64,
    pub before:i32,
    pub after:i32,
    pub frames:u64,
}

/// Only after finalization, test a real local command against the foreign
/// actor. This is a targetability test, not cross-seam projectile combat.
fn combat_probe(runtime:&mut SimRuntime,proxy:&proxy::NativeProxy,grid:Grid,gate:Candidate,target:u64,strength:i32,budget:&mut Budget)->Result<CombatReceipt,String> {
    proxy.verify(runtime)?;
    let local=runtime.simulation.session().current_house().ok_or("missing combat local house")?;
    let sim=&runtime.simulation;
    if sim.house_alliances().is_allied(sim.interner(),local,proxy.id)
        || sim.house_alliances().is_allied(sim.interner(),proxy.id,local)
        || sim.entities().owner_of(target)!=Some(proxy.id) {
        return Err("foreign unit not hostile or wrong owner".into());
    }
    let start=approach_cell(runtime,grid,gate)?;
    let attacker=spawn(runtime,start,strength)?;
    let sim=&mut runtime.simulation;
    let before=sim.entities().get_with_core(target).ok_or("combat target missing")?.1.health().current();
    if before!=strength {return Err("foreign target changed before attack diagnostic".into());}
    let attack=Command::Attack{attacker_id:attacker,target_id:target};
    let tick=sim.session().tick();
    if !sim.can_issue_local_command(&attack,&runtime.resources.rules)
        || !sim.issue_local_command(CommandEnvelope::new(local,tick,attack)) {
        return Err("native attack command refused".into());
    }
    let start_frame=budget.frames;
    loop {
        budget.step(runtime)?;
        proxy.verify(runtime)?;
        let sim=&runtime.simulation;
        let (actor,core)=sim.entities().get_with_core(target).ok_or("combat target disappeared before damage evidence")?;
        if actor.owner()!=proxy.id {return Err("combat target changed owner".into());}
        let after=core.health().current();
        if after>0 && after<before {
            return Ok(CombatReceipt{attacker,target,before,after,frames:budget.frames-start_frame});
        }
    }
}

fn destination_loop(runtime:&mut SimRuntime,proxy:&proxy::NativeProxy,grid:Grid,gate:Candidate,strength:i32,limit:u64,
    requests:Receiver<Request>,replies:SyncSender<Reply>,progress:&AtomicU64)
    ->Result<DestinationReport,String> {
    let mut budget=Budget::new(limit);
    let mut stats=Counters::default();
    let owner=proxy.id;
    let mut before_poll_frames=0;
    let mut pending:Option<(Offer,u64,u64)>=None; // offer, local id, staged tick
    let mut cancelled:Option<(Offer,u64)>=None;
    let mut activated:Option<Receipt>=None;
    let mut finalized:Option<(Receipt,u64,u64)>=None; // receipt, source retirement tick, local receive tick
    let mut rejected:Option<(Offer,Option<u64>)>=None;
    loop {
        budget.check()?;
        proxy.verify(runtime)?;
        // Deliberate diagnostic stall: destination continues normal native
        // simulation, but postpones polling until source has committed >=3
        // frames. It does not wait on a channel or on another tick.
        if before_poll_frames==0 || progress.load(Ordering::Acquire)<STALL_FRAMES {
            budget.step(runtime)?;
            before_poll_frames+=1;
            continue;
        }
        if let Some((offer,discarded))=rejected {
            // Rejection is only created before activation, after discarding
            // any never-admitted constructor. Retry delivery on saturation.
            if transmit(&replies,Reply::Rejected(offer,discarded),&mut stats)? {
                return Err("native async destination refused placement before activation".into());
            }
            budget.step(runtime)?;
            continue;
        }
        if let Some((receipt,source_retired_tick,finalized_tick))=finalized {
            if transmit(&replies,Reply::Finalized(receipt,source_retired_tick),&mut stats)? {
                let (_,discarded_id)=cancelled.ok_or("native destination never cancelled first offer")?;
                let combat=if proxy.foreign {Some(combat_probe(runtime,proxy,grid,gate,receipt.native_id,strength,&mut budget)?)} else {None};
                return Ok(DestinationReport{combat,discarded_id,frames:budget.frames,
                    before_poll_frames,stats,receipt,source_retired_tick,finalized_tick});
            }
            budget.step(runtime)?;
            verify_arrived(runtime,owner,receipt.native_id,receipt.offer.snapshot)?;
            continue;
        }
        for _ in 0..DRAIN_PER_LANE {
            let Some(request)=try_reply(&requests)? else {break;};
            stats.received=stats.received.saturating_add(1);
            let offer=request.offer();
            if offer.snapshot.health!=strength || offer.snapshot.rank!=0
                || !(1..=2).contains(&offer.tx.sequence)
                || offer.tx.id.match_id!=1 || offer.tx.id.origin!=offer.tx.from.region
                || offer.tx.from.region==gate.region || offer.tx.destination!=gate.region
                || crate::border::strip(grid,offer.tx.from.region,gate.region).is_none()
                || offer.tx.from.local_id!=offer.snapshot.source_id || offer.tx.epoch.checked_add(1)!=Some(offer.tx.sequence) {
                return Err("native async invalid narrow offer".into());
            }
            if let Some((old,discarded_id))=cancelled {
                if old.tx.sequence==offer.tx.sequence {
                    if old!=offer {return Err("native async changed cancelled offer".into());}
                    let _=transmit(&replies,Reply::Cancelled(old,discarded_id),&mut stats)?;
                    continue;
                }
                if offer.snapshot!=old.snapshot || offer.tx.id!=old.tx.id {return Err("native async changed source identity".into());}
            }
            if let Some(receipt)=activated {
                if receipt.offer!=offer {return Err("native async changed activated offer".into());}
                match request {
                    Request::Prepare(_)|Request::Activate(_)=>{
                        let _=transmit(&replies,Reply::Activated(receipt),&mut stats)?;
                    }
                    Request::Finalize(proof,source_retired_tick)
                        if proof==receipt && source_retired_tick>0=>{
                        verify_arrived(runtime,owner,receipt.native_id,offer.snapshot)?;
                        // One terminal audit, not a production frame-wide entity scan.
                        // The fresh House may own exactly the one admitted actor.
                        {
                            let mut owned=runtime.simulation.entities().iter_sorted()
                                .filter_map(|(id,actor)|(actor.owner()==owner).then_some(id));
                            if owned.next()!=Some(receipt.native_id) || owned.next().is_some() {
                                return Err("native parking proxy owns unexpected actors".into());
                            }
                        }
                        finalized=Some((receipt,source_retired_tick,runtime.simulation.session().tick()));
                        break;
                    }
                    _=>return Err("native async invalid post-activation request".into()),
                }
                continue;
            }
            match request {
                Request::Prepare(o)=>{
                    if let Some((old,_,_))=pending {
                        if old!=o {return Err("native async changed pending offer".into());}
                    } else {
                        let expected=if cancelled.is_some(){2}else{1};
                        if o.tx.sequence!=expected {return Err("native async invalid sequence".into());}
                        if !accepts(runtime,gate.local) {rejected=Some((o,None));break;}
                        let id=stage(runtime,owner,gate,o.snapshot)?;
                        budget.step(runtime)?;
                        held_isolated(runtime,owner,gate,id,o.snapshot)?;
                        pending=Some((o,id,runtime.simulation.session().tick()));
                    }
                    let (_,native_id,_)=pending.ok_or("missing staged identity")?;
                    let _=transmit(&replies,Reply::Ready(o,native_id),&mut stats)?;
                }
                Request::Abort(o) if o.tx.sequence==1=>{
                    let (old,id,_)=pending.ok_or("abort without staged reservation")?;
                    if old!=o {return Err("native async abort mismatch".into());}
                    discard(runtime,owner,gate,id,o.snapshot)?;
                    pending=None;
                    cancelled=Some((o,id));
                    let _=transmit(&replies,Reply::Cancelled(o,id),&mut stats)?;
                }
                Request::Activate(o) if o.tx.sequence==2=>{
                    let (old,id,staged_tick)=pending.ok_or("activate without staged reservation")?;
                    if old!=o {
                        return Err("native async activate mismatch".into());
                    }
                    if cancelled.is_some_and(|(_,old_id)|old_id==id) {
                        return Err("native async reused discarded local ID".into());
                    }
                    // Gate can be occupied after staging. Reject safely
                    // before activation, with source still frozen.
                    if !accepts(runtime,gate.local) {
                        discard(runtime,owner,gate,id,o.snapshot)?;
                        pending=None;
                        rejected=Some((o,Some(id)));
                        break;
                    }
                    // If native reveal itself fails ambiguously, fail closed
                    // without sending a rejection that could revive the source.
                    reveal(runtime,owner,gate,id,o.snapshot)?;
                    pending=None;
                    budget.step(runtime)?;
                    verify_arrived(runtime,owner,id,o.snapshot)?;
                    let receipt=Receipt{offer:o,native_id:id,staged_tick,
                        active_tick:runtime.simulation.session().tick()};
                    activated=Some(receipt);
                    let _=transmit(&replies,Reply::Activated(receipt),&mut stats)?;
                    break;
                }
                _=>return Err("native async unexpected request".into()),
            }
        }
        if finalized.is_some() || rejected.is_some() {continue;}
        budget.step(runtime)?;
        if let Some((o,id,_))=pending {held_isolated(runtime,owner,gate,id,o.snapshot)?;}
        if let Some(receipt)=activated {verify_arrived(runtime,owner,receipt.native_id,receipt.offer.snapshot)?;}
    }
}

#[derive(Debug)]
pub struct AsyncReport {
    pub pair:GatePair,
    pub global_serial:u64,
    pub final_epoch:u64,
    pub combat:Option<CombatReceipt>,
    pub foreign:bool,
    pub source_start:LocalCell,
    pub movement_frames:u64,
    pub source_candidates:usize,
    pub destination_candidates:usize,
    pub source_owner:String,
    pub destination_owner:String,
    pub destination_home:String,
    pub proxy_country:String,
    pub houses_before:usize,
    pub source_id:u64,
    pub restored_id:u64,
    pub destination_id:u64,
    pub discarded_id:u64,
    pub source_frozen_tick:u64,
    pub source_restored_tick:u64,
    pub source_activation_ack_tick:u64,
    pub source_retired_tick:u64,
    pub destination_staged_tick:u64,
    pub destination_active_tick:u64,
    pub destination_finalized_tick:u64,
    pub source_frames:u64,
    pub destination_frames:u64,
    pub first_wait_frames:u64,
    pub destination_before_poll_frames:u64,
    pub source_full:u64,
    pub destination_full:u64,
    pub health:i32,
    pub facing:u8,
    pub rank:u16,
}

pub fn run(loads:Vec<LoadConfig>,grid:Grid,limit:u64,foreign:bool)->Result<AsyncReport,String> {
    if loads.len()!=grid.count() || loads.len()<2 || !(MIN_FRAMES..=MAX_FRAMES).contains(&limit) {
        return Err("native async probe requires matching 2+ region grid and bounded frame budget".into());
    }
    let source=0usize;
    let destination=(1..grid.count()).find(|&r|crate::border::strip(grid,source,r).is_some())
        .ok_or("native async requires cardinal neighbor")?;
    let mut picks=loads.into_iter().enumerate().filter(|(r,_)|*r==source||*r==destination);
    let (_,mut source_load)=picks.next().ok_or("missing source load")?;
    let (_,mut destination_load)=picks.next().ok_or("missing destination load")?;
    source_load.passive_local=false;
    destination_load.passive_local=false;
    let gates=Arc::new(OnceLock::<GatePair>::new());
    let bindings=Arc::new(OnceLock::<HouseBindings>::new());
    let source_bindings=bindings.clone();
    let progress=Arc::new(AtomicU64::new(0));
    let (request_tx,request_rx)=mpsc::sync_channel(CAPACITY);
    let (reply_tx,reply_rx)=mpsc::sync_channel(CAPACITY);
    let ag=gates.clone();
    let ap=progress.clone();
    let (a,a_boot)=prepare_with_ready(source,move || {
        let mut runtime=load_skirmish(&source_load)?;
        let boot=inspect(&runtime,grid,source,destination)?;
        let strength=boot.strength;
        let profile=proxy::HomeProfile::read(&runtime)?;
        Ok((move || {
            let gate=ag.get().ok_or("native async unselected gate")?.source;
            source_loop(&mut runtime,grid,gate,destination,source_bindings.get().ok_or("native bindings not installed")?.clone(),strength,limit,request_tx,reply_rx,&ap)
        },(boot,profile)))
    })?;
    let (a_boot,profile)=a_boot;
    if profile.name != a_boot.owner {cancel(vec![a]);return Err("source profile mismatch".into());}
    let bg=gates.clone();
    let b_result=prepare_with_ready(destination,move || {
        let mut runtime=load_skirmish(&destination_load)?;
        let boot=inspect(&runtime,grid,destination,source)?;
        let strength=boot.strength;
        let proxy=proxy::NativeProxy::provision(&mut runtime,0,profile,foreign)?;
        let receipt=(proxy.name.clone(),proxy.local_home.clone(),proxy.profile.country.clone(),proxy.houses_before);
        Ok((move || {
            let gate=bg.get().ok_or("native async unselected gate")?.destination;
            destination_loop(&mut runtime,&proxy,grid,gate,strength,limit,request_rx,reply_tx,&progress)
        },(boot,receipt)))
    });
    let (b,b_boot)=match b_result {Ok(value)=>value,Err(e)=>{cancel(vec![a]);return Err(e);}};
    let (b_boot,(proxy_name,destination_home,proxy_country,houses_before))=b_boot;
    // Two-seat diagnostic identity scope only, not the 120-player directory.
    use crate::federation::{Seat, SeatKind};
    use crate::identity::ProxyBinding;
    use crate::live::Player;
    let players=[
        Player{seat:Seat{global_id:0,region:source,local_slot:0,kind:SeatKind::Local},native_house:a_boot.owner.clone()},
        Player{seat:Seat{global_id:1,region:destination,local_slot:0,kind:SeatKind::Local},native_house:b_boot.owner.clone()},
    ];
    let binding=ProxyBinding{region:destination,player:0,native_house:proxy_name.clone()};
    let bound=HouseBindings::new(grid,&players,&[binding]).map_err(route_error);
    if destination_home!=b_boot.owner || bound.and_then(|b|bindings.set(b).map_err(|_|"native bindings already installed".into())).is_err() {
        cancel(vec![a]);cancel(vec![b]);return Err("native diagnostic proxy binding conflict".into());
    }
    let Some(selected)=pair(grid,&a_boot.candidates,&b_boot.candidates).filter(|_|a_boot.strength==b_boot.strength) else {
        cancel(vec![a]);cancel(vec![b]);return Err("no matching native async gate".into());
    };
    if gates.set(selected).is_err() {cancel(vec![a]);cancel(vec![b]);return Err("native async gate already selected".into());}
    let _=a.start.send(());
    let _=b.start.send(());
    let ar=finish(a.task);
    let br=finish(b.task);
    let ar=ar?;
    let br=br?;
    if ar.receipt!=br.receipt || ar.retired_tick!=br.source_retired_tick || ar.first_wait_frames<STALL_FRAMES || ar.stats.full==0 || br.before_poll_frames==0 {
        return Err("native async receipt or stalled-source progress mismatch".into());
    }
    Ok(AsyncReport{pair:selected,combat:br.combat,foreign,global_serial:ar.route.id.serial,final_epoch:ar.route.epoch,source_start:ar.start,movement_frames:ar.movement_frames,source_candidates:a_boot.candidates.len(),destination_candidates:b_boot.candidates.len(),
        source_owner:a_boot.owner,destination_owner:proxy_name,destination_home,proxy_country,houses_before,source_id:ar.snapshot.source_id,
        restored_id:ar.restored_id,destination_id:br.receipt.native_id,discarded_id:br.discarded_id,
        source_frozen_tick:ar.frozen_tick,source_restored_tick:ar.restored_tick,
        source_activation_ack_tick:ar.activation_ack_tick,source_retired_tick:ar.retired_tick,destination_staged_tick:br.receipt.staged_tick,
        destination_active_tick:br.receipt.active_tick,destination_finalized_tick:br.finalized_tick,source_frames:ar.frames,destination_frames:br.frames,
        first_wait_frames:ar.first_wait_frames,destination_before_poll_frames:br.before_poll_frames,
        source_full:ar.stats.full,destination_full:br.stats.full,health:ar.snapshot.health,
        facing:ar.snapshot.facing,rank:ar.snapshot.rank})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_typed_lanes_are_bounded_and_terminal_receipt_survives_sender_drop() {
        let offer=Offer{tx:Transaction{id:crate::identity::GlobalId{match_id:1,origin:0,serial:1},sequence:2,epoch:1,from:NativeKey{region:0,local_id:17},destination:1},snapshot:Snapshot{source_id:17,health:400,facing:64,rank:0}};
        let receipt=Receipt{offer,native_id:18,staged_tick:8,active_tick:10};
        let (tx,rx)=mpsc::sync_channel(CAPACITY);
        let (reply_tx,reply_rx)=mpsc::sync_channel(CAPACITY);
        let mut stats=Counters::default();
        for _ in 0..CAPACITY {
            assert!(transmit(&tx,Request::Finalize(receipt,11),&mut stats).unwrap());
        }
        assert!(!transmit(&tx,Request::Finalize(receipt,11),&mut stats).unwrap());
        assert_eq!(stats.full,1);
        assert!(transmit(&reply_tx,Reply::Finalized(receipt,11),&mut stats).unwrap());
        drop(reply_tx);
        // Closing the peer after a successful send must not erase its ACK.
        assert_eq!(try_reply(&reply_rx).unwrap(),Some(Reply::Finalized(receipt,11)));
        assert!(try_reply(&reply_rx).is_err());
        assert_eq!(try_reply(&rx).unwrap(),Some(Request::Finalize(receipt,11)));
    }
}
