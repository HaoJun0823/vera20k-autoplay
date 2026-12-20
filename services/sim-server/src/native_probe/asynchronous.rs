// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 11E.5: two disposable native owner loops, one narrow actor, two
//! transactions (cancel then commit). The mock Node remains separate:
//! its logical seam/cell admission cannot safely admit native actors.
//! No waits for peer messages inside a native frame loop.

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
    Commit(Offer, u64), // source's own committed retirement tick
}
impl Request {
    fn offer(self)->Offer {
        match self {Self::Prepare(o)|Self::Abort(o)|Self::Commit(o,_)=>o}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Receipt {
    offer:Offer,
    source_retired_tick:u64,
    native_id:u64,
    staged_tick:u64,
    active_tick:u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    Ready(Offer),
    Cancelled(Offer),
    Committed(Receipt),
}
impl Reply {
    fn offer(self)->Offer {
        match self {Self::Ready(o)|Self::Cancelled(o)=>o,Self::Committed(r)=>r.offer}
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
}

fn source_loop(runtime:&mut SimRuntime,gate:Candidate,strength:i32,limit:u64,
    requests:SyncSender<Request>,replies:Receiver<Reply>,progress:&AtomicU64)
    ->Result<SourceReport,String> {
    let id=spawn(runtime,gate,strength)?;
    let wanted=snapshot(runtime,id)?;
    if wanted.health!=strength || wanted.facing!=64 || wanted.rank!=0 {
        return Err("native async requires full-health rookie facing 64".into());
    }
    freeze(runtime,gate,id,wanted)?;
    let frozen_tick=runtime.simulation.session().tick();
    let mut request=Request::Prepare(Offer{sequence:1,snapshot:wanted});
    let mut budget=Budget::new(limit);
    let mut stats=Counters::default();
    let mut first_wait_frames=0;
    let mut restored_tick=None;
    let mut retired_tick=None;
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
                    held(runtime,gate,id,wanted)?;
                    budget.check()?;
                    // retire() performs exactly one committed native frame,
                    // then checks physical removal. No Commit sent before it.
                    let retired=retire(runtime,gate,id,wanted,frozen_tick)?;
                    budget.frames+=1;
                    retired_tick=Some(retired.tick);
                    request=Request::Commit(o,retired.tick);
                }
                (Request::Abort(_)|Request::Commit(_,_),Reply::Ready(_))=>{},
                (Request::Abort(o),Reply::Cancelled(_)) if o.sequence==1=>{
                    reveal(runtime,gate,id,wanted)?;
                    restored_tick=Some(runtime.simulation.session().tick());
                    freeze(runtime,gate,id,wanted)?;
                    request=Request::Prepare(Offer{sequence:2,snapshot:wanted});
                }
                (Request::Commit(o,tick),Reply::Committed(receipt))
                    if receipt.offer==o && receipt.source_retired_tick==tick=>{
                    let restored_tick=restored_tick.ok_or("native source never restored")?;
                    let retired_tick=retired_tick.ok_or("native source never retired")?;
                    if runtime.simulation.entities().get(id).is_some()
                        || runtime.simulation.in_logic_vector(id) {
                        return Err("source actor present after commit".into());
                    }
                    return Ok(SourceReport{snapshot:wanted,restored_id:id,frozen_tick,
                        restored_tick,retired_tick,frames:budget.frames,first_wait_frames,stats,receipt});
                }
                _=>return Err("native async unexpected reply for current phase".into()),
            }
        }
        // A terminal ACK may have been queued between the last poll and
        // the destination dropping its request receiver. Let the next
        // reply poll decide disconnect; never report false success or thaw.
        match send(&requests,request,&mut stats) {
            SendStatus::Disconnected if !matches!(request,Request::Commit(_,_)) =>
                return Err("native async destination disconnected before commit".into()),
            _=>{},
        }
        // Every loop executes a real ordinary native frame regardless of
        // queue capacity or whether the peer answered. No tick matching.
        budget.step(runtime)?;
        if !matches!(request,Request::Commit(_,_)) {held(runtime,gate,id,wanted)?;}
        if matches!(request,Request::Prepare(Offer{sequence:1,..})) {
            first_wait_frames+=1;
            progress.store(first_wait_frames,Ordering::Release);
        }
    }
}

