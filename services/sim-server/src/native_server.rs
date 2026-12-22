// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12M standalone, durable single-writer native authority runtime.
//! No player-save bypass, independent-world resurrection, or socket protocol.
//! Recovery starts with a fresh real tick-zero authority, then replays only
//! durable Commit records and compares actual native evidence before exposing
//! anything. Durable reservations for uncommitted frames remain pending.

use std::{collections::{BTreeMap,BTreeSet,VecDeque},path::Path};
use serde::{Deserialize,Serialize};
use vera20k_core::{sim::{command::{Command,CommandEnvelope},intern::InternedId,world::StableIdLane},
    util::sha256::{Sha256,sha256_bytes}};
use crate::{LoadConfig,engine,session,world_ownership::WorldOwnership,
    native_lifecycle::{NativeLifecycleAuthority,LifecyclePublication},
    native_server_journal::{Journal,encode}};

const MAX_BATCH:usize=128;
const MAX_PENDING:usize=4096;
const MAX_RECEIPTS:usize=4096;

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
pub struct StartupIdentity {
    /// Same-binary recovery policy. The standalone binary hashes itself.
    /// Embedders must supply a stable build/artifact identity.
    pub build:[u8;32],
    pub map_hash:u64,
    pub seed:u32,
    pub computers:u16,
    pub mode_id:i32,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)]
pub struct ServerConfig {
    pub tick_ms:u32,
    /// Conservative native allocation budget, not a universal bound.
    pub numeric_demand:u32,
    pub regional:bool,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)]
pub enum ServerMode { Running,Paused,Stopped,Faulted }

#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize,PartialOrd,Ord)]
pub struct CommandKey {
    pub owner:u32,
    pub sequence:u64,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)]
pub struct CommandTicket {
    pub key:CommandKey,
    pub frame:u64,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)]
pub enum CommandStatus {
    Reserved,
    /// The reserved frame committed durably; NOT a gameplay success or even
    /// proof that the native receiver admitted this individual order.
    FrameCommitted,
    Cancelled,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize)]
pub struct CommandReceipt {
    pub ticket:CommandTicket,
    pub status:CommandStatus,
}

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
struct Order {
    ticket:CommandTicket,
    command:Command,
}
impl Order {
    fn envelope(&self)->CommandEnvelope{
        CommandEnvelope::new(InternedId::from_index(self.ticket.key.owner),self.ticket.frame,self.command.clone())
    }
}

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
struct Boundary {
    tick:u64,
    binary_frame:u32,
    state_hash:u64,
    next_ordinal:u64,
    session:u64,
    grant_sequence:u64,
    grant_start:u32,
    grant_end:u32,
    consumed:u32,
    high_water:u32,
    dummy:[u64;8],
    map_globals_revision:u64,
    global_evidence:[u8;32],
    identity_evidence:[u8;32],
}

fn hash_record<T:Serialize+?Sized>(item:&T)->Result<[u8;32],String>{
    Ok(sha256_bytes(&encode(item)?))
}
fn hash_bytes(hash:&mut Sha256,bytes:&[u8]){
    hash.update(&(bytes.len() as u64).to_le_bytes());hash.update(bytes);
}

