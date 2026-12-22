// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12N opt-in evidence from the actual 12M durable writer. No alternative
//! rules, mutated fixtures, or authority publication. A run without a final
//! footer and COMPLETE marker is not successful evidence.
use std::{collections::{BTreeMap,BTreeSet},fs::{self,File},io::{BufWriter,Write},path::{Path,PathBuf}};
use serde_json::{Value,json};
use vera20k_core::sim::world::{
    native_global::NativeGlobalAuditEvent,
    native_region_combat::{NativeDamageTarget,NativeRegionCombatEvent},
};
use crate::native_server::{CommandReceipt,DurableFrame,NativeServer,ServerMode};

const SCHEMA:&str="12N-native-v1";
type ActorRegions=BTreeMap<u64,u16>;

/// Extra diagnostic work is deliberately outside the measured durable
/// advance, and can be disabled altogether for a separate timing run.
fn census(server:&NativeServer,previous:&ActorRegions)->Result<(Value,ActorRegions),String>{
    let authority=server.acceptance_authority()?;
    let (sim,_)=authority.acceptance_inputs();
    let snap=authority.snapshot();
    let mut regions=vec![0usize;authority.map().regions().len()];
    let mut types=BTreeMap::<String,usize>::new();
    let mut categories=BTreeMap::<String,usize>::new();
    let mut current=ActorRegions::new();
    // These are live association-state observations, not evidence that
    // an attach/detach action happened during this particular frame.
    let mut associations:BTreeMap<&str,usize>=["miner","bomb","spawn_manager","enslaved",
        "passenger","garrison","mind_control","parasite","fully_cloaked","disguised",
        "tethered","deployed","active_teams"].into_iter().map(|name|(name,0)).collect();
    associations.insert("active_teams",authority.global_snapshot().active_teams);
    for (id,actor) in sim.entities().iter_sorted(){
        let row=snap.entities.get(&id).ok_or("acceptance actor missing committed census")?;
        if row.alive&&!row.pending_delete{
            for (key,active) in [
                ("miner",sim.miner(id).is_some()),("bomb",sim.has_bomb(id)),
                ("spawn_manager",sim.spawn_manager(id).is_some()),("enslaved",actor.is_enslaved()),
                ("passenger",actor.passenger_role().inside_transport().is_some()),
                ("garrison",!actor.passenger_role().occupants().is_empty()),
                ("mind_control",actor.capture_manager().is_some_and(|m|!m.nodes().is_empty())),
                ("parasite",actor.parasite().eater().is_some()||actor.parasite().class().is_some_and(|p|p.victim().is_some())),
                ("fully_cloaked",actor.cloak().is_some_and(|c|c.is_fully_cloaked())),
                ("disguised",actor.disguise_state().is_some_and(|d|d.disguised())),
                ("tethered",actor.is_tethered()),("deployed",actor.is_deployed()),
            ]{
                if active{*associations.get_mut(key).expect("known association")+=1;}
            }
        }
        if !row.alive||!row.live||row.limbo||row.pending_delete{continue;}
        *types.entry(sim.resolve(row.type_id).to_owned()).or_default()+=1;
        *categories.entry(format!("{:?}",row.category)).or_default()+=1;
        if row.category.is_foot(){
            if let Some((owner,_))=authority.map().owned_at((actor.position.rx(),actor.position.ry())){
                regions[usize::from(owner)]+=1;
                current.insert(id,owner);
            }
        }
    }
    let crossed=current.iter().filter(|(id,owner)|previous.get(*id).is_some_and(|old|old!=*owner)).count();
    let factory_products=snap.factories.iter().filter(|f|f.product.is_some()).count();
    let owner_hashes: BTreeMap<_,_>=sim.state_hash_owners().into_iter().collect();
    Ok((json!({"owner_hashes":owner_hashes,"types":types,"categories":categories,
        "region_foot":regions,"foot_crossings":crossed,"factory_products":factory_products,"associations":associations,
        "actors":snap.entities.len()}),current))
}

