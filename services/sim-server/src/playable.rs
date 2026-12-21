// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 11K local trusted command/identity plane for strict owners.
//! No socket protocol or presentation yet. Native gameplay remains in Engine.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use crate::federation::{Seat, SeatKind};
use crate::identity::{Directory, GlobalId, HouseBindings, NativeKey, Route};
use crate::live::Player;
use crate::topology::{Grid, WorldCell, LocalCell};
use crate::engine::Engine;
use vera20k_core::sim::intern::InternedId;
use vera20k_core::sim::command::Command;
use crate::host::Driver;
#[path="playable_travel.rs"] mod travel;
use travel::{Travel,Approach,Status,Refusal};
#[path="playable_fixture.rs"] mod fixture;
pub use fixture::{Spec as FixtureSpec,Attempt as FixtureAttempt};
pub use travel::Crossing;
#[path="playable_combat.rs"] mod combat;
use combat::Combat;
#[path="playable_impact.rs"] mod impact;
use impact::Relay;
#[path="playable_players.rs"] mod global;
pub use global::{MatchOutcome,PlayerState,PlayerAudit};
use global::Ledger;
#[path="playable_view.rs"] mod view;
pub(crate) use view::{Picture,native_id};
use vera20k_core::federation_wire as wire;
use crate::native_probe::{proxy::{HomeProfile,NativeProxy},Candidate};

const MAX_ACTORS: usize = 262_144;
const MAX_BATCH: usize = 128;
const MAX_RECEIPTS: usize = 4096;
type Result<T> = std::result::Result<T,String>;