impl Boundary {
    fn read(authority:&NativeLifecycleAuthority)->Result<Self,String>{
        let s=authority.snapshot();
        let g=authority.global_snapshot();
        let high_water=authority.durable_numeric_high_water();
        if authority.poisoned() || s.tick!=authority.map().frontier() || s.tick!=g.tick
            || s.numeric.grant.session!=g.session_id || s.lane.count()!=1 ||
            s.lane.owner()!=0 || g.creation_lanes!=1 || !authority.parked_snapshots().is_empty(){
            return Err("durable server requires healthy single creation-lane authority".into());
        }
        // The native state_hash omits the interner and does not by itself
        // certify every RNG stream / native queue. Bind these already captured
        // actual global records as well, without hashing the whole map again.
        let mut h=Sha256::new();
        hash_bytes(&mut h,&encode(&g.dictionary)?);
        for record in [&g.house_array_record,&g.alliance_record,&g.power_record,&g.session_record,
            &g.production_record,&g.team_record,&g.do_list_record,&g.local_commands_record]{
            hash_bytes(&mut h,record);
        }
        hash_bytes(&mut h,&encode(&g.pending_commands)?);
        for rng in [&g.rng.scenario,&g.rng.main,&g.rng.mapgen]{
            h.update(&[rng.disabled]);h.update(&rng.index_a.to_le_bytes());h.update(&rng.index_b.to_le_bytes());
            for &word in &rng.words{h.update(&word.to_le_bytes());}
        }
        h.update(&g.alliance_writes.to_le_bytes());
        h.update(&[u8::from(g.team_driver_attached)]);
        h.update(&(g.active_teams as u64).to_le_bytes());
        Ok(Self{tick:s.tick,binary_frame:g.binary_frame,state_hash:s.state_hash,next_ordinal:s.next_ordinal,
            session:g.session_id,grant_sequence:s.numeric.grant.sequence,grant_start:s.numeric.grant.start,
            grant_end:s.numeric.grant.end,consumed:s.numeric.consumed_through,high_water,dummy:s.shared_dummy,
            map_globals_revision:authority.map().globals_revision(),global_evidence:h.finalize(),
            identity_evidence:hash_record(&(&s.registry,&s.numeric_objects))?})
    }
}

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
struct Manifest {
    source:StartupIdentity,
    config:ServerConfig,
    rules_hash:u64,
    rules_inputs_hash:u64,
    region_rects:Vec<[i32;4]>,
    halo:u16,
    seat_owners:Vec<u32>,
    initial:Boundary,
}
impl Manifest {
    fn read(authority:&NativeLifecycleAuthority,source:StartupIdentity,config:ServerConfig)->Result<Self,String>{
        let initial=Boundary::read(authority)?;
        let (rules_hash,rules_inputs_hash,regional_available)=authority.durable_runtime_inputs();
        if initial.tick!=0 || initial.session==0 || config.tick_ms==0 || config.numeric_demand==0
            || (config.regional && !regional_available){
            return Err("durable server requires valid tick-zero bootstrap and frame budget".into());
        }
        let map=authority.map();
        let region_rects=(0..map.layout().count()).map(|owner|{
            let rect=map.layout().tile(owner).expect("canonical region owner");[rect.x0,rect.y0,rect.x1,rect.y1]
        }).collect();
        let seat_owners=authority.global_snapshot().houses.iter()
            .filter(|h|h.human&&!h.passive&&!h.bot_seat)
            .map(|h|h.owner.index()).collect();
        Ok(Self{source,config,rules_hash,rules_inputs_hash,region_rects,halo:map.halo_width(),seat_owners,initial})
    }
}

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
pub(crate) struct Commit {
    after:Boundary,
    order_keys:Vec<CommandKey>,
    native_admitted_count:u64,
    native_admissions:[u8;32],
    map_receipt:[u8;32],
}
impl Commit {
    fn read(authority:&NativeLifecycleAuthority,orders:&[Order],publication:&LifecyclePublication)
        ->Result<Self,String>
    {
        let after=Boundary::read(authority)?;
        if publication.tick!=after.tick || publication.global.snapshot.tick!=after.tick {
            return Err("native publication and durable frontier differ".into());
        }
        // Record actual changed Cell revisions/subscriber counts, in native
        // publication order. The map itself is rebuilt, not restored from this digest.
        let cells:Vec<_>=publication.map.cells.iter().map(|r|
            (r.owner,r.index as u64,r.previous_revision,r.revision,r.halo_writes as u64)).collect();
        Ok(Self{after,order_keys:orders.iter().map(|order|order.ticket.key).collect(),
            native_admitted_count:publication.admitted_commands.len() as u64,
            native_admissions:hash_record(&publication.admitted_commands)?,
            map_receipt:hash_record(&(publication.map.globals_changed,cells))?})
    }
}

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
struct End {
    frontier:u64,
    native_terminal_hash:u64,
    score_finalized:bool,
    order_keys:Vec<CommandKey>,
}
impl End {
    fn read(authority:&NativeLifecycleAuthority,orders:&[Order])->Option<Self>{
        let ending=authority.uncommitted_end()?;
        Some(Self{frontier:ending.tick,native_terminal_hash:ending.state_hash,
            score_finalized:ending.score_finalized,order_keys:orders.iter().map(|o|o.ticket.key).collect()})
    }
}

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
enum Record {
    Start(Manifest),
    Reserve(Order),
    Cancel(CommandKey),
    Commit(Commit),
    End(End),
    Mode(ServerMode),
    Fault{frontier:u64,reason:String},
}