fn verify_arrived(runtime:&SimRuntime,id:u64,wanted:Snapshot)->Result<(),String> {
    same_payload(runtime,id,wanted)?;
    let sim=&runtime.simulation;
    if !sim.entities().is_active(id) || !sim.entities().is_live_on_map(id)
        || !sim.in_logic_vector(id) || sim.object_is_pending_delete(id) {
        return Err("native async destination not live after frame".into());
    }
    Ok(())
}

fn destination_loop(runtime:&mut SimRuntime,gate:Candidate,strength:i32,limit:u64,
    requests:Receiver<Request>,replies:SyncSender<Reply>,progress:&AtomicU64)
    ->Result<DestinationReport,String> {
    let mut budget=Budget::new(limit);
    let mut stats=Counters::default();
    let mut before_poll_frames=0;
    let mut pending:Option<(Offer,u64,u64)>=None; // offer, local id, staged tick
    let mut cancelled:Option<(Offer,u64)>=None;
    let mut committed:Option<Receipt>=None;
    loop {
        budget.check()?;
        // Deliberate diagnostic stall: destination continues normal native
        // simulation, but postpones polling until source has committed >=3
        // frames. It does not wait on a channel or on another tick.
        if before_poll_frames==0 || progress.load(Ordering::Acquire)<STALL_FRAMES {
            budget.step(runtime)?;
            before_poll_frames+=1;
            continue;
        }
        if let Some(receipt)=committed {
            // ACK may have encountered a full reply queue. Retry without
            // re-running either the constructor or the activation.
            if transmit(&replies,Reply::Committed(receipt),&mut stats)? {
                let (_,discarded_id)=cancelled.ok_or("native destination never cancelled first offer")?;
                return Ok(DestinationReport{discarded_id,frames:budget.frames,
                    before_poll_frames,stats,receipt});
            }
            budget.step(runtime)?;
            verify_arrived(runtime,receipt.native_id,receipt.offer.snapshot)?;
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
            match request {
                Request::Prepare(o)=>{
                    if let Some((old,_,_))=pending {
                        if old!=o {return Err("native async changed pending offer".into());}
                    } else {
                        let expected=if cancelled.is_some(){2}else{1};
                        if o.sequence!=expected {return Err("native async invalid sequence".into());}
                        let id=stage(runtime,gate,o.snapshot)?;
                        budget.step(runtime)?;
                        held(runtime,gate,id,o.snapshot)?;
                        pending=Some((o,id,runtime.simulation.session().tick()));
                    }
                    let _=transmit(&replies,Reply::Ready(o),&mut stats)?;
                }
                Request::Abort(o) if o.sequence==1=>{
                    let (old,id,_)=pending.ok_or("abort without staged reservation")?;
                    if old!=o {return Err("native async abort mismatch".into());}
                    discard(runtime,gate,id,o.snapshot)?;
                    pending=None;
                    cancelled=Some((o,id));
                    let _=transmit(&replies,Reply::Cancelled(o),&mut stats)?;
                }
                Request::Commit(o,source_retired_tick) if o.sequence==2=>{
                    let (old,id,staged_tick)=pending.ok_or("commit without staged reservation")?;
                    if old!=o || source_retired_tick==0 {
                        return Err("native async commit mismatch".into());
                    }
                    if cancelled.is_some_and(|(_,old_id)|old_id==id) {
                        return Err("native async reused discarded local ID".into());
                    }
                    // Admission checked again at this owner boundary. This
                    // diagnostic fails closed if another actor took the cell.
                    reveal(runtime,gate,id,o.snapshot)?;
                    pending=None;
                    budget.step(runtime)?;
                    verify_arrived(runtime,id,o.snapshot)?;
                    committed=Some(Receipt{offer:o,source_retired_tick,native_id:id,staged_tick,
                        active_tick:runtime.simulation.session().tick()});
                    break;
                }
                _=>return Err("native async unexpected request".into()),
            }
        }
        // Do not advance a second time before first ACK attempt. Terminal
        // receipt is replayed on subsequent local iterations, not activation.
        if committed.is_some() {continue;}
        budget.step(runtime)?;
        if let Some((o,id,_))=pending {held(runtime,gate,id,o.snapshot)?;}
    }
}

