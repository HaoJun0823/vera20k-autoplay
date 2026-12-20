// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.
use super::*;
use crate::identity::Transaction;
use crate::native_probe::{Candidate,GatePair,transfer::{self,Payload}};
use crate::frame_gate::Owner;
use std::collections::VecDeque;

const MAX_JOURNEYS:usize=128;
const DEADLINE:u64=1024;
const MAX_GATES:usize=16;
type Gates=BTreeMap<(usize,usize),Vec<GatePair>>;

#[derive(Clone,Copy,Debug)]
pub(super) struct Journey { route:Route,target:WorldCell,gate:Option<GatePair>,deadline:u64,issued:bool }
#[derive(Clone,Copy,Debug)]
struct Handoff { tx:Transaction,pair:GatePair,frozen:Option<Option<Payload>>,admitted:Option<Option<u64>>,retired:bool }
#[derive(Clone,Copy,Debug)]
pub(super) struct Approach { id:GlobalId,route:Route,cell:LocalCell,issue:bool,final_leg:bool }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Status { Waiting,Arrived,Rejected,Finished }
#[derive(Default)]
pub(super) struct Travel {
    gates:Gates, journeys:BTreeMap<GlobalId,Journey>, handoffs:BTreeMap<GlobalId,Handoff>,
    statuses:BTreeMap<GlobalId,Status>, pub(super) crossed:u64,pub(super) rejected:u64,
}
fn cell_key(c:Candidate)->(usize,u16,u16){(c.region,c.local.x,c.local.y)}

/// Build explicit, deterministic paired crossings from native boot terrain.
/// Native occupancy is rechecked at use, not assumed from this directory.
pub(super) fn build_gates(grid:Grid,boots:Vec<BTreeMap<usize,Vec<Candidate>>>)->Gates{
    let mut gates=Gates::new();
    for (a,links) in boots.iter().enumerate(){
        for (&b,source) in links{
            let Some(dest)=boots.get(b).and_then(|r|r.get(&a)) else{continue;};
            let by_tangent:BTreeMap<_,_>=dest.iter().map(|c|(c.tangent,*c)).collect();
            let mut pairs:Vec<_>=source.iter().filter_map(|s|by_tangent.get(&s.tangent)
                .map(|d|GatePair{source:*s,destination:*d})).collect();
            pairs.sort_by_key(|p|(p.source.depth+p.destination.depth,
                p.source.tangent.abs_diff(grid.pitch()/2),p.source.tangent));
            // Spread reservations over different physical cells, not one midpoint.
            pairs.truncate(MAX_GATES);
            if !pairs.is_empty(){gates.insert((a,b),pairs);}
        }
    }
    gates
}
fn next_hop(gates:&Gates,from:usize,to:usize)->Option<usize>{
    if from==to{return Some(to);}
    let mut seen=BTreeSet::from([from]);let mut q=VecDeque::from([(from,from)]);
    while let Some((at,first))=q.pop_front(){
        for (&(a,b),pairs) in gates{
            if a!=at||pairs.is_empty()||!seen.insert(b){continue;}
            let hop=if at==from{b}else{first};
            if b==to{return Some(hop);}
            q.push_back((b,hop));
        }
    }
    None
}
impl Travel{
    pub(super) fn new(gates:Gates)->Self{Self{gates,..Self::default()}}
    pub(super) fn active(&self,id:GlobalId)->bool{self.journeys.contains_key(&id)}
    pub(super) fn in_transit(&self,id:GlobalId)->bool{self.handoffs.contains_key(&id)}
    pub(super) fn can_route(&self,route:Route,target:WorldCell,grid:Grid)->bool{
        grid.unproject(target).is_some_and(|(dest,_)|next_hop(&self.gates,route.native.region,dest).is_some())
    }
    pub(super) fn queue(&mut self,route:Route,target:WorldCell,frame:u64)->bool{
        if self.journeys.len()>=MAX_JOURNEYS||self.active(route.id){return false;}
        self.journeys.insert(route.id,Journey{route,target,gate:None,deadline:frame.saturating_add(DEADLINE),issued:false});true
    }
    pub(super) fn cancel(&mut self,id:GlobalId)->bool{
        if self.handoffs.contains_key(&id){return false;}
        self.journeys.remove(&id);true
    }
    /// Allocate approaches in global-ID order once per frame, distinct
    /// source/destination cells across simultaneous crossings.
    pub(super) fn approaches(&mut self,grid:Grid,frame:u64)->Vec<Approach>{
        let mut reserved=BTreeSet::new();
        for j in self.journeys.values(){if let Some(g)=j.gate{reserved.insert(cell_key(g.source));reserved.insert(cell_key(g.destination));}}
        let mut result=Vec::new();
        let mut expired=Vec::new();
        for (&id,j) in &mut self.journeys{
            if self.handoffs.contains_key(&id){continue;}
            if frame>j.deadline{expired.push(id);continue;}
            let Some((dest,cell))=grid.unproject(j.target) else{expired.push(id);continue;};
            if dest==j.route.native.region{
                result.push(Approach{id,route:j.route,cell,issue:true,final_leg:true});continue;
            }
            if j.gate.is_none(){
                let Some(hop)=next_hop(&self.gates,j.route.native.region,dest) else{expired.push(id);continue;};
                if let Some(g)=self.gates.get(&(j.route.native.region,hop)).and_then(|v|v.iter().find(|g|
                    !reserved.contains(&cell_key(g.source))&&!reserved.contains(&cell_key(g.destination)))).copied(){
                    reserved.insert(cell_key(g.source));reserved.insert(cell_key(g.destination));j.gate=Some(g);
                }
            }
            if let Some(g)=j.gate{
                result.push(Approach{id,route:j.route,cell:g.source.local,issue:!j.issued,final_leg:false});j.issued=true;
            }
        }
        for id in expired{self.journeys.remove(&id);self.rejected+=1;}
        result
    }
    pub(super) fn record(&mut self,id:GlobalId,state:Status)->Result<()>{
        if self.statuses.insert(id,state).is_some(){return Err("duplicate approach receipt".into());}Ok(())
    }
    /// After ordinary frame and lifecycle reconciliation, fence ready source
    /// actors. These immutable transactions are executed at next pre-step.
    pub(super) fn ready(&mut self,directory:&mut Directory,frame:u64)->Result<()>{
        for (id,state) in std::mem::take(&mut self.statuses){
            let Some(j)=self.journeys.get(&id).copied() else{continue;};
            match state{
                Status::Rejected=>{self.journeys.remove(&id);self.rejected+=1;}
                Status::Finished=>{self.journeys.remove(&id);}
                Status::Waiting=>{}
                Status::Arrived=>{
                    let Some(pair)=j.gate else{return Err("arrival without gate".into());};
                    if directory.route(j.route.player,id,j.route.epoch).is_err(){
                        self.journeys.remove(&id);self.rejected+=1;continue;
                    }
                    let tx=directory.begin(j.route.player,id,j.route.epoch,pair.destination.region).map_err(|e|format!("{e:?}"))?;
                    self.handoffs.insert(id,Handoff{tx,pair,frozen:None,admitted:None,retired:false});
                }
            }
        }
        // A successful transfer refreshes the per-hop movement deadline.
        let _=frame;
        Ok(())
    }
}

