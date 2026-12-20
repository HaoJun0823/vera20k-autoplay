// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Opt-in live owner protocol. One explicitly seeded, narrow vehicle for
//! global player zero; all regional owners keep running ordinary frames.
//! Coordinator calls may wait for receipts; an owner never waits on a peer.
//! Not a complete skirmish client, arbitrary-unit migration or network API.

use super::*;
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver,SyncSender,TrySendError,TryRecvError};
use std::thread::JoinHandle;
use std::time::Instant;
use vera20k_core::sim::command::{Command,CommandEnvelope};
use crate::identity::{Directory,GlobalId,HouseBindings,NativeKey,ProxyBinding,Route,Transaction};
use crate::federation::seat_directory;
use crate::live::{Player,LiveRunReport,inspect_boot};
use crate::{AuthorityHost,LocalClient,RunConfig};
use crate::battle_view;

const MAX_MOVE_FRAMES:u64=1024;
const RPC_WAIT:Duration=Duration::from_secs(120);

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Transfer {tx:Transaction,gate:Candidate,payload:Snapshot}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum State {
    Empty, Seeded(u64), Active(Route), Frozen(Transfer),
    Staged(Transfer,u64), Revealed(Transfer,u64),
    Unbound(Transaction,u64),
}

#[derive(Clone,Copy,Debug)]
enum Action {
    Seed(Candidate), Bind(Route), Move(Route,LocalCell), Freeze(Transaction,Candidate),
    Stage(Transfer), Activate(Transaction), Retire(Transaction,NativeKey),
    Restore(Transaction), Finalize(Transaction,NativeKey), Inspect(Route), Suggest(Route,Candidate),
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Reply {
    Seeded(u64), Bound, Arrived(LocalCell), Frozen(Snapshot), Staged(u64),
    Activated(u64), Retired, Restored, Finalized, Rejected(Option<u64>),
    Observed(LocalCell,i32), Suggested(LocalCell),
}

#[derive(Clone,Copy,Debug)]
struct Request {serial:u64,action:Action}

#[derive(Clone,Copy,Debug)]
struct Receipt {serial:u64,frame:u64,reply:Reply}

#[derive(Clone,Copy,Debug)]
enum Check {
    None, Live(u64), Held(Transfer,u64), Gone(u64,LocalCell),
    Move(Route,LocalCell,u64), Inspect(Route),
}

struct Pending {serial:u64,issued:u64,check:Check,reply:Reply}

pub(crate) struct Worker {
    region:usize, grid:Grid, owner:InternedId,
    proxy:Option<proxy::NativeProxy>, strength:i32, state:State,
    inbox:Receiver<Request>, outbox:SyncSender<Receipt>,
    pending:Option<Pending>, unsent:Option<Receipt>, last_serial:u64,
}

impl Worker {
    fn active(&self,runtime:&SimRuntime,route:Route)->Result<(),String>{
        if self.state!=State::Active(route) || route.player!=0 || route.native.region!=self.region {
            return Err("owner lease/epoch mismatch".into());
        }
        self.live(runtime,route.native.local_id)
    }
    fn live(&self,runtime:&SimRuntime,id:u64)->Result<(),String>{
        let sim=&runtime.simulation;
        if sim.entities().owner_of(id)!=Some(self.owner) || !sim.entities().is_live_on_map(id)
            || !sim.in_logic_vector(id) || sim.object_is_pending_delete(id) {
            return Err("joint actor absent, transferred or not live".into());
        }
        Ok(())
    }
    fn arrived(&self,runtime:&SimRuntime,id:u64,cell:LocalCell)->Result<bool,String>{
        self.live(runtime,id)?;
        let sim=&runtime.simulation;
        let actor=sim.entities().get(id).ok_or("joint actor missing")?;
        Ok((actor.position.rx(),actor.position.ry())==(cell.x,cell.y)
            && sim.entities().is_locomotor_resting(id)
            && sim.occupancy().contains_entity(cell.x,cell.y,id))
    }
    fn gate(&self,gate:Candidate,peer:usize)->Result<(),String>{
        if gate.region!=self.region || self.grid.project(self.region,gate.local)!=Some(gate.world)
            || crate::border::strip(self.grid,self.region,peer).is_none() {
            return Err("invalid joint gate binding".into());
        }
        Ok(())
    }
    fn done(&mut self,request:Request,frame:u64,check:Check,reply:Reply){
        self.pending=Some(Pending{serial:request.serial,issued:frame,check,reply});
    }
    fn dispatch(&mut self,runtime:&mut SimRuntime,frame:u64,request:Request)->Result<(),String>{
        if let Some(proxy)=&self.proxy {proxy.verify(runtime)?;}
        let (check,reply)=match request.action {
            Action::Seed(gate)=>{
                if self.region!=0 || self.state!=State::Empty || gate.region!=self.region
                    || self.grid.project(self.region,gate.local)!=Some(gate.world) {return Err("invalid seed request".into());}
                let start=asynchronous::approach_cell(runtime,self.grid,gate)?;
                let id=spawn(runtime,start,self.strength)?;
                self.state=State::Seeded(id);
                (Check::Live(id),Reply::Seeded(id))
            }
            Action::Bind(route)=>{
                let id=route.native.local_id;
                let valid=match self.state {
                    State::Seeded(seeded)=>seeded==id && route.epoch==0 && route.id.origin==self.region,
                    State::Unbound(tx,expected)=>expected==id && route.id==tx.id && tx.epoch.checked_add(1)==Some(route.epoch),
                    _=>false,
                };
                if !valid || route.native.region!=self.region || route.player!=0 {return Err("invalid joint lease install".into());}
                self.live(runtime,id)?;
                self.state=State::Active(route);
                (Check::Live(id),Reply::Bound)
            }
            Action::Move(route,cell)=>{
                self.active(runtime,route)?;
                let id=route.native.local_id;
                if self.grid.project(self.region,cell).is_none()
                    || !runtime.simulation.playfield_bounds().is_some_and(|b| b.contains_geometry_packed(i32::from(cell.x),i32::from(cell.y))) {
                    return Err("joint move out of playfield".into());
                }
                if !self.arrived(runtime,id,cell)? {
                    // Existing house-order receiver, including foreign owner.
                    // No arbitrary payload/record or caller-controlled native ID.
                    let tick=runtime.simulation.session().tick();
                    let order=CommandEnvelope::new(self.owner,tick,Command::Move{entity_id:id,target_rx:cell.x,target_ry:cell.y});
                    runtime.simulation.apply_house_order_groups(vec![vec![order]],&runtime.resources.rules,&mut FrameEffects::default());
                }
                (Check::Move(route,cell,frame.checked_add(MAX_MOVE_FRAMES).ok_or("frame overflow")?),Reply::Arrived(cell))
            }
            Action::Freeze(tx,gate)=>{
                let State::Active(route)=self.state else {return Err("source not leased".into());};
                self.active(runtime,route)?;
                if tx.from!=route.native || tx.id!=route.id || tx.epoch!=route.epoch {return Err("source transaction does not match lease".into());}
                self.gate(gate,tx.destination)?;
                if !self.arrived(runtime,tx.from.local_id,gate.local)? {return Err("source not resting at gate".into());}
                let payload=snapshot(runtime,self.owner,tx.from.local_id)?;
                if payload.health!=self.strength || payload.rank!=0 {return Err("unsupported damaged or promoted actor".into());}
                freeze(runtime,self.owner,gate,tx.from.local_id,payload)?;
                let transfer=Transfer{tx,gate,payload};
                self.state=State::Frozen(transfer);
                (Check::Held(transfer,tx.from.local_id),Reply::Frozen(payload))
            }
            Action::Stage(transfer)=>{
                let tx=transfer.tx;
                self.gate(transfer.gate,tx.from.region)?;
                if self.state!=State::Empty || tx.destination!=self.region || tx.from.local_id!=transfer.payload.source_id
                    || transfer.payload.health!=self.strength || transfer.payload.rank!=0 {
                    return Err("invalid stage transaction".into());
                }
                if !accepts(runtime,transfer.gate.local) {
                    (Check::None,Reply::Rejected(None))
                } else {
                    let id=stage(runtime,self.owner,transfer.gate,transfer.payload)?;
                    self.state=State::Staged(transfer,id);
                    (Check::Held(transfer,id),Reply::Staged(id))
                }
            }
            Action::Activate(tx)=>{
                let State::Staged(transfer,id)=self.state else {return Err("destination not staged".into());};
                if transfer.tx!=tx {return Err("activation transaction mismatch".into());}
                if !accepts(runtime,transfer.gate.local) {
                    discard(runtime,self.owner,transfer.gate,id,transfer.payload)?;
                    self.state=State::Empty;
                    (Check::Gone(id,transfer.gate.local),Reply::Rejected(Some(id)))
                } else {
                    reveal(runtime,self.owner,transfer.gate,id,transfer.payload)?;
                    self.state=State::Revealed(transfer,id);
                    (Check::Live(id),Reply::Activated(id))
                }
            }
            Action::Retire(tx,destination)=>{
                let State::Frozen(transfer)=self.state else {return Err("source not frozen".into());};
                if transfer.tx!=tx || destination.region!=tx.destination || destination.local_id==0 {return Err("retirement proof mismatch".into());}
                let id=tx.from.local_id;
                held_isolated(runtime,self.owner,transfer.gate,id,transfer.payload)?;
                // No nested call to advance(): the regular Host drives deletion.
                runtime.simulation.uninit_with_context(id,UninitContext::new(&runtime.resources.rules));
                if !runtime.simulation.object_is_pending_delete(id) || runtime.simulation.entities().is_live_on_map(id) {
                    return Err("retirement did not enter pending deletion".into());
                }
                self.state=State::Empty;
                (Check::Gone(id,transfer.gate.local),Reply::Retired)
            }
            Action::Restore(tx)=>{
                let State::Frozen(transfer)=self.state else {return Err("no frozen source".into());};
                if transfer.tx!=tx {return Err("restore transaction mismatch".into());}
                let id=tx.from.local_id;
                reveal(runtime,self.owner,transfer.gate,id,transfer.payload)?;
                self.state=State::Unbound(tx,id);
                (Check::Live(id),Reply::Restored)
            }
            Action::Finalize(tx,retired)=>{
                let State::Revealed(transfer,id)=self.state else {return Err("no activated target".into());};
                if transfer.tx!=tx || retired!=tx.from {return Err("finalize retirement mismatch".into());}
                self.live(runtime,id)?;
                self.state=State::Unbound(tx,id);
                (Check::Live(id),Reply::Finalized)
            }
            Action::Inspect(route)=>{
                self.active(runtime,route)?;
                (Check::Inspect(route),Reply::Bound) // replace with observation after committed frame
            }
            Action::Suggest(route,gate)=>{
                self.active(runtime,route)?;
                if gate.region!=self.region || !self.arrived(runtime,route.native.local_id,gate.local)? {
                    return Err("joint continuation actor not at entry".into());
                }
                let cell=asynchronous::approach_cell(runtime,self.grid,gate)?.local;
                (Check::Live(route.native.local_id),Reply::Suggested(cell))
            }
        };
        self.done(request,frame,check,reply);
        Ok(())
    }
    /// At most one action or one receipt attempt per committed frame.
    /// A full channel retains its receipt, not a blocking owner or dropped proof.
    pub(crate) fn pump(&mut self,runtime:&mut SimRuntime,frame:u64)->Result<(),String>{
        if let Some(receipt)=self.unsent.take() {
            match self.outbox.try_send(receipt) {
                Ok(())=>{}, Err(TrySendError::Full(r))=>self.unsent=Some(r),
                Err(TrySendError::Disconnected(_))=>return Err("joint coordinator disconnected".into()),
            }
            return Ok(());
        }
        if let Some(mut pending)=self.pending.take(){
            if frame<=pending.issued {self.pending=Some(pending);return Ok(());}
            match pending.check {
                Check::None=>{},
                Check::Live(id)=>self.live(runtime,id)?,
                Check::Held(transfer,id)=>held_isolated(runtime,self.owner,transfer.gate,id,transfer.payload)?,
                Check::Gone(id,cell)=>{
                    let sim=&runtime.simulation;
                    if sim.entities().get(id).is_some() || sim.object_is_pending_delete(id)
                        || sim.in_logic_vector(id) || sim.occupancy().contains_entity(cell.x,cell.y,id) {
                        return Err("joint source/constructor not retired after frame".into());
                    }
                }
                Check::Inspect(route)=>{
                    self.active(runtime,route)?;
                    let (actor,core)=runtime.simulation.entities().get_with_core(route.native.local_id).ok_or("inspect actor absent")?;
                    pending.reply=Reply::Observed(LocalCell{x:actor.position.rx(),y:actor.position.ry()},core.health().current());
                }
                Check::Move(route,cell,deadline)=>{
                    self.active(runtime,route)?;
                    if !self.arrived(runtime,route.native.local_id,cell)? {
                        if frame>=deadline {return Err("joint native approach exceeded frame budget".into());}
                        self.pending=Some(pending);return Ok(());
                    }
                }
            }
            self.unsent=Some(Receipt{serial:pending.serial,frame,reply:pending.reply});
            return Ok(());
        }
        // Audit frozen/staged objects while other owners advance. No entity scan.
        match self.state {
            State::Frozen(t)=>held_isolated(runtime,self.owner,t.gate,t.tx.from.local_id,t.payload)?,
            State::Staged(t,id)=>held_isolated(runtime,self.owner,t.gate,id,t.payload)?,
            _=>{},
        }
        match self.inbox.try_recv() {
            Ok(request)=>{
                if request.serial<=self.last_serial {return Err("stale joint request".into());}
                self.last_serial=request.serial;
                self.dispatch(runtime,frame,request)
            }
            Err(TryRecvError::Empty)=>Ok(()),
            Err(TryRecvError::Disconnected)=>Err("joint coordinator disconnected".into()),
        }
    }
}

struct OwnerRun {
    live:LiveRunReport, samples:Vec<crate::FrameSample>, elapsed:Duration,
}

struct Endpoint {
    send:SyncSender<Request>, recv:Receiver<Receipt>,
    client:LocalClient, task:Option<JoinHandle<Result<OwnerRun,String>>>,
    view:battle_view::Reader, economy:crate::economy_view::Reader, last_frame:u64,
}
struct BootData {
    houses:Vec<String>, profile:Option<proxy::HomeProfile>,
    proxy_name:Option<String>, candidates:BTreeMap<usize,Vec<Candidate>>,
}

/// Only in-process capabilities. An interactive shell must run calls on
/// its coordinator thread, not synchronously on a UI/render thread.
#[derive(Clone)]
pub struct Session {proof:Arc<()>}

#[derive(Clone,Copy,Debug)]
pub struct Travel {pub route:Route,pub reached:bool,pub rolled_back:bool}

/// Diagnostic proof that the timed owner path ran its regular publishers.
pub struct BenchmarkAudit {
    pub region:usize, pub economy_captures:u64, pub economy_last_frame:u64,
    pub economy_skips:u64, pub economy_work_us:u128, pub view_captures:u64,
    pub queued:u64, pub rejected:u64,
}

pub struct JointFederation {
    grid:Grid, owners:Vec<Endpoint>, players:Vec<Player>,
    gates:BTreeMap<(usize,usize),GatePair>, directory:Directory,
    session:Option<Arc<()>>, serial:u64, poisoned:bool, seeded:bool,
    view:battle_view::Book,
    started:Instant,
}

fn route_error(e:crate::identity::Error)->String {format!("joint route: {e:?}")}

impl JointFederation {
    /// Start all ordinary runtimes and bind exactly one foreign player
    /// projection per destination, rather than replicate the full roster.
    pub fn launch(loads:Vec<LoadConfig>,config:RunConfig,grid:Grid,match_id:u64)->Result<Self,String>{
        if loads.len()!=grid.count() || grid.count()<2 || !config.paced
            || config.max_frames.is_some() || match_id==0 {
            return Err("joint mode needs >=2 matching regions, paced unbounded owners and nonzero match ID".into());
        }
        Self::launch_inner(loads,config,grid,match_id,false,None)
    }

