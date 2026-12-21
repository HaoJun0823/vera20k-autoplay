// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 11F.1: coordinator-owned identity and routing contract.
//! Only explicit, trusted owner receipts may mutate this directory.
//! No Simulation references, per-frame scans, locks, wire changes or
//! automatic foreign House creation. Used by the opt-in joint owner ingress.

use std::collections::{BTreeMap, BTreeSet};
use crate::live::Player;
use vera20k_core::sim::world::StableIdLane;
use vera20k_core::sim::world::native_namespace::WorldCoordinate;
use crate::world_ownership::WorldOwnership;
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
#[derive(Clone,Copy)]
enum OwnerLayout {
    Cropped(Grid),
    Native(WorldOwnership),
}
impl OwnerLayout {
    fn count(self)->usize {
        match self {Self::Cropped(g)=>g.count(),Self::Native(g)=>usize::from(g.count())}
    }
    fn contains(self,region:usize)->bool {region<self.count()}
    fn permits_transfer(self,from:usize,to:usize)->bool {
        match self {
            Self::Cropped(grid)=>crate::border::strip(grid,from,to).is_some(),
            // Stock teleport/Chrono and transport may legitimately cross
            // non-neighbour owners. Placement/graph validation is separate.
            Self::Native(_)=>from!=to&&self.contains(from)&&self.contains(to),
        }
    }
}

#[derive(Clone)]
pub struct HouseBindings {
    layout: OwnerLayout,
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
        Ok(Self{layout:OwnerLayout::Cropped(grid),homes,houses})
    }
    /// Every native owner uses the exact same global House name/handle.
    /// This declares expected bindings; the caller must verify the actual
    /// House roster in each Simulation before enabling routing.
    pub fn new_native(layout:WorldOwnership,players:&[Player])->Result<Self,Error> {
        let mut homes=Vec::with_capacity(players.len());
        let mut names=BTreeSet::new();
        let mut houses=BTreeMap::new();
        for (id,p) in players.iter().enumerate() {
            if p.seat.global_id!=id || !OwnerLayout::Native(layout).contains(p.seat.region)
                || p.native_house.trim().is_empty() || !names.insert(p.native_house.to_ascii_uppercase()) {
                return Err(Error::InvalidBinding);
            }
            homes.push(p.seat.region);
            for region in 0..usize::from(layout.count()) {
                houses.insert((region,id),p.native_house.clone());
            }
        }
        Ok(Self{layout:OwnerLayout::Native(layout),homes,houses})
    }
    /// Register only a verified owner-local provisioning receipt.
    pub(crate) fn add_proxy(&mut self,p:ProxyBinding)->Result<(),Error>{
        if !matches!(self.layout,OwnerLayout::Cropped(_)) || p.player>=self.homes.len() || !self.layout.contains(p.region)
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
    // When enabled, GlobalId.serial IS the native creation ordinal. A move
    // may change NativeKey.region but never NativeKey.local_id.
    native_lanes:Option<u16>,
    next_tx:u64,
    actors:BTreeMap<GlobalId,Record>,
    native:BTreeMap<NativeKey,GlobalId>,
}
impl Directory {
    pub fn new(bindings:HouseBindings,match_id:u64,capacity:usize)->Result<Self,Error> {
        if matches!(bindings.layout,OwnerLayout::Native(_)) {return Err(Error::InvalidBinding);}
        Self::construct(bindings,match_id,capacity,None)
    }
    fn construct(bindings:HouseBindings,match_id:u64,capacity:usize,native_lanes:Option<u16>)->Result<Self,Error> {
        if match_id==0 || capacity==0 {return Err(Error::InvalidBinding);}
        let births=vec![0;bindings.layout.count()];
        Ok(Self{bindings,match_id,capacity,births,native_lanes,next_tx:0,actors:BTreeMap::new(),native:BTreeMap::new()})
    }
    /// New stable-identity mode only. Legacy cropped-map migration continues
    /// to use region-local IDs with the old directory constructor.
    pub fn new_native_namespace(bindings:HouseBindings,match_id:u64,capacity:usize)->Result<Self,Error> {
        if !matches!(bindings.layout,OwnerLayout::Native(_)) {return Err(Error::InvalidBinding);}
        let lanes=u16::try_from(bindings.layout.count()).map_err(|_|Error::InvalidBinding)?;
        StableIdLane::new(0,lanes).ok_or(Error::InvalidBinding)?;
        Self::construct(bindings,match_id,capacity,Some(lanes))
    }
    pub fn uses_native_namespace(&self)->bool { self.native_lanes.is_some() }

    /// Resolve a native stable ID across current owners, even after a group
    /// handoff. The creation lane is decoded; it is not the current region.
    /// Busy/pending actors are not routable.
    pub fn by_global_native(&self,stable_id:u64)->Result<Option<Route>,Error> {
        let lanes=self.native_lanes.ok_or(Error::InvalidBinding)?;
        let (lane,serial)=StableIdLane::decode(lanes,stable_id).ok_or(Error::Conflict)?;
        let id=GlobalId{match_id:self.match_id,origin:usize::from(lane.owner()),serial};
        if !self.actors.contains_key(&id) {return Ok(None);}
        let route=self.current(id)?;
        if route.native.local_id!=stable_id {return Err(Error::Conflict);}
        Ok(Some(route))
    }