struct Book {
    seats:BTreeSet<u32>,
    last:BTreeMap<u32,u64>,
    pending:BTreeMap<u64,Vec<Order>>,
    recent:BTreeMap<CommandKey,(Order,CommandStatus)>,
    finished:VecDeque<CommandKey>,
    mode:ServerMode,
    committed:u64,
}
impl Book {
    fn new(manifest:&Manifest)->Self{
        Self{seats:manifest.seat_owners.iter().copied().collect(),last:BTreeMap::new(),
            pending:BTreeMap::new(),recent:BTreeMap::new(),finished:VecDeque::new(),
            mode:ServerMode::Running,committed:0}
    }
    fn receipt(&self,key:CommandKey)->Option<CommandReceipt>{
        let (order,status)=self.recent.get(&key)?;
        Some(CommandReceipt{ticket:order.ticket,status:*status})
    }
    fn check_reserve(&self,order:&Order)->Result<(),String>{
        let key=order.ticket.key;
        if self.mode!=ServerMode::Running || !self.seats.contains(&key.owner){
            return Err("native server seat or mode cannot reserve orders".into());
        }
        if self.last.get(&key.owner).copied().unwrap_or(0).checked_add(1)!=Some(key.sequence){
            return Err("duplicate, expired or out-of-order seat sequence".into());
        }
        if self.committed.checked_add(2)!=Some(order.ticket.frame){
            return Err("native server requires the C+2 reservation fence".into());
        }
        if self.pending.values().map(Vec::len).sum::<usize>()>=MAX_PENDING
            || self.pending.get(&order.ticket.frame).is_some_and(|batch|batch.len()>=MAX_BATCH){
            return Err("native server command backlog or frame full".into());
        }
        Ok(())
    }
    fn reserve(&mut self,order:Order){
        let key=order.ticket.key;
        self.last.insert(key.owner,key.sequence);
        self.pending.entry(order.ticket.frame).or_default().push(order.clone());
        self.recent.insert(key,(order,CommandStatus::Reserved));
    }
    fn check_cancel(&self,key:CommandKey)->Result<u64,String>{
        if !matches!(self.mode,ServerMode::Running|ServerMode::Paused){
            return Err("native server is terminal".into());
        }
        let receipt=self.receipt(key).filter(|r|r.status==CommandStatus::Reserved)
            .ok_or("command is not a retained pending reservation")?;
        if !self.pending.get(&receipt.ticket.frame).is_some_and(|orders|
            orders.iter().any(|order|order.ticket.key==key)){
            return Err("native server command index mismatch".into());
        }
        Ok(receipt.ticket.frame)
    }
    fn finish_order(&mut self,key:CommandKey,status:CommandStatus){
        self.recent.get_mut(&key).expect("reserved order retained").1=status;
        self.finished.push_back(key);
        while self.finished.len()>MAX_RECEIPTS{
            let old=self.finished.pop_front().expect("finished receipt");
            self.recent.remove(&old);
        }
    }
    fn cancel(&mut self,key:CommandKey,frame:u64){
        let batch=self.pending.get_mut(&frame).expect("validated cancellation");
        batch.retain(|order|order.ticket.key!=key);
        if batch.is_empty(){self.pending.remove(&frame);}
        self.finish_order(key,CommandStatus::Cancelled);
    }
    fn next_orders(&self)->Result<Vec<Order>,String>{
        if self.mode!=ServerMode::Running{return Err("native server is not running".into());}
        let next=self.committed.checked_add(1).ok_or("native server tick exhausted")?;
        if self.pending.keys().next().is_some_and(|&frame|frame<next){
            return Err("stale server reservation".into());
        }
        Ok(self.pending.get(&next).cloned().unwrap_or_default())
    }
    fn commit(&mut self,record:&Commit){
        for order in self.pending.remove(&record.after.tick).unwrap_or_default(){
            self.finish_order(order.ticket.key,CommandStatus::FrameCommitted);
        }
        self.committed=record.after.tick;
    }
    fn check_mode(&self,mode:ServerMode)->Result<(),String>{
        if !matches!((self.mode,mode),(ServerMode::Running,ServerMode::Paused|ServerMode::Stopped)
            |(ServerMode::Paused,ServerMode::Running|ServerMode::Stopped)){
            return Err("invalid native server lifecycle transition".into());
        }
        Ok(())
    }
    fn set_mode(&mut self,mode:ServerMode){
        self.mode=mode;
        if matches!(mode,ServerMode::Stopped|ServerMode::Faulted){
            for order in std::mem::take(&mut self.pending).into_values().flatten(){
                self.finish_order(order.ticket.key,CommandStatus::Cancelled);
            }
        }
    }
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct ServerView {
    pub session:u64,
    pub committed:u64,
    pub state_hash:u64,
    pub mode:ServerMode,
    pub pending:usize,
    /// The live writer had an ambiguous failure and may not continue.
    /// Recover the journal against a new authority to resolve the prefix.
    pub uncertain:bool,
    pub match_ended:bool,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct RecoveryReport {
    pub replayed_frames:u64,
    pub truncated_incomplete_tail:bool,
}

#[derive(Debug)]
pub struct DurableFrame {
    pub(crate) record:Commit,
    pub view:ServerView,
    pub committed_orders:Vec<CommandReceipt>,
    pub native:LifecyclePublication,
}

#[derive(Debug)]
pub enum AdvanceResult {
    Committed(DurableFrame),
    /// Native terminal attempt did not commit a new tick. Its separate
    /// durable End receipt prevents any further native advancement.
    MatchEnded(ServerView),
}

/// Sole owner; neither a mutable Simulation nor speculative native projection
/// escapes. All management calls are serialized by the caller taking &mut self.
/// No network identity is authenticated here: seats are trusted local handles.
pub struct NativeServer {
    authority:NativeLifecycleAuthority,
    manifest:Manifest,
    book:Book,
    last:Boundary,
    journal:Journal,
    uncertain:bool,
    ending:Option<End>,
}

impl NativeServer {
    pub fn create(path:&Path,authority:NativeLifecycleAuthority,source:StartupIdentity,config:ServerConfig)
        ->Result<Self,String>
    {
        let manifest=Manifest::read(&authority,source,config)?;
        let mut journal=Journal::create(path)?;
        journal.append(&Record::Start(manifest.clone()))?;
        Ok(Self{authority,book:Book::new(&manifest),last:manifest.initial.clone(),manifest,journal,uncertain:false,ending:None})
    }

    /// Fresh tick-zero bootstrap supplied by the original loader. Replay one
    /// fully committed frame per record; do not execute a pending reservation
    /// until the caller advances this reconstructed owner after recovery.
    pub fn recover(path:&Path,authority:NativeLifecycleAuthority,source:StartupIdentity,config:ServerConfig)
        ->Result<(Self,RecoveryReport),String>
    {
        let actual=Manifest::read(&authority,source,config)?;
        let mut journal=Journal::open(path)?;
        let Some(Record::Start(manifest))=journal.read_next::<Record>()? else{
            return Err("missing durable authority startup record".into());
        };
        if manifest!=actual{return Err("authority startup manifest mismatch; no journal rewrite".into());}
        let mut server=Self{authority,book:Book::new(&manifest),last:manifest.initial.clone(),
            manifest,journal,uncertain:false,ending:None};
        while let Some(record)=server.journal.read_next::<Record>()?{
            match record{
                Record::Start(_)=>return Err("duplicate authority startup record".into()),
                Record::Reserve(order)=>{
                    server.check_reserve(&order)?;
                    server.book.reserve(order);
                }
                Record::Cancel(key)=>{
                    let frame=server.book.check_cancel(key)?;
                    server.book.cancel(key,frame);
                }
                Record::Commit(expected)=>{
                    let orders=server.book.next_orders()?;
                    if server.book.committed.checked_add(1)!=Some(expected.after.tick)
                        || orders.iter().map(|o|o.ticket.key).ne(expected.order_keys.iter().copied()){
                        return Err("durable commit reservation/frontier mismatch".into());
                    }
                    let (actual,_)=server.execute(&orders)?;
                    if actual!=expected{
                        return Err(format!("native recovery divergence at tick {}: no journal rewrite",expected.after.tick));
                    }
                    server.book.commit(&actual);server.last=actual.after;
                }
                Record::End(expected)=>{
                    let orders=server.book.next_orders()?;
                    if expected.frontier!=server.last.tick
                        || orders.iter().map(|o|o.ticket.key).ne(expected.order_keys.iter().copied()){
                        return Err("durable terminal reservation/frontier mismatch".into());
                    }
                    // Verify the separately persisted native terminal attempt
                    // in the fresh replay owner; never publish a phantom tick.
                    if server.execute(&orders).is_ok() || End::read(&server.authority,&orders).as_ref()!=Some(&expected){
                        return Err("native recovery terminal receipt diverged".into());
                    }
                    server.book.set_mode(ServerMode::Stopped);server.ending=Some(expected);
                }
                Record::Mode(mode)=>{
                    server.book.check_mode(mode)?;
                    server.book.set_mode(mode);
                }
                Record::Fault{frontier,reason}=>{
                    if server.book.mode!=ServerMode::Running || frontier!=server.last.tick || reason.is_empty(){
                        return Err("invalid authority fault record".into());
                    }
                    server.book.set_mode(ServerMode::Faulted);
                }
            }
        }
        let repaired=server.journal.finish_recovery()?;
        let report=RecoveryReport{replayed_frames:server.last.tick,truncated_incomplete_tail:repaired};
        Ok((server,report))
    }

    pub fn view(&self)->ServerView{
        ServerView{session:self.last.session,committed:self.last.tick,state_hash:self.last.state_hash,
            mode:if self.uncertain{ServerMode::Faulted}else{self.book.mode},
            pending:self.book.pending.values().map(Vec::len).sum(),uncertain:self.uncertain,match_ended:self.ending.is_some()}
    }
    /// Split out stable input identity from the execution mode and runtime
    /// sampling options so ordinary and regional native paths can be
    /// compared without discarding any relevant startup input.
    pub(crate) fn acceptance_identity(&self)->serde_json::Value{
        use serde_json::json;
        json!({"source":&self.manifest.source,"tick_ms":self.manifest.config.tick_ms,
            "numeric_demand":self.manifest.config.numeric_demand,
            "rules_hash":self.manifest.rules_hash,"rules_inputs_hash":self.manifest.rules_inputs_hash,
            "region_rects":&self.manifest.region_rects,"halo":self.manifest.halo,
            "seat_owners":&self.manifest.seat_owners,"initial":&self.manifest.initial})
    }
    pub(crate) fn acceptance_boundary(&self)->Result<serde_json::Value,String>{
        self.healthy()?;
        use serde_json::json;
        // Management evidence excludes Running/Paused: a planned restart
        // may pause/resume without mutating any queued command or sequence.
        // Preserve actual pending payloads and all retained receipt states.
        let recent:Vec<_>=self.book.recent.iter().collect();
        let digest=hash_record(&(&self.book.last,&self.book.pending,recent,&self.book.finished))?;
        Ok(json!({"native":&self.last,"book":digest,"pending":self.view().pending}))
    }
    pub(crate) fn acceptance_authority(&self)->Result<&NativeLifecycleAuthority,String>{
        self.healthy()?;
        if self.authority.poisoned(){return Err("no committed native diagnostics after terminal attempt".into());}
        Ok(&self.authority)
    }
    pub(crate) fn acceptance_terminal(&self)->serde_json::Value{
        serde_json::json!(&self.ending)
    }

    pub fn seats(&self)->&[u32]{&self.manifest.seat_owners}
    pub fn last_sequence(&self,owner:u32)->Option<u64>{
        (!self.uncertain&&self.book.seats.contains(&owner)).then(||self.book.last.get(&owner).copied().unwrap_or(0))
    }
    pub fn receipt(&self,key:CommandKey)->Option<CommandReceipt>{if self.uncertain{None}else{self.book.receipt(key)}}

    /// Trusted authority inspection only. Do not expose an unverified
    /// in-memory frame or present these IDs as a remote player's fog view.
    pub fn seat_actor_ids(&self)->Result<Vec<(u32,u64)>,String>{
        self.healthy()?;
        if self.authority.poisoned(){return Err("uncommitted native world not inspectable".into());}
        Ok(self.authority.snapshot().entities.values().filter(|e|
            self.book.seats.contains(&e.owner.index())&&e.alive&&e.live&&!e.limbo&&!e.pending_delete)
            .map(|e|(e.owner.index(),e.id)).collect())
    }
    pub fn type_id(&self,name:&str)->Result<Option<u32>,String>{
        self.healthy()?;
        if self.authority.poisoned(){return Err("uncommitted native world not inspectable".into());}
        Ok(self.authority.global_snapshot().dictionary.iter().position(|n|n.eq_ignore_ascii_case(name))
            .and_then(|index|u32::try_from(index).ok()))
    }

    fn healthy(&self)->Result<(),String>{
        if self.uncertain{return Err("authority writer has an uncertain frame; recover instead".into());}
        Ok(())
    }
    fn check_reserve(&self,order:&Order)->Result<(),String>{
        self.book.check_reserve(order)?;
        let owner=InternedId::from_index(order.ticket.key.owner);
        if !self.authority.global_snapshot().houses.iter().any(|h|
            h.owner==owner&&h.human&&!h.passive&&!h.bot_seat&&!h.defeated&&!h.lost){
            return Err("local seat is no longer active".into());
        }
        self.authority.validate_server_order(&order.envelope(),self.manifest.config.tick_ms,
            self.manifest.config.numeric_demand)
    }
    fn append(&mut self,record:&Record)->Result<(),String>{
        self.uncertain=true;
        self.journal.append(record)
        // The caller clears uncertain only after its in-memory Book update.

    }

    /// Idempotent retry while receipt is retained. Reusing a consumed seat
    /// sequence with different payload is rejected; old sequences never
    /// become available again, even after bounded receipt eviction.
    pub fn submit(&mut self,owner:u32,sequence:u64,command:Command)->Result<CommandReceipt,String>{
        self.healthy()?;
        let key=CommandKey{owner,sequence};
        if let Some((old,status))=self.book.recent.get(&key){
            if old.command!=command{return Err("seat sequence already has another payload".into());}
            return Ok(CommandReceipt{ticket:old.ticket,status:*status});
        }
        let frame=self.last.tick.checked_add(2).ok_or("no future command frame")?;
        let order=Order{ticket:CommandTicket{key,frame},command};
        self.check_reserve(&order)?;
        self.append(&Record::Reserve(order.clone()))?;
        let receipt=CommandReceipt{ticket:order.ticket,status:CommandStatus::Reserved};
        self.book.reserve(order);
        self.uncertain=false;
        Ok(receipt)
    }

    pub fn cancel(&mut self,key:CommandKey)->Result<CommandReceipt,String>{
        self.healthy()?;
        if let Some(receipt)=self.book.receipt(key){
            if receipt.status==CommandStatus::Cancelled{return Ok(receipt);}
        }
        let frame=self.book.check_cancel(key)?;
        self.append(&Record::Cancel(key))?;
        self.book.cancel(key,frame);
        self.uncertain=false;
        Ok(CommandReceipt{ticket:CommandTicket{key,frame},status:CommandStatus::Cancelled})
    }

    fn change_mode(&mut self,mode:ServerMode)->Result<(),String>{
        self.healthy()?;
        if self.book.mode==mode{return Ok(());}
        self.book.check_mode(mode)?;
        self.append(&Record::Mode(mode))?;
        self.book.set_mode(mode);
        self.uncertain=false;
        Ok(())
    }
    pub fn pause(&mut self)->Result<(),String>{self.change_mode(ServerMode::Paused)}
    pub fn resume(&mut self)->Result<(),String>{self.change_mode(ServerMode::Running)}
    /// Permanently stop this session, cancelling pending reservations. A
    /// resumable planned restart should use pause, not shutdown.
    pub fn shutdown(&mut self)->Result<(),String>{self.change_mode(ServerMode::Stopped)}

    fn execute(&mut self,orders:&[Order])->Result<(Commit,LifecyclePublication),String>{
        let config=self.manifest.config;
        let commands:Vec<_>=orders.iter().map(Order::envelope).collect();
        let publication=if config.regional{
            self.authority.advance_regional(&commands,config.tick_ms,config.numeric_demand)?
        }else{self.authority.advance(&commands,config.tick_ms,config.numeric_demand)?};
        let record=Commit::read(&self.authority,orders,&publication)?;
        if self.last.tick.checked_add(1)!=Some(record.after.tick){
            return Err("native server advanced outside its durable frontier".into());
        }
        Ok((record,publication))
    }

    pub fn advance(&mut self)->Result<AdvanceResult,String>{
        self.healthy()?;
        let orders=self.book.next_orders()?;
        self.journal.reserve_frame()?;
        // Panic or I/O error after the native turn started is terminal for
        // this in-memory writer. No success/projection before sync_all.
        self.uncertain=true;
        let (record,publication)=match self.execute(&orders){
            Ok(result)=>result,
            Err(reason)=>{
                if let Some(end)=End::read(&self.authority,&orders){
                    if end.frontier!=self.last.tick{return Err("native terminal frontier mismatch".into());}
                    self.journal.append(&Record::End(end.clone()))?;
                    self.book.set_mode(ServerMode::Stopped);self.ending=Some(end);
                    self.uncertain=false;
                    return Ok(AdvanceResult::MatchEnded(self.view()));
                }
                let detail:String=if reason.is_empty(){"native turn failed".into()}else{reason.chars().take(512).collect()};
                if self.journal.append(&Record::Fault{frontier:self.last.tick,reason:detail}).is_ok(){
                    self.book.set_mode(ServerMode::Faulted);self.uncertain=false;
                }
                return Err(format!("native server frame failed: {reason}"));
            }
        };
        self.journal.append(&Record::Commit(record.clone()))?;
        self.book.commit(&record);self.last=record.after.clone();
        self.uncertain=false;
        let committed_orders=orders.iter().map(|o|CommandReceipt{ticket:o.ticket,status:CommandStatus::FrameCommitted}).collect();
        Ok(AdvanceResult::Committed(DurableFrame{record,view:self.view(),committed_orders,native:publication}))
    }
}

/// The existing stock bootstrap loader, actual creation lane 0/1, actual
/// canonical map and NumericAuthority, without the experimental proxy world.
/// Both new and recovered sessions use exactly this entry point.
pub fn load_native_server(config:&LoadConfig,mode_id:i32,session_id:u64,
    cols:u16,rows:u16,halo:u16,build:[u8;32])
    ->Result<(NativeLifecycleAuthority,StartupIdentity),String>
{
    if session_id==0{return Err("native server session ID must be nonzero".into());}
    let mode=session::validate_stock_config(config,mode_id)?;
    let lane=StableIdLane::new(0,1).ok_or("invalid native creation lane")?;
    let (mut runtime,map_hash,header)=engine::load_bootstrap_mode(config,mode.clone(),lane)?;
    session::validate_stock_runtime(config,&runtime,&mode)?;
    let layout=WorldOwnership::from_map(&header,cols,rows)?;
    let boot=runtime.simulation.federation_seal_numeric_bootstrap(session_id)?;
    let resources=std::sync::Arc::try_unwrap(runtime.resources).map_err(|_|"native resource owner is shared")?;
    let authority=NativeLifecycleAuthority::bootstrap(runtime.simulation,resources.rules,boot,layout,halo)?;
    let source=StartupIdentity{build,map_hash,seed:config.seed,
        computers:u16::try_from(config.computers).map_err(|_|"native seat count overflow")?,mode_id};
    Ok((authority,source))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{native_lifecycle::tests::{regional_single,terminal_single},native_server_journal::tests::TempDir};
    use std::io::Write as _;

    fn source()->StartupIdentity{StartupIdentity{build:[7;32],map_hash:19,seed:17,computers:3,mode_id:1}}
    fn config()->ServerConfig{ServerConfig{tick_ms:33,numeric_demand:512,regional:true}}
    fn create(path:&Path)->(NativeServer,[InternedId;4],u64,u64){
        let (authority,owners,left,right)=regional_single();
        (NativeServer::create(path,authority,source(),config()).unwrap(),owners,left,right)
    }
    fn recover(path:&Path)->(NativeServer,RecoveryReport){
        NativeServer::recover(path,regional_single().0,source(),config()).unwrap()
    }
    fn step(server:&mut NativeServer)->DurableFrame{
        match server.advance().unwrap(){
            AdvanceResult::Committed(frame)=>frame,
            AdvanceResult::MatchEnded(_)=>panic!("fixture unexpectedly ended"),
        }
    }
    fn move_to(actor:u64,x:u16)->Command{Command::Move{entity_id:actor,target_rx:x,target_ry:8}}

    #[test]
    fn native_server_restart_retains_exact_native_commit_and_pending_reservations(){
        let tmp=TempDir::new();
        let path=tmp.0.join("restart");let uninterrupted=tmp.0.join("uninterrupted");
        let (mut server,owners,left,right)=create(&path);
        let seat=owners[0].index();let other=owners[1].index();
        let order=move_to(left,18);
        let first=server.submit(seat,1,order.clone()).unwrap();
        assert_eq!(first.ticket.frame,2);
        assert_eq!(server.submit(seat,1,order.clone()).unwrap(),first);
        assert!(server.submit(seat,1,move_to(left,17)).is_err());
        assert!(server.submit(seat,3,order.clone()).is_err());
        assert!(server.submit(owners[2].index(),1,move_to(right,14)).is_err());
        assert!(server.submit(seat,2,Command::QueueProduction{type_id:InternedId::from_index(u32::MAX)}).is_err());
        let second=server.submit(other,1,move_to(right,14)).unwrap();
        assert_eq!(server.cancel(second.ticket.key).unwrap().status,CommandStatus::Cancelled);
        assert_eq!(server.cancel(second.ticket.key).unwrap().status,CommandStatus::Cancelled);
        assert_eq!(server.view().pending,1);
        let first_frame=step(&mut server);
        assert!(first_frame.committed_orders.is_empty());
        assert_eq!(first_frame.native.tick,1);
        let at_one=server.view();
        server.pause().unwrap();
        assert!(server.advance().is_err());
        assert!(server.submit(seat,2,order.clone()).is_err());
        drop(server);

        let (mut server,report)=recover(&path);
        assert_eq!(report.replayed_frames,1);
        assert!(!report.truncated_incomplete_tail);
        assert_eq!(server.view().state_hash,at_one.state_hash);
        assert_eq!(server.view().mode,ServerMode::Paused);
        assert_eq!(server.view().pending,1);
        assert_eq!(server.receipt(first.ticket.key),Some(first));
        assert_eq!(server.receipt(second.ticket.key).unwrap().status,CommandStatus::Cancelled);
        server.resume().unwrap();
        let at_two=step(&mut server);
        assert_eq!(at_two.committed_orders,vec![CommandReceipt{ticket:first.ticket,status:CommandStatus::FrameCommitted}]);
        assert_eq!(server.submit(seat,1,order.clone()).unwrap().status,CommandStatus::FrameCommitted);
        let third=server.submit(seat,2,move_to(left,21)).unwrap();
        assert_eq!(third.ticket.frame,4);
        for _ in 0..6{step(&mut server);}
        let final_view=server.view();
        let final_proof=server.last.clone();
        assert_eq!(server.receipt(third.ticket.key).unwrap().status,CommandStatus::FrameCommitted);
        drop(server);

        let (mut control,reference,reference_left,reference_right)=create(&uninterrupted);
        assert_eq!((owners,left,right),(reference,reference_left,reference_right));
        control.submit(seat,1,order).unwrap();
        let cancelled=control.submit(other,1,move_to(right,14)).unwrap();
        control.cancel(cancelled.ticket.key).unwrap();
        step(&mut control);step(&mut control);
        control.submit(seat,2,move_to(left,21)).unwrap();
        for _ in 0..6{step(&mut control);}
        assert_eq!(control.view(),final_view);
        assert_eq!(control.last,final_proof);
    }

    #[test]
    fn native_server_ambiguous_torn_or_complete_commit_recovers_without_double_dispatch(){
        for (bytes,complete) in [(5,false),(usize::MAX,true)]{
            let tmp=TempDir::new();let path=tmp.0.join("session");
            let (mut server,owners,left,_)=create(&path);let owner=owners[0].index();
            let receipt=server.submit(owner,1,move_to(left,18)).unwrap();
            step(&mut server);
            server.journal.inject_write_failure(bytes);
            assert!(server.advance().is_err());
            assert!(server.view().uncertain);
            assert_eq!(server.view().committed,1);
            assert!(server.receipt(receipt.ticket.key).is_none());
            assert!(server.advance().is_err());
            drop(server);
            let (mut recovered,report)=recover(&path);
            assert_eq!(report.truncated_incomplete_tail,!complete);
            assert_eq!(report.replayed_frames,if complete{2}else{1});
            if !complete{
                assert_eq!(recovered.receipt(receipt.ticket.key).unwrap().status,CommandStatus::Reserved);
                assert_eq!(step(&mut recovered).committed_orders.len(),1);
            }
            assert_eq!(recovered.receipt(receipt.ticket.key).unwrap().status,CommandStatus::FrameCommitted);
            assert_eq!(recovered.view().committed,2);
            assert_eq!(recovered.submit(owner,1,move_to(left,18)).unwrap().status,CommandStatus::FrameCommitted);
            assert!(step(&mut recovered).committed_orders.is_empty());
        }
    }

    #[test]
    fn native_server_recovery_divergence_does_not_rewrite_even_a_torn_tail(){
        let tmp=TempDir::new();let path=tmp.0.join("valid");let forged=tmp.0.join("forged");
        let (mut server,_,_,_)=create(&path);step(&mut server);drop(server);
        let mut good=Journal::open(&path).unwrap();
        let mut bad=Journal::create(&forged).unwrap();
        let mut changed=false;
        while let Some(mut record)=good.read_next::<Record>().unwrap(){
            if let Record::Commit(ref mut commit)=record{commit.after.state_hash^=1;changed=true;}
            bad.append(&record).unwrap();
        }
        assert!(changed);drop(bad);drop(good);
        // Structurally valid SHA chain but a false native commit.
        std::fs::OpenOptions::new().append(true).open(&forged).unwrap().write_all(b"V20").unwrap();
        let before=std::fs::read(&forged).unwrap();
        assert!(NativeServer::recover(&forged,regional_single().0,source(),config()).is_err());
        assert_eq!(std::fs::read(&forged).unwrap(),before);
        let valid_before=std::fs::read(&path).unwrap();
        let mut different=source();different.build[0]^=1;
        assert!(NativeServer::recover(&path,regional_single().0,different,config()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(),valid_before);
    }

    #[test]
    fn native_server_shutdown_and_receipt_eviction_never_reopen_a_sequence(){
        let tmp=TempDir::new();let path=tmp.0.join("session");
        let (mut server,owners,left,_)=create(&path);
        let owner=owners[0].index();
        for seq in 1..=MAX_BATCH as u64{server.submit(owner,seq,move_to(left,18)).unwrap();}
        assert!(server.submit(owner,MAX_BATCH as u64+1,move_to(left,18)).is_err());
        let first=CommandKey{owner,sequence:1};
        server.cancel(first).unwrap();
        let last=server.submit(owner,MAX_BATCH as u64+1,move_to(left,18)).unwrap();
        server.shutdown().unwrap();drop(server);
        let (mut server,_)=recover(&path);
        assert_eq!(server.view().mode,ServerMode::Stopped);
        assert_eq!(server.view().pending,0);
        assert_eq!(server.receipt(last.ticket.key).unwrap().status,CommandStatus::Cancelled);
        assert!(server.resume().is_err());
        assert!(server.advance().is_err());

        // Independent bounded Book test: dropping old terminal receipts does
        // not discard their seat sequence watermark.
        let mut book=Book::new(&server.manifest);
        for sequence in 1..=MAX_RECEIPTS as u64+1{
            let key=CommandKey{owner,sequence};
            let order=Order{ticket:CommandTicket{key,frame:2},command:move_to(left,18)};
            book.check_reserve(&order).unwrap();book.reserve(order);
            let frame=book.check_cancel(key).unwrap();book.cancel(key,frame);
        }
        assert!(book.receipt(first).is_none());
        assert_eq!(book.last[&owner],MAX_RECEIPTS as u64+1);
        assert!(book.check_reserve(&Order{ticket:CommandTicket{key:first,frame:2},command:move_to(left,18)}).is_err());
    }

    #[test]
    fn native_server_terminal_native_attempt_has_no_phantom_commit(){
        let tmp=TempDir::new();let path=tmp.0.join("session");
        let mut server=NativeServer::create(&path,terminal_single(),source(),config()).unwrap();
        let initial=server.view();
        match server.advance().unwrap(){
            AdvanceResult::MatchEnded(view)=>{
                assert_eq!(view.committed,initial.committed);
                assert_eq!(view.state_hash,initial.state_hash);
                assert!(view.match_ended);
            }
            AdvanceResult::Committed(_)=>panic!("terminal native attempt published a phantom tick"),
        }
        assert!(server.advance().is_err());drop(server);
        let (mut server,report)=NativeServer::recover(&path,terminal_single(),source(),config()).unwrap();
        assert_eq!(report.replayed_frames,0);
        assert_eq!(server.view().mode,ServerMode::Stopped);
        assert!(server.view().match_ended);
        assert!(server.resume().is_err());
    }
}