    /// Bounded, unpaced timing of the actual live owner lane with its
    /// foreign Houses, mailbox pump and periodic telemetry, no migrations.
    /// Uses the same startup and owner driver as the interactive mode.
    pub fn benchmark(loads:Vec<LoadConfig>,config:RunConfig,grid:Grid)->Result<(crate::federation::Report,Vec<BenchmarkAudit>),String>{
        if config.paced || !config.max_frames.is_some_and(|n|n.get()<=1_000_000) {
            return Err("joint benchmark needs unpaced bounded frames".into());
        }
        let mut joint=Self::launch_inner(loads,config,grid,1,true,None)?;
        let seats=joint.players.iter().map(|p|p.seat).collect();
        // No client commands or stop requests; all owners must reach Limit.
        let runs=joint.join_owners()?;
        let elapsed=joint.started.elapsed();
        let audit=runs.iter().enumerate().map(|(region,r)|BenchmarkAudit{
            region,economy_captures:r.live.economy.captures,economy_last_frame:r.live.economy.last.frame,
            economy_skips:r.live.economy.skipped,economy_work_us:r.live.economy.total_work.as_micros(),
            view_captures:r.live.view.captures,queued:r.live.run.final_projection.queued_commands,
            rejected:r.live.run.final_projection.rejected_commands,
        }).collect();
        let regions=runs.into_iter().enumerate().map(|(region,r)|crate::federation::RegionReport{
            region,elapsed:r.elapsed,report:r.live.run,samples:r.samples,cells:None
        }).collect();
        Ok((crate::federation::Report{elapsed,seats,regions,grid:None},audit))
    }

