// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 11F.1: coordinator-owned identity and routing contract.
//! Only explicit, trusted owner receipts may mutate this directory.
//! No Simulation references, per-frame scans, locks, wire changes or
//! automatic foreign House creation. Used by the opt-in joint owner ingress.

use std::collections::{BTreeMap, BTreeSet};
use crate::live::Player;
use crate::topology::{Grid, LocalCell, WorldCell};

#[path = "identity_group.rs"]
mod group;
pub use group::{GroupTicket, GroupStage, GroupRollback};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidBinding, MissingBinding, WrongMatch, Unknown, WrongPlayer, WrongEpoch,
    WrongRegion, InvalidCell, Busy, Conflict, WrongTransaction, WrongPhase, Exhausted,
}

/// Only a runtime-verified dedicated foreign House may be supplied here.
/// This contract does not create or verify that native House itself.
#[derive(Clone, Debug)]
pub struct ProxyBinding {
    pub region: usize,
    pub player: usize,
    pub native_house: String,
}

/// Immutable startup binding. Home players retain their original identity.
/// A local House name/slot never doubles as another global player's proxy.
#[derive(Clone)]
pub struct HouseBindings {
    grid: Grid,
    homes: Vec<usize>,
    houses: BTreeMap<(usize,usize),String>,
}
impl HouseBindings {
    pub fn new(grid:Grid,players:&[Player],proxies:&[ProxyBinding])->Result<Self,Error> {
        let mut houses=BTreeMap::new();
        let mut names=BTreeSet::new();
        let mut slots=BTreeSet::new();
        let mut homes=Vec::with_capacity(players.len());
        for (id,p) in players.iter().enumerate() {
            let s=p.seat;
            if s.global_id!=id || grid.tile(s.region).is_none() || p.native_house.trim().is_empty()
                || !slots.insert((s.region,s.local_slot))
                || !names.insert((s.region,p.native_house.to_ascii_lowercase())) {
                return Err(Error::InvalidBinding);
            }
            homes.push(s.region);
            houses.insert((s.region,id),p.native_house.clone());
        }
        for p in proxies {
            if p.player>=homes.len() || grid.tile(p.region).is_none() || p.native_house.trim().is_empty()
                || houses.contains_key(&(p.region,p.player))
                || !names.insert((p.region,p.native_house.to_ascii_lowercase())) {
                return Err(Error::InvalidBinding);
            }
            houses.insert((p.region,p.player),p.native_house.clone());
        }
        Ok(Self{grid,homes,houses})
    }
    /// Register only a verified owner-local provisioning receipt.
    pub(crate) fn add_proxy(&mut self,p:ProxyBinding)->Result<(),Error>{
        if p.player>=self.homes.len() || self.grid.tile(p.region).is_none()
            || p.native_house.trim().is_empty() || self.houses.contains_key(&(p.region,p.player))
            || self.houses.iter().any(|(&(region,_),name)|region==p.region&&name.eq_ignore_ascii_case(&p.native_house)){
            return Err(Error::InvalidBinding);
        }
        self.houses.insert((p.region,p.player),p.native_house);
        Ok(())
    }
    pub fn home(&self,player:usize)->Option<usize> {self.homes.get(player).copied()}
    pub fn house(&self,region:usize,player:usize)->Option<&str> {
        self.houses.get(&(region,player)).map(String::as_str)
    }
}