/// Return an immutable plan for all owners before any phases run. Receipts
/// are exchanged through Book, never by sharing Simulation references.
pub(super) fn perform(shared:&Shared,region:usize,engine:&mut Engine,owner:Option<InternedId>,
    frame:u64,gate:&mut Owner)->Result<()>{
    let plans:Vec<_>=lock(shared)?.travel.handoffs.values().copied().collect();
    if plans.is_empty(){return Ok(());}
    for h in plans.iter().filter(|h|h.tx.from.region==region){
        let owner=owner.ok_or("missing source player binding")?;
        let out=transfer::freeze(engine.runtime_mut(),owner,h.tx.from.local_id,h.pair.source)?;
        let mut b=lock(shared)?;let live=b.travel.handoffs.get_mut(&h.tx.id).ok_or("missing freeze plan")?;
        if live.frozen.replace(out).is_some(){return Err("duplicate freeze".into());}
    }
    gate.phase(frame,1)?;
    for h in plans.iter().filter(|h|h.tx.destination==region){
        let frozen=lock(shared)?.travel.handoffs.get(&h.tx.id).ok_or("missing destination plan")?.frozen.ok_or("missing freeze receipt")?;
        let admitted=match frozen{
            Some(payload)=>transfer::admit(engine.runtime_mut(),owner.ok_or("missing destination proxy")?,h.pair.destination,payload)?,
            None=>None
        };
        let mut b=lock(shared)?;let live=b.travel.handoffs.get_mut(&h.tx.id).ok_or("missing admit plan")?;
        if live.admitted.replace(admitted).is_some(){return Err("duplicate admission".into());}
    }
    gate.phase(frame,2)?;
    for h in plans.iter().filter(|h|h.tx.from.region==region){
        let live=*lock(shared)?.travel.handoffs.get(&h.tx.id).ok_or("missing retirement plan")?;
        let owner=owner.ok_or("missing source proxy")?;
        let admitted=live.admitted.ok_or("missing admission receipt")?;
        if let Some(payload)=live.frozen.ok_or("missing source receipt")?{
            if admitted.is_some(){transfer::retire(engine.runtime_mut(),owner,h.tx.from.local_id,h.pair.source,payload)?;}
            else{transfer::restore(engine.runtime_mut(),owner,h.tx.from.local_id,h.pair.source,payload)?;}
        }else{
            if admitted.is_some(){return Err("destination activated without freeze".into());}
            let sim=&engine.runtime().simulation;
            if sim.entities().owner_of(h.tx.from.local_id)!=Some(owner)
                || !sim.entities().is_live_on_map(h.tx.from.local_id){
                return Err("declined freeze did not preserve live source".into());
            }
        }
        // Freeze declined means source remained an active original object.
        let mut b=lock(shared)?;b.travel.handoffs.get_mut(&h.tx.id).ok_or("missing source plan")?.retired=true;
    }
    gate.phase(frame,3)?;
    Ok(())
}