fn activity(server:&NativeServer,frame:&DurableFrame,diagnostic:bool)->Result<Value,String>{
    let a=server.acceptance_authority()?;
    let (sim,_)=a.acceptance_inputs();
    let p=&frame.native;
    let mut house=0usize;let mut strategy=0usize;let mut team=0usize;
    for event in &p.global.audit{
        match event{
            NativeGlobalAuditEvent::HouseCompleted{..}=>house+=1,
            NativeGlobalAuditEvent::StrategyCompleted{..}=>strategy+=1,
            NativeGlobalAuditEvent::TeamDriverVisited{..}=>team+=1,
        }
    }
    let regional=match (&p.regional_phase,&p.regional_combat,&p.regional_effects){
        (None,None,None)=>Value::Null,
        (Some(m),Some(c),Some(e))=>{
            let mut impacts=0usize;let mut receivers=0usize;
            let mut participants=BTreeSet::<(u16,u16,u64,u64)>::new();
            let mut observed=BTreeSet::<(&str,String)>::new();
            for event in &c.events{
                match event{
                    NativeRegionCombatEvent::ImpactBegin(route)=>{
                        impacts+=1;
                        if diagnostic{
                            let payload=&route.detonation.payload;
                            observed.insert(("warhead",sim.resolve(payload.warhead).to_owned()));
                            if let Some(id)=payload.installed_weapon(){observed.insert(("weapon",sim.resolve(id).to_owned()));}
                            if let Some(id)=payload.projectile_type(){observed.insert(("projectile",sim.resolve(id).to_owned()));}
                        }
                    }
                    NativeRegionCombatEvent::ReceiverBegin(route)=>{
                        receivers+=1;
                        if diagnostic{
                            observed.insert(("warhead",sim.resolve(route.warhead).to_owned()));
                            if let (Some(from),Some(to),Some(attacker),NativeDamageTarget::Entity(target))=
                                (route.attacker_owner,route.receiver_owner,route.attacker,route.target){
                                if from!=to{participants.insert((from,to,attacker,target));}
                            }
                        }
                    }
                    _=>{}
                }
            }
            let launches=e.audit.clicks.iter().filter(|x|x.called_launch).count();
            if diagnostic{
                for click in e.audit.clicks.iter().filter(|x|x.called_launch){
                    observed.insert(("superweapon",sim.resolve(click.sw_type).to_owned()));
                }
            }
            json!({"movement":m.movement.candidates,"admission":m.admission.logic_entries,
                "dummy_deferred":m.movement.batches.iter().map(|x|x.dummy_deferred).sum::<usize>(),
                "cross_flights":c.cross_region_flights,"cross_impacts":c.cross_region_impacts,
                "cross_receivers":c.cross_region_receivers,"impacts":impacts,"receivers":receivers,
                "stages":e.audit.stages.len(),"animations":e.audit.anim_dispatch.len(),
                "radiation_sites":e.audit.radiation.len(),"sw_called_launch":launches,
                "participants":participants,"observed":observed})
        }
        _=>return Err("incomplete regional acceptance receipt".into()),
    };
    Ok(json!({"house":house,"strategy":strategy,"team":team,"born":p.delta.born.len(),
        "retired":p.delta.retired.len(),"footprint":p.delta.footprint_changes.len(),
        "cells":p.map.cells.len(),"halo":p.map.cells.iter().map(|x|x.halo_writes).sum::<usize>(),
        "wallet":p.global.delta.wallet_changes.len(),"production":p.global.delta.production_changed,
        "alliances":p.global.delta.alliances_added.len()+p.global.delta.alliances_removed.len(),
        "team_changed":p.global.delta.team_state_changed,"regional":regional}))
}