#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
pub struct GlobalId {
    pub match_id:u64,
    pub origin:usize,
    pub serial:u64,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
pub struct NativeKey {
    pub region:usize,
    pub local_id:u64,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Route {
    pub id:GlobalId,
    pub player:usize,
    /// Routing generation increments after successful migration OR rollback.
    /// Native owner must check it at command execution, not just submission.
    pub epoch:u64,
    pub native:NativeKey,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Transaction {
    pub id:GlobalId,
    pub sequence:u64,
    pub epoch:u64,
    pub from:NativeKey,
    pub destination:usize,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Phase { Preparing, Staged(NativeKey), ActivationRequested(NativeKey), Activated(NativeKey) }
#[derive(Clone,Copy,Debug)]
struct Pending { tx:Transaction, phase:Phase, group:Option<u64> }
#[derive(Clone,Copy,Debug)]
struct Record { route:Route, pending:Option<Pending> }

/// Only tracked/migratable actors need a record; existing local gameplay
/// need not use this directory. Reverse reservations prevent aliasing
/// native identities. No dead-actor tombstones: birth counters never reuse.
pub struct Directory {
    bindings:HouseBindings,
    match_id:u64,
    capacity:usize,
    births:Vec<u64>,
    next_tx:u64,
    actors:BTreeMap<GlobalId,Record>,
    native:BTreeMap<NativeKey,GlobalId>,
}
impl Directory {
    pub fn new(bindings:HouseBindings,match_id:u64,capacity:usize)->Result<Self,Error> {
        if match_id==0 || capacity==0 {return Err(Error::InvalidBinding);}
        let births=vec![0;bindings.grid.count()];
        Ok(Self{bindings,match_id,capacity,births,next_tx:0,actors:BTreeMap::new(),native:BTreeMap::new()})
    }
    pub(crate) fn has_house(&self,region:usize,player:usize)->bool{
        self.bindings.house(region,player).is_some()
    }
    /// Ordered authoritative roster; avoid probing every global seat for every region.
    pub(crate) fn region_players(&self,region:usize)->impl Iterator<Item=usize>+'_ {
        self.bindings.houses.range((region,0)..=(region,usize::MAX)).map(|(&(_,player),_)|player)
    }
    pub(crate) fn add_proxy(&mut self,p:ProxyBinding)->Result<(),Error>{self.bindings.add_proxy(p)}
    pub fn register(&mut self,player:usize,native:NativeKey)->Result<Route,Error> {
        if self.bindings.house(native.region,player).is_none() {return Err(Error::MissingBinding);}
        self.register_inner(player,native)
    }
    /// Noncompetitive actors still have identity but never a player command capability.
    pub(crate) fn register_unowned(&mut self,native:NativeKey)->Result<Route,Error> {
        self.register_inner(usize::MAX,native)
    }
    fn register_inner(&mut self,player:usize,native:NativeKey)->Result<Route,Error> {
        if self.bindings.grid.tile(native.region).is_none() {return Err(Error::WrongRegion);}
        if native.local_id==0 || self.native.contains_key(&native) {return Err(Error::Conflict);}
        if self.actors.len()>=self.capacity {return Err(Error::Exhausted);}
        let serial=self.births[native.region].checked_add(1).ok_or(Error::Exhausted)?;
        let id=GlobalId{match_id:self.match_id,origin:native.region,serial};
        let route=Route{id,player,epoch:0,native};
        self.births[native.region]=serial;
        self.actors.insert(id,Record{route,pending:None});
        self.native.insert(native,id);
        Ok(route)
    }
    pub(crate) fn current(&self,id:GlobalId)->Result<Route,Error> {
        let record=self.record(id)?;
        if record.pending.is_some() {return Err(Error::Busy);}
        Ok(record.route)
    }

    pub(crate) fn by_native(&self,key:NativeKey)->Result<Option<Route>,Error> {
        self.native.get(&key).map(|id| self.current(*id)).transpose()
    }

    /// A native capture changes authority generation without changing identity.
    pub(crate) fn rebind_owner(&mut self,id:GlobalId,player:Option<usize>)->Result<Route,Error> {
        let old=self.current(id)?;
        let player=player.unwrap_or(usize::MAX);
        if player!=usize::MAX && self.bindings.house(old.native.region,player).is_none() {
            return Err(Error::MissingBinding);
        }
        if old.player==player {return Ok(old);}
        let r=self.actors.get_mut(&id).ok_or(Error::Unknown)?;
        r.route.epoch=r.route.epoch.checked_add(1).ok_or(Error::Exhausted)?;
        r.route.player=player;
        Ok(r.route)
    }

    fn record(&self,id:GlobalId)->Result<&Record,Error> {
        if id.match_id!=self.match_id {return Err(Error::WrongMatch);}
        self.actors.get(&id).ok_or(Error::Unknown)
    }
    /// Caller supplies an already-authenticated global player, not a
    /// client-provided House. Fenced actors are never returned for routing.
    pub fn route(&self,player:usize,id:GlobalId,epoch:u64)->Result<Route,Error> {
        let r=self.record(id)?;
        if player!=r.route.player {return Err(Error::WrongPlayer);}
        if epoch!=r.route.epoch {return Err(Error::WrongEpoch);}
        if r.pending.is_some() {return Err(Error::Busy);}
        Ok(r.route)
    }
    pub fn route_move(&self,player:usize,id:GlobalId,epoch:u64,target:WorldCell)->Result<(Route,LocalCell),Error> {
        let route=self.route(player,id,epoch)?;
        let (region,cell)=self.bindings.grid.unproject(target).ok_or(Error::InvalidCell)?;
        if region!=route.native.region {return Err(Error::WrongRegion);}
        Ok((route,cell))
    }
    /// Fence the route BEFORE sending prepare; no native mutation here.
    /// Foreign House admission is explicit and cardinal only.
    pub fn begin(&mut self,player:usize,id:GlobalId,epoch:u64,destination:usize)->Result<Transaction,Error> {
        let r=self.route(player,id,epoch)?;
        if crate::border::strip(self.bindings.grid,r.native.region,destination).is_none() {
            return Err(Error::WrongRegion);
        }
        if self.bindings.house(destination,player).is_none() {return Err(Error::MissingBinding);}
        r.epoch.checked_add(1).ok_or(Error::Exhausted)?;
        let sequence=self.next_tx.checked_add(1).ok_or(Error::Exhausted)?;
        let tx=Transaction{id,sequence,epoch,from:r.native,destination};
        self.next_tx=sequence;
        self.actors.get_mut(&id).ok_or(Error::Unknown)?.pending=Some(Pending{tx,phase:Phase::Preparing,group:None});
        Ok(tx)
    }
    fn pending(&self,tx:Transaction)->Result<Pending,Error> {
        let p=self.record(tx.id)?.pending.ok_or(Error::WrongTransaction)?;
        if p.tx!=tx || p.group.is_some() {return Err(Error::WrongTransaction);}
        Ok(p)
    }
    fn phase(&mut self,tx:Transaction,phase:Phase)->Result<(),Error> {
        self.pending(tx)?;
        self.actors.get_mut(&tx.id).ok_or(Error::Unknown)?.pending=Some(Pending{tx,phase,group:None});
        Ok(())
    }
    /// Trusted receipt after native destination staging. Reserve its ID,
    /// which may numerically equal the source ID in another region.
    pub fn staged(&mut self,tx:Transaction,destination:NativeKey)->Result<(),Error> {
        if self.pending(tx)?.phase!=Phase::Preparing {return Err(Error::WrongPhase);}
        if destination.region!=tx.destination || destination.local_id==0 {return Err(Error::WrongRegion);}
        if self.native.contains_key(&destination) {return Err(Error::Conflict);}
        self.phase(tx,Phase::Staged(destination))?;
        self.native.insert(destination,tx.id);
        Ok(())
    }
    pub fn request_activation(&mut self,tx:Transaction)->Result<(),Error> {
        let Phase::Staged(dest)=self.pending(tx)?.phase else {return Err(Error::WrongPhase);};
        self.phase(tx,Phase::ActivationRequested(dest))
    }
    /// Only an exact matching native activation receipt can advance phase.
    pub fn activated(&mut self,tx:Transaction,destination:NativeKey)->Result<(),Error> {
        if self.pending(tx)?.phase!=Phase::ActivationRequested(destination) {return Err(Error::WrongPhase);}
        self.phase(tx,Phase::Activated(destination))
    }
    /// After native source retirement AND destination finalization receipt.
    /// Until then both native IDs remain reserved and routing stays fenced.
    pub fn finalized(&mut self,tx:Transaction,destination:NativeKey,retired_source:NativeKey)->Result<Route,Error> {
        if retired_source!=tx.from {return Err(Error::Conflict);}
        if self.pending(tx)?.phase!=Phase::Activated(destination) {return Err(Error::WrongPhase);}
        let r=self.actors.get_mut(&tx.id).ok_or(Error::Unknown)?;
        let epoch=r.route.epoch.checked_add(1).ok_or(Error::Exhausted)?;
        r.route.native=destination;
        r.route.epoch=epoch;
        r.pending=None;
        self.native.remove(&tx.from);
        Ok(r.route)
    }
    /// Trusted explicit negative receipt (destination never activated and
    /// any staged object discarded) plus successful same-ID source restore.
    /// A timeout/disconnect is NOT this proof. Post-activation is irreversible.
    pub fn rejected_and_restored(&mut self,tx:Transaction,discarded:Option<NativeKey>,restored:NativeKey)->Result<Route,Error> {
        let staged=match self.pending(tx)?.phase {
            Phase::Preparing=>None,
            Phase::Staged(d)|Phase::ActivationRequested(d)=>Some(d),
            Phase::Activated(_)=>return Err(Error::WrongPhase),
        };
        if discarded!=staged || restored!=tx.from {return Err(Error::Conflict);}
        let r=self.actors.get_mut(&tx.id).ok_or(Error::Unknown)?;
        r.route.epoch=r.route.epoch.checked_add(1).ok_or(Error::Exhausted)?;
        r.pending=None;
        if let Some(d)=staged {self.native.remove(&d);}
        Ok(r.route)
    }
    /// Owner-confirmed death of a currently routable actor. No implicit
    /// death on pending transfers; stale generations never remove new owners.
    pub fn remove(&mut self,player:usize,id:GlobalId,epoch:u64)->Result<(),Error> {
        let r=self.route(player,id,epoch)?;
        self.actors.remove(&id);
        self.native.remove(&r.native);
        Ok(())
    }
}

fn fixture(proxy:bool)->Result<Directory,String> {
    let grid=Grid::new(2,2,32)?;
    let players=crate::federation::seat_directory(&[0,0,0,0]).into_iter().map(|seat|Player{
        seat,native_house:"Local".into()
    }).collect::<Vec<_>>();
    let proxies=if proxy {vec![ProxyBinding{region:1,player:0,native_house:"Foreign0".into()}]} else {vec![]};
    let b=HouseBindings::new(grid,&players,&proxies).map_err(|e|format!("{e:?}"))?;
    Directory::new(b,77,16).map_err(|e|format!("{e:?}"))
}
fn check<T>(r:Result<T,Error>)->Result<T,String>{r.map_err(|e|format!("{e:?}"))}
fn require(v:bool,label:&str)->Result<(),String>{if v {Ok(())} else {Err(label.into())}}
fn key(region:usize,local_id:u64)->NativeKey{NativeKey{region,local_id}}

fn missing_proxy() -> Result<(),String> {
    let mut d=fixture(false)?;
    let a=check(d.register(0,key(0,7)))?;
    require(d.begin(0,a.id,0,1)==Err(Error::MissingBinding)
        && d.route(0,a.id,0)==Ok(a),"foreign House silently aliased")?;
    require(d.begin(0,a.id,0,3)==Err(Error::WrongRegion),"diagonal accepted")
}
fn commit_and_fence() -> Result<(),String> {
    let mut d=fixture(true)?;
    let a=check(d.register(0,key(0,7)))?;
    let b=check(d.register(1,key(1,7)))?;
    let tx=check(d.begin(0,a.id,0,1))?;
    require(d.route(0,a.id,0)==Err(Error::Busy)
        && d.staged(tx,key(1,7))==Err(Error::Conflict),"source route or target identity conflict")?;
    let dest=key(1,8);
    check(d.staged(tx,dest))?;
    require(d.activated(tx,dest)==Err(Error::WrongPhase),"early activation accepted")?;
    check(d.request_activation(tx))?;
    check(d.activated(tx,dest))?;
    require(d.rejected_and_restored(tx,Some(dest),a.native)==Err(Error::WrongPhase)
        && d.route(0,a.id,0)==Err(Error::Busy),"activated source not fenced")?;
    require(d.finalized(tx,dest,key(0,99))==Err(Error::Conflict),"wrong retired source accepted")?;
    let r=check(d.finalized(tx,dest,a.native))?;
    require(r.player==0 && r.id==a.id && r.epoch==1 && r.native==dest
        && d.route(0,a.id,0)==Err(Error::WrongEpoch)
        && d.route(1,a.id,1)==Err(Error::WrongPlayer)
        && d.route(1,b.id,0)==Ok(b)
        && d.finalized(tx,dest,a.native)==Err(Error::WrongTransaction),"global identity or epoch mismatch")?;
    require(d.route_move(0,a.id,1,WorldCell{u:66,v:31}).is_ok()
        && d.route_move(0,a.id,1,WorldCell{u:62,v:31})==Err(Error::WrongRegion),"cross region route mismatch")?;
    let back=check(d.begin(0,a.id,1,0))?;
    check(d.staged(back,a.native))?;
    check(d.request_activation(back))?;
    check(d.activated(back,a.native))?;
    let r=check(d.finalized(back,a.native,dest))?;
    require(r.id==a.id && r.epoch==2 && r.native==a.native && r.player==0,"roundtrip changed global identity")
}
fn reject_and_reuse() -> Result<(),String> {
    let mut d=fixture(true)?;
    let a=check(d.register(0,key(0,7)))?;
    let tx=check(d.begin(0,a.id,0,1))?;
    let dest=key(1,9);
    check(d.staged(tx,dest))?;
    check(d.request_activation(tx))?;
    require(d.rejected_and_restored(tx,None,a.native)==Err(Error::Conflict),"missing staged discard proof accepted")?;
    let restored=check(d.rejected_and_restored(tx,Some(dest),a.native))?;
    require(restored.native==a.native && restored.epoch==1
        && d.route(0,a.id,0)==Err(Error::WrongEpoch),"stale pre-freeze command accepted")?;
    let next=check(d.begin(0,a.id,1,1))?;
    require(next.sequence!=tx.sequence && d.staged(tx,dest)==Err(Error::WrongTransaction),"stale transfer accepted")?;
    check(d.staged(next,dest))?;
    check(d.rejected_and_restored(next,Some(dest),a.native))?;
    check(d.remove(0,a.id,2))?;
    let fresh=check(d.register(0,a.native))?;
    require(fresh.id!=a.id && d.route(0,a.id,2)==Err(Error::Unknown),"birth identity reused")
}
fn binding_collision() -> Result<(),String> {
    let grid=Grid::new(2,1,32)?;
    let players=crate::federation::seat_directory(&[0,0]).into_iter().map(|seat|Player{seat,native_house:"Local".into()}).collect::<Vec<_>>();
    let conflict=ProxyBinding{region:1,player:0,native_house:"LOCAL".into()};
    require(matches!(HouseBindings::new(grid,&players,&[conflict]),Err(Error::InvalidBinding)),
        "proxy reused another player's native House")
}

pub fn run_identity_smoke()->Result<Vec<&'static str>,String>{
    let cases:[(&str,fn()->Result<(),String>);4]=[
        ("missing_proxy",missing_proxy),("commit_and_fence",commit_and_fence),
        ("reject_and_reuse",reject_and_reuse),("binding_collision",binding_collision)];
    let mut passed=Vec::new();
    for (name,case) in cases {case().map_err(|e|format!("identity {name}: {e}"))?;passed.push(name);}
    Ok(passed)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn missing_binding_fails_closed(){missing_proxy().unwrap();}
    #[test] fn commit_preserves_identity(){commit_and_fence().unwrap();}
    #[test] fn rejection_fences_stale_intents(){reject_and_reuse().unwrap();}
    #[test] fn no_implicit_house_reuse(){binding_collision().unwrap();}
}
