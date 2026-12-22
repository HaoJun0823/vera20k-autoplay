//! AP119: observed capital latency. The Broker owns purchase transitions;
//! these bounded witnesses never authorize purchases or issue commands.
use std::collections::BTreeMap;
use crate::{rules::{object_type::ObjectCategory,ruleset::RuleSet},
    sim::{command_feedback::{AttemptId,ConversionKind},control::{knowledge_query::Provider,observation::Observation},
        production::ProductionCategory}};
use vera20k_skylyn_core::{contracts::{DemandRef,PurchaseId},decision::Goal,
    operation::{ProductionClock,ProductionPurpose},procurement::Ticket};

#[derive(Debug,Clone,Copy)]
pub(super) struct Intent {
    pub selection:Option<(Goal,u64,u64,u64)>,
    pub estimated_ticks:u64,
    pub focus:Option<(u16,u16)>,
    pub worker_bay:Option<u64>,
}
#[derive(Debug,Clone,Copy)]
struct Active{
    origin:ProductionPurpose,product:Provider,clock:ProductionClock,
    deploy:Option<(AttemptId,u64)>,
    fire:Option<(u64,u64,Option<i32>,Option<i32>)>,
    worker_bay:Option<u64>,
}
#[derive(Debug,Clone,Copy)]
struct Yard{purchase:PurchaseId,at:u64,cell:(u16,u16)}
#[derive(Debug,Default)]
pub(super) struct Book{
    owner:Option<crate::sim::intern::InternedId>,
    quotes:BTreeMap<PurchaseId,Intent>,
    active:BTreeMap<u64,Active>,
    yards:BTreeMap<u64,Yard>,
    bays:BTreeMap<u64,u64>,
    worker_retry:BTreeMap<u64,u64>,
    waits:BTreeMap<Goal,(DemandRef,&'static str,u64,u64)>,
}
const SERVICE_LIMIT:u64=10800;
impl Book{
    pub(super) fn propose(&mut self,obs:&Observation<'_>,id:PurchaseId,intent:Intent){
        log::info!("auto play: ap119_capital_quote {}",serde_json::json!({
            "tick":obs.tick(),"house":obs.house().index(),"purchase":id.0,
            "root":intent.selection.map(|(root,..)|format!("{root:?}")),
            "selected":intent.selection.map(|(_,since,_,_)|since),
            "estimated_native_ticks":intent.estimated_ticks,
            "tail":intent.selection.map(|(_,_,_,tail)|tail),
            "focus":intent.focus,"worker_bay":intent.worker_bay
        }));
        self.owner=Some(obs.house());
        self.quotes.insert(id,intent);
    }
    pub(super) fn retain_quotes(&mut self,mut live:impl FnMut(PurchaseId)->bool){
        self.quotes.retain(|id,_|live(*id));
    }
    pub(super) fn delivered(&mut self,rules:&RuleSet,obs:&Observation<'_>,actor:u64,
        t:Ticket<Provider,ProductionCategory>,origin:ProductionPurpose){
        let Some(intent)=self.quotes.remove(&t.id)else{return;};
        let Some((admitted,executed))=t.attempt.map(|a|a.issued_at).zip(t.executed_at)else{return;};
        let now=obs.tick();
        let Some(clock)=ProductionClock::new(intent.selection.map(|(_,since,_,_)|since),
            t.proposed_at,admitted,executed,now)else{return;};
        if self.active.contains_key(&actor){return;}
        log::info!("auto play: ap119_production_timeline {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"actor":actor,"purchase":t.id.0,
            "goal":format!("{:?}",origin.goal),"root":intent.selection.map(|(root,..)|format!("{root:?}")),
            "selected":clock.selected,"proposed":clock.proposed,"admitted":clock.admitted,
            "executed":clock.executed,"delivered":now,"estimated_native_ticks":intent.estimated_ticks,
            "selection_wait":clock.selected.map(|at|clock.proposed-at),
            "admission_wait":clock.admitted-clock.proposed,"execution_wait":clock.executed-clock.admitted,
            "native_delivery_wait":now-clock.executed,"tail":intent.selection.map(|(_,_,_,tail)|tail),
            "deadline":intent.selection.map(|(_,_,until,_)|until),"cost":t.quote.cost,
            "line":format!("{:?}",t.quote.line),"producer":t.quote.producer,
            "type_id":t.quote.product.type_id.index(),"focus":intent.focus,"worker_bay":intent.worker_bay
        }));
        if let Some(focus)=intent.focus{
            if let Some(at)=obs.observed_object_cell(actor){
                if let Some((&yard,_))=self.yards.iter().find(|(id,y)|obs.owns_object(**id)
                    &&super::advance::cell_distance(y.cell,focus)<=2
                    &&super::advance::cell_distance(y.cell,at)<=15){
                    self.bays.insert(actor,yard);
                }
            }
        }
        // Bound evidence collection even if a large army never fires.
        // Never discard a tracked expansion/worker to retain generic combat.
        if self.active.len()>=512{
            if let Some((&old,_))=self.active.iter().filter(|(_,a)|a.worker_bay.is_none()
                &&a.origin.goal!=Goal::Expansion).min_by_key(|(_,a)|a.clock.delivered){
                if let Some(a)=self.active.remove(&old){
                    log::info!("auto play: ap119_production_unserved {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":old,"purchase":a.origin.purchase.0,
                        "reason":"EvidenceCapacity","age":now.saturating_sub(a.clock.delivered)}));
                }
            }else{
                log::info!("auto play: ap119_production_unserved {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":actor,"purchase":origin.purchase.0,
                    "reason":"EvidenceCapacity","age":0}));
                return;
            }
        }
        self.active.insert(actor,Active{origin,product:t.quote.product,clock,deploy:None,
            fire:None,worker_bay:intent.worker_bay});
        if let Some(factory)=obs.own_factory_handoff(rules,actor).filter(|&id|obs.owns_object(id)){
            self.service(obs,factory,"NativeProductHandoff",Some(actor));
        }
    }
    fn service(&mut self,obs:&Observation<'_>,actor:u64,kind:&str,subject:Option<u64>){
        let Some(a)=self.active.get_mut(&actor)else{return;};
        if !a.clock.first_service(obs.tick()){return;}
        log::info!("auto play: ap119_production_service {}",serde_json::json!({
            "tick":obs.tick(),"house":obs.house().index(),"actor":actor,"purchase":a.origin.purchase.0,
            "goal":format!("{:?}",a.origin.goal),"kind":kind,"subject":subject,
            "delivery_to_service":obs.tick()-a.clock.delivered,
            "selected_to_service":a.clock.selected.map(|at|obs.tick()-at),
            "intended_bay":a.worker_bay
        }));
        self.active.remove(&actor);
    }
    pub(super) fn deploy_admitted(&mut self,actor:u64,attempt:AttemptId,now:u64){
        if let Some(a)=self.active.get_mut(&actor){
            a.deploy=Some((attempt,now));
        }
    }
    pub(super) fn mining_witness(&mut self,obs:&Observation<'_>,worker:u64,bay:u64){
        if self.owner!=Some(obs.house()){return;}
        if let Some(intended)=self.worker_destination(worker).filter(|&id|id!=bay){
            // The worker is earning elsewhere. Do not buy a procession of
            // replacement trucks or interrupt that healthy trip.
            self.worker_retry.insert(intended,obs.tick().saturating_add(1800));
        }
        self.service(obs,worker,"OreDockIncomeWitness",Some(bay));
        self.service(obs,bay,"OreDockIncomeWitness",Some(worker));
        if let Some(yard)=self.bays.remove(&bay){
            if let Some(y)=self.yards.remove(&yard).filter(|_|obs.owns_object(yard)){
                self.bays.retain(|_,id|*id!=yard);
                log::info!("auto play: ap119_expansion_income {}",serde_json::json!({
                    "tick":obs.tick(),"house":obs.house().index(),"yard":yard,"bay":bay,
                    "worker":worker,"maker_purchase":y.purchase.0,"deployed":y.at,
                    "deployment_to_income":obs.tick().saturating_sub(y.at)
                }));
            }
        }
    }
    pub(super) fn managed_witness(&mut self,obs:&Observation<'_>,master:u64){
        if self.owner!=Some(obs.house()){return;}
        self.service(obs,master,"ManagedOreIncomeWitness",None);
    }
    pub(super) fn worker_pending(&self,bay:u64,now:u64)->bool{
        self.worker_retry.get(&bay).is_some_and(|&until|now<until)
            ||self.quotes.values().any(|q|q.worker_bay==Some(bay))
            ||self.active.values().any(|a|a.worker_bay==Some(bay)
                &&now.saturating_sub(a.clock.delivered)<SERVICE_LIMIT)
    }
    pub(super) fn worker_destination(&self,actor:u64)->Option<u64>{
        self.active.get(&actor)?.worker_bay
    }
    pub(super) fn wait(&mut self,obs:&Observation<'_>,goal:Goal,demand:DemandRef,status:&'static str)->u64{
        let now=obs.tick();
        let first=self.waits.get(&goal).filter(|(d,s,_,last)|*d==demand&&*s==status
            &&now.saturating_sub(*last)<=60).map_or(now,|(_,_,first,_)|*first);
        self.waits.insert(goal,(demand,status,first,now));
        now-first
    }
    pub(super) fn observe(&mut self,rules:&RuleSet,obs:&Observation<'_>){
        let now=obs.tick();
        if now%15!=0{return;}
        self.worker_retry.retain(|bay,until|now<*until&&obs.owns_object(*bay));
        self.waits.retain(|_,(_,_,_,at)|now.saturating_sub(*at)<=600);
        self.yards.retain(|id,y|obs.owns_object(*id)&&now.saturating_sub(y.at)<SERVICE_LIMIT);
        self.bays.retain(|bay,yard|obs.owns_object(*bay)&&self.yards.contains_key(yard));
        // Only pending first-service receipts. No per-unit lifetime scan.
        // Expiration is censored, not successful service.
        let actors:Vec<_>=self.active.keys().copied().collect();
        for id in actors{
            let Some(a)=self.active.get(&id).copied()else{continue;};
            if let Some((attempt,at))=a.deploy.filter(|(_,at)|now.saturating_sub(*at)<900){
                if let Some(yard)=obs.conversion_result(attempt,id,ConversionKind::Deploy){
                    if obs.entity_type(rules,yard).is_some_and(|ty|ty.build_const_eligible()){
                        if a.origin.goal==Goal::Expansion{
                            if let Some(cell)=obs.observed_object_cell(yard){
                                self.yards.insert(yard,Yard{purchase:a.origin.purchase,at:now,cell});
                            }
                        }
                        self.service(obs,id,"NativeYardDeployment",Some(yard));continue;
                    }
                }
                // Conversion may remove the source before the destination exists.
                if now.saturating_sub(at)<120&&!obs.owns_object(id){continue;}
            }
            let expired=now.saturating_sub(a.clock.delivered)>=SERVICE_LIMIT;
            if expired||!obs.owns_object(id){
                if let Some(bay)=a.worker_bay{
                    self.worker_retry.insert(bay,now.saturating_add(900));
                }
                log::info!("auto play: ap119_production_unserved {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"purchase":a.origin.purchase.0,
                    "reason":if expired{"ObservationWindow"}else{"OwnershipOrRemoval"},
                    "age":now.saturating_sub(a.clock.delivered)}));
                self.active.remove(&id);continue;
            }
            if let Goal::Garrison(site)=a.origin.goal{
                if obs.own_occupants(site).contains(&id){
                    self.service(obs,id,"NativeGarrisonInstalled",Some(site));continue;
                }
            }
            let Some(ty)=obs.entity_type(rules,id)else{continue;};
            // Completion is a structure milestone, not evidence of ultimate
            // technology usage or weapon output. Refinery requires income.
            if a.product.category==ObjectCategory::Building&&!ty.resource_destination
                &&ty.enslaves.is_none()&&ty.factory_type().is_none()&&!obs.building_under_construction(id){
                self.service(obs,id,"StructureCompleted",None);continue;
            }
            let target=obs.attack_target(id).filter(|&target|obs.visible_enemy_contains(target)&&obs.is_hostile(target)
                &&obs.can_contribute_attack(rules,id,target));
            let fire=target.map(|target|(now,target,obs.own_rearm_start(id),obs.own_ammo(id)));
            if let (Some((at,old,old_rearm,old_ammo)),Some((_,new,rearm,ammo)))=(a.fire,fire){
                if now.saturating_sub(at)==15&&old==new
                    &&(rearm.is_some()&&rearm!=old_rearm
                        ||ammo.zip(old_ammo).is_some_and(|(n,o)|n<o)){
                    self.service(obs,id,"NativeFireCycleCandidate",Some(new));continue;
                }
            }
            if let Some(a)=self.active.get_mut(&id){a.fire=fire;}
        }
    }
}
