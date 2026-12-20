// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 11E.2: pure mock ownership transfer. Not connected to native actors,
//! commands, timers or the lossy border mailbox. A trusted in-process owner
//! must retry its current message until a matching terminal response arrives.

use std::collections::BTreeMap;
use crate::border::strip;
use crate::topology::{Grid, WorldCell};

pub const MAX_ACTORS: usize = 4096; // mock capacity; includes escrow/reservations

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EntityId {
    pub origin: usize,
    pub serial: u64,
}

/// Mock identity/state only. Do NOT interpret this as a native save record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Actor {
    pub id: EntityId,
    pub epoch: u64,
    pub player: u32,
    pub cell: WorldCell,
    pub health: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub match_id: u64,
    pub source: usize,
    pub destination: usize,
    pub sequence: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offer {
    pub actor: Actor,
    pub target: WorldCell,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Prepare(Offer), Ready, Commit, Committed, Abort, Cancelled, Rejected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    pub key: Key,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidRegion, InvalidActor, InvalidTarget, Busy, Missing, TooLate,
    Exhausted, WrongRoute, OutOfOrder, Conflict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase { Preparing, Aborting, Committing }

#[derive(Clone, Copy, Debug)]
struct Escrow {
    key: Key,
    offer: Offer,
    phase: Phase,
}

impl Escrow {
    fn message(self) -> Message {
        Message { key:self.key, kind:match self.phase {
            Phase::Preparing => Kind::Prepare(self.offer),
            Phase::Aborting => Kind::Abort,
            Phase::Committing => Kind::Commit,
        }}
    }
}

#[derive(Default)]
struct Outgoing {
    /// Last fully concluded sequence; never reused in this match.
    concluded: u64,
    escrow: Option<Escrow>,
}

#[derive(Clone, Copy, Debug)]
struct Terminal {
    sequence: u64,
    result: Kind,
}

#[derive(Default)]
struct Incoming {
    /// At most one pending transaction and one terminal replay record.
    pending: Option<Offer>,
    terminal: Option<Terminal>,
}

impl Incoming {
    fn expected(&self) -> Option<u64> {
        self.terminal.map_or(Some(1), |t| t.sequence.checked_add(1))
    }
}

/// Mock owner, operated by exactly one thread. No shared mutable world,
/// no queues or locks inside. One active transfer per directed neighbor.
/// Failure/restart persistence is deliberately outside this model.
pub struct Node {
    grid: Grid,
    match_id: u64,
    region: usize,
    live: BTreeMap<EntityId, Actor>,
    outgoing: BTreeMap<usize, Outgoing>,
    incoming: BTreeMap<usize, Incoming>,
}

impl Node {
    /// Initial IDs can originate only once in their designated region.
    /// No reseed/insert API after construction.
    pub fn new(grid: Grid, match_id: u64, region: usize, initial: Vec<Actor>) -> Result<Self, Error> {
        if grid.tile(region).is_none() { return Err(Error::InvalidRegion); }
        if initial.len() > MAX_ACTORS { return Err(Error::Busy); }
        let mut node = Self { grid, match_id, region, live:BTreeMap::new(),
            outgoing:BTreeMap::new(), incoming:BTreeMap::new() };
        for peer in 0..grid.count() {
            if strip(grid,region,peer).is_some() {
                node.outgoing.insert(peer,Outgoing::default());
                node.incoming.insert(peer,Incoming::default());
            }
        }
        for actor in initial {
            if actor.id.origin != region || actor.epoch != 0 || actor.health == 0
                || grid.unproject(actor.cell).is_none_or(|(r,_)|r!=region)
                || node.live.contains_key(&actor.id)
                || node.live.values().any(|a| a.cell==actor.cell)
            { return Err(Error::InvalidActor); }
            node.live.insert(actor.id,actor);
        }
        Ok(node)
    }

    /// Only these records may execute mock gameplay. Frozen escrow and
    /// incoming reservations are deliberately absent from the active map.
    pub fn active(&self, id: EntityId) -> Option<&Actor> { self.live.get(&id) }
    pub fn active_count(&self) -> usize { self.live.len() }
    pub fn frozen_count(&self) -> usize {
        self.outgoing.values().filter(|l|l.escrow.is_some()).count()
    }
    pub fn reserved_count(&self) -> usize {
        self.incoming.values().filter(|l|l.pending.is_some()).count()
    }
    fn capacity_used(&self) -> usize {
        self.active_count()+self.frozen_count()+self.reserved_count()
    }
    fn conflicts(&self,id:EntityId,cell:WorldCell) -> bool {
        // Bounded mock scan; native integration must use its existing
        // store/occupancy indexes, not this scan for ordinary gameplay.
        self.live.contains_key(&id) || self.live.values().any(|a|a.cell==cell)
            || self.outgoing.values().filter_map(|l|l.escrow)
                .any(|e|e.offer.actor.id==id || e.offer.actor.cell==cell)
            || self.incoming.values().filter_map(|l|l.pending)
                .any(|o|o.actor.id==id || o.target==cell)
    }

    fn valid_route(&self, source:usize, destination:usize, offer:Offer) -> bool {
        strip(self.grid,source,destination).is_some_and(|r|r.contains(offer.actor.cell))
            && strip(self.grid,destination,source).is_some_and(|r|r.contains(offer.target))
            && self.grid.unproject(offer.actor.cell).is_some_and(|(r,_)|r==source)
            && self.grid.unproject(offer.target).is_some_and(|(r,_)|r==destination)
            && offer.actor.id.origin < self.grid.count()
            && offer.actor.epoch < u64::MAX && offer.actor.health > 0
    }

    /// Freeze before Prepare: move the sole active record into source
    /// escrow, retaining its source cell/capacity until a terminal reply.
    /// This conservative choice may pause the actor during congestion.
    pub fn begin(&mut self, id:EntityId, destination:usize, target:WorldCell) -> Result<Message,Error> {
        let link = self.outgoing.get(&destination).ok_or(Error::InvalidRegion)?;
        if link.escrow.is_some() { return Err(Error::Busy); }
        let sequence = link.concluded.checked_add(1).ok_or(Error::Exhausted)?;
        let actor = *self.live.get(&id).ok_or(Error::Missing)?;
        let offer = Offer{actor,target};
        if !self.valid_route(self.region,destination,offer) { return Err(Error::InvalidTarget); }
        let key = Key{match_id:self.match_id,source:self.region,destination,sequence};
        let escrow = Escrow{key,offer,phase:Phase::Preparing};
        self.live.remove(&id);
        self.outgoing.get_mut(&destination).ok_or(Error::InvalidRegion)?.escrow=Some(escrow);
        Ok(escrow.message())
    }

    /// No implicit cancellation on timeout; caller may retry indefinitely.
    pub fn retry(&self, peer:usize) -> Option<Message> {
        self.outgoing.get(&peer)?.escrow.map(Escrow::message)
    }

    /// Before Commit, ask destination for an explicit terminal cancellation.
    /// Once Commit is chosen, only retry Commit; never resurrect on timeout.
    pub fn cancel(&mut self, peer:usize) -> Result<Message,Error> {
        let e = self.outgoing.get_mut(&peer).ok_or(Error::InvalidRegion)?
            .escrow.as_mut().ok_or(Error::Missing)?;
        if e.phase==Phase::Committing { return Err(Error::TooLate); }
        e.phase=Phase::Aborting;
        Ok(e.message())
    }

    /// 'from' is the trusted transport peer, not caller-supplied identity
    /// from an untrusted remote network. Direction comes from the message
    /// kind. Returns next response/request if appropriate. Stale packets
    /// never mutate state; caller may drop errors and retry its current phase.
    pub fn receive(&mut self, from:usize, message:Message) -> Result<Option<Message>,Error> {
        let key=message.key;
        if key.match_id!=self.match_id || key.sequence==0
            || strip(self.grid,key.source,key.destination).is_none()
        { return Err(Error::WrongRoute); }
        match message.kind {
            Kind::Prepare(_) | Kind::Commit | Kind::Abort => {
                if from!=key.source || self.region!=key.destination { return Err(Error::WrongRoute); }
                self.request(message).map(Some)
            }
            _ => {
                if from!=key.destination || self.region!=key.source { return Err(Error::WrongRoute); }
                self.response(message)
            }
        }
    }

    fn terminal(&mut self, key:Key, result:Kind) -> Message {
        let link=self.incoming.get_mut(&key.source).expect("validated incoming neighbor");
        link.pending=None;
        link.terminal=Some(Terminal{sequence:key.sequence,result});
        Message{key,kind:result}
    }

    fn request(&mut self, message:Message) -> Result<Message,Error> {
        let key=message.key;
        let link=self.incoming.get(&key.source).ok_or(Error::WrongRoute)?;
        if let Some(t)=link.terminal {
            if key.sequence==t.sequence { return Ok(Message{key,kind:t.result}); }
            if key.sequence<t.sequence { return Err(Error::OutOfOrder); }
        }
        if link.expected()!=Some(key.sequence) { return Err(Error::OutOfOrder); }
        let pending=link.pending;
        match message.kind {
            Kind::Prepare(offer) => {
                if let Some(old)=pending {
                    if old!=offer { return Err(Error::Conflict); }
                    return Ok(Message{key,kind:Kind::Ready});
                }
                if !self.valid_route(key.source,key.destination,offer)
                    || self.capacity_used()>=MAX_ACTORS || self.conflicts(offer.actor.id,offer.target)
                { return Ok(self.terminal(key,Kind::Rejected)); }
                self.incoming.get_mut(&key.source).expect("validated neighbor").pending=Some(offer);
                Ok(Message{key,kind:Kind::Ready})
            }
            Kind::Abort => Ok(self.terminal(key,Kind::Cancelled)),
            Kind::Commit => {
                let offer=pending.ok_or(Error::OutOfOrder)?;
                // Reservation has exclusive mock target cell, ID and capacity.
                let actor=Actor{cell:offer.target,epoch:offer.actor.epoch.checked_add(1).ok_or(Error::Exhausted)?,..offer.actor};
                if self.live.contains_key(&actor.id) || self.live.values().any(|a|a.cell==actor.cell) {
                    return Err(Error::Conflict); // fail closed: never overwrite
                }
                self.live.insert(actor.id,actor);
                Ok(self.terminal(key,Kind::Committed))
            }
            _ => Err(Error::WrongRoute),
        }
    }

    fn response(&mut self, message:Message) -> Result<Option<Message>,Error> {
        let key=message.key;
        let link=self.outgoing.get_mut(&key.destination).ok_or(Error::WrongRoute)?;
        let Some(escrow)=link.escrow.as_mut() else {
            return if key.sequence<=link.concluded {Ok(None)} else {Err(Error::OutOfOrder)};
        };
        if escrow.key!=key {
            return if key.sequence<=link.concluded {Ok(None)} else {Err(Error::OutOfOrder)};
        }
        match (escrow.phase,message.kind) {
            (Phase::Preparing,Kind::Ready) => {
                escrow.phase=Phase::Committing;
                Ok(Some(escrow.message()))
            }
            (Phase::Committing,Kind::Ready) => Ok(Some(escrow.message())),
            (Phase::Aborting,Kind::Ready) => Ok(Some(escrow.message())),
            (Phase::Preparing,Kind::Rejected) | (Phase::Aborting,Kind::Rejected|Kind::Cancelled) => {
                let actor=escrow.offer.actor;
                if self.live.contains_key(&actor.id) || self.live.values().any(|a|a.cell==actor.cell) {
                    return Err(Error::Conflict);
                }
                self.live.insert(actor.id,actor);
                link.escrow=None;
                link.concluded=key.sequence;
                Ok(None)
            }
            (Phase::Committing,Kind::Committed) => {
                link.escrow=None;
                link.concluded=key.sequence;
                Ok(None)
            }
            _ => Err(Error::Conflict), // in particular never thaw after Commit
        }
    }
}

// Reusable deterministic tests, also runnable inside the existing control
// smoke without loading extra retail maps or creating native entities.
fn mock<T>(result: Result<T,Error>) -> Result<T,String> {
    result.map_err(|e|format!("mock migration: {e:?}"))
}

macro_rules! verify {
    ($condition:expr) => {
        if !$condition { return Err(format!("migration invariant: {}",stringify!($condition))); }
    };
}

fn respond(node:&mut Node,from:usize,message:Message) -> Result<Message,String> {
    mock(node.receive(from,message))?.ok_or_else(||"expected migration response".into())
}

fn fixture(blocked:bool) -> Result<(Node,Node,Actor,WorldCell),String> {
    let grid=Grid::new(2,1,32)?;
    let actor=Actor{id:EntityId{origin:0,serial:17},epoch:0,player:42,
        cell:WorldCell{u:62,v:31},health:137};
    let target=WorldCell{u:66,v:31};
    let initial=if blocked {vec![Actor{id:EntityId{origin:1,serial:17},epoch:0,
        player:99,cell:target,health:100}]} else {vec![]};
    Ok((mock(Node::new(grid,7,0,vec![actor]))?,mock(Node::new(grid,7,1,initial))?,actor,target))
}

fn exclusive(a:&Node,b:&Node,id:EntityId) -> bool {
    (a.active(id).is_some() as usize) + (b.active(id).is_some() as usize) <= 1
}

fn lost_ack_and_roundtrip() -> Result<(),String> {
    let (mut a,mut b,actor,target)=fixture(false)?;
    let prepare=mock(a.begin(actor.id,1,target))?;
    verify!(a.active(actor.id).is_none() && a.frozen_count()==1);
    let ready=respond(&mut b,0,prepare)?;
    verify!(ready.kind==Kind::Ready && b.reserved_count()==1 && b.active_count()==0);
    verify!(respond(&mut b,0,prepare)?==ready);
    verify!(exclusive(&a,&b,actor.id));
    let commit=respond(&mut a,1,ready)?;
    verify!(commit.kind==Kind::Commit && exclusive(&a,&b,actor.id));
    verify!(a.cancel(1)==Err(Error::TooLate)); // cannot return actor after sending Commit
    let ack=respond(&mut b,0,commit)?;
    verify!(ack.kind==Kind::Committed && b.active(actor.id)==Some(&Actor{epoch:1,cell:target,..actor}));
    verify!(exclusive(&a,&b,actor.id) && a.frozen_count()==1);
    // Drop first ack, retry commit. Destination activates only once.
    verify!(a.retry(1)==Some(commit));
    verify!(respond(&mut b,0,commit)?==ack && b.active_count()==1);
    verify!(mock(a.receive(1,ack))?.is_none() && a.frozen_count()==0);
    verify!(mock(a.receive(1,ack))?.is_none()); // duplicate ack
    // Move back via independent reverse-link sequence, same global identity.
    let back=mock(b.begin(actor.id,0,actor.cell))?;
    let r=respond(&mut a,1,back)?;
    let c=respond(&mut b,0,r)?;
    let d=respond(&mut a,1,c)?;
    mock(b.receive(0,d))?;
    verify!(a.active(actor.id)==Some(&Actor{epoch:2,..actor}) && b.active_count()==0);
    // Stale first commit cannot recreate a departed actor.
    verify!(respond(&mut b,0,commit)?==ack && b.active_count()==0);
    verify!(exclusive(&a,&b,actor.id));
    // Advance source stream then old transaction must no longer replay.
    let newer=mock(a.begin(actor.id,1,target))?;
    verify!(newer.key.sequence==2);
    let newer_ready=respond(&mut b,0,newer)?;
    let newer_commit=respond(&mut a,1,newer_ready)?;
    let newer_ack=respond(&mut b,0,newer_commit)?;
    mock(a.receive(1,newer_ack))?;
    verify!(b.receive(0,commit)==Err(Error::OutOfOrder));
    verify!(b.active(actor.id)==Some(&Actor{epoch:3,cell:target,..actor}));
    verify!(exclusive(&a,&b,actor.id));
    Ok(())
}

fn abort_before_offer() -> Result<(),String> {
    let (mut a,mut b,actor,target)=fixture(false)?;
    let prepare=mock(a.begin(actor.id,1,target))?;
    let abort=mock(a.cancel(1))?;
    verify!(a.active_count()==0 && a.retry(1)==Some(abort));
    let cancelled=respond(&mut b,0,abort)?;
    verify!(cancelled.kind==Kind::Cancelled && b.reserved_count()==0);
    // Late Prepare and duplicate Abort get same terminal result.
    verify!(respond(&mut b,0,prepare)?==cancelled);
    verify!(respond(&mut b,0,abort)?==cancelled);
    mock(a.receive(1,cancelled))?;
    mock(a.receive(1,cancelled))?;
    verify!(a.active(actor.id)==Some(&actor) && b.active_count()==0);
    verify!(a.frozen_count()==0 && exclusive(&a,&b,actor.id));
    let next=mock(a.begin(actor.id,1,target))?;
    verify!(next.key.sequence==2);
    verify!(respond(&mut b,0,next)?.kind==Kind::Ready);
    verify!(mock(a.receive(1,cancelled))?.is_none()); // old ack cannot thaw new transaction
    verify!(a.active_count()==0 && a.retry(1)==Some(next));
    Ok(())
}

fn abort_after_reservation() -> Result<(),String> {
    let (mut a,mut b,actor,target)=fixture(false)?;
    let prepare=mock(a.begin(actor.id,1,target))?;
    let ready=respond(&mut b,0,prepare)?;
    let abort=mock(a.cancel(1))?;
    verify!(respond(&mut a,1,ready)?==abort); // stale ready cannot select Commit
    let done=respond(&mut b,0,abort)?;
    verify!(b.reserved_count()==0 && b.active_count()==0);
    verify!(respond(&mut b,0,Message{key:prepare.key,kind:Kind::Commit})?==done);
    mock(a.receive(1,done))?;
    verify!(a.active(actor.id)==Some(&actor) && exclusive(&a,&b,actor.id));
    Ok(())
}

fn rejected_occupied() -> Result<(),String> {
    let (mut a,mut b,actor,target)=fixture(true)?;
    let prepare=mock(a.begin(actor.id,1,target))?;
    let reject=respond(&mut b,0,prepare)?;
    verify!(reject.kind==Kind::Rejected && b.reserved_count()==0);
    verify!(respond(&mut b,0,prepare)?==reject);
    // Lost rejection keeps source frozen until explicit terminal reply.
    verify!(a.retry(1)==Some(prepare) && a.active_count()==0);
    mock(a.receive(1,reject))?;
    verify!(a.active(actor.id)==Some(&actor) && b.active_count()==1);
    verify!(b.active(actor.id).is_none() && exclusive(&a,&b,actor.id));
    Ok(())
}

fn invalid_and_duplicate() -> Result<(),String> {
    let (mut a,mut b,actor,target)=fixture(false)?;
    // Invalid parity, wrong region, non-adjacent route: no freeze.
    verify!(a.begin(actor.id,1,WorldCell{u:66,v:30})==Err(Error::InvalidTarget));
    verify!(a.begin(actor.id,9,target)==Err(Error::InvalidRegion));
    verify!(a.active(actor.id)==Some(&actor));
    let prepare=mock(a.begin(actor.id,1,target))?;
    verify!(a.begin(actor.id,1,target)==Err(Error::Busy));
    verify!(b.receive(1,prepare)==Err(Error::WrongRoute));
    verify!(b.receive(0,Message{key:Key{match_id:8,..prepare.key},..prepare})==Err(Error::WrongRoute));
    verify!(b.receive(0,Message{key:Key{sequence:2,..prepare.key},..prepare})==Err(Error::OutOfOrder));
    verify!(b.receive(0,Message{kind:Kind::Commit,..prepare})==Err(Error::OutOfOrder));
    let ready=respond(&mut b,0,prepare)?;
    let changed=Message{kind:Kind::Prepare(Offer{actor:Actor{health:1,..actor},target}),..prepare};
    verify!(b.receive(0,changed)==Err(Error::Conflict));
    let commit=respond(&mut a,1,ready)?;
    // A contradictory acknowledgement cannot thaw a committed source.
    verify!(a.receive(1,Message{kind:Kind::Rejected,..ready})==Err(Error::Conflict));
    verify!(a.retry(1)==Some(commit) && a.active_count()==0);
    let done=respond(&mut b,0,commit)?;
    mock(a.receive(1,done))?;
    verify!(b.active(actor.id)==Some(&Actor{epoch:1,cell:target,..actor}));
    Ok(())
}

fn competing_reservations() -> Result<(),String> {
    // 2x2: source 1 (north) and source 2 (west) want the same corner of 3.
    let grid=Grid::new(2,2,32)?;
    let target=WorldCell{u:65,v:64}; // local u=1,v=0, valid cell
    let first=Actor{id:EntityId{origin:1,serial:1},epoch:0,player:1,
        cell:WorldCell{u:66,v:63},health:50};
    let second=Actor{id:EntityId{origin:2,serial:1},epoch:0,player:2,
        cell:WorldCell{u:63,v:64},health:55};
    let mut a=mock(Node::new(grid,7,1,vec![first]))?;
    let mut b=mock(Node::new(grid,7,2,vec![second]))?;
    let mut c=mock(Node::new(grid,7,3,vec![]))?;
    let p=mock(a.begin(first.id,3,target))?;
    verify!(a.begin(first.id,0,WorldCell{u:62,v:31})==Err(Error::Missing));
    let q=mock(b.begin(second.id,3,target))?;
    let ready=respond(&mut c,1,p)?;
    let rejected=respond(&mut c,2,q)?;
    verify!(ready.kind==Kind::Ready && rejected.kind==Kind::Rejected);
    verify!(c.reserved_count()==1);
    mock(b.receive(3,rejected))?;
    let commit=respond(&mut a,3,ready)?;
    let done=respond(&mut c,1,commit)?;
    mock(a.receive(3,done))?;
    verify!(c.active(first.id)==Some(&Actor{epoch:1,cell:target,..first}));
    verify!(c.active(second.id).is_none() && b.active(second.id)==Some(&second));
    verify!(a.active_count()==0 && c.reserved_count()==0);
    Ok(())
}

/// Exercise bounded, deterministic lossy/reordered deliveries, then restore
/// transport. This is a stress smoke, not a formal proof or crash-recovery test.
fn fault_schedules() -> Result<(),String> {
    for seed in 1..=64u64 {
        let (mut a,mut b,actor,target)=fixture(false)?;
        let initial=mock(a.begin(actor.id,1,target))?;
        let mut pending=vec![(0usize,initial)];
        let mut rng=seed;
        for _ in 0..96 {
            rng=rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            let choice=(rng>>32) as usize;
            if choice%11==0 && a.retry(1).is_some_and(|m|matches!(m.kind,Kind::Prepare(_))) {
                let abort=mock(a.cancel(1))?;
                if pending.len()<64 { pending.push((0,abort)); }
            }
            if choice%3==0 {
                if let Some(m)=a.retry(1) {
                    if pending.len()<64 { pending.push((0,m)); }
                }
            }
            if !pending.is_empty() {
                let i=choice%pending.len();
                let (from,msg)=pending.swap_remove(i);
                if choice%5==0 { continue; } // loss
                if choice%7==0 && pending.len()<64 { pending.push((from,msg)); } // duplicate
                let reply=if from==0 { mock(b.receive(0,msg))? } else { mock(a.receive(1,msg))? };
                if let Some(reply)=reply {
                    if pending.len()<64 { pending.push((1-from,reply)); }
                }
            }
            verify!(exclusive(&a,&b,actor.id));
            verify!(a.frozen_count()<=1 && b.reserved_count()<=1);
        }
        // Restore delivery and finish any outstanding transaction; no
        // timeout-based rollback. A new retry may be Commit or Abort.
        for _ in 0..3 {
            let Some(m)=a.retry(1) else { break; };
            let reply=respond(&mut b,0,m)?;
            mock(a.receive(1,reply))?;
            verify!(exclusive(&a,&b,actor.id));
        }
        verify!(a.active_count()+b.active_count()==1 && a.frozen_count()==0 && b.reserved_count()==0);
        if let Some(result)=b.active(actor.id) {
            verify!(*result==(Actor{epoch:1,cell:target,..actor}));
        } else {
            verify!(a.active(actor.id)==Some(&actor));
        }
    }
    Ok(())
}

/// Runs mock cases only, no native assets or game state.
pub fn run_mock_smoke() -> Result<Vec<&'static str>,String> {
    let cases:[(&str,fn()->Result<(),String>);7]=[
        ("lost_ack_and_roundtrip",lost_ack_and_roundtrip),
        ("abort_before_offer",abort_before_offer),
        ("abort_after_reservation",abort_after_reservation),
        ("rejected_occupied",rejected_occupied),
        ("invalid_and_duplicate",invalid_and_duplicate),
        ("competing_reservations",competing_reservations),
        ("fault_schedules",fault_schedules),
    ];
    let mut passed=Vec::new();
    for (name,test) in cases {
        test().map_err(|e|format!("{name}: {e}"))?;
        passed.push(name);
    }
    Ok(passed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn lost_ack() { lost_ack_and_roundtrip().unwrap(); }
    #[test] fn abort_reordered() { abort_before_offer().unwrap(); }
    #[test] fn abort_reserved() { abort_after_reservation().unwrap(); }
    #[test] fn occupied() { rejected_occupied().unwrap(); }
    #[test] fn faults() { invalid_and_duplicate().unwrap(); }
    #[test] fn reservation_contention() { competing_reservations().unwrap(); }
    #[test] fn bounded_fault_schedules() { fault_schedules().unwrap(); }
}