    /// Paced, bounded observation of the same joint owner path. No player
    /// commands, no migrations, no viewer admission on the simulation thread.
    pub fn launch_observer(loads:Vec<LoadConfig>,config:RunConfig,grid:Grid)->Result<Self,String>{
        if !config.paced || !config.max_frames.is_some_and(|n|n.get()<=100_000) {
            return Err("joint observation requires paced 1..100000 frames".into());
        }
        Self::launch_inner(loads,config,grid,1,false,None)
    }

    pub fn launch_native_observer(loads:Vec<LoadConfig>,config:RunConfig,grid:Grid,
        latest:crate::native_view::Latest)->Result<Self,String>{
        if !config.paced || !config.max_frames.is_some_and(|n|n.get()<=100_000) {
            return Err("native client requires paced bounded owners".into());
        }
        Self::launch_inner(loads,config,grid,1,false,Some(latest))
    }

    pub fn subscribe_observer(&mut self)->Result<battle_view::Query,String>{
        self.view.subscribe_scope(self.grid.world(),battle_view::Scope::LiveStored)
    }
    pub fn stopped_regions(&self)->Vec<bool>{
        self.owners.iter().map(|o|o.task.as_ref().is_none_or(|t|t.is_finished())).collect()
    }

    fn launch_inner(loads:Vec<LoadConfig>,config:RunConfig,grid:Grid,match_id:u64,sampled:bool,native_view:Option<crate::native_view::Latest>)->Result<Self,String>{
        if loads.len()!=grid.count() || grid.count()<2 || match_id==0 {
            return Err("invalid joint region count or match ID".into());
        }
        let seats=seat_directory(&loads.iter().map(|l|l.computers).collect::<Vec<_>>());
        let requests=battle_view::RequestSlot::default();
        let mut tasks=Vec::new();
        let mut data=Vec::new();
        let mut profile:Option<proxy::HomeProfile>=None;
        for (region,mut load) in loads.into_iter().enumerate(){
            load.passive_local=false;
            let home_profile=profile.clone();
            let view_requests=requests.clone();
            let native_view = if region==0 {native_view.clone()} else {None};
            let result=prepare_with_ready(region,move || {
                let (mut runtime,map_hash)=crate::engine::load_skirmish_with_hash(&load)?;
                let capture=native_view.map(|latest|crate::native_view::Capture{latest,map_hash,rules_hash:runtime.resources.rules.simulation_config_hash()});
                validate_grid(&runtime,Some(grid),region)?;
                let (boot,house_ids)=inspect_boot(&runtime,region,load.computers)?;
                let strength=runtime.resources.rules.object(PROBE_TYPE).filter(|o|o.category==ObjectCategory::Vehicle && o.strength>0)
                    .ok_or("missing joint vehicle type")?.strength;
                let (native_proxy,source_profile)=if region==0 {
                    (None,Some(proxy::HomeProfile::read(&runtime)?))
                } else {
                    (Some(proxy::NativeProxy::provision(&mut runtime,0,home_profile.ok_or("missing joint home profile")?,true)?),None)
                };
                let owner=if let Some(p)=&native_proxy {p.id} else {runtime.simulation.session().current_house().ok_or("missing joint home")?};
                let proxy_name=native_proxy.as_ref().map(|p|p.name.clone());
                let candidates=(0..grid.count()).filter(|&r|crate::border::strip(grid,region,r).is_some())
                    .map(|peer|(peer,candidates(grid,region,peer,|cell|accepts(&runtime,cell)))).collect();
                let (send,inbox)=mpsc::sync_channel(1);
                let (outbox,recv)=mpsc::sync_channel(1);
                let worker=Worker{region,grid,owner,proxy:native_proxy,strength,state:State::Empty,
                    inbox,outbox,pending:None,unsent:None,last_serial:0};
                let (host,client)=AuthorityHost::new_federated(runtime)?;
                let (publisher,economy)=host.economy_mailbox(region,&house_ids);
                let (view,reader)=battle_view::mailbox(view_requests);
                Ok((move || {
                    let mut samples=Vec::new();
                    if sampled {samples.try_reserve_exact(config.max_frames.ok_or("missing joint sample bound")?.get() as usize).map_err(|e|e.to_string())?;}
                    let start=Instant::now();
                    let (run,economy,view,border)=host.run_with_joint_views(config,region,grid,house_ids,publisher,view,None,Some(worker),sampled.then_some(&mut samples),capture)?;
                    Ok(OwnerRun{live:LiveRunReport{run,economy,view,border},samples,elapsed:start.elapsed()})
                },(send,recv,client,reader,economy,BootData{houses:boot.houses,profile:source_profile,proxy_name,candidates})))
            });
            match result {
                Ok((task,metadata))=>{
                    if region==0 {profile=metadata.5.profile.clone();}
                    tasks.push(task);data.push(metadata);
                }
                Err(e)=>{cancel(tasks);return Err(e);}
            }
        }
        let players:Vec<_>=seats.into_iter().map(|seat|Player{native_house:data[seat.region].5.houses[seat.local_slot].clone(),seat}).collect();
        let proxies=data.iter().enumerate().filter_map(|(region,d)|d.5.proxy_name.clone().map(|native_house|ProxyBinding{region,player:0,native_house})).collect::<Vec<_>>();
        let mut gates=BTreeMap::new();
        for (region,d) in data.iter().enumerate(){
            for (&peer,entries) in &d.5.candidates {
                if let Some(other)=data[peer].5.candidates.get(&region) {
                    if let Some(gate)=pair(grid,entries,other){gates.insert((region,peer),gate);}
                }
            }
        }
        let directory=match HouseBindings::new(grid,&players,&proxies).and_then(|b|Directory::new(b,match_id,1)){
            Ok(d)=>d,Err(e)=>{cancel(tasks);return Err(route_error(e));}
        };
        let mut owners=Vec::new();
        let mut failed=false;
        let started=Instant::now();
        for (task,(send,recv,client,view,economy,_)) in tasks.into_iter().zip(data){
            if task.start.send(()).is_err(){failed=true;}
            owners.push(Endpoint{send,recv,client,task:Some(task.task),view,economy,last_frame:0});
        }
        let mut joint=Self{grid,owners,players,gates,directory,session:None,serial:0,poisoned:false,seeded:false,view:battle_view::Book::new(grid,requests),started};
        if failed {joint.request_stop();let _=joint.shutdown();return Err("joint start failed".into());}
        Ok(joint)
    }