/// Source deletions are checked after the native step; no public metadata
/// transition until every owner has supplied its complete frame receipt.
pub(super) fn prove_retirement(shared:&Shared,region:usize,engine:&Engine)->Result<()>{
    let retired:Vec<_>=lock(shared)?.travel.handoffs.values().filter(|h|
        h.tx.from.region==region && h.admitted.is_some_and(|a|a.is_some())).copied().collect();
    let sim=&engine.runtime().simulation;
    for h in retired{
        if sim.entities().contains(h.tx.from.local_id)||sim.object_is_pending_delete(h.tx.from.local_id)||sim.in_logic_vector(h.tx.from.local_id){
            return Err("retired native source still exists after step".into());
        }
    }
    Ok(())
}
impl Book{
    /// Called before applying native lifecycle deltas so a migrated actor's
    /// destination birth cannot allocate a second GlobalId.
    pub(super) fn finalize_handoffs(&mut self,frame:u64)->Result<()>{
        for (id,h) in std::mem::take(&mut self.travel.handoffs){
            if !h.retired || h.frozen.is_none(){return Err("incomplete transfer receipt".into());}
            match h.admitted.ok_or("missing destination result")?{
                Some(local_id)=>{
                    let dest=NativeKey{region:h.tx.destination,local_id};
                    self.directory.staged(h.tx,dest).map_err(|e|format!("{e:?}"))?;
                    self.directory.request_activation(h.tx).map_err(|e|format!("{e:?}"))?;
                    self.directory.activated(h.tx,dest).map_err(|e|format!("{e:?}"))?;
                    let route=self.directory.finalized(h.tx,dest,h.tx.from).map_err(|e|format!("{e:?}"))?;
                    self.by_region[h.tx.from.region].remove(&h.tx.from.local_id);
                    self.by_region[dest.region].insert(dest.local_id);
                    self.actors.get_mut(&id).ok_or("missing transferred actor")?.route=route;
                    let j=self.travel.journeys.get_mut(&id).ok_or("missing journey")?;
                    j.route=route;j.gate=None;j.issued=false;j.deadline=frame.saturating_add(DEADLINE);
                    self.travel.crossed+=1;
                }
                None=>{
                    let route=self.directory.rejected_and_restored(h.tx,None,h.tx.from).map_err(|e|format!("{e:?}"))?;
                    self.actors.get_mut(&id).ok_or("missing rolled-back actor")?.route=route;
                    self.travel.journeys.remove(&id);self.travel.rejected+=1;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn routing_uses_neighbour_graph_and_rejects_disconnected(){
        let c=|region|Candidate{region,tangent:1,depth:0,world:WorldCell{u:1,v:2},local:LocalCell{x:2,y:3}};
        let mut gates=Gates::new();
        for(a,b)in [(0,1),(1,3),(0,2),(2,3)]{
            gates.insert((a,b),vec![GatePair{source:c(a),destination:c(b)}]);
        }
        assert_eq!(next_hop(&gates,0,3),Some(1));
        assert_eq!(next_hop(&gates,3,0),None);
    }
    #[test]
    fn parallel_gate_reservation_and_transfer_keep_original_global_ids(){
        let grid=Grid::new(2,1,32).unwrap();
        let players=roster(&[1,1]).into_iter().map(|seat|Player{
            seat,native_house:format!("House{}",seat.local_slot)}).collect::<Vec<_>>();
        let c=|region,x,y|Candidate{region,tangent:x as u32,depth:0,world:grid.project(region,LocalCell{x,y}).unwrap(),local:LocalCell{x,y}};
        let g1=GatePair{source:c(0,32,32),destination:c(1,32,32)};
        let g2=GatePair{source:c(0,33,32),destination:c(1,33,32)};
        let mut gates=Gates::new();gates.insert((0,1),vec![g1,g2]);
        let initial=vec![
            Delta{full:true,changes:vec![Change{local_id:10,value:Some((Some(0),"MTNK".into()))},
                Change{local_id:11,value:Some((Some(0),"MTNK".into()))}]},
            Delta{full:true,changes:vec![]}
        ];
        let p=crate::identity::ProxyBinding{region:1,player:0,native_house:"Proxy".into()};
        let shared=Book::new_with_travel(grid,players,99,20,initial,&[p],Travel::new(gates)).unwrap();
        let mut b=lock(&shared).unwrap();
        let original:Vec<_>=b.actors.values().map(|a|a.route).collect();
        let target=grid.project(1,LocalCell{x:34,y:34}).unwrap();
        for route in &original{assert!(b.travel.queue(*route,target,1));}
        let moves=b.travel.approaches(grid,1);
        assert_eq!(moves.len(),2);assert_ne!(moves[0].cell,moves[1].cell);
        for a in moves{b.travel.record(a.id,Status::Arrived).unwrap();}
        {
            let book=&mut *b;
            book.travel.ready(&mut book.directory,1).unwrap();
        }
        for route in &original{assert!(b.directory.route(0,route.id,0).is_err());}
        let payload=Payload{health:100,facing:0,veterancy:Default::default()};
        for (i,h) in b.travel.handoffs.values_mut().enumerate(){
            h.frozen=Some(Some(payload));h.admitted=Some(Some(50+i as u64));h.retired=true;
        }
        b.finalize_handoffs(2).unwrap();
        b.apply(0,Delta{full:false,changes:vec![Change{local_id:10,value:None},Change{local_id:11,value:None}]}).unwrap();
        b.apply(1,Delta{full:false,changes:vec![Change{local_id:50,value:Some((Some(0),"MTNK".into()))},
            Change{local_id:51,value:Some((Some(0),"MTNK".into()))}]}).unwrap();
        assert_eq!(b.actors.len(),2);assert_eq!(b.travel.crossed,2);
        for route in &original{
            let new=b.directory.route(0,route.id,1).unwrap();assert_eq!(new.native.region,1);
            assert!(b.directory.route(0,route.id,0).is_err());
        }
    }

    #[test]
    fn blocked_destination_rolls_back_same_native_id_and_advances_epoch(){
        let grid=Grid::new(2,1,32).unwrap();
        let players=roster(&[1,1]).into_iter().map(|seat|Player{
            seat,native_house:format!("House{}",seat.local_slot)}).collect::<Vec<_>>();
        let c=|region|Candidate{region,tangent:0,depth:0,
            world:grid.project(region,LocalCell{x:32,y:32}).unwrap(),local:LocalCell{x:32,y:32}};
        let mut gates=Gates::new();gates.insert((0,1),vec![GatePair{source:c(0),destination:c(1)}]);
        let p=crate::identity::ProxyBinding{region:1,player:0,native_house:"Proxy".into()};
        let initial=vec![Delta{full:true,changes:vec![Change{local_id:10,value:Some((Some(0),"MTNK".into()))}]},
            Delta{full:true,changes:vec![]}];
        let shared=Book::new_with_travel(grid,players,99,20,initial,&[p],Travel::new(gates)).unwrap();
        let mut b=lock(&shared).unwrap();
        let original=b.actors.values().next().unwrap().route;
        assert!(b.travel.queue(original,c(1).world,1));
        assert_eq!(b.travel.approaches(grid,1).len(),1);
        b.travel.record(original.id,Status::Arrived).unwrap();
        {let book=&mut *b;book.travel.ready(&mut book.directory,1).unwrap();}
        let h=b.travel.handoffs.get_mut(&original.id).unwrap();
        h.frozen=Some(Some(Payload{health:100,facing:0,veterancy:Default::default()}));
        h.admitted=Some(None);h.retired=true;
        b.finalize_handoffs(2).unwrap();
        let restored=b.directory.route(0,original.id,1).unwrap();
        assert_eq!(restored.native,original.native);
        assert_eq!(b.actors.len(),1);assert_eq!(b.travel.rejected,1);
        assert!(!b.travel.active(original.id));
    }

}