pub struct EvidenceWriter{
    dir:PathBuf,
    writer:BufWriter<File>,
    diagnostic:bool,
    previous:ActorRegions,
    frontier:u64,
    start:u64,
    requested:u64,
    regional:bool,
}

impl EvidenceWriter{
    /// A new directory per run/segment avoids accidentally blessing stale
    /// traces. The same executable and journal can be used for replay.
    pub fn create(dir:&Path,server:&NativeServer,workers:usize,requested:u64,
        regional:bool,diagnostic:bool,schedule_hash:[u8;32])->Result<Self,String>{
        if requested==0||requested>100_000||workers==0{
            return Err("acceptance needs a finite positive frame budget <= 100000".into());
        }
        let a=server.acceptance_authority()?;
        let (_,rules)=a.acceptance_inputs();
        let catalog=crate::stock_oracle::catalog_rules(rules);
        let houses:Vec<_>=a.global_snapshot().houses.iter().map(|h|
            json!({"owner":h.owner.index(),"name":h.name,"human":h.human,"passive":h.passive,
                "bot":h.bot_seat,"profile":format!("{:?}",h.ai_profile),
                "difficulty":h.difficulty.table_index()})).collect();
        fs::create_dir(dir).map_err(|e|format!("new acceptance directory: {e}"))?;
        fs::write(dir.join("catalog.csv"),catalog).map_err(|e|e.to_string())?;
        let writer=BufWriter::new(File::create(dir.join("trace.jsonl")).map_err(|e|e.to_string())?);
        let start=server.view().committed;
        let (sample,previous)=if diagnostic{census(server,&ActorRegions::new())?}else{(Value::Null,ActorRegions::new())};
        let mut this=Self{dir:dir.into(),writer,diagnostic,previous,frontier:start,start,requested,regional};
        this.line(&json!({"kind":"start","schema":SCHEMA,"identity":server.acceptance_identity(),
            "workers":workers,"regional":regional,"diagnostic":diagnostic,"requested":requested,
            "schedule":schedule_hash,"houses":houses,"boundary":server.acceptance_boundary()?,
            "sample":sample}))?;
        Ok(this)
    }
    fn line(&mut self,value:&Value)->Result<(),String>{
        serde_json::to_writer(&mut self.writer,value).map_err(|e|e.to_string())?;
        self.writer.write_all(b"\n").map_err(|e|e.to_string())
    }
    pub fn commit(&mut self,server:&NativeServer,frame:&DurableFrame,management:&[CommandReceipt],
        elapsed_ns:u64)->Result<(),String>{
        let tick=frame.view.committed;
        if self.frontier.checked_add(1)!=Some(tick)||server.view()!=frame.view
            ||tick-self.start>self.requested||frame.native.regional_phase.is_some()!=self.regional{
            return Err("acceptance commit frontier or mode mismatch".into());
        }
        let (sample,previous)=if self.diagnostic{census(server,&self.previous)?}else{(Value::Null,ActorRegions::new())};
        let activity=activity(server,frame,self.diagnostic)?;
        self.line(&json!({"kind":"commit","tick":tick,"boundary":server.acceptance_boundary()?,
            "native":&frame.record,"management":management,"receipts":&frame.committed_orders,
            "elapsed_ns":elapsed_ns,"sample":sample,"activity":activity}))?;
        self.previous=previous;self.frontier=tick;
        Ok(())
    }
    /// A no-commit native end may consume management requests, but cannot
    /// masquerade as a committed tick or a completed requested frame budget.
    pub fn finish(mut self,server:&NativeServer,management:&[CommandReceipt])->Result<(),String>{
        let v=server.view();
        let frames=self.frontier-self.start;
        if v.uncertain||v.committed!=self.frontier||
            !(v.mode==ServerMode::Paused&&frames==self.requested&&!v.match_ended
                ||v.mode==ServerMode::Stopped&&frames<self.requested&&v.match_ended){
            return Err("acceptance run ended outside a durable stopping boundary".into());
        }
        self.line(&json!({"kind":"finish","tick":self.frontier,"frames":frames,
            "reason":if v.match_ended{"MatchEnded"}else{"Limit"},
            "terminal":server.acceptance_terminal(),"management":management,
            "boundary":server.acceptance_boundary()?}))?;
        self.writer.flush().map_err(|e|e.to_string())?;
        self.writer.get_ref().sync_all().map_err(|e|e.to_string())?;
        fs::write(self.dir.join("COMPLETE"),format!("{SCHEMA}\n")).map_err(|e|e.to_string())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{native_lifecycle::tests::{regional_single,terminal_single},
        native_server::{AdvanceResult,ServerConfig,StartupIdentity},
        native_server_journal::tests::TempDir};
    fn source()->StartupIdentity{
        StartupIdentity{build:[2;32],map_hash:42,seed:17,computers:2,mode_id:1}
    }
    fn config(regional:bool)->ServerConfig{ServerConfig{tick_ms:33,numeric_demand:512,regional}}
    fn rows(dir:&Path)->Vec<Value>{
        fs::read_to_string(dir.join("trace.jsonl")).unwrap().lines()
            .map(|line|serde_json::from_str(line).unwrap()).collect()
    }
    #[test]
    fn native_acceptance_actual_ordinary_and_regional_committed_evidence(){
        let tmp=TempDir::new();
        let mut outputs=Vec::new();
        for regional in [false,true]{
            let name=if regional{"regional"}else{"ordinary"};
            let dir=tmp.0.join(name);
            let (authority,_,_,_)=regional_single();
            let mut server=NativeServer::create(&tmp.0.join(format!("{name}.journal")),authority,source(),config(regional)).unwrap();
            let mut evidence=EvidenceWriter::create(&dir,&server,1,3,regional,true,[0;32]).unwrap();
            assert!(!dir.join("COMPLETE").exists());
            for _ in 0..3{
                let AdvanceResult::Committed(frame)=server.advance().unwrap()else{panic!("fixture ended")};
                evidence.commit(&server,&frame,&[],123).unwrap();
            }
            server.pause().unwrap();
            evidence.finish(&server,&[]).unwrap();
            assert_eq!(fs::read_to_string(dir.join("COMPLETE")).unwrap(),"12N-native-v1\n");
            outputs.push(rows(&dir));
        }
        let (ordinary,regional)=(&outputs[0],&outputs[1]);
        assert_eq!(ordinary.len(),5);
        assert_eq!(ordinary[0]["identity"],regional[0]["identity"]);
        for tick in 1..=3{
            assert_eq!(ordinary[tick]["boundary"],regional[tick]["boundary"]);
            assert_eq!(ordinary[tick]["native"],regional[tick]["native"]);
            assert_eq!(ordinary[tick]["sample"],regional[tick]["sample"]);
            assert!(ordinary[tick]["activity"]["regional"].is_null());
            assert_eq!(regional[tick]["activity"]["regional"]["stages"],21);
        }
    }
    #[test]
    fn native_acceptance_terminal_does_not_add_frame_and_timing_omits_census(){
        let tmp=TempDir::new();
        let mut server=NativeServer::create(&tmp.0.join("journal"),terminal_single(),source(),config(true)).unwrap();
        let dir=tmp.0.join("ending");
        let evidence=EvidenceWriter::create(&dir,&server,1,2,true,false,[0;32]).unwrap();
        assert!(matches!(server.advance().unwrap(),AdvanceResult::MatchEnded(_)));
        evidence.finish(&server,&[]).unwrap();
        let output=rows(&dir);
        assert_eq!(output.len(),2);
        assert!(output[0]["sample"].is_null());
        assert_eq!(output[1]["reason"],"MatchEnded");
        assert_eq!(output[1]["frames"],0);
        assert_eq!(output[1]["terminal"]["frontier"],0);
    }
}
