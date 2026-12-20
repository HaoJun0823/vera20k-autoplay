// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 11E.4: bounded in-process migration transport for the mock transaction.
//! No SimRuntime mutation or production frame integration. Each endpoint is
//! owned exclusively by a region thread. No blocking operations in pump().

use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use crate::migration::{Actor, EntityId, Error, Message, Node};
use crate::topology::{Grid, WorldCell};

/// Separate request and response FIFO per directed transaction direction.
/// At most four cardinal peers, four queues per undirected adjacency.
pub const CAPACITY: usize = 2;
pub const DRAIN_PER_LANE: usize = CAPACITY;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub sent: u64,
    pub full: u64,
    pub disconnected: u64,
    pub received: u64,
    pub protocol_errors: u64,
}

fn inc(n:&mut u64) { *n=n.saturating_add(1); }

struct Link {
    peer: usize,
    /// Our outgoing transaction requests and the replies to those requests.
    requests_out: SyncSender<Message>,
    replies_in: Receiver<Message>,
    /// Peer's transaction requests and our replies to those requests.
    requests_in: Receiver<Message>,
    replies_out: SyncSender<Message>,
    counters: Counters,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SendStatus { Sent, Full, Disconnected }

pub(crate) fn send<T>(tx:&SyncSender<T>, message:T, counters:&mut Counters)->SendStatus {
    match tx.try_send(message) {
        Ok(()) => {inc(&mut counters.sent); SendStatus::Sent},
        Err(TrySendError::Full(_)) => {inc(&mut counters.full); SendStatus::Full},
        Err(TrySendError::Disconnected(_)) => {inc(&mut counters.disconnected); SendStatus::Disconnected},
    }
}

/// A region-local mock transaction owner. No external access to channel
/// senders: peer identity is supplied by topology, never message contents.
/// The protocol retains the current request, and reconstructs responses on
/// duplicate requests; a full mailbox need not allocate a retry buffer.
pub struct Owner {
    node: Node,
    links: Vec<Link>,
    pumps: u64,
}

impl Owner {
    pub fn begin(&mut self,id:EntityId,peer:usize,target:WorldCell)->Result<(),Error> {
        self.node.begin(id,peer,target).map(|_|())
    }
    pub fn cancel(&mut self,peer:usize)->Result<(),Error> {
        self.node.cancel(peer).map(|_|())
    }
    pub fn active(&self,id:EntityId)->Option<&Actor> { self.node.active(id) }
    pub fn frozen_count(&self)->usize { self.node.frozen_count() }
    pub fn reserved_count(&self)->usize { self.node.reserved_count() }
    pub fn active_count(&self)->usize { self.node.active_count() }
    pub fn pumps(&self)->u64 { self.pumps }
    pub fn counters(&self,peer:usize)->Option<Counters> {
        self.links.iter().find(|l|l.peer==peer).map(|l|l.counters)
    }