    pub fn players(&self)->&[Player]{&self.players}
    /// Planned gate target for a cardinal neighbor; actual terrain/occupancy
    /// is rechecked by the owner on arrival and staging.
    pub fn entry_target(&self,source:usize,destination:usize)->Option<WorldCell>{
        self.gates.get(&(source,destination)).map(|p|p.destination.world)
    }
    pub fn attach(&mut self)->Result<Session,String>{
        if self.poisoned || self.session.is_some(){return Err("joint player already attached or server failed".into());}
        let proof=Arc::new(());self.session=Some(proof.clone());Ok(Session{proof})
    }
    pub fn detach(&mut self,session:&Session)->Result<(),String>{
        self.authenticate(session)?;self.session=None;Ok(())
    }
    fn authenticate(&self,session:&Session)->Result<(),String>{
        if self.poisoned || !self.session.as_ref().is_some_and(|p|Arc::ptr_eq(p,&session.proof)){return Err("stale joint session or failed server".into());}
        Ok(())
    }
    fn call(&mut self,region:usize,action:Action)->Result<Receipt,String>{
        if self.poisoned {return Err("joint coordinator stopped after uncertain transaction".into());}
        self.serial=self.serial.checked_add(1).ok_or("joint serial exhausted")?;
        let serial=self.serial;
        let result:Result<Receipt,String>=(||{
            if self.owners.iter().any(|o|o.task.as_ref().is_some_and(|t|t.is_finished())) {
                return Err("joint region already ended".into());
            }
            let endpoint=self.owners.get(region).ok_or("unknown joint region")?;
            endpoint.send.try_send(Request{serial,action}).map_err(|e|format!("joint inbox refused: {e}"))?;
            let end=Instant::now()+RPC_WAIT;
            loop {
                if Instant::now()>=end{return Err("joint receipt timeout".into());}
                match endpoint.recv.recv_timeout(Duration::from_millis(20)){
                    Ok(receipt) if receipt.serial==serial && receipt.frame>endpoint.last_frame=>return Ok(receipt),
                    Ok(_)=>return Err("joint mismatched receipt serial".into()),
                    Err(mpsc::RecvTimeoutError::Disconnected)=>return Err("joint owner disconnected".into()),
                    Err(mpsc::RecvTimeoutError::Timeout)=>{
                        if self.owners.iter().any(|o|o.task.as_ref().is_some_and(|t|t.is_finished())) {
                            return Err("joint region ended during operation".into());
                        }
                    }
                }
            }
        })();
        match &result {Ok(receipt)=>self.owners[region].last_frame=receipt.frame,Err(_)=>self.fail()}
        result
    }
    fn fail(&mut self){self.poisoned=true;self.request_stop();}
    fn expect(&mut self,region:usize,action:Action,expected:Reply)->Result<(),String>{
        let r=self.call(region,action)?;
        if r.reply!=expected {self.fail();return Err(format!("joint unexpected receipt: {:?}",r.reply));}
        Ok(())
    }
    /// Explicit fixture creation, not a general spawn cheat exposed to network users.
    pub fn seed_vehicle(&mut self,session:&Session,peer:usize)->Result<Route,String>{
        self.authenticate(session)?;
        if self.seeded{return Err("joint fixture already seeded".into());}
        let pair=*self.gates.get(&(0,peer)).ok_or("no legal joint seam")?;
        let Reply::Seeded(local_id)=self.call(0,Action::Seed(pair.source))?.reply else {self.fail();return Err("joint seed receipt mismatch".into());};
        self.seeded=true;
        let route=match self.directory.register(0,NativeKey{region:0,local_id}){Ok(r)=>r,Err(e)=>{self.fail();return Err(route_error(e));}};
        self.expect(0,Action::Bind(route),Reply::Bound)?;
        Ok(route)
    }
    pub fn route(&self,session:&Session,id:GlobalId,epoch:u64)->Result<Route,String>{
        self.authenticate(session)?;self.directory.route(0,id,epoch).map_err(route_error)
    }
    /// Semantic world target. Local move or one cardinal transfer and
    /// continued movement in destination. Multi-hop is caller-directed.
    pub fn move_to(&mut self,session:&Session,id:GlobalId,epoch:u64,target:WorldCell)->Result<Travel,String>{
        let route=self.route(session,id,epoch)?;
        let (destination,cell)=self.grid.unproject(target).ok_or("joint target is padding/outside grid")?;
        let source=route.native.region;
        if source==destination {
            self.expect(source,Action::Move(route,cell),Reply::Arrived(cell))?;
            return Ok(Travel{route,reached:true,rolled_back:false});
        }
        let gate=*self.gates.get(&(source,destination)).ok_or("joint target has no cardinal gate")?;
        // Move to gate before fencing. No other commands on this synchronous
        // coordinator; each owner independently ticks while it moves.
        self.expect(source,Action::Move(route,gate.source.local),Reply::Arrived(gate.source.local))?;
        let tx=self.directory.begin(0,id,epoch,destination).map_err(route_error)?;
        let result=self.transfer(route,tx,gate,cell);
        if result.is_err(){self.fail();}
        result
    }
    fn transfer(&mut self,route:Route,tx:Transaction,gate:GatePair,cell:LocalCell)->Result<Travel,String>{
        let source=tx.from.region;
        let destination=tx.destination;
        let Reply::Frozen(payload)=self.call(source,Action::Freeze(tx,gate.source))?.reply else {return Err("joint freeze receipt mismatch".into());};
        let staged=self.call(destination,Action::Stage(Transfer{tx,gate:gate.destination,payload}))?.reply;
        let dest=match staged {
            Reply::Staged(local_id)=>NativeKey{region:destination,local_id},
            Reply::Rejected(None)=>return self.rollback(route,tx,None),
            _=>return Err("joint stage receipt mismatch".into()),
        };
        self.directory.staged(tx,dest).map_err(route_error)?;
        self.directory.request_activation(tx).map_err(route_error)?;
        match self.call(destination,Action::Activate(tx))?.reply {
            Reply::Activated(id) if id==dest.local_id=>{},
            Reply::Rejected(Some(id)) if id==dest.local_id=>return self.rollback(route,tx,Some(dest)),
            _=>return Err("joint activation receipt mismatch".into()),
        }
        self.directory.activated(tx,dest).map_err(route_error)?;
        self.expect(source,Action::Retire(tx,dest),Reply::Retired)?;
        self.expect(destination,Action::Finalize(tx,tx.from),Reply::Finalized)?;
        let arrived=self.directory.finalized(tx,dest,tx.from).map_err(route_error)?;
        self.expect(destination,Action::Bind(arrived),Reply::Bound)?;
        self.expect(destination,Action::Move(arrived,cell),Reply::Arrived(cell))?;
        Ok(Travel{route:arrived,reached:true,rolled_back:false})
    }
    fn rollback(&mut self,route:Route,tx:Transaction,discarded:Option<NativeKey>)->Result<Travel,String>{
        self.expect(tx.from.region,Action::Restore(tx),Reply::Restored)?;
        let restored=self.directory.rejected_and_restored(tx,discarded,route.native).map_err(route_error)?;
        self.expect(tx.from.region,Action::Bind(restored),Reply::Bound)?;
        Ok(Travel{route:restored,reached:false,rolled_back:true})
    }
    pub fn inspect(&mut self,session:&Session,id:GlobalId,epoch:u64)->Result<(WorldCell,i32),String>{
        let route=self.route(session,id,epoch)?;
        let receipt=self.call(route.native.region,Action::Inspect(route))?;
        let Reply::Observed(cell,health)=receipt.reply else {self.fail();return Err("joint observation mismatch".into());};
        Ok((self.grid.project(route.native.region,cell).ok_or("joint actor outside lattice")?,health))
    }
    /// Find a currently free native neighbor of the arrival gate. Diagnostic
    /// helper only; ordinary gameplay callers supply semantic world targets.
    pub fn continuation_target(&mut self,session:&Session,id:GlobalId,epoch:u64,previous:usize)->Result<WorldCell,String>{
        let route=self.route(session,id,epoch)?;
        let gate=self.gates.get(&(previous,route.native.region)).ok_or("missing entry gate")?.destination;
        let Reply::Suggested(cell)=self.call(route.native.region,Action::Suggest(route,gate))?.reply else {
            self.fail();return Err("joint continuation receipt mismatch".into());
        };
        self.grid.project(route.native.region,cell).ok_or("joint continuation outside lattice".into())
    }
    pub fn subscribe_viewport(&mut self,rect:crate::topology::Viewport)->Result<battle_view::Query,String>{self.view.subscribe_scope(rect,battle_view::Scope::Indexed)}
    pub fn operator_view(&mut self)->Option<battle_view::Snapshot>{
        for (region,owner) in self.owners.iter().enumerate(){
            if let Some(sample)=owner.view.latest(){self.view.insert(region,sample);}
        }
        self.view.snapshot()
    }
    pub fn projections(&self)->Vec<Option<crate::Projection>> {self.owners.iter().map(|o|o.client.latest()).collect()}
    pub fn home_wallet(&self,session:&Session)->Result<Option<crate::economy_view::Wallet>,String>{
        self.authenticate(session)?;
        Ok(self.owners[0].economy.latest().and_then(|s|s.wallets.first().copied().flatten()))
    }
    pub fn request_stop(&self){for owner in &self.owners{owner.client.request_stop();}}
    pub fn shutdown(&mut self)->Result<Vec<LiveRunReport>,String>{
        self.request_stop();self.poisoned=true;
        Ok(self.join_owners()?.into_iter().map(|r|r.live).collect())
    }
    fn join_owners(&mut self)->Result<Vec<OwnerRun>,String>{
        let results:Vec<_>=self.owners.iter_mut().filter_map(|o|o.task.take()).map(finish).collect();
        results.into_iter().collect()
    }
}
impl Drop for JointFederation {
    fn drop(&mut self){let _=self.shutdown();}
}