    fn validate_destination_id(&self,tx:Transaction,dest:NativeKey)->Result<(),Error> {
        if self.native_lanes.is_some() && dest.local_id!=tx.from.local_id {
            return Err(Error::Conflict);
        }
        Ok(())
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
        if !self.bindings.layout.contains(native.region) {return Err(Error::WrongRegion);}
        if native.local_id==0 || self.native.contains_key(&native) {return Err(Error::Conflict);}
        if self.actors.len()>=self.capacity {return Err(Error::Exhausted);}
        // The authority must register births in ascending creation order for
        // each lane. Gaps (non-entity objects) are valid; reused/late IDs are not.
        let serial=if let Some(lanes)=self.native_lanes {
            let (lane,ordinal)=StableIdLane::decode(lanes,native.local_id).ok_or(Error::Conflict)?;
            if usize::from(lane.owner())!=native.region || ordinal<=self.births[native.region] {
                return Err(Error::Conflict);
            }
            ordinal
        }else{self.births[native.region].checked_add(1).ok_or(Error::Exhausted)?};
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
        let OwnerLayout::Cropped(grid)=self.bindings.layout else {return Err(Error::InvalidCell);};
        let (region,cell)=grid.unproject(target).ok_or(Error::InvalidCell)?;
        if region!=route.native.region {return Err(Error::WrongRegion);}
        Ok((route,cell))
    }
    /// Route an unchanged canonical world coordinate. A cross-region move
    /// target is legal: the source owner needs it for path planning and future
    /// migration, not a misleading crop-local substitute.
    pub fn route_native_move(&self,player:usize,id:GlobalId,epoch:u64,target:WorldCoordinate)
        ->Result<(Route,u16,WorldCoordinate),Error>
    {
        let route=self.route(player,id,epoch)?;
        let OwnerLayout::Native(layout)=self.bindings.layout else {return Err(Error::InvalidCell);};
        let destination=layout.coord_owner(target).ok_or(Error::InvalidCell)?;
        Ok((route,destination,target))
    }
    /// Fence the route BEFORE sending prepare; no native mutation here.
    /// Foreign House admission is explicit and cardinal only.
    pub fn begin(&mut self,player:usize,id:GlobalId,epoch:u64,destination:usize)->Result<Transaction,Error> {
        let r=self.route(player,id,epoch)?;
        if !self.bindings.layout.permits_transfer(r.native.region,destination) {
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
        self.validate_destination_id(tx,destination)?;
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

#[cfg(test)]
mod native_namespace_tests {
    use super::*;
    use crate::world_ownership::CellRect;

    fn setup()->Directory {
        let layout=WorldOwnership::new(CellRect{x0:1,y0:1,x1:65,y1:65},2,2).unwrap();
        let players=crate::federation::seat_directory(&[0,0,0,0]).into_iter().map(|seat|Player{
            seat,native_house:format!("Global{}",seat.global_id),
        }).collect::<Vec<_>>();
        Directory::new_native_namespace(HouseBindings::new_native(layout,&players).unwrap(),42,32).unwrap()
    }
    #[test]
    fn native_ids_are_preserved_and_resolve_after_diagonal_handoff() {
        let mut d=setup();
        let lane=StableIdLane::new(0,4).unwrap();
        let a=d.register(0,key(0,lane.id_at(1).unwrap())).unwrap();
        let b=d.register(0,key(0,lane.id_at(4).unwrap())).unwrap();
        assert_eq!((a.id.origin,b.id.serial),(0,4));
        let target=WorldCoordinate{x:40*256+7,y:40*256+13,z:54};
        assert_eq!(d.route_native_move(0,a.id,0,target).unwrap(),(a,3,target));
        assert_eq!(d.register(0,key(0,lane.id_at(3).unwrap())),Err(Error::Conflict));
        let g=d.begin_group(&[a,b],3).unwrap();
        assert_eq!(d.by_global_native(a.native.local_id),Err(Error::Busy));
        let mut receipts:Vec<_>=g.members().iter().map(|&tx|GroupStage{tx,destination:key(3,tx.from.local_id)}).collect();
        receipts[1].destination.local_id+=1;
        assert_eq!(d.stage_group(&g,&receipts),Err(Error::Conflict));
        receipts[1].destination.local_id-=1;
        d.stage_group(&g,&receipts).unwrap();
        d.request_group_activation(&g).unwrap();
        d.activate_group(&g,&receipts).unwrap();
        let routes=d.finalize_group(&g,&receipts,&[a.native,b.native]).unwrap();
        assert_eq!(d.by_global_native(a.native.local_id).unwrap(),Some(routes[0]));
        assert_eq!(routes[0].id,a.id);
        assert_eq!(routes[0].native,key(3,a.native.local_id));
        assert_eq!(routes[0].epoch,1);
        d.remove(0,a.id,1).unwrap();
        assert_eq!(d.by_global_native(a.native.local_id).unwrap(),None);
        assert_eq!(d.register(0,a.native),Err(Error::Conflict));
    }
    #[test]
    fn native_legacy_and_wrong_lane_paths_fail_closed() {
        let mut d=setup();
        let foreign=StableIdLane::new(1,4).unwrap().id_at(1).unwrap();
        assert_eq!(d.register(0,key(0,foreign)),Err(Error::Conflict));
        let id=StableIdLane::new(0,4).unwrap().id_at(1).unwrap();
        let a=d.register(0,key(0,id)).unwrap();
        assert_eq!(d.route_move(0,a.id,0,WorldCell{u:1,v:1}),Err(Error::InvalidCell));
        let tx=d.begin(0,a.id,0,3).unwrap();
        assert_eq!(d.staged(tx,key(3,id+1)),Err(Error::Conflict));
        d.staged(tx,key(3,id)).unwrap();
        d.rejected_and_restored(tx,Some(key(3,id)),a.native).unwrap();
        assert_eq!(d.by_global_native(id).unwrap().unwrap().native,a.native);
    }
}