    /// Bounded owner-local safe-boundary work. For each neighbor:
    /// - consume <= CAPACITY replies and <= CAPACITY requests;
    /// - send at most one reply per consumed request;
    /// - try once to send the current outgoing phase.
    /// No blocking send/receive, spin, sleep, timeout, frame barrier or
    /// unbounded allocation. Congestion isolates the affected transaction.
    pub fn pump(&mut self) {
        inc(&mut self.pumps);
        for link in &mut self.links {
            for _ in 0..DRAIN_PER_LANE {
                match link.replies_in.try_recv() {
                    Ok(message) => {
                        inc(&mut link.counters.received);
                        // A response may select a new outbound phase. It is
                        // sent by retry below, never queued twice in this pump.
                        if self.node.receive(link.peer,message).is_err() {
                            inc(&mut link.counters.protocol_errors);
                        }
                    }
                    Err(TryRecvError::Empty|TryRecvError::Disconnected) => break,
                }
            }
            for _ in 0..DRAIN_PER_LANE {
                match link.requests_in.try_recv() {
                    Ok(message) => {
                        inc(&mut link.counters.received);
                        match self.node.receive(link.peer,message) {
                            Ok(Some(reply)) => {send(&link.replies_out,reply,&mut link.counters);},
                            Ok(None) => {},
                            Err(_) => inc(&mut link.counters.protocol_errors),
                        }
                    }
                    Err(TryRecvError::Empty|TryRecvError::Disconnected) => break,
                }
            }
            // Even a disconnected peer cannot implicitly thaw a source.
            // Retry (including Abort/Commit) remains the sole recovery path.
            if let Some(request)=self.node.retry(link.peer) {
                send(&link.requests_out,request,&mut link.counters);
            }
        }
    }
}

/// Initialize before starting owners. Each adjacency has independent lanes
/// for requests and responses in *both* directions, preventing request
/// saturation from starving replies on the reverse transaction.
pub fn owners(grid:Grid,match_id:u64,initial:Vec<Vec<Actor>>)->Result<Vec<Owner>,Error> {
    if initial.len()!=grid.count() {return Err(Error::InvalidRegion);}
    let mut owners=initial.into_iter().enumerate().map(|(region,actors)|{
        Node::new(grid,match_id,region,actors).map(|node|Owner{node,links:Vec::new(),pumps:0})
    }).collect::<Result<Vec<_>,_>>()?;
    for a in 0..grid.count() {
        for b in a+1..grid.count() {
            if crate::border::strip(grid,a,b).is_none() {continue;}
            let (ab_requests,ab_rx)=mpsc::sync_channel(CAPACITY);
            let (ab_replies,ab_reply_rx)=mpsc::sync_channel(CAPACITY);
            let (ba_requests,ba_rx)=mpsc::sync_channel(CAPACITY);
            let (ba_replies,ba_reply_rx)=mpsc::sync_channel(CAPACITY);
            owners[a].links.push(Link{peer:b,requests_out:ab_requests,replies_in:ab_reply_rx,
                requests_in:ba_rx,replies_out:ba_replies,counters:Counters::default()});
            owners[b].links.push(Link{peer:a,requests_out:ba_requests,replies_in:ba_reply_rx,
                requests_in:ab_rx,replies_out:ab_replies,counters:Counters::default()});
        }
    }
    Ok(owners)
}

fn checked<T>(r:Result<T,Error>)->Result<T,String> {r.map_err(|e|format!("{e:?}"))}
fn require(ok:bool, why:&str)->Result<(),String> {if ok {Ok(())} else {Err(why.into())}}

fn actor(region:usize,serial:u64,u:u32,v:u32)->Actor {
    Actor{id:EntityId{origin:region,serial},epoch:0,player:region as u32+40,
        cell:WorldCell{u,v},health:137}
}

fn pair(initial_a:Vec<Actor>,initial_b:Vec<Actor>)->Result<(Owner,Owner),String> {
    let mut v=checked(owners(Grid::new(2,1,32)?,9,vec![initial_a,initial_b]))?;
    let b=v.pop().ok_or("missing b")?;
    let a=v.pop().ok_or("missing a")?;
    Ok((a,b))
}

fn exclusive(a:&Owner,b:&Owner,id:EntityId)->bool {
    (a.active(id).is_some() as usize)+(b.active(id).is_some() as usize)<=1
}

fn completed(owner:&Owner,wanted:Actor,target:WorldCell)->bool {
    owner.active(wanted.id)==Some(&Actor{epoch:wanted.epoch+1,cell:target,..wanted})
}

fn duplex() -> Result<(),String> {
    let x=actor(0,1,62,31);
    let y=actor(1,2,65,32);
    let xt=WorldCell{u:66,v:31};
    let yt=WorldCell{u:61,v:32};
    let (mut a,mut b)=pair(vec![x],vec![y])?;
    checked(a.begin(x.id,1,xt))?;
    checked(b.begin(y.id,0,yt))?;
    // Fill one lane, then vary relative pump rates. Requests and replies
    // on each link cannot crowd out the opposite transaction's responses.
    for _ in 0..12 {a.pump();}
    for _ in 0..64 {
        a.pump(); a.pump(); b.pump();
        require(exclusive(&a,&b,x.id)&&exclusive(&a,&b,y.id),"duplex duplicate actor")?;
    }
    require(completed(&b,x,xt)&&completed(&a,y,yt) && a.frozen_count()+b.frozen_count()==0
        && a.reserved_count()+b.reserved_count()==0 && a.active_count()+b.active_count()==2,
        "duplex did not converge")?;
    Ok(())
}

fn abort_full() -> Result<(),String> {
    let x=actor(0,1,62,31);
    let (mut a,mut b)=pair(vec![x],vec![])?;
    checked(a.begin(x.id,1,WorldCell{u:66,v:31}))?;
    for _ in 0..16 {a.pump();}
    checked(a.cancel(1))?;
    require(a.active_count()==0 && a.frozen_count()==1,"cancel thawed without receipt")?;
    for _ in 0..64 {
        a.pump(); b.pump();
        require(exclusive(&a,&b,x.id),"abort duplicate actor")?;
    }
    require(a.active(x.id)==Some(&x)&&a.frozen_count()==0&&b.active_count()==0&&b.reserved_count()==0,
        "abort did not converge")
}

/// Inject duplicate packets into the fixed queue without polling the source.
/// Drop Committed once, then rely on the source's current-phase retry.
fn reply_full_and_lost_ack() -> Result<(),String> {
    use crate::migration::Kind;
    let x=actor(0,1,62,31);
    let target=WorldCell{u:66,v:31};
    let (mut a,mut b)=pair(vec![x],vec![])?;
    checked(a.begin(x.id,1,target))?;
    for _ in 0..CAPACITY {a.pump();}
    b.pump(); // reply lane full of Ready
    let prepare=a.node.retry(1).ok_or("missing prepare")?;
    a.links[0].requests_out.try_send(prepare).map_err(|e|e.to_string())?;
    b.pump(); // duplicate Ready cannot fit; destination reservation retained
    require(b.counters(0).is_some_and(|s|s.full>0) && b.reserved_count()==1,
        "reply mailbox saturation was not exercised")?;
    a.pump(); // select Commit
    b.pump(); // activate and emit Committed
    let ack=a.links[0].replies_in.try_recv().map_err(|e|e.to_string())?;
    require(ack.kind==Kind::Committed && completed(&b,x,target) &&
        a.frozen_count()==1 && exclusive(&a,&b,x.id),"missing lost-ack checkpoint")?;
    for _ in 0..32 {
        a.pump(); b.pump();
        require(exclusive(&a,&b,x.id),"duplicate activation after lost ack")?;
    }
    require(completed(&b,x,target) && b.active_count()==1 && a.frozen_count()==0
        && b.reserved_count()==0,"retry did not replay terminal decision")
}


fn independent_neighbor() -> Result<(),String> {
    let x=actor(0,1,62,31);
    let y=actor(0,2,31,62);
    let xt=WorldCell{u:66,v:31};
    let yt=WorldCell{u:31,v:66};
    let mut v=checked(owners(Grid::new(2,2,32)?,9,vec![vec![x,y],vec![],vec![],vec![]]))?;
    let mut c=v.remove(2);
    let mut b=v.remove(1);
    let mut a=v.remove(0);
    checked(a.begin(x.id,1,xt))?;
    checked(a.begin(y.id,2,yt))?;
    for _ in 0..64 {
        a.pump(); c.pump();
        require(exclusive(&a,&c,y.id),"neighbor duplicate actor")?;
    }
    require(b.pumps()==0 && a.frozen_count()==1 && a.active(x.id).is_none()
        && completed(&c,y,yt) && a.counters(1).is_some_and(|s|s.full>0),
        "stalled neighbor prevented independent migration")?;
    for _ in 0..64 {a.pump(); b.pump(); c.pump();}
    require(completed(&b,x,xt) && a.frozen_count()==0 && b.reserved_count()==0,
        "stalled neighbor did not recover")
}

fn disconnected() -> Result<(),String> {
    let x=actor(0,1,62,31);
    let (mut a,b)=pair(vec![x],vec![])?;
    checked(a.begin(x.id,1,WorldCell{u:66,v:31}))?;
    drop(b);
    for _ in 0..32 {a.pump();}
    checked(a.cancel(1))?;
    for _ in 0..32 {a.pump();}
    require(a.pumps()==64 && a.active_count()==0 && a.frozen_count()==1
        && a.counters(1).is_some_and(|s|s.disconnected>0),
        "disconnected peer caused implicit thaw or blocked owner")?;

    // Disconnect after the receiver has committed, but before source
    // consumes the terminal acknowledgement. The owner must not restore
    // its frozen actor even if there will never be another response.
    let (mut a,mut b)=pair(vec![x],vec![])?;
    let target=WorldCell{u:66,v:31};
    checked(a.begin(x.id,1,target))?;
    a.pump(); b.pump(); a.pump(); b.pump();
    require(completed(&b,x,target) && a.frozen_count()==1,"missing committed disconnect checkpoint")?;
    // Simulate a lost acknowledgement before removing the destination.
    for _ in 0..CAPACITY {let _=a.links[0].replies_in.try_recv();}
    drop(b);
    for _ in 0..64 {a.pump();}
    require(a.cancel(1)==Err(Error::TooLate) && a.frozen_count()==1
        && a.active_count()==0 && a.counters(1).is_some_and(|s|s.disconnected>0),
        "committed source resurrected after peer disconnected")
}

/// Real OS threads with independent pump loops. Only the smoke harness has
/// a gate: the deliberately paused peer begins after 128 fast-owner pumps.
/// No gameplay simulation or measured speedup is claimed.
fn threaded_stall() -> Result<(),String> {
    use std::sync::atomic::{AtomicBool,Ordering};
    use std::time::{Duration,Instant};
    let x=actor(0,1,62,31);
    let target=WorldCell{u:66,v:31};
    let (mut a,mut b)=pair(vec![x],vec![])?;
    let (resume_tx,resume_rx)=mpsc::sync_channel::<()>(1);
    let done=AtomicBool::new(false);
    std::thread::scope(|scope| {
        let done_a=&done;
        let fast=scope.spawn(move || {
            let result=(|| {
                checked(a.begin(x.id,1,target))?;
                for _ in 0..128 {a.pump();}
                require(a.pumps()==128 && a.frozen_count()==1 &&
                    a.counters(1).is_some_and(|s|s.full>=126),"fast owner failed stalled-peer test")?;
                resume_tx.send(()).map_err(|_|"slow owner unavailable")?;
                let deadline=Instant::now()+Duration::from_secs(10);
                while a.frozen_count()!=0 {
                    a.pump();
                    require(Instant::now()<deadline,"fast owner convergence deadline")?;
                    std::thread::yield_now();
                }
                require(a.active_count()==0,"source unexpectedly active after commit")
            })();
            done_a.store(true,Ordering::Release);
            result
        });
        let done_b=&done;
        let slow=scope.spawn(move || {
            resume_rx.recv_timeout(Duration::from_secs(10)).map_err(|e|e.to_string())?;
            let deadline=Instant::now()+Duration::from_secs(10);
            while !done_b.load(Ordering::Acquire) {
                b.pump();
                require(Instant::now()<deadline,"slow owner convergence deadline")?;
                std::thread::yield_now();
            }
            require(completed(&b,x,target) && b.active_count()==1 && b.reserved_count()==0,
                "destination did not finish exactly one admission")
        });
        let a_result=fast.join().map_err(|_|"fast owner panicked".to_string())?;
        let b_result=slow.join().map_err(|_|"slow owner panicked".to_string())?;
        a_result?;
        b_result
    })
}

pub fn run_transport_smoke()->Result<Vec<&'static str>,String> {
    let cases:[(&str,fn()->Result<(),String>);6]=[
        ("duplex",duplex),
        ("abort_full",abort_full),
        ("reply_full_and_lost_ack",reply_full_and_lost_ack),
        ("independent_neighbor",independent_neighbor),
        ("disconnected",disconnected),
        ("threaded_stall",threaded_stall),
    ];
    let mut passed=Vec::new();
    for (name,case) in cases {
        case().map_err(|e|format!("transport {name}: {e}"))?;
        passed.push(name);
    }
    Ok(passed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn duplex_lanes() {duplex().unwrap();}
    #[test] fn abort_full_lane() {abort_full().unwrap();}
    #[test] fn full_reply_replay() {reply_full_and_lost_ack().unwrap();}
    #[test] fn independent_links() {independent_neighbor().unwrap();}
    #[test] fn disconnect_fails_closed() {disconnected().unwrap();}
    #[test] fn real_thread_stall() {threaded_stall().unwrap();}
}