#[derive(Debug)]
pub struct AsyncReport {
    pub pair:GatePair,
    pub source_candidates:usize,
    pub destination_candidates:usize,
    pub source_owner:String,
    pub destination_owner:String,
    pub source_id:u64,
    pub restored_id:u64,
    pub destination_id:u64,
    pub discarded_id:u64,
    pub source_frozen_tick:u64,
    pub source_restored_tick:u64,
    pub source_retired_tick:u64,
    pub destination_staged_tick:u64,
    pub destination_active_tick:u64,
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
        Ok((move || {
            let gate=ag.get().ok_or("native async unselected gate")?.source;
            source_loop(&mut runtime,gate,strength,limit,request_tx,reply_rx,&ap)
        },boot))
    })?;
    let bg=gates.clone();
    let b_result=prepare_with_ready(destination,move || {
        let mut runtime=load_skirmish(&destination_load)?;
        let boot=inspect(&runtime,grid,destination,source)?;
        let strength=boot.strength;
        Ok((move || {
            let gate=bg.get().ok_or("native async unselected gate")?.destination;
            destination_loop(&mut runtime,gate,strength,limit,request_rx,reply_tx,&progress)
        },boot))
    });
    let (b,b_boot)=match b_result {Ok(value)=>value,Err(e)=>{cancel(vec![a]);return Err(e);}};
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
    if ar.receipt!=br.receipt || ar.first_wait_frames<STALL_FRAMES || ar.stats.full==0 || br.before_poll_frames==0 {
        return Err("native async receipt or stalled-source progress mismatch".into());
    }
    Ok(AsyncReport{pair:selected,source_candidates:a_boot.candidates.len(),destination_candidates:b_boot.candidates.len(),
        source_owner:a_boot.owner,destination_owner:b_boot.owner,source_id:ar.snapshot.source_id,
        restored_id:ar.restored_id,destination_id:br.receipt.native_id,discarded_id:br.discarded_id,
        source_frozen_tick:ar.frozen_tick,source_restored_tick:ar.restored_tick,
        source_retired_tick:ar.retired_tick,destination_staged_tick:br.receipt.staged_tick,
        destination_active_tick:br.receipt.active_tick,source_frames:ar.frames,destination_frames:br.frames,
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
        let receipt=Receipt{offer,source_retired_tick:11,native_id:18,staged_tick:8,active_tick:10};
        let (tx,rx)=mpsc::sync_channel(CAPACITY);
        let (reply_tx,reply_rx)=mpsc::sync_channel(CAPACITY);
        let mut stats=Counters::default();
        for _ in 0..CAPACITY {
            assert!(transmit(&tx,Request::Commit(offer,11),&mut stats).unwrap());
        }
        assert!(!transmit(&tx,Request::Commit(offer,11),&mut stats).unwrap());
        assert_eq!(stats.full,1);
        assert!(transmit(&reply_tx,Reply::Committed(receipt),&mut stats).unwrap());
        drop(reply_tx);
        // Closing the peer after a successful send must not erase its ACK.
        assert_eq!(try_reply(&reply_rx).unwrap(),Some(Reply::Committed(receipt)));
        assert!(try_reply(&reply_rx).is_err());
        assert_eq!(try_reply(&rx).unwrap(),Some(Request::Commit(offer,11)));
    }
}
