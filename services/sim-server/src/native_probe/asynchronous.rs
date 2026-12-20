// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 11E.6: two disposable native owner loops, one narrow actor, two
//! transactions (cancel then commit). The mock Node remains separate:
//! its logical seam/cell admission cannot safely admit native actors.
//! No waits for peer messages inside a native frame loop.
//! 11F.2: destination uses an isolated, source-attributed parking House.

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};
use std::time::Instant;
use crate::migration_transport::{CAPACITY, DRAIN_PER_LANE, Counters, SendStatus, send};

pub const MIN_FRAMES: u64 = 16;
pub const MAX_FRAMES: u64 = 1024;
const STALL_FRAMES: u64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Offer {
    // Unique inside this disposable session. Native stable IDs have only
    // regional meaning; source region + source ID identify the probe.
    sequence: u8,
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
    Ready(Offer),
    Cancelled(Offer),
    Rejected(Offer),
    Activated(Receipt),
    Finalized(Receipt,u64),
}
impl Reply {
    fn offer(self)->Offer {
        match self {Self::Ready(o)|Self::Cancelled(o)|Self::Rejected(o)=>o,Self::Activated(r)|Self::Finalized(r,_)=>r.offer}
    }
}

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
}

fn source_loop(runtime:&mut SimRuntime,gate:Candidate,strength:i32,limit:u64,
    requests:SyncSender<Request>,replies:Receiver<Reply>,progress:&AtomicU64)
    ->Result<SourceReport,String> {
    let owner=runtime.simulation.session().current_house().ok_or("missing source house")?;
    let id=spawn(runtime,gate,strength)?;
    let wanted=snapshot(runtime,owner,id)?;
    if wanted.health!=strength || wanted.facing!=64 || wanted.rank!=0 {
        return Err("native async requires full-health rookie facing 64".into());
    }
    freeze(runtime,owner,gate,id,wanted)?;
    let frozen_tick=runtime.simulation.session().tick();
    let mut request=Request::Prepare(Offer{sequence:1,snapshot:wanted});
    let mut budget=Budget::new(limit);
    let mut stats=Counters::default();
    let mut first_wait_frames=0;
    let mut restored_tick=None;
    let mut retired_tick=None;
    let mut activation_ack_tick=None;
    loop {
        budget.check()?;
        for _ in 0..DRAIN_PER_LANE {
            let Some(reply)=try_reply(&replies)? else {break;};
            stats.received=stats.received.saturating_add(1);
            let offer=request.offer();
            if reply.offer().snapshot!=wanted || reply.offer().sequence>offer.sequence {
                return Err("native async mismatched response".into());
            }
            if reply.offer().sequence<offer.sequence {continue;} // late first transaction
            match (request,reply) {
                (Request::Prepare(o),Reply::Ready(_)) if o.sequence==1=>{
                    request=Request::Abort(o);
                }
                (Request::Prepare(o),Reply::Ready(_)) if o.sequence==2=>{
                    held_isolated(runtime,owner,gate,id,wanted)?;
                    // Do NOT destroy the source at Ready. The destination
                    // must prove successful native admission first.
                    request=Request::Activate(o);
                }
                (Request::Abort(_)|Request::Activate(_)|Request::Finalize(_,_),Reply::Ready(_))=>{},
                (Request::Activate(o),Reply::Activated(receipt)) if receipt.offer==o=>{
                    held_isolated(runtime,owner,gate,id,wanted)?;
                    if receipt.native_id==0 || receipt.staged_tick>=receipt.active_tick {
                        return Err("native async invalid activation receipt".into());
                    }
                    budget.check()?;
                    activation_ack_tick=Some(runtime.simulation.session().tick());
                    // Source remains hidden until this activation proof.
                    let retired=retire(runtime,gate,id,wanted,frozen_tick)?;
                    budget.frames+=1;
                    retired_tick=Some(retired.tick);
                    request=Request::Finalize(receipt,retired.tick);
                }
                (Request::Finalize(old,_),Reply::Activated(receipt)) if old==receipt=>{},
                (Request::Prepare(_)|Request::Activate(_),Reply::Rejected(_))=>{
                    // Only an explicit pre-activation rejection can restore
                    // here; never infer failure from silence/disconnect.
                    reveal(runtime,owner,gate,id,wanted)?;
                    return Err("native async admission rejected; source restored with same ID".into());
                }
                (Request::Abort(o),Reply::Cancelled(_)) if o.sequence==1=>{
                    reveal(runtime,owner,gate,id,wanted)?;
                    restored_tick=Some(runtime.simulation.session().tick());
                    freeze(runtime,owner,gate,id,wanted)?;
                    request=Request::Prepare(Offer{sequence:2,snapshot:wanted});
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
                    return Ok(SourceReport{snapshot:wanted,restored_id:id,frozen_tick,
                        restored_tick,retired_tick,activation_ack_tick,frames:budget.frames,first_wait_frames,stats,receipt});
                }
                _=>return Err("native async unexpected reply for current phase".into()),
            }
        }
        // A terminal rejection or final ACK may have been queued between
        // the last poll and destination dropping its request receiver.
        // Let the next reply poll decide disconnect; no implicit thaw.
        let _=send(&requests,request,&mut stats);
        // Every loop executes a real ordinary native frame regardless of
        // queue capacity or whether the peer answered. No tick matching.
        budget.step(runtime)?;
        if !matches!(request,Request::Finalize(_,_)) {held_isolated(runtime,owner,gate,id,wanted)?;}
        if matches!(request,Request::Prepare(Offer{sequence:1,..})) {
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

fn destination_loop(runtime:&mut SimRuntime,proxy:&proxy::ParkingProxy,gate:Candidate,strength:i32,limit:u64,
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
    let mut rejected:Option<Offer>=None;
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
        if let Some(offer)=rejected {
            // Rejection is only created before activation, after discarding
            // any never-admitted constructor. Retry delivery on saturation.
            if transmit(&replies,Reply::Rejected(offer),&mut stats)? {
                return Err("native async destination refused placement before activation".into());
            }
            budget.step(runtime)?;
            continue;
        }
        if let Some((receipt,source_retired_tick,finalized_tick))=finalized {
            if transmit(&replies,Reply::Finalized(receipt,source_retired_tick),&mut stats)? {
                let (_,discarded_id)=cancelled.ok_or("native destination never cancelled first offer")?;
                return Ok(DestinationReport{discarded_id,frames:budget.frames,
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
                || offer.snapshot.facing!=64 || !(1..=2).contains(&offer.sequence) {
                return Err("native async invalid narrow offer".into());
            }
            if let Some((old,_))=cancelled {
                if old.sequence==offer.sequence {
                    if old!=offer {return Err("native async changed cancelled offer".into());}
                    let _=transmit(&replies,Reply::Cancelled(old),&mut stats)?;
                    continue;
                }
                if offer.snapshot!=old.snapshot {return Err("native async changed source identity".into());}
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
                        if o.sequence!=expected {return Err("native async invalid sequence".into());}
                        if !accepts(runtime,gate.local) {rejected=Some(o);break;}
                        let id=stage(runtime,owner,gate,o.snapshot)?;
                        budget.step(runtime)?;
                        held_isolated(runtime,owner,gate,id,o.snapshot)?;
                        pending=Some((o,id,runtime.simulation.session().tick()));
                    }
                    let _=transmit(&replies,Reply::Ready(o),&mut stats)?;
                }
                Request::Abort(o) if o.sequence==1=>{
                    let (old,id,_)=pending.ok_or("abort without staged reservation")?;
                    if old!=o {return Err("native async abort mismatch".into());}
                    discard(runtime,owner,gate,id,o.snapshot)?;
                    pending=None;
                    cancelled=Some((o,id));
                    let _=transmit(&replies,Reply::Cancelled(o),&mut stats)?;
                }
                Request::Activate(o) if o.sequence==2=>{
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
                        rejected=Some(o);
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

pub fn run(loads:Vec<LoadConfig>,grid:Grid,limit:u64)->Result<AsyncReport,String> {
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
            source_loop(&mut runtime,gate,strength,limit,request_tx,reply_rx,&ap)
        },(boot,profile)))
    })?;
    let (a_boot,profile)=a_boot;
    if profile.name != a_boot.owner {cancel(vec![a]);return Err("source profile mismatch".into());}
    let bg=gates.clone();
    let b_result=prepare_with_ready(destination,move || {
        let mut runtime=load_skirmish(&destination_load)?;
        let boot=inspect(&runtime,grid,destination,source)?;
        let strength=boot.strength;
        let proxy=proxy::ParkingProxy::provision(&mut runtime,0,profile)?;
        let receipt=(proxy.name.clone(),proxy.local_home.clone(),proxy.profile.country.clone(),proxy.houses_before);
        Ok((move || {
            let gate=bg.get().ok_or("native async unselected gate")?.destination;
            destination_loop(&mut runtime,&proxy,gate,strength,limit,request_rx,reply_tx,&progress)
        },(boot,receipt)))
    });
    let (b,b_boot)=match b_result {Ok(value)=>value,Err(e)=>{cancel(vec![a]);return Err(e);}};
    let (b_boot,(proxy_name,destination_home,proxy_country,houses_before))=b_boot;
    // Two-seat diagnostic identity scope only, not the 120-player directory.
    use crate::federation::{Seat, SeatKind};
    use crate::identity::{HouseBindings, ProxyBinding};
    use crate::live::Player;
    let players=[
        Player{seat:Seat{global_id:0,region:source,local_slot:0,kind:SeatKind::Local},native_house:a_boot.owner.clone()},
        Player{seat:Seat{global_id:1,region:destination,local_slot:0,kind:SeatKind::Local},native_house:b_boot.owner.clone()},
    ];
    let binding=ProxyBinding{region:destination,player:0,native_house:proxy_name.clone()};
    if destination_home!=b_boot.owner || HouseBindings::new(grid,&players,&[binding]).is_err() {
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
    Ok(AsyncReport{pair:selected,source_candidates:a_boot.candidates.len(),destination_candidates:b_boot.candidates.len(),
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
        let offer=Offer{sequence:2,snapshot:Snapshot{source_id:17,health:400,facing:64,rank:0}};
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