/// Actual competitive seats only; non-home workers use a native observer.
pub fn roster(computers: &[usize]) -> Vec<Seat> {
    let mut result = Vec::new();
    for (region, &n) in computers.iter().enumerate() {
        for slot in (if region == 0 { 0 } else { 1 })..=n {
            result.push(Seat { global_id:result.len(),region,local_slot:slot,
                kind:if region==0 && slot==0 {SeatKind::Local} else {SeatKind::Computer} });
        }
    }
    result
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Intent {
    Move { actor:GlobalId, epoch:u64, target:WorldCell },
    Stop { actor:GlobalId, epoch:u64 },
    Deploy { actor:GlobalId, epoch:u64 },
    Attack { actor:GlobalId, epoch:u64, target:GlobalId, target_epoch:u64 },
    ForceAttackCell { actor:GlobalId, epoch:u64, target:WorldCell },
    QueueProduction { type_name:String },
    CancelProduction { type_name:String, all:bool },
    PlaceBuilding { type_name:String, cell:WorldCell },
}

pub use crate::session::Admission;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt { pub admission:Admission, pub admitted:bool }
#[derive(Clone,Copy,Debug)]
pub struct Audit {
    pub committed:u64,pub actors:usize,pub admitted:u64,pub refused:u64,
    pub crossed:u64,pub travel_rejected:u64,pub travel_retried:u64,pub travel_projectile_wait_frames:u64,
    pub combat_started:u64,pub combat_ai_started:u64,pub combat_cancelled:u64,
    pub combat_dispatched:u64,pub combat_latched:u64,pub combat_refused:u64,pub halo_partial:u64,
    pub impact_emitted:u64,pub impact_unsupported:u64,pub impact_routed:u64,pub impact_delivered:u64,
    pub impact_empty:u64,pub impact_records:u64,pub impact_excluded:u64,pub impact_retired:u64,
    pub impact_unattributed:u64,pub impact_pending:u64,pub impact_foreign_centers:u64,pub credit_queued:u64,pub credit_applied:u64,pub credit_skipped:u64,pub credit_pending:u64,pub combat_rendezvous:u64,pub combat_resumed:u64,pub strategic_raids:u64,
}
/// Non-stock, deterministic headless traffic driver. Only issues real native
/// transfer orders to eligible AI tanks; never creates entities or fake work.
#[derive(Clone,Copy,Debug)]
pub struct Pressure { pub start:u64,pub end:u64,pub interval:u64,pub units:usize }
impl Pressure {
    fn due(self,frame:u64)->bool{
        frame>=self.start && frame<=self.end && (frame-self.start)%self.interval==0
    }
}
/// Strict committed traffic counters, only collected when explicitly requested.
#[derive(Clone,Copy,Debug)]
pub struct Activity {
    pub frame:u64,
    pub crossed:u64,
    pub pursuit_started:u64,
    pub pursuit_active:usize,
    pub travel_active:usize,
    pub combat_dispatched:u64,
    pub impact_delivered:u64,
    pub impact_unsupported:u64,
    pub halo_partial:u64,
    pub strategic_raids:u64,
    pub income_applied:u64,
    pub eliminated:usize,
    pub pressure_candidates:u64,
    pub pressure_queued:u64,
    pub pressure_profiles:u64,
    pub pressure_eligible:u64,
    pub pressure_targeted:u64,
    pub pressure_rearming:u64,
    pub pressure_other_only:u64,
    pub fixture_attempted:u64,
    pub fixture_spawned:u64,
    pub fixture_eligible:u64,
    pub fixture_target_spawned:u64,
    pub fixture_queued:u64,
    pub fixture_crossed:u64,
    pub fixture_attack_accepted:u64,
    pub fixture_attack_latched:u64,
    pub travel_rejected:u64,
    pub travel_retried:u64,
    pub impact_empty:u64,
    pub impact_records:u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Actor { pub route:Route, pub type_name:String }
#[derive(Clone, Debug)]
pub(crate) struct Change { pub local_id:u64, pub value:Option<(Option<usize>,String)> }
#[derive(Debug)]
pub(crate) struct Delta { pub full:bool, pub changes:Vec<Change> }
#[derive(Clone, Debug)]
struct Pending { admission:Admission, intent:Intent }
#[derive(Clone, Debug)]
pub(crate) enum NativeIntent {
    Travel(Route,WorldCell), Pursue(Route,Route), Move(Route,LocalCell), Stop(Route), Deploy(Route), Attack(Route,Route), ForceAttackCell(Route,LocalCell),
    QueueProduction(String), CancelProduction(String,bool), PlaceBuilding(String,LocalCell),
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct SightCheck {admission:Admission,actor:Route,target:Route}
struct Staged { frame:u64, delta:Delta, receipts:Vec<Receipt> }

pub(crate) struct Book {
    grid:Grid, players:Vec<Player>, directory:Directory,
    activity:Option<Vec<Activity>>,
    fixture:Option<fixture::State>,
    pressure_profiles:u64,pressure_eligible:u64,pressure_targeted:u64,pressure_rearming:u64,pressure_other_only:u64,
    pressure_reasons:BTreeMap<&'static str,u64>,
    pressure:Option<Pressure>, pressure_rows:Vec<Vec<(u64,WorldCell)>>, pressure_candidates:u64, pressure_queued:u64,
    actors:BTreeMap<GlobalId,Actor>, by_region:Vec<BTreeSet<u64>>,
    committed:u64, limit:u64, sequence:u64,
    pending:BTreeMap<u64,Vec<Pending>>,
    staged:Vec<Option<Staged>>, receipts:Vec<Receipt>, admitted:u64,refused:u64,
    attached:Option<Arc<()>>, ever_attached:bool, failed:bool, closing:bool,
    travel:Travel, combat:Combat, relay:Relay, ledger:Ledger, planned_frame:u64,
    view:Option<view::ViewBook>, content:Option<wire::Manifest>,view_allowed:bool,
    profiles:BTreeMap<usize,HomeProfile>,
    proxy_receipts:Vec<crate::identity::ProxyBinding>,
    ai_journeys:BTreeMap<GlobalId,(Route,WorldCell)>,
    sight_queries:Vec<Vec<SightCheck>>,sight_expected:Vec<Vec<SightCheck>>,
    sight_ready:Vec<(SightCheck,bool)>,sight_latest:BTreeMap<GlobalId,u64>,
    orders:Vec<Vec<(Admission,NativeIntent)>>, refusals:Vec<Vec<Receipt>>, approaches:Vec<Vec<Approach>>,
}
pub(crate) type Shared = Arc<Mutex<Book>>;

/// Process-local capability, intentionally not a remote authentication token.
#[derive(Clone)]
pub struct Client { shared:Shared, proof:Arc<()> }

fn lock(shared:&Shared)->Result<std::sync::MutexGuard<'_,Book>> {
    shared.lock().map_err(|_|"playable coordinator poisoned".into())
}
impl Client {
    fn verify(&self,b:&Book)->Result<()> {
        if b.failed || !b.attached.as_ref().is_some_and(|p|Arc::ptr_eq(p,&self.proof)) {
            return Err("stale or failed session".into());
        }
        Ok(())
    }
    pub fn submit(&self, client_sequence:u64, intent:Intent)->Result<Admission> {
        let mut b=lock(&self.shared)?;
        self.verify(&b)?;
        if b.closing{return Err("session is stopping".into());}
        // The next frame may already be executing. Always select C+2 while
        // holding the same lock used by commit; scheduling cannot alter it.
        let frame=crate::session::target_frame(b.committed,Some(b.limit))?;
        if b.sequence.checked_add(1)!=Some(client_sequence) {return Err("duplicate or out-of-order client sequence".into());}
        b.resolve(&intent)?;
        if b.pending.get(&frame).is_some_and(|v|v.len()>=MAX_BATCH) {
            return Err("command frame full".into());
        }
        let sequence=b.sequence.checked_add(1).ok_or("sequence exhausted")?;
        b.sequence=sequence;
        let admission=Admission{sequence,frame};
        b.pending.entry(frame).or_default().push(Pending{admission,intent});
        Ok(admission)
    }
    /// Before opening the listener, bind the original square source map.
    pub fn set_presentation_map(&self,map_hash:u64,size:u32)->Result<()>{
        let mut b=lock(&self.shared)?;self.verify(&b)?;
        if !b.view_allowed||b.view.is_some()||b.committed!=0{return Err("presentation map already in use".into());}
        let m=b.content.as_mut().ok_or("missing manifest")?;
        let mut candidate=m.clone();
        if candidate.cols!=candidate.rows||size!=candidate.cols*candidate.tile_size||size>500 {
            return Err("source map size does not match world grid".into());
        }
        candidate.world_content=Some([map_hash,candidate.content.first().ok_or("missing region")?[1]]);
        candidate.bootstrap_content().ok_or("incompatible regional rules")?;
        *m=candidate;Ok(())
    }
    pub fn presentation_manifest(&self)->Result<wire::Manifest>{
        let b=lock(&self.shared)?;self.verify(&b)?;
        b.content.clone().filter(|m|m.bootstrap_content().is_some()).ok_or("invalid presentation manifest".into())
    }
    pub(crate) fn enable_view(&self,home:[u64;2])->Result<wire::Manifest>{
        let mut b=lock(&self.shared)?;self.verify(&b)?;
        let m=b.content.clone().ok_or("missing playable content manifest")?;
        if !b.view_allowed||m.bootstrap_content()!=Some(home)||b.view.is_some(){return Err("view content or attachment mismatch".into());}
        b.view=Some(view::ViewBook::new(m.clone(),b.grid.count()));Ok(m)
    }
    pub(crate) fn view_picture(&self,rect:wire::Rect)->Result<(u64,Option<Arc<Picture>>)>{
        let mut b=lock(&self.shared)?;self.verify(&b)?;
        let frame=b.committed;
        let picture=b.view.as_mut().ok_or("view not attached")?.request(rect)?;
        Ok((frame,picture))
    }
    pub(crate) fn disable_view(&self){
        if let Ok(mut b)=lock(&self.shared){b.view=None;}
    }
    pub fn committed(&self)->Result<u64> { let b=lock(&self.shared)?;self.verify(&b)?;Ok(b.committed) }
    pub fn player_state(&self)->Result<PlayerState>{
        let b=lock(&self.shared)?;self.verify(&b)?;
        b.ledger.state(0).ok_or("global player ledger unavailable".into())
    }
    pub fn player_audit(&self)->Result<PlayerAudit>{
        let b=lock(&self.shared)?;self.verify(&b)?;Ok(b.ledger.audit())
    }
    /// Trusted offline end-of-run report, not an enemy economy API.
    pub fn final_player_states(&self)->Result<Vec<PlayerState>>{
        let b=lock(&self.shared)?;self.verify(&b)?;
        if b.committed!=b.limit{return Err("final global standings not available".into());}
        Ok(b.ledger.final_states())
    }
    pub fn audit(&self)->Result<Audit>{
        let b=lock(&self.shared)?;self.verify(&b)?;
        Ok(Audit{committed:b.committed,actors:b.actors.len(),admitted:b.admitted,refused:b.refused,crossed:b.travel.crossed,travel_rejected:b.travel.rejected,travel_retried:b.travel.retried,travel_projectile_wait_frames:b.travel.projectile_wait_frames,
            combat_started:b.combat.committed.started,combat_ai_started:b.combat.committed.ai_started,combat_cancelled:b.combat.committed.cancelled,
            combat_dispatched:b.combat.committed.dispatched,combat_latched:b.combat.committed.latched,combat_refused:b.combat.committed.refused,halo_partial:b.combat.committed.halo_partial,
            impact_emitted:b.relay.committed.emitted,impact_unsupported:b.relay.committed.unsupported,
            impact_routed:b.relay.committed.routed,impact_delivered:b.relay.committed.delivered,
            impact_empty:b.relay.committed.empty,impact_records:b.relay.committed.records,
            impact_excluded:b.relay.committed.excluded,impact_retired:b.relay.committed.retired,
            impact_unattributed:b.relay.committed.unattributed,impact_pending:b.relay.committed.pending,impact_foreign_centers:b.relay.committed.foreign_centers,
            credit_queued:b.relay.committed.credit_queued,credit_applied:b.relay.committed.credit_applied,
            credit_skipped:b.relay.committed.credit_skipped,credit_pending:b.relay.committed.credit_pending,
            combat_rendezvous:b.combat.committed.rendezvous,combat_resumed:b.combat.committed.resumed,strategic_raids:b.combat.committed.strategic_raids})
    }
    /// End-of-run headless diagnostics, independent of client protocol.
    pub fn travel_metrics(&self)->Result<Vec<(String,u64)>>{
        let b=lock(&self.shared)?;self.verify(&b)?;
        let mut rows=b.travel.audit_rows()?;
        if b.pressure_reasons.values().sum::<u64>()!=b.pressure_profiles-b.pressure_eligible{
            return Err("pressure profile rejection accounting mismatch".into());
        }
        rows.extend(b.pressure_reasons.iter().map(|(k,v)|(format!("pressure_reason_{k}"),*v)));
        Ok(rows)
    }
    pub fn seam_metrics(&self)->Result<Vec<(usize,usize,usize,usize,u64,u64,usize)>>{
        let b=lock(&self.shared)?;self.verify(&b)?;
        Ok(b.travel.seam_rows(b.grid))
    }
    pub fn take_crossings(&self)->Result<Vec<Crossing>>{
        let mut b=lock(&self.shared)?;self.verify(&b)?;
        if b.grid.padding()==0||b.committed!=b.limit{return Err("crossing audit requires completed padded run".into());}
        b.travel.take_crossings()
    }
    pub fn take_activity(&self)->Result<Vec<Activity>>{
        let mut b=lock(&self.shared)?;self.verify(&b)?;
        if b.committed!=b.limit{return Err("activity requires completed run".into());}
        b.activity.take().ok_or_else(||"activity collection not enabled".into())
    }
    pub fn take_fixture_attempts(&self)->Result<Vec<FixtureAttempt>>{
        let mut b=lock(&self.shared)?;self.verify(&b)?;
        if b.committed!=b.limit{return Err("fixture requires completed run".into());}
        Ok(b.fixture.take().ok_or("fixture not enabled")?.finish())
    }
    pub fn take_receipts(&self)->Result<Vec<Receipt>> {
        let mut b=lock(&self.shared)?;self.verify(&b)?;Ok(std::mem::take(&mut b.receipts))
    }
    pub fn detach(&self)->Result<()> {
        let mut b=lock(&self.shared)?;self.verify(&b)?;b.attached=None;b.receipts.clear();Ok(())
    }
    // Trusted local diagnostic only. Do not expose hidden actors to transport.
    pub fn own_actors(&self)->Result<Vec<Actor>> {
        let b=lock(&self.shared)?;self.verify(&b)?;
        Ok(b.actors.values().filter(|a|a.route.player==0).cloned().collect())
    }
}

impl Book {
    pub(crate) fn new(grid:Grid,players:Vec<Player>,match_id:u64,limit:u64,
        initial:Vec<Delta>)->Result<Shared> {
        Self::new_with_travel(grid,players,match_id,limit,initial,&[],Travel::default())
    }
    fn new_with_travel(grid:Grid,players:Vec<Player>,match_id:u64,limit:u64,initial:Vec<Delta>,
        proxies:&[crate::identity::ProxyBinding],travel:Travel)->Result<Shared>{
        if players.first().is_none_or(|p|p.seat.global_id!=0 || p.seat.kind!=SeatKind::Local)
            || players.iter().filter(|p|p.seat.kind==SeatKind::Local).count()!=1
            || initial.len()!=grid.count() || limit==0 {return Err("invalid playable roster".into());}
        let bindings=HouseBindings::new(grid,&players,proxies).map_err(|e|format!("{e:?}"))?;
        let ledger=Ledger::new(&players,grid.count());
        let mut book=Self{grid,players,activity:None,fixture:None,pressure_profiles:0,pressure_eligible:0,pressure_targeted:0,pressure_rearming:0,pressure_other_only:0,pressure_reasons:BTreeMap::new(),pressure:None,pressure_rows:vec![vec![];grid.count()],pressure_candidates:0,pressure_queued:0,directory:Directory::new(bindings,match_id,MAX_ACTORS).map_err(|e|format!("{e:?}"))?,
            actors:BTreeMap::new(),by_region:vec![BTreeSet::new();grid.count()],committed:0,limit,sequence:0,
            pending:BTreeMap::new(),staged:(0..grid.count()).map(|_|None).collect(),receipts:Vec::new(),admitted:0,refused:0,attached:None,ever_attached:false,failed:false,closing:false,travel,combat:Combat::new(grid.count()),relay:Relay::new(grid.count()),ledger,planned_frame:0,view:None,content:None,view_allowed:false,profiles:BTreeMap::new(),proxy_receipts:vec![],ai_journeys:BTreeMap::new(),
            sight_queries:vec![vec![];grid.count()],sight_expected:vec![vec![];grid.count()],
            sight_ready:vec![],sight_latest:BTreeMap::new(),
            orders:vec![vec![];grid.count()],refusals:vec![vec![];grid.count()],approaches:vec![vec![];grid.count()]};
        for (region,delta) in initial.into_iter().enumerate() {book.apply(region,delta)?;}
        Ok(Arc::new(Mutex::new(book)))
    }
    pub(crate) fn attach(shared:&Shared)->Result<Client> {
        let mut b=lock(shared)?;
        if b.failed || b.ever_attached {return Err("cannot attach or reconnect in 11K".into());}
        let proof=Arc::new(());b.attached=Some(proof.clone());b.ever_attached=true;
        Ok(Client{shared:shared.clone(),proof})
    }
    fn apply(&mut self,region:usize,delta:Delta)->Result<()> {
        let mut changes=BTreeMap::new();
        for change in delta.changes {
            if change.local_id==0 || changes.insert(change.local_id,change.value).is_some() {
                return Err("duplicate or zero lifecycle ID".into());
            }
        }
        if delta.full {
            for id in &self.by_region[region] {changes.entry(*id).or_insert(None);}
        }
        for (local_id,value) in changes {
            let key=NativeKey{region,local_id};
            let prior=self.directory.by_native(key).map_err(|e|format!("{e:?}"))?;
            match value {
                Some((player,type_name))=>{
                    let route=match prior {
                        Some(prior)=>self.directory.rebind_owner(prior.id,player),
                        None=>match player {
                            Some(p)=>self.directory.register(p,key),
                            None=>self.directory.register_unowned(key)
                        }
                    }.map_err(|e|format!("{e:?}"))?;
                    self.by_region[region].insert(local_id);
                    self.actors.insert(route.id,Actor{route,type_name});
                }
                None=>if let Some(prior)=prior {
                    self.directory.remove(prior.player,prior.id,prior.epoch).map_err(|e|format!("{e:?}"))?;
                    self.by_region[region].remove(&local_id);
                    self.actors.remove(&prior.id);
                }
            }
        }
        Ok(())
    }
    fn resolve(&self,intent:&Intent)->Result<(usize,NativeIntent)> {
        if self.ledger.ended()||self.ledger.eliminated(0){return Err("global match or player has ended".into());}
        let own=|id,epoch|self.directory.route(0,id,epoch).map_err(|e|format!("{e:?}"));
        let locate=|target|self.grid.unproject(target).ok_or_else(||"invalid world cell".to_string());
        let (region,native)=match intent {
            Intent::Move{actor,epoch,target}=>{
                let r=own(*actor,*epoch)?;let (region,cell)=locate(*target)?;
                if self.travel.active(r.id)||self.combat.travelling(r.id){return Err("actor already travelling; stop first".into());}
                if region!=r.native.region{
                    if self.actors.get(&r.id).is_none_or(|a|crate::native_probe::transfer::Tank::parse(&a.type_name).is_none())
                        || !self.travel.can_route(r,*target,self.grid){return Err("unsupported cross-region route or actor type".into());}
                    (r.native.region,NativeIntent::Travel(r,*target))
                }else{(region,NativeIntent::Move(r,cell))}
            }
            Intent::Stop{actor,epoch}=>{let r=own(*actor,*epoch)?;(r.native.region,NativeIntent::Stop(r))}
            Intent::Deploy{actor,epoch}=>{let r=own(*actor,*epoch)?;
                if self.travel.active(r.id)||self.combat.travelling(r.id)||r.native.region!=self.players[0].seat.region{return Err("deploy requires local non-travelling actor".into());}
                (r.native.region,NativeIntent::Deploy(r))}
            Intent::Attack{actor,epoch,target,target_epoch}=>{
                let r=own(*actor,*epoch)?;let target=self.directory.current(*target).map_err(|e|format!("{e:?}"))?;
                if self.ledger.eliminated(target.player)||self.travel.active(r.id)||self.combat.travelling(r.id)||self.travel.in_transit(target.id)||target.epoch!=*target_epoch {
                    return Err("busy actor or stale attack target".into());
                }
                if r.native.region!=target.native.region{
                    if !self.can_pursue(r,target){return Err("unsupported remote attack pursuit".into());}
                    (r.native.region,NativeIntent::Pursue(r,target))
                }else{(r.native.region,NativeIntent::Attack(r,target))}
            }
            Intent::ForceAttackCell{actor,epoch,target}=>{
                let r=own(*actor,*epoch)?;let(region,cell)=locate(*target)?;
                if region!=r.native.region||self.travel.active(r.id)||self.combat.travelling(r.id){
                    return Err("force-fire requires a local non-travelling actor and cell".into());
                }
                (region,NativeIntent::ForceAttackCell(r,cell))
            }
            Intent::QueueProduction{type_name}=>{
                if type_name.is_empty()||type_name.len()>64{return Err("invalid type name".into());}
                (self.players[0].seat.region,NativeIntent::QueueProduction(type_name.clone()))
            }
            Intent::CancelProduction{type_name,all}=>{
                if type_name.is_empty()||type_name.len()>64{return Err("invalid type name".into());}
                (self.players[0].seat.region,NativeIntent::CancelProduction(type_name.clone(),*all))
            }
            Intent::PlaceBuilding{type_name,cell}=>{
                let(region,cell)=locate(*cell)?;
                if region!=self.players[0].seat.region || type_name.is_empty() || type_name.len()>64 {
                    return Err("invalid home building placement".into());
                }
                (region,NativeIntent::PlaceBuilding(type_name.clone(),cell))
            }
        };
        Ok((region,native))
    }
    pub(crate) fn begin(shared:&Shared,region:usize,frame:u64)->Result<(Vec<(Admission,NativeIntent)>,Vec<Receipt>)> {
        let mut b=lock(shared)?;
        if b.failed || frame!=b.committed+1 {return Err("playable frame mismatch".into());}
        // Partition the complete batch once, independent of which owner
        // reaches this boundary first. Future client submissions target C+2.
        if b.planned_frame!=frame{
            if let Some(view)=b.view.as_mut(){view.plan(frame);}
            let mut verified=std::mem::take(&mut b.sight_ready);
            verified.sort_by_key(|(q,_)|q.admission.sequence);
            for(q,visible)in verified{
                let latest=b.sight_latest.get(&q.actor.id)==Some(&q.admission.sequence);
                if latest{b.sight_latest.remove(&q.actor.id);}
                let intent=Intent::Attack{actor:q.actor.id,epoch:q.actor.epoch,target:q.target.id,target_epoch:q.target.epoch};
                let admitted=latest&&visible&&match b.resolve(&intent){
                    Ok((_,NativeIntent::Pursue(r,t)))=>{b.combat.cancel(r.id);b.start_pursuit(r,t,frame,false)}
                    Ok((dest,NativeIntent::Attack(r,t)))=>{
                        b.combat.cancel(r.id);b.orders[dest].push((q.admission,NativeIntent::Attack(r,t)));continue;
                    }
                    _=>false,
                };
                b.refusals[q.actor.native.region].push(Receipt{admission:q.admission,admitted});
            }
            let batch=b.pending.remove(&frame).unwrap_or_default();
            for p in batch{
                match b.resolve(&p.intent){
                    Ok((dest,NativeIntent::Travel(route,target)))=>{
                        b.sight_latest.remove(&route.id);
                        b.combat.cancel(route.id);
                        let admitted=b.travel.queue(route,target,frame);
                        b.refusals[dest].push(Receipt{admission:p.admission,admitted});
                    }
                    Ok((dest,NativeIntent::Pursue(route,target)))=>{
                        if b.ledger.state(0).is_some(){
                            if frame==b.limit{
                                b.refusals[dest].push(Receipt{admission:p.admission,admitted:false});
                            }else{
                                let q=SightCheck{admission:p.admission,actor:route,target};
                                b.sight_latest.insert(route.id,p.admission.sequence);
                                b.sight_queries[target.native.region].push(q);
                                b.sight_expected[target.native.region].push(q);
                            }
                        }else{
                            b.combat.cancel(route.id);
                            let admitted=b.start_pursuit(route,target,frame,false);
                            b.refusals[dest].push(Receipt{admission:p.admission,admitted});
                        }
                    }
                    Ok((dest,intent))=>{
                        match &intent{
                            NativeIntent::Stop(r)=>{b.sight_latest.remove(&r.id);b.travel.cancel(r.id);b.combat.cancel(r.id);}
                            NativeIntent::Move(r,_)|NativeIntent::Attack(r,_)|NativeIntent::Deploy(r)|NativeIntent::ForceAttackCell(r,_)=>{
                                b.sight_latest.remove(&r.id);b.combat.cancel(r.id);
                            }
                            _=>{}
                        }
                        b.orders[dest].push((p.admission,intent));
                    }
                    Err(_)=>b.refusals[0].push(Receipt{admission:p.admission,admitted:false}),
                }
            }
            b.plan_pursuits(frame);
            let grid=b.grid;
            for approach in b.travel.approaches(grid,frame){b.approaches[approach.route.native.region].push(approach);}
            b.planned_frame=frame;
        }
        Ok((std::mem::take(&mut b.orders[region]),std::mem::take(&mut b.refusals[region])))
    }
    /// Owner-local requests are not client commands. A future AI world
    /// planner supplies them; commit orders by GlobalId, not thread arrival.
    pub(crate) fn propose_ai_journey(shared:&Shared,region:usize,frame:u64,local_id:u64,target:WorldCell)->Result<bool>{
        let mut b=lock(shared)?;
        if b.failed||frame!=b.committed+1 {return Err("AI proposal frame mismatch".into());}
        if b.ledger.ended(){return Ok(false);}
        let Ok(Some(route))=b.directory.by_native(NativeKey{region,local_id}) else{return Ok(false);};
        if b.ledger.eliminated(route.player)||b.players.get(route.player).is_none_or(|p|p.seat.kind!=SeatKind::Computer)
            || b.ai_journeys.values().filter(|(r,_)|r.native.region==region).count()>=MAX_BATCH || b.ai_journeys.contains_key(&route.id)
            || b.travel.active(route.id)||b.combat.active(route.id)
            || b.actors.get(&route.id).is_none_or(|a|crate::native_probe::transfer::Tank::parse(&a.type_name).is_none())
            || !b.travel.can_route(route,target,b.grid)
            || b.grid.unproject(target).is_none_or(|(dest,_)|dest==region){return Ok(false);}
        b.ai_journeys.insert(route.id,(route,target));Ok(true)
    }
    fn proxy_requests(shared:&Shared,region:usize)->Result<Vec<(usize,HomeProfile)>>{
        let b=lock(shared)?;
        b.travel.required_bindings().into_iter()
            .filter(|&(dest,player)|dest==region&&!b.directory.has_house(dest,player))
            .map(|(_,player)|Ok((player,b.profiles.get(&player).ok_or("missing player profile")?.clone())))
            .collect()
    }
    fn take_approaches(shared:&Shared,region:usize)->Result<Vec<Approach>>{
        Ok(std::mem::take(&mut lock(shared)?.approaches[region]))
    }
    #[cfg(test)]
    pub(crate) fn stage(shared:&Shared,region:usize,frame:u64,delta:Delta,receipts:Vec<Receipt>)->Result<()> {
        lock(shared)?.stage_locked(region,frame,delta,receipts)
    }
    fn stage_locked(&mut self,region:usize,frame:u64,delta:Delta,receipts:Vec<Receipt>)->Result<()>{
        if self.failed || self.committed+1!=frame || self.staged[region].is_some() {return Err("duplicate or stale frame delta".into());}
        self.staged[region]=Some(Staged{frame,delta,receipts});Ok(())
    }
    pub(crate) fn commit(shared:&Shared,frame:u64)->Result<()> {
        let mut b=lock(shared)?;
        if b.failed || b.committed+1!=frame || b.staged.iter().any(|s|s.as_ref().is_none_or(|v|v.frame!=frame)){
            b.failed=true;return Err("incomplete playable commit".into());
        }
        if b.sight_expected.iter().any(|q|!q.is_empty())||b.sight_queries.iter().any(|q|!q.is_empty()){
            b.failed=true;return Err("incomplete target visibility proof".into());
        }
        // Native foreign House creation is owner-local; coordinator accepts
        // only the receipts at the global commit, before fencing a departure.
        let mut proxies=std::mem::take(&mut b.proxy_receipts);
        proxies.sort_by_key(|p|(p.region,p.player));
        for proxy in proxies{
            if let Err(e)=b.directory.add_proxy(proxy){b.failed=true;return Err(format!("{e:?}"));}
        }
        if let Err(e)=b.finalize_handoffs(frame){b.failed=true;return Err(e);}
        for region in 0..b.staged.len(){
            let stage=b.staged[region].take().expect("verified stage");
            if let Err(e)=b.apply(region,stage.delta){b.failed=true;return Err(e);}
            for receipt in &stage.receipts {
                if receipt.admitted {b.admitted+=1;} else {b.refused+=1;}
            }
            if b.receipts.len()+stage.receipts.len()>MAX_RECEIPTS {
                // Slow client must not hold the game. Invalidate session rather
                // than silently lose an accepted-command receipt.
                b.attached=None;b.receipts.clear();
            }
            if b.attached.is_some(){b.receipts.extend(stage.receipts);}
        }
        if let Err(e)=b.commit_impacts(frame){b.failed=true;return Err(e);}
        {
            let book=&mut *b;
            if let Err(e)=book.ledger.commit(&book.directory,frame){book.failed=true;return Err(e);}
            book.travel.prune_players(&book.ledger);
            if let Some(view)=book.view.as_mut(){view.commit(&book.directory,&book.ledger,frame);}
        }
        let proposals=std::mem::take(&mut b.ai_journeys);
        if frame<b.limit{
            for (_, (route,target)) in proposals{
                if !b.ledger.ended()&&!b.ledger.eliminated(route.player)&&b.directory.route(route.player,route.id,route.epoch).is_ok(){
                    b.travel.queue(route,target,frame.saturating_add(1));
                }
            }
        }
        // Deterministic operator-driven stress only, after real lifecycle and
        // standings are committed. Reuse existing native gated journeys.
        if let Some(p)=b.pressure.filter(|p|p.due(frame)){
            let rows=std::mem::take(&mut b.pressure_rows);
            let cols=(b.grid.world().width/b.grid.pitch()) as usize;
            for (region,ids) in rows.into_iter().enumerate(){
                b.pressure_candidates+=ids.len() as u64;
                if frame>=b.limit||b.ledger.ended()||cols<2{continue;}
                let col=region%cols;
                let peer=if col%2==1||col+1==cols{region-1}else{region+1};
                let mut issued=0;
                for (id,origin) in ids{
                    let Ok(Some(route))=b.directory.by_native(NativeKey{region,local_id:id})else{continue;};
                    if b.ledger.eliminated(route.player)||b.combat.active(route.id)||b.travel.active(route.id){continue;}
                    if b.travel.queue_region_from(route,peer,frame+1,Some(origin)){
                        b.pressure_queued+=1;issued+=1;
                        if issued==p.units{break;}
                    }
                }
            }
            b.pressure_rows=vec![vec![];b.grid.count()];
        }
        if let Some(mut fixture)=b.fixture.take(){
            let result=fixture.commit(&mut b,frame);
            b.fixture=Some(fixture);
            if let Err(e)=result{b.failed=true;return Err(e);}
        }
        if frame<b.limit {
            let book=&mut *b;
            if let Err(e)=book.travel.ready(&mut book.directory,frame){book.failed=true;return Err(e);}
        }
        if let Err(e)=b.commit_halos(frame){b.failed=true;return Err(e);}
        b.combat.commit();
        b.receipts.sort_by_key(|r|r.admission.sequence);
        b.committed=frame;
        if b.activity.is_some() {
            let ledger=b.ledger.audit();
            let f=b.fixture.as_ref().map_or(fixture::Counts::default(),|f|f.counts);
            let sample=Activity{frame,crossed:b.travel.crossed,
                pursuit_started:b.combat.committed.started,pursuit_active:b.combat.active_count(),
                travel_active:b.travel.active_count(),combat_dispatched:b.combat.committed.dispatched,
                impact_delivered:b.relay.committed.delivered,impact_unsupported:b.relay.committed.unsupported,
                halo_partial:b.combat.committed.halo_partial,strategic_raids:b.combat.committed.strategic_raids,
                income_applied:ledger.income_applied,eliminated:ledger.eliminated,
                pressure_candidates:b.pressure_candidates,pressure_queued:b.pressure_queued,
                pressure_profiles:b.pressure_profiles,pressure_eligible:b.pressure_eligible,
                pressure_targeted:b.pressure_targeted,pressure_rearming:b.pressure_rearming,
                pressure_other_only:b.pressure_other_only,
                fixture_attempted:f.attempted,fixture_spawned:f.spawned,fixture_eligible:f.eligible,
                fixture_target_spawned:f.target_spawned,fixture_queued:f.queued,fixture_crossed:f.crossed,
                fixture_attack_accepted:f.attack_accepted,fixture_attack_latched:f.attack_latched,
                travel_rejected:b.travel.rejected,travel_retried:b.travel.retried,
                impact_empty:b.relay.committed.empty,impact_records:b.relay.committed.records};
            b.activity.as_mut().expect("enabled activity").push(sample);
        }
        Ok(())
    }
}

/// Owner-local adapter: native IDs and interned type IDs never leave this boundary.
/// Check single ownership before publishing a padded frame. Geometry cannot
/// express the odd left cut exactly, so audit both live native anchors and
/// the extra native-playable column (including multi-cell footprints).
fn audit_padded_owner(runtime:&vera20k_core::sim::runtime::SimRuntime,grid:Grid,region:usize,guard:&[LocalCell],perimeter:&[LocalCell])->Result<()>{
    if grid.padding()==0{return Ok(());}
    let sim=&runtime.simulation;
    let terrain=sim.resolved_terrain().ok_or("padded owner missing terrain")?;
    let path=sim.path_grid().ok_or("padded owner missing path grid")?;
    for c in guard{
        if path.cell(c.x,c.y).is_none_or(|p|p.ground_walkable||p.bridge_walkable){
            return Err(format!("padded owner {region}: guard became pathable at {},{}",c.x,c.y));
        }
        let Some(t)=terrain.cell(c.x,c.y)else{return Err("padded owner lost guard cell".into());};
        if !t.outside_playfield||!t.ground_walk_blocked
            ||t.zone_type!=vera20k_core::map::resolved_terrain::zone_class::OUTSIDE{
            return Err(format!("padded owner {region}: native guard changed at {},{}",c.x,c.y));
        }
    }
    for c in perimeter{
        let ((ground,_),(deck,_))=sim.raw_cell_occupation().occupants_both_at_xy(c.x,c.y);
        if ground!=0||deck!=0||sim.occupancy().get(c.x,c.y).is_some_and(|o|!o.is_empty()){
            return Err(format!("padded owner {region}: nonowned perimeter occupied at {},{}",c.x,c.y));
        }
    }
    for (id,actor) in sim.entities().iter_sorted(){
        if grid.project(region,LocalCell{x:actor.position.rx(),y:actor.position.ry()}).is_none()
            && sim.entities().is_live_on_map(id){
            return Err(format!("padded owner {region}: live nonowned actor {id} ({}) at {},{}",
                sim.resolve(actor.type_ref()),actor.position.rx(),actor.position.ry()));
        }
    }
    Ok(())
}

pub(crate) struct Lane { pub region:usize,pub houses:Vec<(InternedId,usize)>,pub shared:Shared, receipts:Vec<Receipt>, approaches:Vec<(Approach,Option<Refusal>)>,
    grid:Grid,halo_cells:Vec<(u16,u16)>,attack_checks:Vec<(Route,Route,bool)>,impact_receipts:Vec<impact::Receipt>,credit_receipts:Vec<impact::CreditReceipt>,
    income_receipts:Vec<global::Payment>,alliance_stamp:Option<(u64,usize)>,view_allowed:bool,pressure:Option<Pressure>,fixture_spec:Option<FixtureSpec>,owner_guard:Vec<LocalCell>,owner_perimeter:Vec<LocalCell> }
impl Lane {
    pub(crate) fn new(region:usize,houses:Vec<(InternedId,usize)>,shared:Shared)->Result<Self>{
        let (grid,gate_cells,view_allowed,pressure,fixture_spec)={let b=lock(&shared)?;(b.grid,b.travel.gate_cells(b.grid,region),b.view_allowed,b.pressure,b.fixture.as_ref().map(|f|f.spec))};
        Ok(Self{region,houses,shared,receipts:vec![],approaches:vec![],grid,halo_cells:combat::halo_cells(grid,region,&gate_cells),attack_checks:vec![],impact_receipts:vec![],credit_receipts:vec![],income_receipts:vec![],alliance_stamp:None,view_allowed,pressure,fixture_spec,owner_guard:grid.overlap_column(region),owner_perimeter:grid.owner_perimeter()})
    }
    fn house(&self,player:usize)->Option<InternedId>{self.houses.iter().find(|(_,p)|*p==player).map(|(id,_)|*id)}
    fn ensure_proxy(&mut self,engine:&mut Engine,player:usize,profile:HomeProfile)->Result<InternedId>{
        if let Some(id)=self.house(player){return Ok(id);}
        let proxy=NativeProxy::provision(engine.runtime_mut(),player,profile,true)?;
        engine.runtime_mut().simulation.federation_enable_foreign_wallet(proxy.id)?;
        self.houses.push((proxy.id,player));
        lock(&self.shared)?.proxy_receipts.push(crate::identity::ProxyBinding{region:self.region,player,native_house:proxy.name});
        Ok(proxy.id)
    }
    pub(crate) fn begin(&mut self,engine:&mut Engine,frame:u64,gate:&mut crate::frame_gate::Owner)->Result<()> {
        travel::perform(&self.shared,self.region,engine,&self.houses,frame,gate)?;
        let owner=self.house(0);
        let(orders,mut receipts)=Book::begin(&self.shared,self.region,frame)?;
        for (player,profile) in Book::proxy_requests(&self.shared,self.region)?{
            self.ensure_proxy(engine,player,profile)?;
        }
        let dead:Vec<_>={
            let b=lock(&self.shared)?;
            self.houses.iter().filter(|(_,p)|b.ledger.eliminated(*p)).map(|(h,_)|*h).collect()
        };
        for house in dead{
            let rt=engine.runtime_mut();
            rt.simulation.federation_eliminate_house(house,&rt.resources.rules)?;
        }
        let payments=lock(&self.shared)?.ledger.take(self.region,frame)?;
        for payment in payments{
            let receipt=payment.execute(self,engine)?;
            self.income_receipts.push(receipt);
        }
        // Immutable F-1 deliveries, after all handoff phases, before native
        // orders and step. No lock held during native receiver execution.
        for credit in Book::take_credits(&self.shared,self.region,frame)?{
            let receipt=credit.execute(self,engine);
            self.credit_receipts.push(receipt);
        }
        for delivery in Book::take_impacts(&self.shared,self.region,frame)?{
            let receipt=delivery.execute(self,engine)?;
            self.impact_receipts.push(receipt);
        }
        for (admission,intent) in orders {
            let target_valid=match &intent{
                NativeIntent::Attack(_,t) if t.player!=usize::MAX=>self.house(t.player).is_some_and(|h|
                    engine.runtime().simulation.entities().owner_of(t.native.local_id)==Some(h)),
                _=>true,
            };
            let admitted=target_valid&&owner.is_some_and(|owner|submit_native(engine,owner,intent));
            receipts.push(Receipt{admission,admitted});
        }
        let combat_orders=lock(&self.shared)?.combat.take_orders(self.region);
        for order in combat_orders{
            match order{
                combat::Order::Attack(r,t)=>{
                    let accepted=self.house(r.player).zip(self.house(t.player)).is_some_and(|(owner,target_owner)|{
                        let sim=&engine.runtime().simulation;
                        r.native.region==self.region&&t.native.region==self.region
                            && sim.entities().owner_of(t.native.local_id)==Some(target_owner)
                            && sim.entities().is_live_on_map(t.native.local_id)
                            && !sim.house_alliances().is_allied(sim.interner(),owner,target_owner)
                            && submit_native_order(engine,owner,NativeIntent::Attack(r,t),true)
                    });
                    self.attack_checks.push((r,t,accepted));
                }
                combat::Order::Stop(r)=>{
                    if let Some(owner)=self.house(r.player){submit_native_order(engine,owner,NativeIntent::Stop(r),true);}
                }
            }
        }
        self.approaches=Book::take_approaches(&self.shared,self.region)?.into_iter().map(|a|{
            let refused=if !a.issue{None}
                else if let Some(owner)=self.house(a.route.player){
                    if a.route.player!=0&&!a.final_leg&&!crate::native_probe::transfer::eligible(engine.runtime(),owner,a.route.native.local_id){
                        Some(Refusal::Eligibility)
                    }else if !submit_native_order(engine,owner,NativeIntent::Move(a.route,a.cell),true){
                        Some(Refusal::Order)
                    }else{None}
                }else{Some(Refusal::Source)};
            (a,refused)
        }).collect();
        self.receipts=receipts;Ok(())
    }
    pub(crate) fn stage(&mut self,engine:&mut Engine,frame:u64)->Result<()> {
        audit_padded_owner(engine.runtime(),self.grid,self.region,&self.owner_guard,&self.owner_perimeter)
            .map_err(|error|format!("frame {frame}: {error}"))?;
        travel::prove_retirement(&self.shared,self.region,engine)?;
        let results:Vec<_>=std::mem::take(&mut self.approaches).into_iter().map(|(a,refused)|{
            let owner=self.house(a.route.player);
            let sim=&engine.runtime().simulation;
            let valid=owner.is_some_and(|owner|sim.entities().owner_of(a.route.native.local_id)==Some(owner)
                && sim.entities().is_live_on_map(a.route.native.local_id));
            let status=if !valid{Status::Rejected(Refusal::Source)}
                else if let Some(reason)=refused{Status::Rejected(reason)}
                else if owner.is_some_and(|owner|crate::native_probe::transfer::arrived(engine.runtime(),owner,a.route.native.local_id,a.cell)){
                    if a.final_leg{Status::Finished}
                    else if engine.runtime_mut().simulation.federation_has_projectile_reference(a.route.native.local_id){
                        Status::ProjectilePending
                    }else{Status::Arrived}
                }
                else if sim.entities().attack_target_of(a.route.native.local_id).is_some(){Status::EngagedAway}
                else if sim.entities().is_locomotor_resting(a.route.native.local_id){Status::RestingAway}
                else{Status::Waiting};
            (a.id,status)
        }).collect();
        let checks:Vec<_>=std::mem::take(&mut self.attack_checks).into_iter().map(|(r,t,accepted)|{
            let latched=accepted&&engine.runtime().simulation.entities().attack_target_of(r.native.local_id)
                ==Some(vera20k_core::sim::combat::TargetKind::Entity(t.native.local_id));
            (r,t,accepted,latched)
        }).collect();
        let pressure_scan=self.pressure.filter(|p|p.due(frame)).map(|p|{
            let sim=&engine.runtime().simulation;
            let mut ids=Vec::new();
            let mut reasons=BTreeMap::new();
            let(mut profiles,mut eligible,mut targeted,mut rearming,mut other_only)=(0u64,0u64,0u64,0u64,0u64);
            for(id,actor)in sim.entities().iter_sorted(){
                let Some(h)=sim.houses().get(&actor.owner())else{continue;};
                if h.is_human()||h.federation_foreign()||h.multiplay_passive()||h.is_defeated()||!sim.entities().is_live_on_map(id)
                    ||crate::native_probe::transfer::Tank::parse(sim.resolve(actor.type_ref())).is_none(){continue;}
                profiles+=1;
                match crate::native_probe::transfer::eligibility_rejection(engine.runtime(),actor.owner(),id){
                    None=>{
                        eligible+=1;
                        if let Some(world)=self.grid.project(self.region,LocalCell{x:actor.position.rx(),y:actor.position.ry()}){
                            ids.push((id,world));
                        }
                    },
                    Some(reason)=>{
                        *reasons.entry(reason).or_insert(0u64)+=1;
                        match reason{"ineligible_target"=>targeted+=1,"ineligible_rearm"=>rearming+=1,_=>other_only+=1}
                    },
                }
            }
            // Pick actual eligible actors nearest the chosen horizontal
            // seam, not the first low native IDs scattered over the map.
            let tile=self.grid.tile(self.region).expect("valid pressure owner");
            let cols=(self.grid.world().width/self.grid.pitch()) as usize;
            let col=self.region%cols;
            let edge=if col%2==1||col+1==cols{tile.u}else{tile.u+tile.width-1};
            let cutoff=p.units*4;
            let rank=|(id,world):&(u64,WorldCell)|(world.u.abs_diff(edge),*id);
            if ids.len()>cutoff{
                ids.select_nth_unstable_by_key(cutoff,rank);
                ids.truncate(cutoff);
            }
            ids.sort_unstable_by_key(rank);
            (ids,profiles,eligible,targeted,rearming,other_only,reasons)
        });
        let fixture_rows=if self.fixture_spec.is_some_and(|s|s.due(frame)){fixture::observe(self,engine,frame)?}else{vec![]};
        let halo=combat::observe(engine,self.grid,self.region,&self.houses,&self.halo_cells,frame);
        // One lock for read-only frame query and owner-local sight batch.
        let (checks_to_prove,query)={
            let mut b=lock(&self.shared)?;
            let query=if self.view_allowed{b.view.as_ref().and_then(|v|v.query(frame))}else{None};
            (std::mem::take(&mut b.sight_queries[self.region]),query)
        };
        let sight:Vec<_>=checks_to_prove.into_iter().map(|q|{
            let visible=self.house(0).zip(self.house(q.target.player)).is_some_and(|(viewer,owner)|
                engine.runtime().simulation.entities().owner_of(q.target.native.local_id)==Some(owner)
                    &&global::human_can_target(engine,viewer,q.target.native.local_id));
            (q,visible)
        }).collect();
        let stamp=(engine.runtime().simulation.house_alliances().writes(),self.houses.len());
        if self.alliance_stamp!=Some(stamp){
            global::validate_ffa(engine,&self.houses).map_err(|error|format!("region {}: {error}",self.region))?;
            self.alliance_stamp=Some(stamp);
        }
        let picture=query.map(|q|view::sample(engine,self.grid,self.region,&self.houses,q));
        let player_rows=global::capture(engine,&self.houses)?;
        let source_batch=impact::source_batch(engine.runtime_mut().simulation.take_federation_impacts()
            .ok_or("native impact journal not enabled")?,&self.houses);
        let delta=capture(engine,&self.houses)?;
        {let mut b=lock(&self.shared)?;
            if !sight.iter().map(|(q,_)|*q).eq(b.sight_expected[self.region].iter().copied()){
                return Err("missing or duplicate target sight receipt".into());
            }
            b.sight_expected[self.region].clear();b.sight_ready.extend(sight);
            b.ledger.stage(self.region,frame,player_rows,std::mem::take(&mut self.income_receipts))?;
            if let (Some(view),Some(picture))=(b.view.as_mut(),picture){view.stage(picture);}
            b.relay.stage_credits(self.region,std::mem::take(&mut self.credit_receipts))?;
            b.relay.stage(self.region,frame,source_batch,std::mem::take(&mut self.impact_receipts))?;
            for(id,status)in results{b.travel.record(id,status)?;}
            for(r,t,accepted,latched)in checks{
                b.combat.note(r,t,accepted,latched);
                if let Some(f)=b.fixture.as_mut(){f.attack(frame,r,t,accepted,latched);}
            }
            if let Some(halo)=halo{b.combat.publish(self.region,halo)?;}
            if let Some((ids,profiles,eligible,targeted,rearming,other_only,reasons))=pressure_scan{
                b.pressure_rows[self.region]=ids;b.pressure_profiles+=profiles;b.pressure_eligible+=eligible;
                b.pressure_targeted+=targeted;b.pressure_rearming+=rearming;b.pressure_other_only+=other_only;
                for (reason,count) in reasons{*b.pressure_reasons.entry(reason).or_default()+=count;}
            }
            if let Some(f)=b.fixture.as_mut(){f.record(fixture_rows);}
            b.stage_locked(self.region,frame,delta,std::mem::take(&mut self.receipts))?;
        }
        Ok(())
    }
}
pub(crate) fn capture(engine:&mut Engine,houses:&[(InternedId,usize)])->Result<Delta>{
    use vera20k_core::sim::Touched;
    let sim=&mut engine.runtime_mut().simulation;
    let touched=sim.take_federation_lifecycle().ok_or("lifecycle journal not enabled")?;
    let (full,ids)=match touched{
        Touched::All=>(true,sim.entities().iter_sorted().map(|(id,_)|id).collect::<Vec<_>>()),
        Touched::Ids(mut ids)=>{ids.sort_unstable();ids.dedup();(false,ids)}
    };
    let changes=ids.into_iter().map(|local_id|{
        let value=sim.entities().get(local_id).map(|actor|{
            let player=houses.iter().find(|(id,_)|*id==actor.owner()).map(|(_,p)|*p);
            (player,sim.resolve(actor.type_ref()).to_owned())
        });
        Change{local_id,value}
    }).collect();
    Ok(Delta{full,changes})
}
fn submit_native(engine:&mut Engine,owner:InternedId,intent:NativeIntent)->bool{
    submit_native_order(engine,owner,intent,false)
}
fn submit_native_order(engine:&mut Engine,owner:InternedId,intent:NativeIntent,trusted_order:bool)->bool{
    let sim=&engine.runtime().simulation;
    if sim.houses().get(&owner).is_none_or(|h|h.is_defeated()){return false;}
    let home=sim.session().current_house()==Some(owner);
    if !home && !sim.houses().get(&owner).is_some_and(|h|h.federation_foreign()
        || (trusted_order&&!h.is_human()&&!h.multiplay_passive()&&!h.is_defeated())){return false;}
    if trusted_order&&!matches!(&intent,NativeIntent::Move(..)|NativeIntent::Stop(..)|NativeIntent::Attack(..)){return false;}
    let owns=|r:Route| sim.entities().owner_of(r.native.local_id)==Some(owner)
        && !sim.object_is_pending_delete(r.native.local_id);
    let valid_cell=|cell:LocalCell|sim.playfield_bounds().is_some_and(|b|
        b.contains_geometry_packed(i32::from(cell.x),i32::from(cell.y)));
    let command=match intent{
        NativeIntent::Move(r,c) if owns(r)&&valid_cell(c)=>Command::Move{entity_id:r.native.local_id,target_rx:c.x,target_ry:c.y},
        NativeIntent::Stop(r) if owns(r)=>Command::Stop{entity_id:r.native.local_id},
        NativeIntent::Deploy(r) if home&&owns(r)=>Command::DeployMcv{entity_id:r.native.local_id},
        NativeIntent::Attack(r,t) if owns(r)&&sim.entities().contains(t.native.local_id)
            && !sim.object_is_pending_delete(t.native.local_id)
            && (r.player!=0||global::human_can_target(engine,owner,t.native.local_id))=>Command::Attack{attacker_id:r.native.local_id,target_id:t.native.local_id},
        NativeIntent::ForceAttackCell(r,c) if owns(r)&&valid_cell(c)=>Command::ForceAttackCell{
            attacker_id:r.native.local_id,target_rx:c.x,target_ry:c.y},
        NativeIntent::QueueProduction(name) if home=>{let Some(type_id)=sim.interner().get(&name) else{return false;};
            Command::QueueProduction{type_id}}
        NativeIntent::CancelProduction(name,all) if home=>{let Some(type_id)=sim.interner().get(&name)else{return false;};
            Command::CancelProductionByType{type_id,all}}
        NativeIntent::PlaceBuilding(name,c) if home&&valid_cell(c)=>{let Some(type_id)=sim.interner().get(&name) else{return false;};
            Command::PlaceReadyBuilding{type_id,rx:c.x,ry:c.y}}
        _=>return false,
    };
    if home {engine.submit(command)}
    else{
        // Native HouseOrder lane previously used by the migration probe.
        // Its return is a spawn flag, not an admission receipt; the native
        // arrival observation is the proof for approach movement.
        let runtime=engine.runtime_mut();
        let tick=runtime.simulation.session().tick();
        let envelope=vera20k_core::sim::command::CommandEnvelope::new(owner,tick,command);
        runtime.simulation.apply_house_order_groups(vec![vec![envelope]],&runtime.resources.rules,
            &mut vera20k_core::sim::world::FrameEffects::default());
        true
    }
}

impl crate::host::CoordinatedHooks<Engine> for Lane {
    fn begin(&mut self,driver:&mut Engine,frame:u64,gate:&mut crate::frame_gate::Owner)->Result<()> {Lane::begin(self,driver,frame,gate)}
    fn stage(&mut self,driver:&mut Engine,frame:u64)->Result<()> {Lane::stage(self,driver,frame)}
    fn commit(&mut self,frame:u64)->Result<()> {Book::commit(&self.shared,frame)}
}

/// Prepared native owners and a local capability. No frame runs before
/// all region boot metadata has been verified and the Book initialized.
pub struct Prepared {
    tasks:Vec<crate::federation::Pending<crate::federation::RegionReport>>,
    control:crate::frame_gate::Controller,
    shared:Shared,
    seats:Vec<Seat>,
    grid:Grid,
    limit:u64,
}
/// Launcher-only capability: no socket command can stop the game. A parent
/// stdin stop/EOF picks a common committed boundary, never an owner tick.
#[derive(Clone)]
pub struct StopHandle{control:crate::frame_gate::Controller,shared:Shared}
impl StopHandle{
    pub fn request_stop(&self)->u64{
        if let Ok(mut b)=lock(&self.shared){b.closing=true;}
        self.control.request_stop()
    }
    pub fn requested(&self)->bool{self.control.stop_target().is_some()}
}
impl Prepared {
    pub fn stop_handle(&self)->StopHandle{StopHandle{control:self.control.clone(),shared:self.shared.clone()}}
    pub fn run(mut self)->Result<crate::federation::Report>{
        let start=std::time::Instant::now();
        let result=crate::federation::execute(std::mem::take(&mut self.tasks),crate::federation::Mode::Playable);
        let regions=match result {
            Ok(regions)=>regions,
            Err(error)=>{
                if let Ok(mut b)=lock(&self.shared){b.failed=true;}
                return Err(self.control.abort(error));
            }
        };
        let committed=lock(&self.shared)?.committed;
        let expected=self.control.stop_target().unwrap_or(self.limit);
        if committed!=expected||self.control.committed()!=expected
            ||regions.iter().any(|r|r.report.final_projection.committed_frames!=expected){

            if let Ok(mut b)=lock(&self.shared){b.failed=true;}
            return Err(self.control.abort("playable final watermark mismatch".into()));
        }
        // Final standings describe this committed prefix. Orders queued for
        // a later frame must not be interpreted as executed.
        {let mut b=lock(&self.shared)?;b.closing=true;b.limit=committed;}
        Ok(crate::federation::Report{elapsed:start.elapsed(),seats:self.seats.clone(),regions,grid:Some(self.grid)})
    }
}
impl Drop for Prepared {
    fn drop(&mut self){
        if !self.tasks.is_empty(){
            self.control.abort("prepared playable session cancelled".into());
            if let Ok(mut b)=lock(&self.shared){b.failed=true;}
            crate::federation::cancel(std::mem::take(&mut self.tasks));
        }
    }
}

/// Loads ordinary regional Simulation instances with competitive seat counts.
/// In regions other than home, the native local seat is an observer, not
/// counted as a competitor. No remote clients or arbitrary map profiles yet.
pub fn prepare(loads:Vec<crate::LoadConfig>,config:crate::RunConfig,grid:Grid,match_id:u64)->Result<(Prepared,Client)> {
    prepare_benchmark(loads,config,grid,match_id,false,false,None,None)
}

/// Opt-in headless benchmark controls, not a production scheduler.
pub fn prepare_benchmark(loads:Vec<crate::LoadConfig>,config:crate::RunConfig,grid:Grid,match_id:u64,serial_native:bool,activity:bool,pressure:Option<Pressure>,fixture:Option<FixtureSpec>)->Result<(Prepared,Client)> {
    use crate::federation::{prepare_with_ready,cancel,validate_grid,RegionReport};
    let limit=config.max_frames.ok_or("11K requires finite frames")?.get();
    if limit>1_000_000 || loads.len()!=grid.count()
        || loads.iter().any(|l|l.computers==0 || l.computers>119 || l.passive_local) {
        return Err("invalid playable owner configuration".into());
    }
    let seats=roster(&loads.iter().map(|l|l.computers).collect::<Vec<_>>());
    if seats.len()>120 || loads.iter().any(|l|l.computers>30) || loads[0].computers>29 {
        return Err("11K supports at most 120 competitors and 30 AI per region".into());
    }
    if pressure.is_some_and(|p|!activity || p.start==0 || p.end<p.start || p.end>=limit || p.interval==0 || !(1..=32).contains(&p.units) || grid.world().width/grid.pitch()<2) {
        return Err("invalid benchmark pressure window (requires activity, horizontal neighbors and 1..32 units)".into());
    }
    if let Some(spec)=fixture{
        if !activity||pressure.is_some(){return Err("fixture requires activity and excludes live pressure".into());}
        spec.validate(grid,limit)?;
    }
    if grid.padding()!=0&&(config.paced||!activity){
        return Err("padded owners require unpaced activity benchmark".into());
    }
    if (activity || serial_native) && (config.paced || limit>100_000) {
        return Err("benchmark controls require unpaced <=100000 frames".into());
    }
    let(control,tickets)=crate::frame_gate::Controller::with_serial_native(loads.len(),limit,serial_native)?;
    let shared=Arc::new(std::sync::OnceLock::<Shared>::new());
    let mut tasks=Vec::new();let mut players=Vec::new();let mut initial=Vec::new();
    let mut profile:Option<HomeProfile>=None;let mut profiles=BTreeMap::new();let mut proxies=Vec::new();let mut gate_boots=Vec::new();let mut player_boots=Vec::new();let mut contents=Vec::new();let mut home_focus=None;
    for (region,(load,ticket)) in loads.into_iter().zip(tickets).enumerate(){
        let assigned:Vec<_>=seats.iter().filter(|s|s.region==region).copied().collect();
        let common=shared.clone();
        let home_profile=profile.clone();
        let loaded=prepare_with_ready(region,move||{
            let (mut runtime,map_hash)=crate::engine::load_region(&load,region!=0,true)?;
            // Content identity is the source map/assets/rules used by the
            // non-simulating client's bootstrap, not the server-only FFA policy.
            let content=[map_hash,runtime.resources.rules.simulation_config_hash()];
            crate::engine::enable_fixed_ffa(&mut runtime)?;
            validate_grid(&runtime,Some(grid),region)?;
            if grid.padding()!=0{
                let guard=grid.overlap_column(region);
                let cells:Vec<_>=guard.iter().map(|c|(c.x,c.y)).collect();
                runtime.simulation.federation_seal_overlap(&cells,&runtime.resources.rules)?;
                audit_padded_owner(&runtime,grid,region,&guard,&grid.owner_perimeter())?;
            }
            let (boot,ids)=crate::live::inspect_boot(&runtime,region,load.computers)?;
            let mut bindings=Vec::new();let mut resolved=Vec::new();let mut local_profiles=Vec::new();
            for seat in assigned{
                let house=*ids.get(seat.local_slot).ok_or("missing house binding")?;
                let state=runtime.simulation.houses().get(&house).ok_or("missing competitive house")?;
                if state.is_human()!=(seat.kind==SeatKind::Local)
                    || runtime.simulation.session().is_observer_house(house){
                    return Err("competitive house role mismatch".into());
                }
                bindings.push((house,seat.global_id));
                local_profiles.push((seat.global_id,HomeProfile::read_house(&runtime,house)?));
                resolved.push(Player{seat,native_house:boot.houses[seat.local_slot].clone()});
            }
            runtime.simulation.enable_federation_global_rules(&runtime.resources.rules)?;
            let (profile,proxy)=if region==0{
                (Some(HomeProfile::read(&runtime)?),None)
            }else{
                let proxy=NativeProxy::provision(&mut runtime,0,home_profile.ok_or("missing home profile")?,true)?;
                runtime.simulation.federation_enable_foreign_wallet(proxy.id)?;
                runtime.simulation.federation_enable_human_proxy_viewer(proxy.id)?;
                bindings.push((proxy.id,0));
                (None,Some(crate::identity::ProxyBinding{region,player:0,native_house:proxy.name}))
            };
            let mut gates=BTreeMap::<usize,Vec<Candidate>>::new();
            for peer in 0..grid.count(){
                if crate::border::strip(grid,region,peer).is_some(){
                    gates.insert(peer,crate::native_probe::candidates(grid,region,peer,|cell|crate::native_probe::accepts(&runtime,cell)));
                }
            }
            let mut engine=Engine::new(runtime)?;
            engine.runtime_mut().simulation.enable_federation_lifecycle();
            engine.runtime_mut().simulation.enable_federation_impacts(impact::window(grid,region));
            let focus=if region==0&&config.paced{
                let house=bindings.iter().find(|(_,p)|*p==0).map(|(h,_)|*h);
                engine.runtime().simulation.entities().values_sorted().filter(|a|Some(a.owner())==house)
                    .find_map(|a|grid.project(0,LocalCell{x:a.position.rx(),y:a.position.ry()}))
                    .map(|c|wire::Cell{u:c.u,v:c.v})
            }else{None};
            let initial=capture(&mut engine,&bindings)?;
            global::validate_ffa(&engine,&bindings)?;
            let player_boot=global::capture(&mut engine,&bindings)?;
            Ok((move||{
                let book=common.get().ok_or("playable coordinator not initialized")?.clone();
                let lane=Lane::new(region,bindings,book)?;
                let host=crate::AuthorityHost::from_playable_engine(engine);
                let start=std::time::Instant::now();
                let(report,samples,cells)=host.run_playable_sampled(config,ticket,true,Some(lane))?;
                Ok(RegionReport{region,elapsed:start.elapsed(),report,samples,cells})
            },(resolved,initial,profile,proxy,gates,local_profiles,player_boot,content,focus)))
        });
        match loaded{
            Ok((task,(resolved,delta,source,proxy,gates,local_profiles,player_boot,content,focus)))=>{
                tasks.push(task);players.extend(resolved);initial.push(delta);gate_boots.push(gates);profiles.extend(local_profiles);player_boots.push(player_boot);contents.push(content);if focus.is_some(){home_focus=focus;}
                if source.is_some(){profile=source;}if let Some(proxy)=proxy{proxies.push(proxy);}
            }
            Err(error)=>{control.abort(error.clone());cancel(tasks);return Err(error);}
        }
    }
    let book=match Book::new_with_travel(grid,players,match_id,limit,initial,&proxies,Travel::new(travel::build_gates(grid,gate_boots))){
        Ok(book)=>book,Err(error)=>{control.abort(error.clone());cancel(tasks);return Err(error);}
    };
    {
        let mut b=lock(&book)?;
        if activity { b.activity=Some(Vec::with_capacity(limit as usize)); }
        b.pressure=pressure;
        if let Some(spec)=fixture{
            match fixture::State::new(spec,grid,&b.travel){
                Ok(state)=>b.fixture=Some(state),
                Err(e)=>{control.abort(e.clone());cancel(tasks);return Err(e);}
            }
        }
        b.profiles=profiles;
        b.view_allowed=config.paced;
        b.content=Some(wire::Manifest{version:wire::VERSION,session:match_id,cols:grid.world().width/grid.pitch(),
            rows:grid.world().height/grid.pitch(),tile_size:grid.size(),content:contents,world_content:None,home_focus});
        let book=&mut *b;
        if let Err(error)=book.ledger.initialize(&book.directory,player_boots){
            control.abort(error.clone());cancel(tasks);return Err(error);
        }
    }
    let client=match Book::attach(&book){
        Ok(client)=>client,Err(error)=>{control.abort(error.clone());cancel(tasks);return Err(error);}
    };
    if shared.set(book.clone()).is_err(){control.abort("duplicate book".into());cancel(tasks);return Err("duplicate book".into());}
    Ok((Prepared{tasks,control,shared:book,seats,grid,limit},client))
}

#[cfg(test)]
pub(crate) fn socket_fixture()->Client{
    let grid=Grid::new(2,1,32).unwrap();
    let players=roster(&[1,2]).into_iter().map(|seat|Player{
        seat,native_house:format!("House{}",seat.local_slot)}).collect();
    let book=Book::new(grid,players,91,10,vec![Delta{full:true,changes:vec![]},Delta{full:true,changes:vec![]}]).unwrap();
    {
        let mut b=lock(&book).unwrap();b.view_allowed=true;
        b.content=Some(wire::Manifest{version:wire::VERSION,session:91,cols:2,rows:1,tile_size:32,
            content:vec![[1,2],[3,2]],world_content:None,home_focus:None});
    }
    Book::attach(&book).unwrap()
}

#[cfg(test)]
mod tests{
    use super::*;
    fn delta(full:bool,records:&[(u64,Option<usize>)])->Delta{
        Delta{full,changes:records.iter().map(|&(local_id,player)|Change{
            local_id,value:Some((player,"TEST".into()))}).collect()}
    }
    fn fixture()->(Shared,Client){
        let grid=Grid::new(2,1,32).unwrap();
        let players=roster(&[1,2]).into_iter().map(|seat|Player{
            seat,native_house:format!("House{}",seat.local_slot)}).collect();
        let book=Book::new(grid,players,91,10,vec![delta(true,&[(7,Some(0)),(9,Some(1)),(10,None)]),
            delta(true,&[(7,Some(2))])]).unwrap();
        let client=Book::attach(&book).unwrap();
        (book,client)
    }
    #[test]
    fn competitive_roster_is_one_human_119_ai(){
        let seats=roster(&[29,30,30,30]);
        assert_eq!(seats.len(),120);
        assert_eq!(seats.iter().filter(|s|s.kind==SeatKind::Local).count(),1);
        assert_eq!(seats.iter().filter(|s|s.kind==SeatKind::Computer).count(),119);
        assert!(seats.iter().filter(|s|s.region!=0).all(|s|s.local_slot!=0));
    }
    #[test]
    fn lifecycle_preserves_capture_identity_and_refuses_stale_epochs(){
        let(book,client)=fixture();
        let actor=client.own_actors().unwrap()[0].route;
        {
            let mut b=lock(&book).unwrap();
            assert_ne!(actor.id,b.directory.by_native(NativeKey{region:1,local_id:7}).unwrap().unwrap().id);
            b.apply(0,delta(false,&[(7,Some(1)),(10,Some(0))])).unwrap();
            let captured=b.directory.current(actor.id).unwrap();
            assert_eq!(captured.epoch,1);assert_eq!(captured.player,1);
            assert!(b.directory.route(0,actor.id,0).is_err());
            let recovered=b.directory.by_native(NativeKey{region:0,local_id:10}).unwrap().unwrap();
            assert_eq!(recovered.epoch,1);
            b.apply(0,Delta{full:false,changes:vec![Change{local_id:7,value:None}]}).unwrap();
            assert!(b.directory.current(actor.id).is_err());
            b.apply(0,delta(false,&[(7,Some(0))])).unwrap();
            assert_ne!(b.directory.by_native(actor.native).unwrap().unwrap().id,actor.id);
        }
    }
    #[test]
    fn tick_assignment_receipts_and_duplicate_rejection(){
        let(book,client)=fixture();let r=client.own_actors().unwrap()[0].route;
        let order=Intent::Stop{actor:r.id,epoch:r.epoch};
        let a=client.submit(1,order.clone()).unwrap();assert_eq!(a.frame,2);
        assert!(client.submit(1,order).is_err());
        assert!(Book::begin(&book,0,1).unwrap().0.is_empty());
        for region in 0..2{Book::stage(&book,region,1,delta(false,&[]),vec![]).unwrap();}
        Book::commit(&book,1).unwrap();
        let(orders,refused)=Book::begin(&book,0,2).unwrap();
        assert_eq!(orders.len(),1);assert!(refused.is_empty());
        assert!(Book::begin(&book,1,2).unwrap().0.is_empty());
        Book::stage(&book,0,2,delta(false,&[]),vec![Receipt{admission:a,admitted:true}]).unwrap();
        assert!(client.take_receipts().unwrap().is_empty());
        Book::stage(&book,1,2,delta(false,&[]),vec![]).unwrap();
        Book::commit(&book,2).unwrap();
        assert_eq!(client.take_receipts().unwrap(),vec![Receipt{admission:a,admitted:true}]);
        assert_eq!(client.committed().unwrap(),2);
        client.detach().unwrap();assert!(client.committed().is_err());
    }
    #[test]
    fn command_is_revalidated_at_assigned_frame(){
        let(book,client)=fixture();let r=client.own_actors().unwrap()[0].route;
        let a=client.submit(1,Intent::Stop{actor:r.id,epoch:r.epoch}).unwrap();
        Book::stage(&book,0,1,delta(false,&[(7,Some(1))]),vec![]).unwrap();
        Book::stage(&book,1,1,delta(false,&[]),vec![]).unwrap();
        Book::commit(&book,1).unwrap();
        let(orders,receipts)=Book::begin(&book,0,2).unwrap();
        assert!(orders.is_empty());assert_eq!(receipts,vec![Receipt{admission:a,admitted:false}]);
    }
    #[test]
    fn incomplete_commit_fails_closed(){
        let(book,client)=fixture();
        Book::stage(&book,0,1,delta(false,&[]),vec![]).unwrap();
        assert!(Book::commit(&book,1).is_err());assert!(client.committed().is_err());
    }
}

impl crate::session::SessionAuthority for Client {
    type Order = Intent;
    fn backend(&self) -> crate::session::Backend { crate::session::Backend::RegionalExperimental }
    fn committed(&self) -> Result<u64> { Client::committed(self) }
    fn admit(&self, sequence:u64, order:Intent) -> Result<Admission> { self.submit(sequence,order) }
}
