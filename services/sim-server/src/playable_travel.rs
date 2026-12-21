// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.
use super::*;
use crate::identity::Transaction;
use crate::native_probe::{Candidate,GatePair,transfer::{self,Payload}};
use crate::frame_gate::Owner;
use std::collections::VecDeque;

const MAX_JOURNEYS:usize=128;
const DEADLINE:u64=1024;
// Fixed sampling budget for existing fixture/halo semantics, not travel capacity.
const SAMPLE_GATES:usize=16;
const MAX_BLOCKED_RETRIES:usize=3;
const MAX_CROSSING_AUDIT:usize=262_144;
type Gates=BTreeMap<(usize,usize),Vec<GatePair>>;

#[derive(Clone,Copy,Debug)]
enum Destination { Cell(WorldCell), Region(usize) }
#[derive(Clone,Debug)]
pub(super) struct Journey { route:Route,target:Destination,origin:Option<WorldCell>,gate:Option<GatePair>,deadline:u64,issued:bool,blocked:Vec<GatePair> }
#[derive(Clone,Copy,Debug)]
struct Handoff { tx:Transaction,player:usize,pair:GatePair,frozen:Option<Option<Payload>>,admitted:Option<Option<u64>>,retired:bool }
#[derive(Clone,Copy,Debug)]
pub(super) struct Approach {
    pub(super) id:GlobalId,
    pub(super) route:Route,
    pub(super) cell:LocalCell,
    pub(super) issue:bool,
    pub(super) final_leg:bool,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Status { Waiting,RestingAway,EngagedAway,ProjectilePending,Arrived,Rejected(Refusal),Finished }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Refusal { Order,Source,Eligibility }
#[derive(Default)]
struct TravelCounts {
    queued:u64, queue_full:u64, queue_duplicate:u64, queue_invalid:u64,
    assigned:u64, adjacent_crossed:u64, gate_wait_frames:u64, resting_away_frames:u64, engaged_away_frames:u64,
    finished:u64,cancelled:u64,pruned:u64,
    timeout_gate:u64,timeout_move:u64,timeout_final:u64,invalid_target:u64,no_route:u64,
    order_refused:u64,source_lost:u64,eligibility_refused:u64,stale_route:u64,
    freeze_rejected:u64,destination_rejected:u64,destination_blocked:u64,
    freeze_reasons:BTreeMap<&'static str,u64>,
}
/// A successfully admitted and retired native handoff, not a plan or spawn.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Crossing{
    pub frame:u64,pub id:GlobalId,pub source:Candidate,pub destination:Candidate,
    pub source_id:u64,pub destination_id:u64,
}
#[derive(Default)]
pub(super) struct Travel {
    gates:Gates, hops:BTreeMap<(usize,usize),usize>, journeys:BTreeMap<GlobalId,Journey>, handoffs:BTreeMap<GlobalId,Handoff>,
    statuses:BTreeMap<GlobalId,Status>, crossings:Vec<Crossing>, counts:TravelCounts, pub(super) crossed:u64,pub(super) rejected:u64, pub(super) retried:u64, pub(super) projectile_wait_frames:u64,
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
            let mut pairs:Vec<_>=source.iter().filter_map(|s|{
                if grid.padding()==0{
                    return by_tangent.get(&s.tangent).map(|d|GatePair{source:*s,destination:*d});
                }
                if grid.project(s.region,s.local)!=Some(s.world){return None;}
                // One cell in native x/y, never a jump over a blocked seam.
                // Prefer a cardinal step (du=dv=1) to a diagonal step.
                [s.tangent.checked_sub(1),Some(s.tangent),s.tangent.checked_add(1)]
                    .into_iter().flatten().filter_map(|t|by_tangent.get(&t))
                    .filter(|d|distance(s.world,d.world)==2&&grid.project(d.region,d.local)==Some(d.world))
                    .min_by_key(|d|{let du=s.world.u.abs_diff(d.world.u);let dv=s.world.v.abs_diff(d.world.v);(du*du+dv*dv,d.tangent)})
                    .map(|d|GatePair{source:*s,destination:*d})
            }).collect();
            pairs.sort_by_key(|p|(p.source.depth+p.destination.depth,
                p.source.tangent.abs_diff(grid.pitch()/2),p.source.tangent));
            // Keep every independently native-accepted paired tangent. The
            // immutable atlas is not an occupancy reservation and does not
            // make the native LocalSize guard traversable.
            if !pairs.is_empty(){gates.insert((a,b),pairs);}
        }
    }
    gates
}
// Historical spatially spread subset, solely for the bounded Halo and
// deterministic fixture wave geometry. Do not expand their scan by accident.
fn sampled_gates(grid:Grid,pairs:&[GatePair])->Vec<GatePair>{
    let mut bands=BTreeSet::new();
    pairs.iter().filter(|p|bands.insert(u64::from(p.source.tangent)*SAMPLE_GATES as u64/u64::from(grid.pitch())))
        .take(SAMPLE_GATES).copied().collect()
}
fn distance(a:WorldCell,b:WorldCell)->u64{
    u64::from(a.u.abs_diff(b.u))+u64::from(a.v.abs_diff(b.v))
}
fn gate_score(j:&Journey,g:&GatePair)->u64{
    let approach=j.origin.map_or(0,|p|distance(p,g.source.world));
    let onward=match j.target{Destination::Cell(p)=>distance(p,g.destination.world),Destination::Region(_)=>0};
    approach+onward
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
    /// Select disjoint directed neighbour links, never bidirectionally
    /// inject into the same pair in one wave. Refuse an undersized fixture.
    pub(super) fn fixture_pairs(&self,grid:Grid,vertical:bool,units:usize)->Result<Vec<GatePair>>{
        let cols=(grid.world().width/grid.pitch()) as usize;
        let rows=(grid.world().height/grid.pitch()) as usize;
        let mut result=Vec::new();
        for from in 0..grid.count(){
            let (col,row)=(from%cols,from/cols);
            let to=if vertical{
                if row%2!=0||row+1>=rows{continue;}from+cols
            }else{
                if col%2!=0||col+1>=cols{continue;}from+1
            };
            let candidates=self.gates.get(&(from,to)).ok_or("fixture link has no native gate pairs")?;
            let candidates=sampled_gates(grid,candidates);
            if candidates.len()<units{return Err(format!("fixture {from}->{to}: requested {units} sampled gates, only {}",candidates.len()));}
            result.extend(candidates.into_iter().take(units));
        }
        if result.is_empty(){return Err("fixture has no adjacent pairs".into());}
        Ok(result)
    }
    pub(super) fn fixture_gate_available(&self,pair:GatePair)->bool{
        self.gates.get(&(pair.source.region,pair.destination.region)).is_some_and(|v|v.contains(&pair))
            && !self.journeys.values().filter_map(|j|j.gate).any(|g|
                [cell_key(g.source),cell_key(g.destination)].into_iter().any(|c|c==cell_key(pair.source)||c==cell_key(pair.destination)))
    }
    /// Used only by the fixture after an owner proved actual native
    /// placement. The original freeze/admit/retire phases are unchanged.
    pub(super) fn assign_fixture_gate(&mut self,id:GlobalId,pair:GatePair,arrived:bool)->Result<()>{
        if !self.fixture_gate_available(pair){return Err("fixture gate no longer available".into());}
        let j=self.journeys.get_mut(&id).ok_or("missing fixture journey")?;
        if j.route.native.region!=pair.source.region||j.gate.is_some(){return Err("fixture journey/gate mismatch".into());}
        j.gate=Some(pair);self.counts.assigned+=1;
        if arrived{self.record(id,Status::Arrived)?;}
        Ok(())
    }
    pub(super) fn take_crossings(&mut self)->Result<Vec<Crossing>>{
        if self.crossings.len() as u64!=self.crossed||self.counts.adjacent_crossed!=self.crossed{
            return Err("padded crossing audit conservation failed".into());
        }
        Ok(std::mem::take(&mut self.crossings))
    }
    pub(super) fn active_count(&self)->usize{self.journeys.len()}
    pub(super) fn new(gates:Gates)->Self{
        // Boot terrain graph is immutable. Runtime occupancy still validated at each crossing.
        let regions:BTreeSet<_>=gates.keys().flat_map(|&(a,b)|[a,b]).collect();
        let mut hops=BTreeMap::new();
        for &from in &regions{for &to in &regions{
            if let Some(hop)=next_hop(&gates,from,to){hops.insert((from,to),hop);}
        }}
        Self{gates,hops,..Self::default()}
    }
    fn hop(&self,from:usize,to:usize)->Option<usize>{
        if from==to{Some(to)}else{self.hops.get(&(from,to)).copied()}
    }
    pub(super) fn active(&self,id:GlobalId)->bool{self.journeys.contains_key(&id)}
    pub(super) fn in_transit(&self,id:GlobalId)->bool{self.handoffs.contains_key(&id)}
    pub(super) fn can_route(&self,route:Route,target:WorldCell,grid:Grid)->bool{
        grid.unproject(target).is_some_and(|(dest,_)|self.hop(route.native.region,dest).is_some())
    }
    pub(super) fn can_reach_region(&self,route:Route,dest:usize)->bool{
        self.hop(route.native.region,dest).is_some()
    }
    pub(super) fn queue_region(&mut self,route:Route,dest:usize,frame:u64)->bool{
        self.queue_region_from(route,dest,frame,None)
    }
    pub(super) fn queue_region_from(&mut self,route:Route,dest:usize,frame:u64,origin:Option<WorldCell>)->bool{
        if route.native.region==dest || !self.can_reach_region(route,dest){self.counts.queue_invalid+=1;return false;}
        self.queue_destination(route,Destination::Region(dest),frame,origin)
    }
    pub(super) fn queue(&mut self,route:Route,target:WorldCell,frame:u64)->bool{
        self.queue_destination(route,Destination::Cell(target),frame,None)
    }
    fn queue_destination(&mut self,route:Route,target:Destination,frame:u64,origin:Option<WorldCell>)->bool{
        if self.active(route.id){self.counts.queue_duplicate+=1;return false;}
        if self.journeys.len()>=MAX_JOURNEYS{self.counts.queue_full+=1;return false;}
        self.journeys.insert(route.id,Journey{route,target,origin,gate:None,deadline:frame.saturating_add(DEADLINE),issued:false,blocked:vec![]});
        self.counts.queued+=1;true
    }
    pub(super) fn cancel(&mut self,id:GlobalId)->bool{
        if self.handoffs.contains_key(&id){return false;}
        if self.journeys.remove(&id).is_some(){self.counts.cancelled+=1;}
        true
    }
    /// Allocate approaches in global-ID order once per frame, distinct
    /// source/destination cells across simultaneous crossings.
    pub(super) fn approaches(&mut self,grid:Grid,frame:u64)->Vec<Approach>{
        let mut reserved=BTreeSet::new();
        for j in self.journeys.values(){if let Some(g)=j.gate{reserved.insert(cell_key(g.source));reserved.insert(cell_key(g.destination));}}
        let mut result=Vec::new();
        let mut expired=Vec::new();let mut complete=Vec::new();
        for (&id,j) in &mut self.journeys{
            if self.handoffs.contains_key(&id){continue;}
            let (dest,cell)=match j.target{
                Destination::Cell(target)=>match grid.unproject(target){Some((dest,cell))=>(dest,Some(cell)),None=>{self.counts.invalid_target+=1;expired.push(id);continue;}},
                Destination::Region(dest)=>(dest,None),
            };
            if frame>j.deadline{
                if dest==j.route.native.region{self.counts.timeout_final+=1;}
                else if j.gate.is_some(){self.counts.timeout_move+=1;}
                else{self.counts.timeout_gate+=1;}
                expired.push(id);continue;
            }
            if dest==j.route.native.region{
                if let Some(cell)=cell{
                    result.push(Approach{id,route:j.route,cell,issue:!j.issued,final_leg:true});j.issued=true;
                }else{complete.push(id);}
                continue;
            }
            if j.gate.is_none(){
                let Some(hop)=self.hops.get(&(j.route.native.region,dest)).copied() else{self.counts.no_route+=1;expired.push(id);continue;};
                if let Some(g)=self.gates.get(&(j.route.native.region,hop)).and_then(|v|v.iter().filter(|g|
                    !j.blocked.contains(g)&&!reserved.contains(&cell_key(g.source))&&!reserved.contains(&cell_key(g.destination)))
                    .min_by_key(|g|gate_score(j,g))).copied(){
                    reserved.insert(cell_key(g.source));reserved.insert(cell_key(g.destination));j.gate=Some(g);
                    self.counts.assigned+=1;
                    // Queue wait and first native approach each get a bounded
                    // budget; blocked retries must NOT renew the hop deadline.
                    if j.blocked.is_empty(){j.deadline=frame.saturating_add(DEADLINE);}
                }else{self.counts.gate_wait_frames+=1;}
            }
            if let Some(g)=j.gate{
                result.push(Approach{id,route:j.route,cell:g.source.local,issue:!j.issued,final_leg:false});j.issued=true;
            }
        }
        for id in expired{self.journeys.remove(&id);self.rejected+=1;}
        for id in complete{self.journeys.remove(&id);self.counts.finished+=1;}
        result
    }
    pub(super) fn audit_rows(&self)->Result<Vec<(String,u64)>>{
        let c=&self.counts;
        let terminal_rejected=c.timeout_gate+c.timeout_move+c.timeout_final+c.invalid_target+c.no_route+
            c.order_refused+c.source_lost+c.eligibility_refused+c.stale_route+c.freeze_rejected+c.destination_rejected;
        let active=self.active_count() as u64;
        if terminal_rejected!=self.rejected||c.queued!=active+c.finished+c.cancelled+c.pruned+self.rejected{
            return Err("travel journey accounting mismatch".into());
        }
        let mut rows=vec![
            ("queued",c.queued),("active",active),("finished",c.finished),("cancelled",c.cancelled),("pruned",c.pruned),
            ("rejected",self.rejected),("crossed",self.crossed),("retried",self.retried),
            ("queue_full",c.queue_full),("queue_duplicate",c.queue_duplicate),("queue_invalid",c.queue_invalid),
            ("assigned",c.assigned),("adjacent_crossed",c.adjacent_crossed),("gate_wait_frames",c.gate_wait_frames),
            ("resting_away_frames",c.resting_away_frames),("engaged_away_frames",c.engaged_away_frames),
            ("projectile_wait_frames",self.projectile_wait_frames),
            ("timeout_gate",c.timeout_gate),("timeout_move",c.timeout_move),("timeout_final",c.timeout_final),
            ("invalid_target",c.invalid_target),("no_route",c.no_route),("order_refused",c.order_refused),
            ("source_lost",c.source_lost),("eligibility_refused",c.eligibility_refused),("stale_route",c.stale_route),
            ("freeze_rejected",c.freeze_rejected),("destination_rejected",c.destination_rejected),
            ("destination_blocked_attempts",c.destination_blocked),
        ].into_iter().map(|(k,v)|(k.to_owned(),v)).collect::<Vec<_>>();
        rows.extend(c.freeze_reasons.iter().map(|(k,v)|(format!("freeze_reason_{k}"),*v)));
        Ok(rows)
    }
    /// Boot-time paired candidate geometry, NOT evidence of native path
    /// reachability. For padded pairs the distance includes a possible one-step tangent change.
    pub(super) fn seam_rows(&self,grid:Grid)->Vec<(usize,usize,usize,usize,u64,u64,usize)>{
        let mut rows=Vec::new();
        for from in 0..grid.count(){for to in 0..grid.count(){
            if crate::border::strip(grid,from,to).is_none(){continue;}
            let pairs=self.gates.get(&(from,to)).map_or(&[][..],Vec::as_slice);
            let gap=|g:&GatePair|distance(g.source.world,g.destination.world);
            rows.push((from,to,pairs.len(),sampled_gates(grid,pairs).len(),
                pairs.iter().map(gap).min().unwrap_or(0),pairs.iter().map(gap).max().unwrap_or(0),
                pairs.iter().filter(|g|gap(g)==2).count()));
        }}
        rows
    }
    /// Called after global player commit, before any new handoff fence.
    pub(super) fn prune_players(&mut self,ledger:&Ledger){
        let handoffs=&self.handoffs;
        let before=self.journeys.len();
        self.journeys.retain(|id,j|handoffs.contains_key(id)||
            (!ledger.ended()&&!ledger.eliminated(j.route.player)));
        self.counts.pruned+=(before-self.journeys.len()) as u64;
    }
    pub(super) fn gate_cells(&self,grid:Grid,region:usize)->Vec<LocalCell>{
        let mut cells=BTreeSet::new();
        for (&(from,_),pairs) in &self.gates{
            if from==region{for pair in sampled_gates(grid,pairs){cells.insert((pair.source.local.x,pair.source.local.y));}}
        }
        cells.into_iter().map(|(x,y)|LocalCell{x,y}).collect()
    }
    /// Only used after all three pre-step handoff phases have completed.
    /// Directory routes are still fenced until global commit.
    pub(super) fn post_handoff_native(&self,id:GlobalId)->Option<(usize,NativeKey)>{
        let h=self.handoffs.get(&id)?;
        if !h.retired{return None;}
        let key=match h.admitted?{
            Some(local_id)=>NativeKey{region:h.tx.destination,local_id},
            None=>h.tx.from,
        };
        Some((h.player,key))
    }
    pub(super) fn required_bindings(&self)->BTreeSet<(usize,usize)>{
        self.journeys.values().filter_map(|j|j.gate.map(|g|(g.destination.region,j.route.player))).collect()
    }
    pub(super) fn record(&mut self,id:GlobalId,state:Status)->Result<()>{
        if self.statuses.insert(id,state).is_some(){return Err("duplicate approach receipt".into());}Ok(())
    }
    /// After ordinary frame and lifecycle reconciliation, fence ready source
    /// actors. These immutable transactions are executed at next pre-step.
    pub(super) fn ready(&mut self,directory:&mut Directory,frame:u64)->Result<()>{
        for (id,state) in std::mem::take(&mut self.statuses){
            let Some(j)=self.journeys.get(&id).cloned() else{continue;};
            match state{
                Status::Rejected(reason)=>{
                    match reason{Refusal::Order=>self.counts.order_refused+=1,Refusal::Source=>self.counts.source_lost+=1,Refusal::Eligibility=>self.counts.eligibility_refused+=1}
                    self.journeys.remove(&id);self.rejected+=1;
                }
                Status::Finished=>{self.journeys.remove(&id);self.counts.finished+=1;}
                Status::Waiting=>{}
                Status::RestingAway=>{self.counts.resting_away_frames+=1;}
                Status::EngagedAway=>{self.counts.engaged_away_frames+=1;}
                // Keep the existing route, gate and deadline. No directory
                // fence or handoff phases while native bullets are alive.
                Status::ProjectilePending=>{self.projectile_wait_frames+=1;}
                Status::Arrived=>{
                    let Some(pair)=j.gate else{return Err("arrival without gate".into());};
                    if directory.route(j.route.player,id,j.route.epoch).is_err(){
                        self.journeys.remove(&id);self.rejected+=1;self.counts.stale_route+=1;continue;
                    }
                    let tx=directory.begin(j.route.player,id,j.route.epoch,pair.destination.region).map_err(|e|format!("{e:?}"))?;
                    self.handoffs.insert(id,Handoff{tx,player:j.route.player,pair,frozen:None,admitted:None,retired:false});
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
pub(super) fn perform(shared:&Shared,region:usize,engine:&mut Engine,houses:&[(InternedId,usize)],
    frame:u64,gate:&mut Owner)->Result<()>{
    let owner_for=|player|houses.iter().find(|(_,p)|*p==player).map(|(id,_)|*id);
    let plans:Vec<_>=lock(shared)?.travel.handoffs.values().copied().collect();
    if plans.is_empty(){return Ok(());}
    for h in plans.iter().filter(|h|h.tx.from.region==region){
        let owner=owner_for(h.player).ok_or("missing source player binding")?;
        let out=transfer::freeze(engine.runtime_mut(),owner,h.tx.from.local_id,h.pair.source)
            .map_err(|e|format!("frame {frame} owner {region} source {}: {e}",h.tx.from.local_id))?;
        let status=match &out{Ok(_)=>"frozen",Err(reason)=>*reason};
        let mut b=lock(shared)?;
        if let Err(reason)=&out{*b.travel.counts.freeze_reasons.entry(*reason).or_default()+=1;}
        if let Some(fixture)=b.fixture.as_mut(){fixture.handoff_status(h.tx.id,status);}
        let live=b.travel.handoffs.get_mut(&h.tx.id).ok_or("missing freeze plan")?;
        if live.frozen.replace(out.ok()).is_some(){return Err("duplicate freeze".into());}
    }
    gate.phase(frame,1)?;
    for h in plans.iter().filter(|h|h.tx.destination==region){
        let frozen=lock(shared)?.travel.handoffs.get(&h.tx.id).ok_or("missing destination plan")?.frozen.ok_or("missing freeze receipt")?;
        let admitted=match frozen{
            Some(payload)=>transfer::admit(engine.runtime_mut(),owner_for(h.player).ok_or("missing destination proxy")?,h.pair.destination,payload)
                .map_err(|e|format!("frame {frame} owner {region} destination for source {}: {e}",h.tx.from.local_id))?,
            None=>None
        };
        let mut b=lock(shared)?;
        if frozen.is_some(){
            if admitted.is_none(){b.travel.counts.destination_blocked+=1;}
            if let Some(fixture)=b.fixture.as_mut(){
                fixture.handoff_status(h.tx.id,if admitted.is_some(){"admitted"}else{"destination_blocked"});
            }
        }
        let live=b.travel.handoffs.get_mut(&h.tx.id).ok_or("missing admit plan")?;
        if live.admitted.replace(admitted).is_some(){return Err("duplicate admission".into());}
    }
    gate.phase(frame,2)?;
    for h in plans.iter().filter(|h|h.tx.from.region==region){
        let live=*lock(shared)?.travel.handoffs.get(&h.tx.id).ok_or("missing retirement plan")?;
        let owner=owner_for(h.player).ok_or("missing source proxy")?;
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
                    if self.grid.padding()!=0&&(distance(h.pair.source.world,h.pair.destination.world)!=2
                        ||self.travel.crossings.len()>=MAX_CROSSING_AUDIT){
                        return Err("padded crossing nonadjacent or audit capacity exceeded".into());
                    }
                    let dest=NativeKey{region:h.tx.destination,local_id};
                    self.directory.staged(h.tx,dest).map_err(|e|format!("{e:?}"))?;
                    self.directory.request_activation(h.tx).map_err(|e|format!("{e:?}"))?;
                    self.directory.activated(h.tx,dest).map_err(|e|format!("{e:?}"))?;
                    let route=self.directory.finalized(h.tx,dest,h.tx.from).map_err(|e|format!("{e:?}"))?;
                    self.by_region[h.tx.from.region].remove(&h.tx.from.local_id);
                    self.by_region[dest.region].insert(dest.local_id);
                    self.actors.get_mut(&id).ok_or("missing transferred actor")?.route=route;
                    let j=self.travel.journeys.get_mut(&id).ok_or("missing journey")?;
                    j.route=route;j.origin=Some(h.pair.destination.world);j.gate=None;j.issued=false;j.blocked.clear();j.deadline=frame.saturating_add(DEADLINE);
                    // Region-only journeys finish at the committed native
                    // admission. A cell destination still has a final move.
                    if matches!(j.target,Destination::Region(dest_region) if dest_region==dest.region){
                        self.travel.journeys.remove(&id);self.travel.counts.finished+=1;
                    }
                    self.travel.crossed+=1;
                    if distance(h.pair.source.world,h.pair.destination.world)==2{
                        self.travel.counts.adjacent_crossed+=1;
                    }
                    if self.grid.padding()!=0{
                        self.travel.crossings.push(Crossing{frame,id,source:h.pair.source,destination:h.pair.destination,
                            source_id:h.tx.from.local_id,destination_id:local_id});
                    }
                    if let Some(fixture)=self.fixture.as_mut(){fixture.crossed(id,dest.region,dest.local_id,frame);}
                }
                None=>{
                    let route=self.directory.rejected_and_restored(h.tx,None,h.tx.from).map_err(|e|format!("{e:?}"))?;
                    self.actors.get_mut(&id).ok_or("missing rolled-back actor")?.route=route;
                    let j=self.travel.journeys.get_mut(&id).ok_or("missing restored journey")?;
                    j.blocked.push(h.pair);
                    let alternative=h.frozen.is_some_and(|p|p.is_some())
                        && j.blocked.len()<=MAX_BLOCKED_RETRIES
                        && self.travel.gates.get(&(h.pair.source.region,h.pair.destination.region))
                            .is_some_and(|gates|gates.iter().any(|g|!j.blocked.contains(g)));
                    if alternative {
                        j.route=route;j.origin=Some(h.pair.source.world);j.gate=None;j.issued=false;
                        // Keep original deadline: bounded retries cannot extend a blocked hop forever.
                        self.travel.retried+=1;
                    } else {
                        if h.frozen.is_some_and(|p|p.is_some()){self.travel.counts.destination_rejected+=1;}
                        else{self.travel.counts.freeze_rejected+=1;}
                        self.travel.journeys.remove(&id);self.travel.rejected+=1;
                    }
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
        let cached=Travel::new(gates.clone());
        for from in 0..5{for to in 0..5{
            assert_eq!(cached.hop(from,to),next_hop(&gates,from,to));
        }}
    }
    #[test]
    fn fixture_links_are_one_way_and_gate_reservation_is_exclusive(){
        let grid=Grid::new(2,2,32).unwrap();
        let c=|region,cell|Candidate{region,tangent:32,depth:0,world:grid.project(region,cell).unwrap(),local:cell};
        let pair=|a,b|GatePair{source:c(a,LocalCell{x:32,y:32}),destination:c(b,LocalCell{x:32,y:32})};
        let gates=BTreeMap::from([((0,1),vec![pair(0,1)]),((2,3),vec![pair(2,3)]),
            ((0,2),vec![pair(0,2)]),((1,3),vec![pair(1,3)])]);
        let mut t=Travel::new(gates);
        assert_eq!(t.fixture_pairs(grid,false,1).unwrap(),vec![pair(0,1),pair(2,3)]);
        assert_eq!(t.fixture_pairs(grid,true,1).unwrap(),vec![pair(0,2),pair(1,3)]);
        assert!(t.fixture_pairs(grid,false,2).is_err());
        let r=Route{id:GlobalId{match_id:1,origin:0,serial:1},player:0,epoch:0,native:NativeKey{region:0,local_id:1}};
        assert!(t.queue_region(r,1,1));
        t.assign_fixture_gate(r.id,pair(0,1),true).unwrap();
        assert!(!t.fixture_gate_available(pair(0,1)));
        assert!(!t.fixture_gate_available(pair(0,2)));
        assert_eq!(t.statuses.get(&r.id),Some(&Status::Arrived));
        // A reservation/arrival is NOT a migration receipt.
        assert_eq!(t.crossed,0);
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
        let payload=Payload{tank:transfer::Tank::Medium,strength:100,health:100,facing:0,veterancy:Default::default(),object_group:-1,control_group:-1,ammo_reload:Default::default(),disguise:Some(Default::default())};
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
    fn projectile_wait_does_not_fence_or_change_epoch_and_rechecks_arrival(){
        let grid=Grid::new(2,1,32).unwrap();
        let players=roster(&[1,1]).into_iter().map(|seat|Player{
            seat,native_house:format!("House{}",seat.local_slot)}).collect::<Vec<_>>();
        let c=|region|Candidate{region,tangent:0,depth:0,
            world:grid.project(region,LocalCell{x:32,y:32}).unwrap(),local:LocalCell{x:32,y:32}};
        let mut gates=Gates::new();gates.insert((0,1),vec![GatePair{source:c(0),destination:c(1)}]);
        let proxy=crate::identity::ProxyBinding{region:1,player:0,native_house:"Proxy".into()};
        let initial=vec![Delta{full:true,changes:vec![Change{local_id:10,value:Some((Some(0),"MTNK".into()))}]},
            Delta{full:true,changes:vec![]}];
        let shared=Book::new_with_travel(grid,players,99,20,initial,&[proxy],Travel::new(gates)).unwrap();
        let mut b=lock(&shared).unwrap();
        let r=b.actors.values().next().unwrap().route;
        assert!(b.travel.queue(r,c(1).world,1));
        assert!(b.travel.approaches(grid,1)[0].issue);
        for frame in 1..4{
            b.travel.record(r.id,Status::ProjectilePending).unwrap();
            {let book=&mut *b;book.travel.ready(&mut book.directory,frame).unwrap();}
            assert_eq!(b.directory.route(r.player,r.id,r.epoch).unwrap(),r);
            assert!(!b.travel.in_transit(r.id));
            let retry=b.travel.approaches(grid,frame+1)[0];
            assert!(!retry.issue);
            assert_eq!(retry.cell,c(0).local);
        }
        assert_eq!(b.travel.projectile_wait_frames,3);
        b.travel.record(r.id,Status::Arrived).unwrap();
        {let book=&mut *b;book.travel.ready(&mut book.directory,4).unwrap();}
        assert!(b.travel.in_transit(r.id));
        assert!(b.directory.route(r.player,r.id,r.epoch).is_err());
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
        h.frozen=Some(Some(Payload{tank:transfer::Tank::Medium,strength:100,health:100,facing:0,veterancy:Default::default(),object_group:-1,control_group:-1,ammo_reload:Default::default(),disguise:Some(Default::default())}));
        h.admitted=Some(None);h.retired=true;
        b.finalize_handoffs(2).unwrap();
        let restored=b.directory.route(0,original.id,1).unwrap();
        assert_eq!(restored.native,original.native);
        assert_eq!(b.actors.len(),1);assert_eq!(b.travel.rejected,1);
        assert!(!b.travel.active(original.id));
    }

    #[test]
    fn ai_owner_requests_binding_then_retries_other_gate_and_waits_for_final_arrival(){
        let grid=Grid::new(2,1,32).unwrap();
        let players=roster(&[1,1]).into_iter().map(|seat|Player{
            seat,native_house:format!("House{}",seat.local_slot)}).collect::<Vec<_>>();
        let c=|region,x|Candidate{region,tangent:u32::from(x),depth:0,
            world:grid.project(region,LocalCell{x,y:32}).unwrap(),local:LocalCell{x,y:32}};
        let g1=GatePair{source:c(0,32),destination:c(1,32)};
        let g2=GatePair{source:c(0,33),destination:c(1,33)};
        let mut gates=Gates::new();gates.insert((0,1),vec![g1,g2]);
        let initial=vec![Delta{full:true,changes:vec![
            Change{local_id:10,value:Some((Some(1),"HTNK".into()))},
            Change{local_id:11,value:Some((Some(0),"MTNK".into()))}]},
            Delta{full:true,changes:vec![]}];
        let shared=Book::new_with_travel(grid,players,99,20,initial,&[],Travel::new(gates)).unwrap();
        let target=c(1,34).world;
        let route=lock(&shared).unwrap().directory.by_native(NativeKey{region:0,local_id:10}).unwrap().unwrap();
        assert!(!Book::propose_ai_journey(&shared,0,1,11,target).unwrap());
        assert!(!Book::propose_ai_journey(&shared,1,1,10,target).unwrap());
        assert!(Book::propose_ai_journey(&shared,0,1,10,target).unwrap());
        assert!(!Book::propose_ai_journey(&shared,0,1,10,target).unwrap());
        for region in 0..2{Book::stage(&shared,region,1,Delta{full:false,changes:vec![]},vec![]).unwrap();}
        Book::commit(&shared,1).unwrap();
        let mut b=lock(&shared).unwrap();
        assert!(b.travel.active(route.id));
        assert_eq!(b.travel.approaches(grid,2)[0].cell,g2.source.local);
        assert_eq!(b.travel.required_bindings(),BTreeSet::from([(1,1)]));
        assert!(!b.directory.has_house(1,1));
        b.directory.add_proxy(crate::identity::ProxyBinding{region:1,player:1,native_house:"VERA_FED_PROXY_1".into()}).unwrap();
        assert!(b.directory.has_house(1,1));assert!(!b.directory.has_house(1,0));
        b.travel.record(route.id,Status::Arrived).unwrap();
        {let book=&mut *b;book.travel.ready(&mut book.directory,2).unwrap();}
        let p=Payload{tank:transfer::Tank::Heavy,strength:400,health:230,facing:0,veterancy:Default::default(),object_group:-1,control_group:-1,ammo_reload:Default::default(),disguise:Some(Default::default())};
        let h=b.travel.handoffs.get_mut(&route.id).unwrap();
        assert_eq!(h.player,1);h.frozen=Some(Some(p));h.admitted=Some(None);h.retired=true;
        b.finalize_handoffs(3).unwrap();
        assert_eq!(b.travel.retried,1);assert_eq!(b.travel.rejected,0);
        let retry=b.travel.approaches(grid,4)[0];
        assert_eq!(retry.cell,g1.source.local);assert_eq!(retry.route.epoch,1);
        b.travel.record(route.id,Status::Arrived).unwrap();
        {let book=&mut *b;book.travel.ready(&mut book.directory,4).unwrap();}
        let h=b.travel.handoffs.get_mut(&route.id).unwrap();
        h.frozen=Some(Some(p));h.admitted=Some(Some(50));h.retired=true;
        b.finalize_handoffs(5).unwrap();
        let final_leg=b.travel.approaches(grid,6)[0];
        assert!(final_leg.final_leg&&final_leg.issue);
        assert_eq!(final_leg.route.player,1);assert_eq!(final_leg.route.epoch,2);
        b.travel.record(route.id,Status::Waiting).unwrap();
        {let book=&mut *b;book.travel.ready(&mut book.directory,6).unwrap();}
        assert!(b.travel.active(route.id));
        assert!(!b.travel.approaches(grid,7)[0].issue);
        b.travel.record(route.id,Status::Finished).unwrap();
        {let book=&mut *b;book.travel.ready(&mut book.directory,7).unwrap();}
        assert!(!b.travel.active(route.id));
    }

    #[test]
    fn padded_atlas_has_only_native_neighbour_steps(){
        let grid=Grid::padded(2,2,32,8).unwrap();
        let mut boots=vec![BTreeMap::new();grid.count()];
        for a in 0..grid.count(){for b in 0..grid.count(){
            if crate::border::strip(grid,a,b).is_some(){
                boots[a].insert(b,crate::native_probe::candidates(grid,a,b,|_|true));
            }
        }}
        let gates=build_gates(grid,boots.clone());
        assert_eq!(gates.len(),8);
        for pairs in gates.values(){
            assert!(!pairs.is_empty());
            assert!(pairs.iter().all(|p|distance(p.source.world,p.destination.world)==2));
            assert!(pairs.iter().any(|p|p.source.tangent.abs_diff(p.destination.tangent)==1));
        }
        // If all source candidates are pushed inland, do not bridge the gap.
        boots[0].insert(1,crate::native_probe::candidates(grid,0,1,|c|
            grid.project(0,c).is_some_and(|w|w.u+4<grid.pitch())));
        assert!(!build_gates(grid,boots).contains_key(&(0,1)));
    }

    #[test]
    fn dense_atlas_can_reserve_one_hundred_distinct_native_pairs(){
        let grid=Grid::new(2,1,128).unwrap();
        let make=|region,tangent|{
            let u=if region==0{grid.pitch()-6}else{grid.pitch()+6};
            let world=WorldCell{u,v:tangent};
            let (_,local)=grid.unproject(world).unwrap();
            Candidate{region,tangent,depth:6,world,local}
        };
        let boots=vec![BTreeMap::from([(1,(1..grid.pitch()).step_by(2).map(|v|make(0,v)).collect())]),
            BTreeMap::from([(0,(1..grid.pitch()).step_by(2).map(|v|make(1,v)).collect())])];
        let mut t=Travel::new(build_gates(grid,boots));
        assert_eq!(t.gates[&(0,1)].len(),128);
        assert_eq!(t.gate_cells(grid,0).len(),SAMPLE_GATES);
        for i in 0..100u64{
            let r=Route{id:GlobalId{match_id:1,origin:0,serial:i+1},player:0,epoch:0,
                native:NativeKey{region:0,local_id:i+1}};
            assert!(t.queue_region_from(r,1,1,Some(make(0,2*i as u32+1).world)));
        }
        let a=t.approaches(grid,1);
        assert_eq!(a.len(),100);
        for (i,a) in a.iter().enumerate(){
            assert_eq!(a.cell,make(0,2*i as u32+1).local);
        }
        let rows=t.audit_rows().unwrap().into_iter().collect::<BTreeMap<_,_>>();
        assert_eq!(rows["queued"],100);
        assert_eq!(rows["assigned"],100);
        assert_eq!(rows["active"],100);
        assert_eq!(rows["crossed"],0); // routing reservation is not a crossing
        assert_eq!(t.seam_rows(grid)[0],(0,1,128,SAMPLE_GATES,12,12,0));
        for a in &a[..10]{assert!(t.cancel(a.id));}
        assert!(t.approaches(grid,DEADLINE+2).is_empty());
        let rows=t.audit_rows().unwrap().into_iter().collect::<BTreeMap<_,_>>();
        assert_eq!(rows["cancelled"],10);
        assert_eq!(rows["timeout_move"],90);
        assert_eq!(rows["rejected"],90);
        assert_eq!(rows["active"],0);
    }

    #[test]
    fn queued_wait_and_first_approach_have_separate_bounded_deadlines(){
        let grid=Grid::new(2,1,32).unwrap();
        let make=|region|Candidate{region,tangent:1,depth:0,world:WorldCell{u:1,v:2},local:LocalCell{x:32,y:32}};
        let mut t=Travel::new(BTreeMap::from([((0,1),vec![GatePair{source:make(0),destination:make(1)}])]));
        let route=|serial|Route{id:GlobalId{match_id:1,origin:0,serial},player:0,epoch:0,
            native:NativeKey{region:0,local_id:serial}};
        assert!(t.queue_region(route(1),1,1));
        assert!(t.queue_region(route(2),1,1));
        assert_eq!(t.approaches(grid,1).len(),1);
        assert!(t.cancel(route(1).id));
        assert_eq!(t.approaches(grid,DEADLINE+1)[0].id,route(2).id);
        assert!(t.journeys[&route(2).id].deadline>DEADLINE+1);
        assert!(t.approaches(grid,2*DEADLINE+2).is_empty());
        let rows=t.audit_rows().unwrap().into_iter().collect::<BTreeMap<_,_>>();
        assert_eq!(rows["gate_wait_frames"],1);
        assert_eq!(rows["timeout_move"],1);
    }

    #[test]
    fn gate_selection_spreads_across_tangent_bands(){
        let grid=Grid::new(2,1,32).unwrap();
        let candidates=|region|(0..grid.pitch()).map(|tangent|Candidate{
            region,tangent,depth:0,world:WorldCell{u:0,v:tangent},local:LocalCell{x:32,y:32}
        }).collect();
        let gates=build_gates(grid,vec![BTreeMap::from([(1,candidates(0))]),BTreeMap::from([(0,candidates(1))])]);
        let pairs=&gates[&(0,1)];
        assert_eq!(pairs.len(),grid.pitch() as usize);
        let pairs=sampled_gates(grid,pairs);
        assert_eq!(pairs.len(),SAMPLE_GATES);
        assert!(pairs.iter().any(|g|g.source.tangent<4));
        assert!(pairs.iter().any(|g|g.source.tangent>=60));
    }

}
