//! AP032 live L2: one inventory ledger, one approval wallet, exact native
//! receipts. L1 owns mandates and exceptional routing, L3 still owns native
//! tasks until AP033. The engine owns queues, payment, delivery and commands.
use std::{cmp::Reverse,collections::{BTreeMap,BTreeSet}};
use crate::rules::{object_type::ObjectCategory,ruleset::RuleSet};
use crate::sim::{command::Command,command_feedback::{Admission,Execution,ExecutionStatus},
    control::{brain::Outbox,intent::{AdmissionStatus,Intent,IntentReceipt},knowledge_query::Provider,
        observation::{EnemyEntity,Observation}},intern::InternedId,
    production::{CanBuild,ProductionCategory,category_for_object}};
use vera20k_skylyn_core::{budget::Budget,contracts::{DecisionRef,DemandRef,PurchaseId},
    decision::{self,Goal,NeedKey,Record,Readiness,Review,ReviewReason,SupplyReport},
    demand::{self,Attempt,StockRelease},procurement::{Broker,Delivery,Effect,Quote}};
use super::{AssistBrain,build,mandates::MaintenanceGrant,supply};

const PERIOD:u64=30;
const REVIEW_DELAY:u64=180;
const ADMISSION_TIMEOUT:u64=900;
const PRIMARY_TERM:u64=300;
const EXIT_GRACE:u64=90;
const MAX_STOCK_SCAN:usize=4096;
const LINES:[ProductionCategory;6]=[ProductionCategory::Building,ProductionCategory::Defense,
    ProductionCategory::Infantry,ProductionCategory::Vehicle,ProductionCategory::Aircraft,ProductionCategory::Ship];

type Ledger=Broker<NeedKey,Provider,ProductionCategory>;
#[derive(Debug,Clone,Copy)]
struct Switch {
    demand:DemandRef,product:Provider,producer:u64,at:u64,
}
#[derive(Debug,Clone,Copy)]
struct Arrival{key:NeedKey,product:Provider,at:u64,origin:DemandRef,beneficiary:DemandRef,proposed:u64,
    purchase:PurchaseId,last_handoff:Option<u64>,field_ready:Option<u64>,bound:Option<vera20k_skylyn_core::contracts::TaskId>}
// AP090: verify the exact live owned object before using an arrival as
// organizational evidence. The raw identity query is only used for own
// property; a historical actor ID is not proof of current type or scope.
fn present_product(obs:&Observation<'_>,actor:u64,product:Provider)->bool{
    obs.owns_object(actor)&&obs.observed_object_cell(actor).is_some()
        &&obs.object_cell_and_type(actor).is_some_and(|(_,id)|id==product.type_id)
}
fn controlled_product(obs:&Observation<'_>,actor:u64,product:Provider)->bool{
    present_product(obs,actor,product)&&!obs.owned_by_hand(actor)
}
#[derive(Debug,Default)]
struct HistoryWork{flushes:u64,previous_scan_rows:u64,suffix_rows:u64,gap_flushes:u64}
#[derive(Debug,Default)]
pub(super) struct State{
    ledger:Ledger,
    owner:Option<InternedId>,
    last:Option<u64>,
    plan_epoch:Option<u64>,
    decisions:Vec<DemandRef>,
    dirty:bool,
    review_after:BTreeMap<Goal,(DecisionRef,u64)>,
    reports:BTreeMap<Goal,SupplyReport>,
    outcomes:BTreeMap<Goal,(DecisionRef,&'static str,u64)>,
    refused_until:BTreeMap<(NeedKey,Provider),u64>,
    primary_pending:BTreeMap<ProductionCategory,Switch>,
    primary_next:BTreeMap<ProductionCategory,u64>,
    arrivals:BTreeMap<u64,Arrival>,
    // Independent of the short handoff/arrival grace. Never creates supply,
    // a task or a purchase. Only the exact native delivery establishes it.
    pub(super) capital:super::capital::Book,
    proposed_purposes:BTreeMap<PurchaseId,vera20k_skylyn_core::operation::ProductionPurpose>,
    production_purposes:BTreeMap<u64,vera20k_skylyn_core::operation::ProductionPurpose>,
    recent_delivery:BTreeMap<(DemandRef,Provider),(u64,u64)>,
    repair_used:Option<u64>,
    repair_proposal:Option<(u64,u64)>, // frame, exact actor
    repair_attempt:Option<(Attempt,u64)>,
    history_cursor:u64,
    history_work:HistoryWork,
    warned_mod:bool,
}

impl State{
    pub(super) fn retry_allowed(&self,now:u64,key:NeedKey,product:Provider)->bool{
        self.refused_until.get(&(key,product)).is_none_or(|&until|now>=until)
    }
    fn refused(&mut self,now:u64,id:PurchaseId){
        if let (Some(p),Some(t))=(self.ledger.book().purchase(id),self.ledger.ticket(id)){
            self.refused_until.insert((p.key,t.quote.product),now.saturating_add(REVIEW_DELAY));
        }
    }
    pub(super) fn supply_reports(&self)->&BTreeMap<Goal,SupplyReport>{&self.reports}
    pub(super) fn supply_report(&self,goal:Goal)->Option<SupplyReport>{self.reports.get(&goal).copied()}
    /// AP109: an outstanding ordinary field acquisition or a real native
    /// handoff is a commitment, not new field stock. Match the logical
    /// capability/area across revision changes; this only withholds new
    /// optional purchases, never grants or transfers historical authority.
    pub(super) fn muster_delivery_pending(&self,obs:&Observation<'_>)->bool{
        let key=NeedKey{capability:decision::Capability::LineCombat,area:decision::Area::Field};
        self.ledger.book().outstanding().any(|p|p.key==key)
            ||self.arrivals.iter().any(|(&id,a)|a.key==key&&a.field_ready.is_none()
                &&controlled_product(obs,id,a.product))
    }
    pub(super) fn authorization_usage(&self)->BTreeMap<DecisionRef,(u32,u64)>{
        self.decisions.iter().map(|d|(d.decision,self.ledger.book().approved_usage(*d))).collect()
    }
    /// AP033 consumes this immutable allocation view; lease is never a
    /// permission to send an autonomous native order by itself.
    pub(super) fn stock_owner(&self,actor:u64)->Option<DemandRef>{self.ledger.book().stock_owner(actor)}
    pub(super) fn stock_lease(&self,actor:u64)->Option<demand::StockLease>{self.ledger.book().stock_lease(actor)}
    pub(super) fn stock_leases(&self)->impl Iterator<Item=demand::StockLease>+'_ {self.ledger.book().stock_leases()}
    /// L1 concrete member selection, distinct from temporary readiness.
    /// The same predicate governs new candidates, held members and the
    /// current duty query; it never invents a substitute actor.
    fn member_authorized(&self,brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
        goal:Goal,demand:DemandRef,key:NeedKey,actor:u64)->bool{
        let l1=&brain.director.l1;let now=obs.tick();
        if l1.actor_paused(now,goal,actor){return false;}
        if super::ferry_work::is_ferry(goal){
            return l1.ferry().is_some_and(|p|super::ferry_work::actor_for(p,goal)==Some(actor));
        }
        if l1.ferry().is_some_and(|p|p.passenger==actor||p.carrier==actor)
            ||l1.ferry_handoff(now).is_some_and(|(site,id)|actor==id&&goal!=Goal::Capture(site)){
            return false;
        }
        let arrival=self.arrivals.get(&actor).filter(|a|controlled_product(obs,actor,a.product));
        match goal{
            Goal::ProtectIncome(site)=>l1.income_stock(site,actor),
            Goal::SupportFront(front)=>!l1.income_reserved(actor)&&l1.support_plan(front,now).is_some_and(|p|
                !p.primary.contains(&actor)&&(p.stock.contains(&actor)||p.product.is_some_and(|prod|
                    arrival.is_some_and(|a|a.key==key&&a.product==prod.key
                        &&brain.census.unit(actor).map(|u|u.type_id)
                            .or_else(||obs.current_contact(rules,actor).filter(|c|c.own).map(|c|c.type_id))
                            ==Some(a.product.type_id))))),
            Goal::Raid(_)|Goal::Intercept(_)=>l1.pressure_plan(goal).is_some_and(|p|
                vera20k_skylyn_core::coordination::selected_or_delivered(actor,p.actor,
                    self.stock_owner(actor)==Some(demand),arrival.is_some_and(|a|
                    (a.origin==demand||a.beneficiary==demand)&&a.key==key
                        &&p.product.is_none_or(|product|product==a.product)))),
            Goal::Attack(target)=>{
                if l1.front_preferred(target,actor){return true;}
                let current=self.stock_owner(actor)==Some(demand);
                if !current&&arrival.is_none_or(|a|a.key!=key){return false;}
                let Some(type_id)=brain.census.unit(actor).map(|u|u.type_id)
                    .or_else(||obs.current_contact(rules,actor).filter(|c|c.own).map(|c|c.type_id))else{return false;};
                let Some(ty)=obs.object_type(rules,type_id)else{return false;};
                l1.front_member(target,actor,Provider{category:ty.category,type_id})
                    &&(current||arrival.is_some_and(|a|a.key==key&&a.product.type_id==type_id))
            }
            _=>true,
        }
    }
    /// Current L2 binding query for L3/native review. No historical roster
    /// or pending proposal can renew a changed selection.
    pub(super) fn allows_duty(&self,brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
        lease:demand::StockLease,goal:Goal)->bool{
        let council=brain.director.l1.council();
        self.stock_lease(lease.actor)==Some(lease)&&council.demand(obs.tick(),goal)==Some(lease.demand)
            &&council.mandates().requirement(obs.tick(),lease.demand).is_some_and(|r|
                self.member_authorized(brain,rules,obs,goal,lease.demand,r.key,lease.actor))
    }
    /// An actual reserved actor or admitted/executing exact purchase is
    /// continuity evidence; a bare authorization is not.
    pub(super) fn has_commitment(&self,demand:DemandRef,key:NeedKey,obs:&Observation<'_>)->bool{
        self.stock_leases().any(|l|l.demand==demand&&obs.owns_object(l.actor)
            &&obs.health(l.actor).is_some()&&!obs.owned_by_hand(l.actor))
            ||self.ledger.tickets().any(|t|t.attempt.is_some()
                &&self.ledger.book().purchase(t.id).is_some_and(|p|p.beneficiary==demand))
            ||self.arrivals.iter().any(|(&actor,a)|a.key==key&&controlled_product(obs,actor,a.product)
                &&obs.tick().saturating_sub(a.at)<240)
    }

    /// An actual admitted exact capture purchase or a still-held native
    /// arrival is a commitment, never a second available engineer.
    pub(super) fn capture_incoming(&self,rules:&RuleSet,obs:&Observation<'_>,
        demand:DemandRef,key:NeedKey)->bool{
        self.ledger.tickets().any(|t|t.attempt.is_some()
            &&self.ledger.book().purchase(t.id).is_some_and(|p|p.beneficiary==demand))
            ||self.arrivals.iter().any(|(&actor,a)|a.key==key&&controlled_product(obs,actor,a.product)
                &&obs.own_factory_handoff(rules,actor).is_some())
    }
    pub(super) fn capture_origin(&self,actor:u64)->Option<u64>{
        match self.production_purposes.get(&actor)?.goal{
            Goal::Capture(site)=>Some(site),_=>None
        }
    }

    /// Evidence of exact native execution, not submission or same-type
    /// observation. Arrival evidence expires with the ordinary ledger view.
    pub(super) fn purchase_progress(&self,demand:DemandRef,product:Provider,since:u64,obs:&Observation<'_>)->(bool,bool){
        let mut in_flight=false;let mut delivered=false;
        for t in self.ledger.tickets().filter(|t|t.quote.product==product
            &&t.proposed_at>=since&&t.executed_at.is_some()
            &&self.ledger.book().purchase(t.id).is_some_and(|p|p.origin==demand||p.beneficiary==demand)){
            if let Some(actor)=t.product_actor{
                let held=obs.factory_line(t.quote.line).is_some_and(|f|f.product_entity==Some(actor)
                    &&f.product==Some(product.type_id));
                in_flight|=held&&obs.owns_object(actor)&&!obs.owned_by_hand(actor);
                delivered|=!held&&controlled_product(obs,actor,product);
            }
        }
        delivered|=self.recent_delivery.get(&(demand,product)).is_some_and(|&(proposed,_)|proposed>=since);
        (in_flight,delivered)
    }

    /// Exact mobile arrival identity, including a native door handoff. An
    /// arrival is not yet a usable guard and its pressure remains zero.
    pub(super) fn arrivals_for(&self,demand:DemandRef,product:Provider,since:u64,obs:&Observation<'_>)->BTreeSet<u64>{
        self.arrivals.iter().filter(|(actor,a)|a.product==product&&a.proposed>=since
            &&(a.origin==demand||a.beneficiary==demand)&&controlled_product(obs,**actor,a.product))
            .map(|(&id,_)|id).collect()
    }
    /// Actual delivery identity for an exact demand even after its earlier
    /// product authorization was consumed. Does not claim usable stock.
    pub(super) fn pressure_arrivals(&self,demand:DemandRef,key:NeedKey,obs:&Observation<'_>)->BTreeSet<u64>{
        self.arrivals.iter().filter(|(actor,a)|a.key==key&&(a.origin==demand||a.beneficiary==demand)
            &&controlled_product(obs,**actor,a.product)&&obs.tick().saturating_sub(a.at)<240)
            .map(|(&id,_)|id).collect()
    }
    pub(super) fn release_actor(&mut self,now:u64,actor:u64){
        // Player or native team handoff must not revive old delivery selection.
        if self.arrivals.remove(&actor).is_some(){self.dirty=true;}
        if let Some(lease)=self.ledger.book().stock_lease(actor){
            self.ledger.release_stock(now,lease,StockRelease::ScopeReleased);
            self.dirty=true;
        }
    }
    pub(super) fn scope_changed(&mut self,now:u64){
        let leases:Vec<_>=self.ledger.book().stock_leases().collect();
        for lease in leases{self.ledger.release_stock(now,lease,StockRelease::ScopeReleased);}
        self.primary_pending.clear();self.primary_next.clear();self.recent_delivery.clear();
        self.reports.clear();self.outcomes.clear();self.refused_until.clear();self.dirty=true;
        for a in self.arrivals.values_mut(){a.bound=None;}
        // Keep a submitted maintenance token for exact late feedback.
        // Accepted native production is not a cancellable L2 reservation.
    }
    fn field_ready(&mut self,brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
        if !obs.forces_enabled(){return;}
        let now=obs.tick();
        for (&actor,a) in &mut self.arrivals{
            if a.field_ready.is_some()||obs.own_factory_handoff(rules,actor).is_some(){continue;}
            let Some(u)=brain.census.unit(actor)else{continue;};
            if !controlled_product(obs,actor,a.product)||u.type_id!=a.product.type_id||u.health_permille<650
                ||!obs.owns_object(actor)||!super::regional_advantage::usable(brain,obs,u)
                ||obs.observed_object_cell(actor).is_none()
                ||!obs.object_type(rules,u.type_id).is_some_and(|ty|ty.category==a.product.category
                    &&super::mandates::fits(rules,ty,u.traits,decision::Capability::LineCombat)){continue;}
            a.field_ready=Some(now);
            self.dirty=true;
            log::info!("auto play: ap088_activation {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":actor,"purchase":a.purchase.0,
                "type_id":a.product.type_id.index(),"delivered":a.at,"event":"ready"
            }));
        }
    }
    pub(super) fn recent_field_activation(&self,actor:u64,obs:&Observation<'_>)->bool{
        self.arrivals.get(&actor).filter(|a|controlled_product(obs,actor,a.product)).and_then(|a|a.field_ready)
            .is_some_and(|at|obs.tick().saturating_sub(at)<vera20k_skylyn_core::knowledge::activation::READY_EVIDENCE)
    }
    /// Called on the authoritative L3 book after sync. No action is issued
    /// and historical delivery never authorizes the task.
    pub(super) fn trace_field_binding(&mut self,rules:&RuleSet,obs:&Observation<'_>,lease:demand::StockLease,
        task:vera20k_skylyn_core::contracts::TaskId,goal:Goal){
        if self.stock_lease(lease.actor)!=Some(lease)||!obs.forces_enabled()
            ||obs.own_factory_handoff(rules,lease.actor).is_some(){return;}
        let Some(a)=self.arrivals.get_mut(&lease.actor)else{return;};
        let Some(ready)=a.field_ready else{return;};
        if a.bound==Some(task)||!controlled_product(obs,lease.actor,a.product)
            ||obs.tick().saturating_sub(ready)>=vera20k_skylyn_core::knowledge::activation::READY_EVIDENCE{return;}
        a.bound=Some(task);
        log::info!("auto play: ap088_activation {}",serde_json::json!({
            "tick":obs.tick(),"house":obs.house().index(),"actor":lease.actor,"purchase":a.purchase.0,
            "type_id":a.product.type_id.index(),"delivered":a.at,"ready":ready,"event":"bound",
            "task":task.0,"lease":lease.id,"goal":format!("{goal:?}")
        }));
    }
    fn proposal_for(&self,now:u64,type_id:InternedId)->Option<PurchaseId>{
        let mut matching=self.ledger.tickets().filter(|t|t.proposed_at==now
            &&t.quote.product.type_id==type_id&&t.attempt.is_none());
        let id=matching.next()?.id;
        matching.next().is_none().then_some(id)
    }
    pub(super) fn intent_receipt(&mut self,r:&IntentReceipt){
        let Intent::QueueProduction{type_id}=r.intent else{return;};
        if r.status!=AdmissionStatus::Queued{
            if let Some(id)=self.proposal_for(r.tick,type_id){
                self.refused(r.tick,id);
                let _=self.ledger.refuse_proposal(r.tick,id);
                self.dirty=true;
                log::info!("auto play: ap032_queue_refused tick={} purchase={} status={:?}",r.tick,id.0,r.status);
            }
        }
        // Queued is only a board receipt. Wait for exact native attempt.
    }
    pub(super) fn admitted(&mut self,r:&Admission){
        if self.owner!=Some(r.attempt.owner){return;}
        let a=Attempt{id:r.attempt.id.0,issued_at:r.attempt.issued_at};
        if let Command::DeployMcv{entity_id}=r.command{
            self.capital.deploy_admitted(entity_id,r.attempt.id,a.issued_at);
        }
        if let Command::ToggleRepair{entity_id}=r.command{
            if self.repair_proposal==Some((a.issued_at,entity_id)){
                self.repair_attempt=Some((a,entity_id));
                log::info!("auto play: ap032_maintenance_admitted tick={} actor={entity_id} attempt={}",a.issued_at,a.id);
            }
            return;
        }
        let Command::QueueProduction{type_id}=r.command else{return;};
        let Some(id)=self.proposal_for(r.attempt.issued_at,type_id)else{return;};
        if let Err(err)=self.ledger.admit(r.attempt.issued_at,id,a){
            log::warn!("auto play: ap032_admission_mismatch purchase={} attempt={} error={err:?}",id.0,a.id);
        }else{
            log::info!("auto play: ap032_purchase_admitted tick={} purchase={} attempt={}",a.issued_at,id.0,a.id);
        }
        self.dirty=true;
    }
    pub(super) fn executed(&mut self,r:&Execution)->Option<u64>{
        if self.owner!=Some(r.attempt.owner){return None;}
        let a=Attempt{id:r.attempt.id.0,issued_at:r.attempt.issued_at};
        if let Command::ToggleRepair{entity_id}=r.command{
            if self.repair_attempt!=Some((a,entity_id)){return None;}
            self.repair_attempt=None;self.repair_proposal=None;
            log::info!("auto play: ap032_maintenance_execution tick={} actor={entity_id} status={:?}",r.tick,r.status);
            return (r.status==ExecutionStatus::Refused).then_some(entity_id);
        }
        let Command::QueueProduction{type_id}=r.command else{return None;};
        let id=self.ledger.attempt_ticket(a)?;
        if !self.ledger.ticket(id).is_some_and(|t|t.quote.product.type_id==type_id){return None;}
        let effect=if r.status==ExecutionStatus::Applied{Effect::Applied(r.product)}else{
            self.refused(r.tick,id);Effect::Refused};
        match self.ledger.execute(r.tick,a,effect){
            Ok(_)=>log::info!("auto play: ap032_purchase_execution tick={} purchase={} attempt={} effect={effect:?}",r.tick,id.0,a.id),
            Err(err)=>log::warn!("auto play: ap032_execution_mismatch tick={} purchase={} error={err:?}",r.tick,id.0),
        }
        self.dirty=true;
        None
    }
    fn observe(&mut self,rules:&RuleSet,obs:&Observation<'_>){
        let now=obs.tick();
        if self.owner.is_some_and(|old|old!=obs.house()){
            log::warn!("auto play: ap032 organization seat changed; dropping old attribution");
            *self=Self::default();
        }
        self.owner=Some(obs.house());
        // Ownership loss/deletion, not handoff, manual scope or a new duty,
        // ends attribution. Sample on the existing organization cadence.
        if now%PERIOD==0{self.production_purposes.retain(|actor,_|obs.owns_object(*actor));}
        self.refused_until.retain(|_,until|now<*until);
        let arrivals_before=self.arrivals.len();
        self.arrivals.retain(|actor,a|{
            if !controlled_product(obs,*actor,a.product){return false;}
            let handoff=obs.own_factory_handoff(rules,*actor).is_some();
            // The last actual door witness, not the purchase age, starts
            // the exit grace. Never interpret a door actor as ready stock.
            if handoff{a.last_handoff=Some(now);}
            let grace=if a.key.capability==decision::Capability::CombatSupport{360}else{EXIT_GRACE};
            handoff||vera20k_skylyn_core::knowledge::activation::retained(
                now,a.at,a.last_handoff,a.field_ready,grace)
        });
        if self.arrivals.len()!=arrivals_before{self.dirty=true;}
        self.recent_delivery.retain(|_,(_,at)|now.saturating_sub(*at)<360);
        let before=self.ledger.tickets().count();
        self.ledger.expire_receipts(now,PERIOD,ADMISSION_TIMEOUT);
        if self.ledger.tickets().count()!=before{self.dirty=true;}
        let tickets:Vec<_>=self.ledger.tickets().collect();
        for t in tickets{
            let Some(actor)=t.product_actor else{continue;};
            let still_held=LINES.iter().any(|&line|obs.factory_line(line)
                .is_some_and(|f|f.product_entity==Some(actor)&&f.product==Some(t.quote.product.type_id)));
            let delivery=if still_held&&obs.owns_object(actor){Delivery::Held}
                else if present_product(obs,actor,t.quote.product)
                    &&obs.entity_type(rules,actor).is_some_and(|ty|ty.category==t.quote.product.category){
                    Delivery::Present
                }else{Delivery::Unknown};
            let prior=self.ledger.book().purchase(t.id);
            match self.ledger.observe_delivery(now,t.id,actor,delivery){
                Ok(true)=>{
                    if delivery==Delivery::Present{
                        if let Some(origin)=self.proposed_purposes.remove(&t.id).filter(|origin|
                            prior.is_some_and(|p|p.origin==origin.demand&&p.proposed_at==origin.proposed_at)){
                            // A transferred beneficiary cannot overwrite why
                            // we originally chose to produce this actor.
                            if let std::collections::btree_map::Entry::Vacant(entry)=self.production_purposes.entry(actor){
                                entry.insert(origin);
                                self.capital.delivered(rules,obs,actor,t,origin);
                                log::info!("auto play: ap117_production_purpose {}",serde_json::json!({
                                    "tick":now,"house":obs.house().index(),"actor":actor,"purchase":origin.purchase.0,
                                    "goal":format!("{:?}",origin.goal),"key":format!("{:?}",origin.key),"priority":origin.priority,
                                    "origin":[origin.demand.decision.id.0,u64::from(origin.demand.decision.revision),u64::from(origin.demand.slot)],
                                    "quoted_cost":origin.quoted_cost,"proposed_at":origin.proposed_at,
                                    "type_id":t.quote.product.type_id.index(),
                                    "beneficiary":prior.map(|p|[p.beneficiary.decision.id.0,
                                        u64::from(p.beneficiary.decision.revision),u64::from(p.beneficiary.slot)])
                                }));
                            }
                        }
                        if let Some(p)=prior{self.recent_delivery.insert((p.origin,t.quote.product),(p.proposed_at,now));
                            self.recent_delivery.insert((p.beneficiary,t.quote.product),(p.proposed_at,now));}
                    }
                    if delivery==Delivery::Present&&t.quote.product.category!=ObjectCategory::Building
                        &&let Some(p)=prior{
                        self.arrivals.insert(actor,Arrival{key:p.key,product:t.quote.product,at:now,
                            origin:p.origin,beneficiary:p.beneficiary,proposed:p.proposed_at,
                            purchase:t.id,last_handoff:obs.own_factory_handoff(rules,actor).map(|_|now),
                            field_ready:None,bound:None});
                    }
                    self.dirty=true;
                    log::info!("auto play: ap032_purchase_terminal tick={now} purchase={} actor={actor} effect={delivery:?}",t.id.0);
                    log::info!("auto play: ap082_delivery {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"purchase":t.id.0,
                        "actor":actor,"type_id":t.quote.product.type_id.index(),"line":format!("{:?}",t.quote.line),
                        "present":delivery==Delivery::Present
                    }));
                }
                Ok(false)=>{},
                Err(err)=>log::warn!("auto play: ap032_delivery_mismatch tick={now} purchase={} error={err:?}",t.id.0),
            }
        }
        self.proposed_purposes.retain(|id,_|self.ledger.ticket(*id).is_some());
        self.capital.retain_quotes(|id|self.ledger.ticket(id).is_some());
        self.capital.observe(rules,obs);
        let mut primary_updated=false;
        self.primary_pending.retain(|line,s|{
            let selected=supply::exact_type(rules,obs,s.product)
                .and_then(|ty|obs.current_producer(rules,ty))==Some(s.producer);
            if selected||now.saturating_sub(s.at)>=120||!obs.production_enabled()
                ||!supply::idle_line(obs,*line)||!obs.owns_object(s.producer){
                log::info!("auto play: ap032_primary_result tick={now} decision={}:{} producer={} selected={selected}",
                    s.demand.decision.id.0,s.demand.decision.revision,s.producer);
                primary_updated=true;false
            }else{true}
        });
        self.dirty|=primary_updated;
        self.primary_next.retain(|_,until|now<*until);
    }

    fn trace(&mut self,now:u64,profile:bool){
        let history=self.ledger.book().history();
        if self.history_cursor==history.sequence(){return;}
        let gap=self.history_cursor<history.discarded();
        if gap{
            log::warn!("auto play: ap032_ledger_gap tick={now} after={} discarded={}",self.history_cursor,history.discarded());
        }
        let suffix=history.entries_after(self.history_cursor);
        if profile{
            self.history_work.flushes=self.history_work.flushes.saturating_add(1);
            self.history_work.previous_scan_rows=self.history_work.previous_scan_rows.saturating_add(history.len() as u64);
            self.history_work.suffix_rows=self.history_work.suffix_rows.saturating_add(suffix.len() as u64);
            self.history_work.gap_flushes=self.history_work.gap_flushes.saturating_add(u64::from(gap));
        }
        // Same cursor advancement (even if INFO is off), same gap warning,
        // and the same ordered full event payload for every retained row.
        // Do not allocate JSON for diagnostics that the logger discards.
        if !log::log_enabled!(log::Level::Info){
            self.history_cursor=history.sequence();return;
        }
        for row in suffix{
            // Bounded structured lineage, independent of L3 task traces.
            let detail=match row.event{
                demand::Event::StockReserved(l)=>serde_json::json!({
                    "kind":"stock_reserved","actor":l.actor,"lease":l.id,
                    "demand":[l.demand.decision.id.0,u64::from(l.demand.decision.revision),u64::from(l.demand.slot)]}),
                demand::Event::StockReleased{lease:l,reason}=>serde_json::json!({
                    "kind":"stock_released","actor":l.actor,"lease":l.id,"reason":format!("{reason:?}"),
                    "demand":[l.demand.decision.id.0,u64::from(l.demand.decision.revision),u64::from(l.demand.slot)]}),
                demand::Event::Proposed(p)=>purchase_event("proposed",p,None),
                demand::Event::Admitted(p)=>purchase_event("admitted",p,None),
                demand::Event::Executing(p)=>purchase_event("executing",p,None),
                demand::Event::Transferred{purchase:p,from}=>purchase_event("transferred",p,
                    Some(serde_json::json!({"from":[from.decision.id.0,u64::from(from.decision.revision),u64::from(from.slot)]}))),
                demand::Event::Ended{purchase:p,outcome}=>purchase_event("ended",p,
                    Some(serde_json::json!({"outcome":format!("{outcome:?}")}))),
            };
            log::info!("auto play: ap032_l2_ledger {}",serde_json::json!({
                "tick":row.tick,"house":self.owner.map(|id|id.index()),"seq":row.sequence,"event":detail}));
        }
        self.history_cursor=history.sequence();
    }
    fn trace_report(&mut self,obs:&Observation<'_>){
        if !obs.decision_profile_enabled()||obs.tick()%600!=0{return;}
        let work=std::mem::take(&mut self.history_work);
        log::info!("auto play: ap115_organization_work {}",serde_json::json!({
            "tick":obs.tick(),"house":obs.house().index(),"kind":"LedgerSuffix",
            "flushes":work.flushes,"previous_scan_rows":work.previous_scan_rows,
            "suffix_rows":work.suffix_rows,"gap_flushes":work.gap_flushes}));
    }
}
fn purchase_event(kind:&str,p:demand::Purchase<NeedKey>,extra:Option<serde_json::Value>)->serde_json::Value{
    serde_json::json!({"kind":kind,"purchase":p.id.0,
        "origin":[p.origin.decision.id.0,u64::from(p.origin.decision.revision),u64::from(p.origin.slot)],
        "beneficiary":[p.beneficiary.decision.id.0,u64::from(p.beneficiary.decision.revision),u64::from(p.beneficiary.slot)],
        "need":format!("{:?}",p.key),"cost":p.quoted_cost,"state":format!("{:?}",p.state),"detail":extra})
}

struct Row{
    demand:DemandRef,record:Record<Provider>,usable:BTreeSet<u64>,external:u32,
    // Exact temporarily unavailable physical leases, not native pipeline.
    held:BTreeMap<u64,demand::StockLease>,
}
impl Row{
    fn goal(&self)->Goal{self.record.need.goal}
    fn key(&self)->NeedKey{self.record.need.key}
    fn priority(&self)->u16{self.record.need.priority}
}

/// Identity-bearing native work that predates AP032, came from the player,
/// or lacked an exact queue receipt. Assign its optimistic contribution to
/// one matching demand only, without creating a purchase/stock receipt.
fn external_pending(state:&State,brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],rows:&mut [Row]){
    let council=brain.director.l1.council();let now=obs.tick();
    let mut assigned=BTreeSet::new();
    // Recently placed exact products may be under native door/radio
    // handoff. They aren't usable stock yet; avoid buying a second one
    // simply because the existing factory must finish its exit.
    for (&actor,a) in &state.arrivals{
        if !controlled_product(obs,actor,a.product)||a.field_ready.is_some()||state.ledger.book().stock_owner(actor).is_some()||!assigned.insert(actor){continue;}
        let Some(at)=obs.observed_object_cell(actor)else{continue;};
        let Some(ty)=supply::exact_type(rules,obs,a.product)else{continue;};
        for row in rows.iter_mut(){
            if row.key()!=a.key||!supply::product_matches(rules,obs,row.record.need,a.product,&row.record.candidates)
                ||!supply::route_from(brain,rules,obs,ty,row.record.need,at){continue;}
            let Ok(p)=state.ledger.book().progress(now,council.mandates(),row.demand,&row.usable)else{continue;};
            if p.procurement_gap()<=row.external{continue;}
            row.external=row.external.saturating_add(1);break;
        }
    }
    for line in LINES{
        let Some(f)=obs.factory_line(line)else{continue;};
        let (Some(id),Some(actor))=(f.product,f.product_entity)else{continue;};
        if state.ledger.product_pending(actor)||!obs.owns_object(actor)||f.suspended
            ||!assigned.insert(actor){continue;}
        let p=Provider{category:line.object_category(),type_id:id};
        let Some(ty)=supply::exact_type(rules,obs,p)else{continue;};
        let Some(producer)=obs.current_producer(rules,ty)else{continue;};
        for row in rows.iter_mut(){
            let Ok(progress)=state.ledger.book().progress(now,council.mandates(),row.demand,&row.usable)
                else{continue;};
            if progress.procurement_gap()<=row.external
                ||!supply::product_matches(rules,obs,row.record.need,p,&row.record.candidates)
                ||!supply::producer_appropriate(brain,rules,obs,row.record.need,ty,producer,visible){continue;}
            row.external=row.external.saturating_add(1);
            break;
        }
    }
    // Native rule-authored FreeUnit creates a distinct future unit, not the
    // refinery actor itself. Count at most one *conditional* miner per
    // unfinished native refinery; never claim it as actual delivered stock.
    let free_miner=|id:InternedId|obs.object_type(rules,id).is_some_and(|ty|
        ty.category==ObjectCategory::Building&&ty.resource_destination
        &&rules.building_free_unit(&ty.id).and_then(|name|rules.object(name))
            .is_some_and(|child|child.resource_gatherer||child.harvester));
    let mut parents=BTreeSet::new();
    for line in [ProductionCategory::Building,ProductionCategory::Defense]{
        if let Some(f)=obs.factory_line(line){
            if let (Some(actor),Some(id))=(f.product_entity,f.product)
                &&!f.suspended&&obs.owns_object(actor)&&free_miner(id){parents.insert(actor);}
        }
    }
    for e in obs.own_entities(){
        if free_miner(e.type_id)&&obs.building_under_construction(e.entity_id)
            &&obs.observed_object_cell(e.entity_id).is_some(){parents.insert(e.entity_id);}
    }
    for row in rows.iter_mut().filter(|r|r.goal()==Goal::Foundation(decision::Capability::Harvester)){
        if let Ok(p)=state.ledger.book().progress(now,council.mandates(),row.demand,&row.usable){
            row.external=row.external.saturating_add((parents.len().min(u32::MAX as usize) as u32)
                .min(p.procurement_gap().saturating_sub(row.external)));
        }
    }
}

fn enqueue_review(state:&mut State,brain:&mut AssistBrain,now:u64,row:&Row,progress:demand::Progress,reason:ReviewReason){
    let expected=row.demand.decision;
    if state.review_after.get(&row.goal()).is_some_and(|&(id,until)|id==expected&&now<until){return;}
    let review=Review{expected,reason,actual_gap:progress.actual_gap(),
        pending:progress.pending.saturating_add(row.external),unallocated:progress.unallocated};
    if brain.director.l1.request_review(row.goal(),review){
        state.review_after.insert(row.goal(),(expected,now.saturating_add(REVIEW_DELAY)));
        log::info!("auto play: ap032_l2_review tick={now} goal={:?} reason={reason:?} decision={}:{} gap={} pending={}",
            row.goal(),expected.id.0,expected.revision,review.actual_gap,review.pending);
    }
}

fn request(state:&mut State,brain:&mut AssistBrain,now:u64,row:&Row,progress:demand::Progress,reason:ReviewReason){
    // A held excess quota is a stock-continuity commitment, not a new
    // production gap. Only the current exact L1 witness can suppress this
    // review, and actual usable stock (not pending/held/free) must cover raw.
    if matches!(reason,ReviewReason::Blocked|ReviewReason::AllowanceExhausted)
        &&brain.director.l1.stock_downshift_floor(now,row.goal(),row.demand)
            .is_some_and(|raw|progress.usable>=raw){return;}
    if row.record.need.max_new==0||progress.actual_gap()<=progress.pending.saturating_add(row.external)
        ||progress.unallocated!=0{return;}
    enqueue_review(state,brain,now,row,progress,reason);
}

/// One ranking of an already qualified row. It produces no reservation.
fn rank_stock(state:&State,brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity],row:&Row,
    preferred:&BTreeMap<Goal,BTreeSet<u64>>,defense_contacts:&[EnemyEntity])->(Vec<u64>,BTreeSet<u64>){
    let now=obs.tick();
    let mut available:Vec<_>=row.usable.iter().copied().collect();
    let incumbents=preferred.get(&row.goal());
    // A genuine compatible incumbent avoids downstream work. For equally
    // qualified free actors, prefer the original investment's purpose.
    let affinity=|id:u64|Reverse(state.production_purposes.get(&id)
        .map_or((0,0),|p|p.affinity(row.goal(),row.key())));
    let switch_work=|id:u64|brain.tasking.duty_snapshot(id).map_or(0u8,|(_,s,phase)|
        if s.goal==row.goal(){0}else if matches!(phase,vera20k_skylyn_core::assignment::Phase::Working|
            vera20k_skylyn_core::assignment::Phase::Recovering){2}else{1});
    let mut fixed=incumbents.cloned().unwrap_or_default();
    if matches!(row.goal(),Goal::Defense|Goal::AirDefense){
        // Allocate actual nearby responders before remote stock, without
        // stealing a live exact operation or bypassing row qualification.
        let risks:BTreeMap<_,_>=defense_contacts.iter().filter_map(|&e|
            super::tasking::capture_risk(brain,rules,obs,e).map(|r|(e.entity_id,r.urgency))).collect();
        available.sort_by_cached_key(|&id|{
            let best=obs.observed_object_cell(id).and_then(|at|defense_contacts.iter()
                .filter(|e|obs.can_contribute_attack(rules,id,e.entity_id)
                    &&(row.goal()!=Goal::AirDefense||obs.object_type(rules,e.type_id).is_some_and(|ty|
                        ty.category==ObjectCategory::Aircraft||ty.balloon_hover||ty.jumpjet&&!obs.is_deployed(e.entity_id))))
                .map(|e|(Reverse(risks.get(&e.entity_id).copied().unwrap_or(0)),
                    obs.engage(rules,id,e.entity_id)!=crate::sim::control::observation::Engage::Ready,
                    super::advance::cell_distance(at,e.cell))).min());
            (best.is_none(),best.unwrap_or((Reverse(0),true,i32::MAX)),
                !incumbents.is_some_and(|ids|ids.contains(&id)),switch_work(id),affinity(id),id)
        });
    }else{
        available.sort_by_cached_key(|&id|(!incumbents.is_some_and(|ids|ids.contains(&id)),switch_work(id),affinity(id),id));
    }
    if let Goal::ProtectIncome(target)|Goal::Raid(target)|Goal::Intercept(target)=row.goal(){
        let at=obs.observed_object_cell(target);
        available.sort_by_cached_key(|&id|(at.zip(obs.observed_object_cell(id))
            .map_or(i32::MAX,|(a,b)|super::advance::cell_distance(a,b)),switch_work(id),affinity(id),id));
    }
    if let Goal::Capture(target)|Goal::BridgeRepair(target)=row.goal(){
        // Two separately legal engineers need not trade their sites.
        // Preserve a currently authorized compatible capture even during its
        // approach; otherwise use observed distance, not a hidden cell.
        let at=if matches!(row.goal(),Goal::Capture(_)){
            super::capture_plan::site_cell(brain,rules,obs,target)
        }else{obs.observed_object_cell(target)};
        let continuing=|id:u64|brain.tasking.duty_snapshot(id).is_some_and(|(_,spec,phase)|
            spec.goal==row.goal()&&phase!=vera20k_skylyn_core::assignment::Phase::AwaitReview
            &&(spec.lease.demand==row.demand
                ||brain.director.l1.council().mandates().stock_continues(now,spec.lease.demand,row.demand)));
        fixed.extend(available.iter().copied().filter(|&id|continuing(id)));
        // L1's joint suggestion is a tie-break for already qualified
        // free stock, not a lease. Keep the collision-free match when
        // possible, but native priority and ledger admission still win.
        if matches!(row.goal(),Goal::Capture(_)){
            fixed.extend(available.iter().copied().filter(|&id|brain.director.l1.capture_preferred(target,id)));
        }
        available.sort_by_cached_key(|&id|(!continuing(id),
            !brain.director.l1.capture_preferred(target,id),
            at.zip(obs.observed_object_cell(id)).map_or(i32::MAX,|(a,b)|super::advance::cell_distance(a,b)),switch_work(id),affinity(id),id));
    }
    if let Goal::Attack(target)=row.goal(){
        fixed.extend(available.iter().copied().filter(|&id|brain.director.l1.front_preferred(target,id)));
        let at=obs.observed_object_cell(target);
        // First allocate the exact heterogeneous actors which L1 modeled,
        // then validated same-product arrivals. No new lease authority.
        available.sort_by_cached_key(|&id|(!brain.director.l1.front_preferred(target,id),
            at.zip(obs.observed_object_cell(id)).map_or(i32::MAX,|(a,b)|super::advance::cell_distance(a,b)),switch_work(id),affinity(id),id));
    }
    if let Goal::Garrison(target)=row.goal(){
        let at=obs.observed_object_cell(target);
        available.sort_by_cached_key(|&id|{
            let Some(u)=brain.census.unit(id)else{return (true,i32::MAX,Reverse(0u16),id);};
            (super::safety::native_capture_target(obs,u)!=Some(target),
                at.map_or(i32::MAX,|p|super::advance::cell_distance(u.cell,p)),
                Reverse(u.health_permille),id)
        });
    }
    if let Goal::Breach(target)=row.goal(){
        available.sort_by_cached_key(|&id|{
            let Some(u)=brain.census.unit(id)else{return (true,i32::MAX,Reverse(0u16),id);};
            let ready=super::siege_work::ready(rules,obs,u,target,visible);
            let distance=if ready{0}else{super::siege_work::post(rules,obs,u,target,visible,None)
                .map_or(i32::MAX,|at|super::advance::cell_distance(u.cell,at))};
            (!ready,distance,Reverse(u.health_permille),id)
        });
    }
    if let Goal::SupportFront(front)=row.goal(){
        if let Some(p)=brain.director.l1.support_plan(front,now){
            fixed.extend(p.stock.iter().copied());
            available.sort_by_key(|&id|(!p.stock.contains(&id),
                obs.observed_object_cell(id).map_or(i32::MAX,|at|super::advance::cell_distance(at,p.anchor.cell)),id));
        }
    }
    if let Some((site,actor))=brain.director.l1.ferry_handoff(now){
        if row.goal()==Goal::Capture(site){fixed.insert(actor);available.sort_by_key(|&id|(id!=actor,id));}
    }
    if let Some(actor)=brain.director.l1.pressure_plan(row.goal()).and_then(|p|p.actor){fixed.insert(actor);}
    (available,fixed)
}

/// Capture fresh host-qualified stock, then reconcile all leases before
/// approving anything. An old valid lease is never stolen merely because a
/// second requirement ranks higher on this pass.
fn allocate(state:&mut State,brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],complete:bool)->Vec<Row>{
    let now=obs.tick();let council=brain.director.l1.council();
    // Prefer qualified incumbent open combat stock across a direct compatible
    // revision. Same-row tie-break only: higher-priority recall, physical
    // qualification and new exact leases still apply.
    let preferred:BTreeMap<Goal,BTreeSet<u64>>=if obs.forces_enabled(){
        let mut rows:BTreeMap<Goal,BTreeSet<u64>>=BTreeMap::new();
        for lease in state.ledger.book().stock_leases(){
            if let Some((_,spec,phase))=brain.tasking.duty_snapshot(lease.actor){
                if !vera20k_skylyn_core::assignment::stock_mission_continues(spec.goal)
                    ||spec.lease!=lease||phase==vera20k_skylyn_core::assignment::Phase::AwaitReview{continue;}
                if council.demand(now,spec.goal).is_some_and(|next|
                    council.mandates().stock_continues(now,lease.demand,next)){
                    rows.entry(spec.goal).or_default().insert(lease.actor);
                }
            }
        }
        rows
    }else{BTreeMap::new()};
    let defense_contacts:Vec<_>=visible.iter().take(512).copied()
        .filter(|e|super::tasking::home_threat(brain,rules,obs,*e))
        .take(32).collect();
    state.ledger.reconcile_mandates(now,council.mandates());
    let released:Vec<_>=state.ledger.book().stock_leases().filter(|&lease|
        brain.tasking.release_authorized(lease)).collect();
    for lease in released{
        if state.ledger.release_stock(now,lease,StockRelease::Reassigned){
            log::info!("auto play: ap064_stock_release {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":lease.actor,"lease":lease.id,"reason":"l1_actor_release"}));
        }
    }
    let mut rows:Vec<_>=council.records().filter_map(|record|{
        let demand=council.demand(now,record.need.goal)?;
        let mut usable:BTreeSet<_>=brain.census.units.iter().take(MAX_STOCK_SCAN).filter(|u|{
            state.member_authorized(brain,rules,obs,record.need.goal,demand,record.need.key,u.entity_id)
                &&supply::stock_qualified_with_owner(brain,rules,obs,record.need,u,visible,state.stock_owner(u.entity_id))
        }).map(|u|u.entity_id).collect();
        // Limbo is not missing stock when the exact native manifest still
        // contains this engineer. No native passenger order is authorized.
        if let Some(p)=brain.director.l1.ferry(){
            if record.need.goal==Goal::FerryPassenger(p.target)
                &&obs.inside_transport(p.passenger)==Some(p.carrier)
                &&super::ferry_work::stock(obs,p,record.need.goal,p.passenger){
                usable.insert(p.passenger);
            }
        }
        Some(Row{demand,record:record.clone(),usable,external:0,held:BTreeMap::new()})
    }).collect();
    rows.sort_by_key(|r|(Reverse(r.priority()),r.goal()));
    let leases:Vec<_>=state.ledger.book().stock_leases().collect();
    for lease in leases{
        if !rows.iter().any(|r|r.demand==lease.demand&&r.usable.contains(&lease.actor)){
            // A live exact duty on a temporarily unsafe/low-health physical
            // actor is held recovery supply, not available stock. L3 must
            // report its outcome before L2 buys a replacement.
            // A changed concrete roster is revoked even if the portable
            // demand revision did not change. Recovery is not permission
            // to stay in a different L1-selected seat.
            let removed=rows.iter().find(|r|r.demand==lease.demand).is_none_or(|r|
                !state.member_authorized(brain,rules,obs,r.goal(),r.demand,r.key(),lease.actor));
            if removed{
                if state.ledger.release_stock(now,lease,StockRelease::Reassigned){
                    log::info!("auto play: ap077_member_revoked {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":lease.actor,"lease":lease.id,
                        "decision":[lease.demand.decision.id.0,u64::from(lease.demand.decision.revision),u64::from(lease.demand.slot)],
                        "reason":"RosterChanged"}));
                }
                continue;
            }
            if brain.tasking.matches_lease(lease)&&obs.owns_object(lease.actor)
                &&!obs.owned_by_hand(lease.actor)&&obs.observed_object_cell(lease.actor).is_some()
                &&obs.health(lease.actor).is_some_and(|h|h>0){
                if let Some(row)=rows.iter_mut().find(|r|r.demand==lease.demand){
                    row.held.insert(lease.actor,lease);
                    continue;
                }
            }
            // Truncated census is not proof a lease vanished. Directly
            // verify its existing actor before releasing it.
            if !complete&&rows.iter().any(|r|r.demand==lease.demand&&brain.census.unit(lease.actor)
                .is_some_and(|u|supply::stock_qualified_with_owner(brain,rules,obs,r.record.need,u,visible,Some(lease.demand)))){continue;}
            state.ledger.release_stock(now,lease,StockRelease::NoLongerUsable);
        }
    }
    if !complete{
        for row in &mut rows{row.external=state.ledger.book().held_count(row.demand,&row.held);}
        return rows;
    }
    for row in &rows{
        let Ok(progress)=state.ledger.book().progress(now,council.mandates(),row.demand,&row.usable)else{continue;};
        // Stable ascending actor identity. Existing valid leases remain
        // assigned unless their exact demand no longer needs the surplus.
        if progress.surplus()>0{
            let surplus=progress.surplus() as usize;
            let mut excess:Vec<_>=state.ledger.book().stock_leases().filter(|l|l.demand==row.demand
                &&row.usable.contains(&l.actor)).collect();
            if let Goal::Attack(target)=row.goal(){
                excess.sort_by_key(|l|(brain.director.l1.front_preferred(target,l.actor),Reverse(l.actor)));
            }else if let Goal::SupportFront(front)=row.goal(){
                excess.sort_by_key(|l|(brain.director.l1.support_plan(front,now)
                    .is_some_and(|p|p.stock.contains(&l.actor)),Reverse(l.actor)));
            }else{excess.reverse();}
            for lease in excess.into_iter().take(surplus){
                state.ledger.release_stock(now,lease,StockRelease::Reassigned);
            }
        }
    }
    // Current valid commitments stay in the one ledger. Only independently
    // qualified, currently free stock participates in this advisory match.
    // A provisional choice never changes leases or purchase accounting.
    let mut ranked=BTreeMap::new();
    let mut requests=Vec::new();
    let mut candidate_edges=0usize;
    let mut truncated=false;
    for row in &rows{
        let Ok(progress)=state.ledger.book().progress(now,council.mandates(),row.demand,&row.usable)else{continue;};
        let missing=progress.actual_gap().saturating_sub(state.ledger.book().held_count(row.demand,&row.held));
        // Even if a later recall opens a new gap, keep the normal ranking
        // available; do not rank zero-gap rows until the actual pass needs it.
        if missing==0{continue;}
        if let Goal::SupportFront(front)=row.goal(){
            if super::front_support::anchor_from_leases(brain,rules,obs,front,state.ledger.book().stock_leases()).is_none(){continue;}
        }
        let (available,fixed)=rank_stock(state,brain,rules,obs,visible,row,&preferred,&defense_contacts);
        let candidates:Vec<_>=available.iter().copied().filter(|&id|state.ledger.book().stock_lease(id).is_none()).collect();
        if requests.len()>=64||candidate_edges.saturating_add(candidates.len())>8192{
            // Do not retain an unbounded second roster. The ordinary
            // authoritative ranked fallback still runs for every row.
            truncated=true;break;
        }
        candidate_edges+=candidates.len();
        requests.push(vera20k_skylyn_core::coordination::StockRequest{demand:row.demand,missing,
            candidates,fixed:fixed.clone()});
        ranked.insert(row.demand,(available,fixed));
    }
    let plan=vera20k_skylyn_core::coordination::plan_free_stock(&requests,8192);
    let predicted=plan.assignments.values().map(|ids|ids.len()).sum::<usize>();
    let mut matched=Vec::new();
    let mut committed=BTreeSet::new();
    // Commit in original L1 priority order. Re-read actual gaps: an earlier
    // authorized recall may have changed a later donor's supply.
    for row in &rows{
        let Ok(progress)=state.ledger.book().progress(now,council.mandates(),row.demand,&row.usable)else{continue;};
        let mut missing=progress.actual_gap().saturating_sub(state.ledger.book().held_count(row.demand,&row.held));
        if missing==0{continue;}
        if let Goal::SupportFront(front)=row.goal(){
            if super::front_support::anchor_from_leases(brain,rules,obs,front,state.ledger.book().stock_leases()).is_none(){
                if now%600<PERIOD{log::info!("auto play: ap075_support_dependency {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"front":front,"status":"AwaitActualParentStock"
                }));}
                continue;
            }
        }
        let (mut available,fixed)=ranked.remove(&row.demand).unwrap_or_else(||rank_stock(state,brain,rules,obs,visible,row,&preferred,&defense_contacts));
        let incumbents=preferred.get(&row.goal());
        if let Some(selected)=plan.assignments.get(&row.demand){
            // Keep an explicit/incumbent choice ahead of the joint advisory
            // plan; otherwise prefer its collision-free free-stock choices.
            // The remaining ranked list is the bounded fallback/recall path.
            available.sort_by_key(|id|(!fixed.contains(id),!selected.contains(id)));
        }
        for actor in available{
            if missing==0{break;}
            if committed.contains(&actor)||!state.member_authorized(brain,rules,obs,row.goal(),row.demand,row.key(),actor){continue;}
            let reservation=if let Some(old)=state.ledger.book().stock_lease(actor){
                if old.demand==row.demand{continue;}
                let Some(donor)=rows.iter().find(|r|r.demand==old.demand)else{continue;};
                if !(vera20k_skylyn_core::decision::recall_allowed(donor.record.need,row.record.need)
                    ||brain.director.l1.support_handoff(donor.goal(),row.goal(),actor,now))
                    ||!brain.census.unit(actor).is_some_and(|u|u.controllable()&&!u.in_service()
                        &&!brain.census.factory_handoffs.contains_key(&actor)
                        &&brain.tracked.tasks.get(actor).is_none()
                        &&super::tasking::open_attack_interruptible(brain,rules,obs,actor)
                        &&!obs.owned_by_hand(actor)){continue;}
                // Check the destination and exact old token before a
                // single ledger replacement; refusal leaves the old owner.
                let result=state.ledger.reassign_stock(now,council.mandates(),old,row.demand,row.key(),true);
                if result.is_ok(){
                    log::debug!("auto play: ap034_stock_recall tick={now} actor={actor} from={:?} to={:?}",
                        donor.goal(),row.goal());
                }
                result
            }else{state.ledger.reserve_stock(now,council.mandates(),row.demand,actor,row.key(),true)};
            if let Ok(lease)=reservation{
                committed.insert(actor);
                missing-=1;
                if plan.assignments.get(&row.demand).is_some_and(|ids|ids.contains(&actor)){
                    matched.push((actor,lease.id,[row.demand.decision.id.0,u64::from(row.demand.decision.revision),u64::from(row.demand.slot)]));
                }
                if incumbents.is_some_and(|ids|ids.contains(&actor)){
                    log::info!("auto play: ap073_stock_continuity {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":actor,"lease":lease.id,
                        "decision":row.demand.decision.id.0,"revision":row.demand.decision.revision,
                        "goal":format!("{:?}",row.goal())
                    }));
                }
                if matches!(row.goal(),Goal::Raid(_)|Goal::Intercept(_)){
                    let planned=brain.director.l1.pressure_plan(row.goal()).and_then(|p|p.actor);
                    let arrival=state.arrivals.get(&actor).is_some_and(|a|
                        (a.origin==row.demand||a.beneficiary==row.demand)&&a.key==row.record.need.key);
                    log::info!("auto play: ap066_pressure_lease {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"goal":format!("{:?}",row.goal()),
                        "actor":actor,"planned":planned,"arrival":arrival,"lease":lease.id,
                        "decision":row.demand.decision.id.0,"revision":row.demand.decision.revision
                    }));
                }
            }
        }
    }
    if plan.relocated>0||plan.incomplete||truncated||now%600<PERIOD{
        let planned:Vec<_>=plan.assignments.iter().flat_map(|(d,ids)|ids.iter().map(move |&id|
            (id,[d.decision.id.0,u64::from(d.decision.revision),u64::from(d.slot)]))).collect();
        log::info!("auto play: ap075_stock_plan {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"rows":requests.len(),"predicted_free":predicted,
            "matched_leases":matched.len(),"matched":matched,"planned":planned,"edge_checks":plan.examined,"relocated":plan.relocated,
            "candidate_edges":candidate_edges,"incomplete":plan.incomplete||truncated
        }));
    }
    // Superseded executing stock may cover the same exact new demand key;
    // never take from a still-live predecessor or re-charge its purchase.
    let tickets:Vec<_>=state.ledger.tickets().collect();
    for t in tickets{
        let Some(p)=state.ledger.book().purchase(t.id)else{continue;};
        if p.state==demand::PurchaseState::Proposed||council.mandates().requirement(now,p.beneficiary).is_some()
            ||t.product_actor.is_none(){continue;}
        let Some(ty)=supply::exact_type(rules,obs,t.quote.product)else{continue;};
        let Some(producer)=obs.current_producer(rules,ty)else{continue;};
        for row in &rows{
            if row.key()!=p.key||!supply::product_matches(rules,obs,row.record.need,t.quote.product,&row.record.candidates)
                ||!supply::producer_appropriate(brain,rules,obs,row.record.need,ty,producer,visible){continue;}
            if state.ledger.transfer(now,council.mandates(),t.id,row.demand,&row.usable,
                obs.production_enabled()||obs.forces_enabled()).is_ok(){break;}
        }
    }
    // A recalled held actor is no longer recovery supply for its donor.
    // Resolve exact identities against the final ledger before counting
    // external native pipeline or reporting purchase gaps.
    for row in &mut rows{
        row.external=state.ledger.book().held_count(row.demand,&row.held);
    }
    external_pending(state,brain,rules,obs,visible,&mut rows);
    rows
}

pub(super) fn line_available(state:&State,obs:&Observation<'_>,line:ProductionCategory)->bool{
    supply::idle_line(obs,line)&&!state.ledger.line_pending(line)&&!state.primary_pending.contains_key(&line)
}

/// Post-allocation coverage belongs to the actual L2 ledger. Publish a
/// bounded current view even when the portfolio deliberately defers buying.
fn report_supply(state:&mut State,brain:&AssistBrain,now:u64,rows:&[Row],complete:bool){
    state.reports.clear();
    if !complete{return;}
    for row in rows{
        let Ok(progress)=state.ledger.book().progress(now,brain.director.l1.council().mandates(),
            row.demand,&row.usable)else{continue;};
        state.reports.insert(row.goal(),SupplyReport{demand:row.demand,key:row.key(),
            observed_at:now,progress,external:row.external});
    }
    state.outcomes.retain(|goal,_|state.reports.contains_key(goal));
}
fn outcome(state:&mut State,obs:&Observation<'_>,row:&Row,status:&'static str,free:i32){
    let now=obs.tick();let id=row.demand.decision;
    let wait_ticks=state.capital.wait(obs,row.goal(),row.demand,status);
    if state.outcomes.get(&row.goal()).is_some_and(|&(old,reason,at)|
        old==id&&reason==status&&now.saturating_sub(at)<600){return;}
    state.outcomes.insert(row.goal(),(id,status,now));
    let Some(r)=state.reports.get(&row.goal())else{return;};
    let (used,cost)=state.ledger.book().approved_usage(row.demand);
    log::info!("auto play: ap069_supply {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"goal":format!("{:?}",row.goal()),
        "decision":[id.id.0,id.revision,u32::from(row.demand.slot)],
        "threshold":r.progress.threshold,"usable":r.progress.usable,"pending":r.progress.pending,
        "external":r.external,"unallocated":r.progress.unallocated,"uncovered":r.uncovered(),
        "policy_max_new":row.record.need.max_new,"free":free,
        "allowance":row.record.allowance.map(|a|(a.quantity,a.total_cost)),
        "used":[u64::from(used),cost],"status":status,"observed_status_ticks":wait_ticks,
        "native_idle_lines":LINES.iter().filter(|&&line|supply::idle_line(obs,line)
            &&obs.factory_line(line).is_some()).map(|line|format!("{line:?}")).collect::<Vec<_>>()
    }));
}

/// L1 decided on this precise alternate producer. Request only the native
/// selector; buy after observing its actual selection at a later epoch.
fn switch_primary(state:&mut State,brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    out:&mut Outbox,row:&Row,product:Provider,line:ProductionCategory,current:u64,visible:&[EnemyEntity])->bool{
    let Some(wanted)=brain.director.l1.approved_producer(row.demand,product)else{return false;};
    if wanted==current||!line_available(state,obs,line)||state.primary_next.contains_key(&line)||obs.has_pending_primary_commands()
        ||obs.has_pending_production_commands()||!obs.can_switch_own_primary(rules,wanted){return false;}
    let Some(ty)=supply::exact_type(rules,obs,product)else{return false;};
    if !super::regional_production::options(brain,rules,obs,ty).contains(&wanted)
        ||!supply::producer_appropriate(brain,rules,obs,row.record.need,ty,wanted,visible){return false;}
    if state.primary_pending.values().any(|s|s.at==obs.tick()){return false;}
    state.primary_pending.insert(line,Switch{demand:row.demand,product,producer:wanted,at:obs.tick()});
    state.primary_next.insert(line,obs.tick().saturating_add(PRIMARY_TERM));
    out.command(Command::TogglePrimaryFactory{entity_id:wanted});
    log::info!("auto play: ap032_primary_request tick={} goal={:?} decision={}:{} line={line:?} old={current} new={wanted}",
        obs.tick(),row.goal(),row.demand.decision.id.0,row.demand.decision.revision);
    true
}

fn procure(state:&mut State,brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],rows:&[Row],budget:&mut Budget,out:&mut Outbox){
    let now=obs.tick();
    for row in rows{
        let progress={
            let c=brain.director.l1.council();
            let Ok(p)=state.ledger.book().progress(now,c.mandates(),row.demand,&row.usable)else{continue;};p
        };
        if progress.procurement_gap()<=row.external{
            outcome(state,obs,row,if progress.actual_gap()==0{"Covered"}else{"PendingOrRecovery"},budget.free);continue;
        }
        if progress.unallocated!=0{
            outcome(state,obs,row,"AllocateBeforePurchase",budget.free);continue;
        }
        if row.record.need.max_new==0{
            outcome(state,obs,row,"PolicyStockOnly",budget.free);continue;
        }
        if brain.director.l1.replacement_paused(now,row.goal()){
            log::info!("auto play: ap064_replacement_hold {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"goal":format!("{:?}",row.goal()),
                "decision":[row.demand.decision.id.0,u64::from(row.demand.decision.revision),u64::from(row.demand.slot)]
            }));
            outcome(state,obs,row,"ReplacementHold",budget.free);continue;
        }
        if let Goal::SupportFront(front)=row.goal(){
            // run() temporarily owns the broker in state; never read the
            // empty AssistBrain procurement slot as if it were actual stock.
            let Some(plan)=brain.director.l1.support_plan(front,now)else{
                outcome(state,obs,row,"SupportPlanUnavailable",budget.free);continue;};
            let Some(a)=super::front_support::anchor_from_leases(brain,rules,obs,front,state.ledger.book().stock_leases())else{
                outcome(state,obs,row,"SupportAnchorUnavailable",budget.free);continue;};
            if !super::front_support::opponents(brain,rules,obs,&a,front,visible).iter().any(|e|
                Some(e.quote.target)==plan.purchase_target&&e.quote.hp.saturating_sub(e.quote.responding90.saturating_mul(2))>=e.quote.hp.div_ceil(3)){
                outcome(state,obs,row,"SupportThreatChanged",budget.free);continue;
            }
        }
        if !row.record.candidates.iter().any(|c|brain.director.l1.purchase_selected(row.goal(),c.key)){
            let status=if row.record.candidates.is_empty(){"NoProductQuote"}
                else if !row.record.candidates.iter().any(|c|c.readiness==Readiness::Ready){"NoReadyProduct"}
                else if !row.record.candidates.iter().any(|c|c.readiness==Readiness::Ready
                    &&state.retry_allowed(now,row.key(),c.key)){"NativeRetryBackoff"}
                else{"PortfolioDeferred"};
            outcome(state,obs,row,status,budget.free);
            request(state,brain,now,row,progress,ReviewReason::Blocked);continue;
        }
        let settling=matches!(row.goal(),Goal::Capture(_)|Goal::Survey|Goal::SurveyAsset(_))
            .then(||brain.census.units.iter().take(MAX_STOCK_SCAN)
                .filter(|u|state.ledger.book().stock_lease(u.entity_id).is_none()&&!row.usable.contains(&u.entity_id))
                .find_map(|u|supply::settling_candidate(brain,rules,obs,row.record.need,u,visible)
                    .map(|task|(u.entity_id,task)))).flatten();
        if let Some((actor,task))=settling{
            log::info!("auto play: ap064_handoff_purchase_hold {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":actor,"old_task":task.0,
                "goal":format!("{:?}",row.goal()),"actual_stock":false}));
            outcome(state,obs,row,"ActorHandoff",budget.free);continue;
        }
        let mut made=false;let mut busy=false;let mut switched=false;let mut route_blocked=false;
        let mut no_cash=false;let mut exhausted=false;let mut wait=false;
        let mut native_blocked=false;let mut missing_producer=false;let mut deadline=false;
        let mut placement=false;let mut grant_mismatch=false;let mut backoff=false;
        let (approved_n,approved_cost)=state.ledger.book().approved_usage(row.demand);
        for sub in &row.record.substitutes{
            if !brain.director.l1.purchase_selected(row.goal(),sub.product){continue;}
            if !state.retry_allowed(now,row.key(),sub.product){backoff=true;continue;}
            let Some(ty)=supply::exact_type(rules,obs,sub.product)else{continue;};
            let line=category_for_object(ty);
            if !line_available(state,obs,line)||super::plan::line_proposed(rules,obs,out,line){
                busy=true;continue;
            }
            let price=obs.cost_of(rules,ty);
            let Ok(price_u)=u64::try_from(price)else{continue;};
            if !brain.director.l1.council().allows_product(now,row.demand,sub.product,price_u){grant_mismatch=true;continue;}
            if row.record.allowance.is_none_or(|a|approved_n>=a.quantity
                ||approved_cost.saturating_add(price_u)>a.total_cost){exhausted=true;continue;}
            if price>budget.free{no_cash=true;continue;}
            // Exact native readiness again, not the AP031 quote from a
            // prior tick. In particular a captured/removed prerequisite
            // and a producer's loss invalidate the purchase.
            if obs.can_build(rules,ty,true)!=CanBuild::Yes
                ||!super::composition::air_stock_allows(rules,obs,ty){native_blocked=true;continue;}
            if obs.in_production(rules,sub.product.type_id)
                ||obs.intent_on_cooldown(&Intent::QueueProduction{type_id:sub.product.type_id}){
                wait=true;continue;
            }
            let finish=now.saturating_add(obs.base_build_ticks(rules,ty).max(0) as u64);
            // A renewed tranche never extends the original L1 assault window.
            let front_expired=if let Goal::Attack(target)=row.goal(){
                brain.director.l1.front_assembly(target,now).is_none_or(|(end,_)|finish>=end)
            }else{false};
            if front_expired||row.record.deadline.is_some_and(|end|finish>=end){deadline=true;continue;}
            let Some(producer)=obs.current_producer(rules,ty)else{missing_producer=true;continue;};
            if !supply::producer_appropriate(brain,rules,obs,row.record.need,ty,producer,visible){
                if switch_primary(state,brain,rules,obs,out,row,sub.product,line,producer,visible){
                    switched=true;break;
                }
                route_blocked=true;continue;
            }
            let worker_bay=if row.goal()==Goal::Foundation(decision::Capability::Harvester){
                brain.director.l1.expansion_worker_bay()
            }else{None};
            if let Some(bay)=worker_bay{
                if state.capital.worker_pending(bay,now)
                    ||super::expand::unserved_worker_bay(brain,rules,obs)!=Some(bay)
                    ||super::expand::worker_service_route(brain,rules,obs,ty,bay,producer,visible).is_none(){
                    route_blocked=true;continue;
                }
            }
            let mut branch=None;
            let mut capital_focus=None;
            if ty.category==ObjectCategory::Building{
                if !super::investment::capacity_current(brain,rules,obs,row.record.need,sub.product.type_id,budget){
                    native_blocked=true;continue;
                }
                if !build::available_structure(brain,rules,obs,ty,sub.product.type_id){placement=true;continue;}
                if let Some((site,air))=super::branch_defense::target(row.record.need){
                    let Some(at)=super::branch_defense::subject(brain,rules,obs,site)else{placement=true;continue;};
                    if budget.free<price.saturating_add(1200)||super::branch_defense::has_cover(rules,obs,at,air){
                        placement=true;continue;
                    }
                    let Some(plot)=build::branch_plot(brain,rules,obs,ty,sub.product.type_id,at,air,visible)else{placement=true;continue;};
                    branch=Some((site,air,plot));
                }else{
                    let mut focus=None;
                    if !build::preflight_site(brain,rules,obs,ty,sub.product.type_id,&mut focus){
                        placement=true;continue;
                    }
                    if ty.resource_destination{capital_focus=focus;}
                }
            }
            let quote=Quote{product:sub.product,line,producer,cost:price};
            let result=state.ledger.propose(now,brain.director.l1.council().mandates(),row.demand,
                &row.usable,row.key(),quote,obs.production_enabled(),row.external,budget);
            match result{
                Ok(id)=>{
                    state.capital.propose(obs,id,super::capital::Intent{
                        selection:brain.director.l1.capital_selection(row.goal(),sub.product,row.demand),
                        estimated_ticks:finish.saturating_sub(now),focus:capital_focus,worker_bay
                    });
                    state.proposed_purposes.insert(id,vera20k_skylyn_core::operation::ProductionPurpose{
                        purchase:id,demand:row.demand,goal:row.goal(),key:row.key(),
                        priority:row.record.need.priority,quoted_cost:price,proposed_at:now,
                    });
                    if let Some((site,air,plot))=branch{
                        brain.asset_defense_builds.insert(sub.product.type_id,site);
                        brain.branch_defense_roles.insert(sub.product.type_id,air);
                        brain.outpost_builds.insert(sub.product.type_id,plot);
                        log::info!("auto play: ap099_branch_queue {}",serde_json::json!({
                            "tick":now,"house":obs.house().index(),"asset":site,"air":air,
                            "plot":plot,"type":sub.product.type_id.index(),"price":price,"purchase":id.0
                        }));
                    }
                    out.intent(Intent::QueueProduction{type_id:sub.product.type_id});
                    log::info!("auto play: ap032_queue_proposed tick={now} goal={:?} decision={}:{} purchase={} product={} line={line:?} producer={producer} price={price} free={} actual={} pending={} external={}",
                        row.goal(),row.demand.decision.id.0,row.demand.decision.revision,id.0,ty.id,budget.free,
                        progress.usable,progress.pending,row.external);
                    log::info!("auto play: ap032_native_quote {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"purchase":id.0,
                        "decision":[row.demand.decision.id.0,u64::from(row.demand.decision.revision)],
                        "slot":row.demand.slot,"goal":format!("{:?}",row.goal()),"type_id":sub.product.type_id.index(),
                        "category":format!("{:?}",sub.product.category),"line":format!("{line:?}"),
                        "producer":producer,"cost":price,"threshold":row.record.need.threshold}));
                    if let Goal::SupportFront(front)=row.goal(){
                        log::info!("auto play: ap048_support_queue {}",serde_json::json!({
                            "tick":now,"house":obs.house().index(),"front":front,"purchase":id.0,
                            "product":sub.product.type_id.index(),"cost":price,
                            "started":brain.director.l1.support_plan(front,now).map(|p|p.started)
                        }));
                    }
                    made=true;break; // at most one new purchase per requirement per review
                }
                Err(demand::Error::AllowanceExceeded)=>exhausted=true,
                Err(demand::Error::NoFunds)=>no_cash=true,
                Err(demand::Error::NotNeeded|demand::Error::UnallocatedSupply)=>break,
                Err(_)=>{},
            }
        }
        let status=if made{"Proposed"}else if switched{"PrimarySwitch"}
            else if row.record.allowance.is_none()||exhausted{"AllowanceMissingOrExhausted"}
            else if grant_mismatch{"ProductNotAuthorized"}else if busy{"LineBusy"}
            else if no_cash{"Funds"}else if backoff{"NativeRetryBackoff"}else if wait{"NativeCooldown"}else if deadline{"Deadline"}
            else if missing_producer{"NoProducer"}else if placement{"PlacementBlocked"}
            else if route_blocked{"ProducerRouteBlocked"}else if native_blocked{"NativeNotReady"}
            else{"NoExecutableSubstitute"};
        outcome(state,obs,row,status,budget.free);
        if made||switched{continue;}
        if exhausted||row.record.allowance.is_none(){
            request(state,brain,now,row,progress,if exhausted{ReviewReason::AllowanceExhausted}else{ReviewReason::Blocked});
        }else if route_blocked||placement{
            request(state,brain,now,row,progress,ReviewReason::ResourceConflict);
        }else if !busy&&!no_cash&&!wait&&!backoff{
            request(state,brain,now,row,progress,ReviewReason::Blocked);
        }
        // A saving hold derives ONLY from an explicit high-priority L1
        // requirement and its currently Ready quote. Never make a virtual
        // army reserve. If the producer/route isn't viable, do not freeze
        // all other spending for an imaginary product.
        if row.priority()>=110&&(no_cash||row.record.allowance.is_none()||exhausted){
            let saving=row.record.candidates.iter().filter(|c|c.readiness==Readiness::Ready)
                .filter_map(|c|{
                    let ty=supply::exact_type(rules,obs,c.key)?;
                    let producer=obs.current_producer(rules,ty)?;
                    if obs.can_build(rules,ty,true)!=CanBuild::Yes||!supply::producer_appropriate(brain,rules,obs,
                        row.record.need,ty,producer,visible){return None;}
                    Some(obs.cost_of(rules,ty).max(0))
                }).min().unwrap_or(0).min(budget.free.max(0));
            if saving>0{*budget=budget.reserving(saving);}
        }
    }
}

fn review_expired(state:&mut State,brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity]){
    let now=obs.tick();
    let rows:Vec<_>=brain.director.l1.council().records().filter_map(|r|{
        if r.deadline.is_none_or(|until|now<until){return None;}
        let expected=brain.director.l1.council().review_reference(r.need.goal)?;
        Some((expected,r.clone()))
    }).collect();
    for (expected,r) in rows{
        // Known free/pending supply or a use-only goal asks L1 for renewal
        // without a production allowance; AP033 owns actual task renewal.
        let unallocated=brain.census.units.iter().filter(|u|state.ledger.book().stock_owner(u.entity_id).is_none()
            &&supply::stock_qualified_with_owner(brain,rules,obs,r.need,u,visible,state.stock_owner(u.entity_id))).take(r.need.threshold as usize).count() as u32;
        let pending=state.ledger.book().outstanding().filter(|p|p.key==r.need.key)
            .count().min(u32::MAX as usize) as u32;
        let row=Row{demand:DemandRef{decision:expected,slot:0},record:r,usable:BTreeSet::new(),external:0,held:BTreeMap::new()};
        let progress=demand::Progress{threshold:row.record.need.threshold,usable:0,unallocated,pending};
        if unallocated>0||pending>0||row.record.need.max_new==0{
            enqueue_review(state,brain,now,&row,progress,ReviewReason::Deadline);
        }else if obs.production_enabled(){
            request(state,brain,now,&row,progress,ReviewReason::Deadline);
        }
    }
}

fn maintenance(state:&mut State,brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,budget:&mut Budget,out:&mut Outbox){
    if !obs.production_enabled()||obs.has_pending_production_commands(){return;}
    let Some(g @ MaintenanceGrant{epoch,actor,max_cost,..})=brain.director.l1.maintenance(obs.tick())else{return;};
    if state.repair_used==Some(epoch)||state.repair_proposal.is_some()
        ||!obs.owns_object(actor)||obs.owned_by_hand(actor){return;}
    let Some((false,price))=obs.own_repair_quote(rules,actor)else{return;};
    if price>max_cost||!budget.try_commit(price){return;}
    state.repair_used=Some(epoch);
    state.repair_proposal=Some((obs.tick(),actor));
    brain.repairing.insert(actor,obs.tick().saturating_add(900));
    out.command(Command::ToggleRepair{entity_id:actor});
    log::info!("auto play: ap032_maintenance_request tick={} grant={} actor={actor} quote={price} limit={} free={}",
        obs.tick(),g.epoch,g.max_cost,budget.free);
}

/// L2 checks exact current stock authority before an exceptional task
/// outcome reaches L1. No new price, product, quantity or strategic goal.
pub(super) fn review_task(brain:&mut AssistBrain,now:u64,n:vera20k_skylyn_core::assignment::ReviewNotice,
    other_live:bool)->Option<vera20k_skylyn_core::assignment::Disposition>{
    let current=brain.procurement.stock_lease(n.lease.actor)==Some(n.lease);
    if !current{return None;}
    let disposition=brain.director.l1.report_task_result(now,n,other_live)?;
    // The release must be observed by L2 on the very next pass even if
    // the council retains the same goal and the periodic interval is not due.
    brain.procurement.dirty=true;
    Some(disposition)
}

pub(super) fn run(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],mut budget:Budget,out:&mut Outbox)->Budget{
    let mut state=std::mem::take(&mut brain.procurement);
    let now=obs.tick();
    // A direct command refused before admission has no attempt token.
    // Only clear the matching local cooldown, never toggle native state.
    if let Some((at,actor))=state.repair_proposal{
        let ttl=if state.repair_attempt.is_some(){ADMISSION_TIMEOUT}else{PERIOD};
        if now.saturating_sub(at)>=ttl{
            if obs.own_repair_quote(rules,actor).is_some_and(|(active,_)|!active)
                &&brain.repairing.get(&actor)==Some(&at.saturating_add(900)){
                brain.repairing.remove(&actor);
            }
            state.repair_proposal=None;state.repair_attempt=None;
        }
    }
    state.observe(rules,obs);
    if now%120==0{
        use crate::rules::object_type::FactoryType;
        let mut producers=BTreeMap::<ProductionCategory,usize>::new();
        for u in brain.census.units.iter().filter(|u|u.slot==super::census::Slot::Building){
            let Some(ty)=obs.entity_type(rules,u.entity_id)else{continue;};
            if !obs.owns_object(u.entity_id)||obs.building_under_construction(u.entity_id){continue;}
            let Some(kind)=ty.factory_type()else{continue;};
            let lines:&[ProductionCategory]=match kind{
                FactoryType::BuildingType=>&[ProductionCategory::Building,ProductionCategory::Defense],
                FactoryType::InfantryType=>&[ProductionCategory::Infantry],
                FactoryType::UnitType if ty.naval=>&[ProductionCategory::Ship],
                FactoryType::UnitType=>&[ProductionCategory::Vehicle],
                FactoryType::AircraftType=>&[ProductionCategory::Aircraft],
            };
            for &line in lines{*producers.entry(line).or_default()+=1;}
        }
        log::info!("auto play: ap119_line_sample {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"cash":obs.credits(),"free":budget.free,
            "production_enabled":obs.production_enabled(),"lines":LINES.iter().map(|&line|{
                let native=obs.factory_line(line);
                serde_json::json!({"line":format!("{line:?}"),"native_record":native.is_some(),
                    "producer_count":producers.get(&line).copied().unwrap_or(0),
                    "idle":(producers.get(&line).copied().unwrap_or(0)>0).then(||supply::idle_line(obs,line)),
                    "pending":state.ledger.line_pending(line),"switch_pending":state.primary_pending.contains_key(&line)})
            }).collect::<Vec<_>>()
        }));
    }
    state.field_ready(brain,rules,obs);
    let ids:Vec<_>=brain.director.l1.council().records().filter_map(|r|
        brain.director.l1.council().demand(now,r.need.goal)).collect();
    let changed=ids!=state.decisions;
    let plan_epoch=brain.director.l1.review_epoch();
    let roster_changed=plan_epoch!=state.plan_epoch;
    if changed||roster_changed||state.dirty||state.last.is_none_or(|at|now.saturating_sub(at)>=PERIOD){
        state.last=Some(now);state.dirty=false;state.decisions=ids;state.plan_epoch=plan_epoch;
        state.review_after.retain(|goal,_|brain.director.l1.council().review_reference(*goal).is_some());
        let complete=brain.census.units.len()<=MAX_STOCK_SCAN;
        let rows=allocate(&mut state,brain,rules,obs,visible,complete);
        report_supply(&mut state,brain,now,&rows,complete);
        if brain.director.l1.maintenance(now).is_some_and(|g|g.urgent){
            maintenance(&mut state,brain,rules,obs,&mut budget,out);
        }
        // The upstream exact queue->product receipt explicitly excludes
        // per-factory MOD queues. Do not create unattributable new work.
        if rules.general.per_factory_queues{
            if !state.warned_mod&&obs.production_enabled(){
                log::warn!("auto play: ap032 unsupported_per_factory_queue tick={now}; new procurement withheld");
                state.warned_mod=true;
            }
        }else if complete&&obs.production_enabled()&&!obs.has_pending_production_commands()
            &&!obs.has_pending_primary_commands(){
            procure(&mut state,brain,rules,obs,visible,&rows,&mut budget,out);
        }
        if now%600<PERIOD {
            log::info!("auto play: ap069_procurement_gate {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"complete":complete,"production":obs.production_enabled(),
                "per_factory":rules.general.per_factory_queues,"pending_native":obs.has_pending_production_commands(),
                "pending_primary":obs.has_pending_primary_commands(),"free":budget.free,"rows":rows.len()
            }));
        }
        if complete&&(obs.production_enabled()||obs.forces_enabled()){
            review_expired(&mut state,brain,rules,obs,visible);
        }
        maintenance(&mut state,brain,rules,obs,&mut budget,out);
        if now%600<PERIOD||changed{
            log::info!("auto play: ap032_epoch tick={now} demands={} stock={} tickets={} free={} debt={} complete={complete}",
                rows.len(),state.ledger.book().stock_leases().count(),state.ledger.tickets().count(),budget.free,budget.committed);
        }
    }
    state.trace(now,obs.decision_profile_enabled());
    brain.procurement=state;
    budget
}

/// Last assistant-only fail-closed guard. A leftover legacy producer or
/// direct queue command cannot escape L1 authorization. The player's own
/// board/command sources are not filtered here. Paid placement is not a
/// purchase; independent native admission still owns it.
pub(super) fn filter_output(brain:&mut AssistBrain,obs:&Observation<'_>,out:&mut Outbox){
    let now=obs.tick();let state=&mut brain.procurement;
    let l1=&brain.director.l1;
    let council=l1.council();
    let mut accepted=BTreeSet::new();
    out.intents.retain(|i|match *i{
        Intent::QueueProduction{type_id}=>{
            let id=state.proposal_for(now,type_id);
            let legal=obs.production_enabled()&&id.is_some_and(|id|{
                let Some(t)=state.ledger.ticket(id)else{return false;};
                let Some(p)=state.ledger.book().purchase(id)else{return false;};
                p.state==demand::PurchaseState::Proposed&&u64::try_from(t.quote.cost).ok().is_some_and(|cost|
                    council.allows_product(now,p.origin,t.quote.product,cost))
                    &&council.records().any(|r|r.decision==Some(p.origin.decision)
                        &&l1.purchase_selected(r.need.goal,t.quote.product))&&accepted.insert(id)
            });
            if !legal{log::warn!("auto play: ap032_legacy_queue_blocked tick={now} product={type_id}");}
            legal
        }
        Intent::CancelProduction{..}|Intent::SuspendProduction{..}=>false,
        Intent::PlaceBuilding{type_id,..}=>obs.production_enabled()
            &&obs.ready_buildings().any(|p|p.type_id==type_id),
        Intent::TakeProduct{category}=>obs.production_enabled()&&obs.finished_product(category).is_some(),
        _=>true,
    });
    // A removed proposal is explicitly refused, not left to age out.
    let lost:Vec<_>=state.ledger.tickets().filter(|t|t.proposed_at==now&&t.attempt.is_none()&&!accepted.contains(&t.id))
        .map(|t|t.id).collect();
    for id in lost{let _=state.ledger.refuse_proposal(now,id);state.dirty=true;}
    out.primary_for_queue.clear();
    let mut primary_seen=BTreeSet::new();let mut repair_seen=false;
    out.commands.retain(|cmd|match *cmd{
        Command::QueueProduction{..}|Command::CancelProductionByType{..}|Command::SuspendProduction{..}
        |Command::QueueProductionAtFactory{..}|Command::CancelProductionAtFactory{..}|Command::SuspendProductionAtFactory{..}
        |Command::CameoAtFactory{..}|Command::CycleProducerFocus{..}
        |Command::PlaceReadyBuilding{..}|Command::PlaceProducedMobile{..}=>false,
        Command::TogglePrimaryFactory{entity_id}=>obs.production_enabled()
            &&state.primary_pending.values().any(|s|s.at==now&&s.producer==entity_id
                &&council.mandates().requirement(now,s.demand).is_some()
                &&l1.approved_producer(s.demand,s.product)==Some(entity_id))
            &&primary_seen.insert(entity_id),
        Command::ToggleRepair{entity_id}=>if !repair_seen&&obs.production_enabled()
            &&state.repair_proposal==Some((now,entity_id))
            &&l1.maintenance(now).is_some_and(|g|g.actor==entity_id){
                repair_seen=true;true
            }else{false},
        _=>true,
    });
    state.trace(now,obs.decision_profile_enabled());
    state.trace_report(obs);
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::sim::{arena_fixture::{clear_ground_ini,rival_arena},
        command_feedback::{Attempt as NativeAttempt,AttemptId}};
    use vera20k_skylyn_core::decision::{Area,Capability};
    use vera20k_skylyn_core::demand::{DecisionCause,Mandates,PurchaseAllowance,Purpose,Requirement};

    #[test]
    fn ap115_history_cursor_reads_only_new_rows_and_reports_gap(){
        let owner=InternedId::from_index(1);
        let key=NeedKey{capability:Capability::LineCombat,area:Area::Field};
        let mut mandates=Mandates::new(16);
        let decision=mandates.publish(0,DecisionCause::StrategicChoice,&[Requirement{
            slot:0,key,threshold:2,deadline:None,purpose:Purpose::StrategicReserve,production:None
        }]).unwrap();
        let demand=DemandRef{decision,slot:0};
        let mut state=State{owner:Some(owner),ledger:Ledger::new(4),..State::default()};
        let lease=state.ledger.reserve_stock(1,&mandates,demand,7,key,true).unwrap();
        state.trace(1,true);
        assert_eq!((state.history_cursor,state.history_work.flushes,
            state.history_work.previous_scan_rows,state.history_work.suffix_rows),(1,1,1,1));
        state.trace(1,true);
        assert_eq!(state.history_work.flushes,1);
        assert!(state.ledger.release_stock(2,lease,StockRelease::Reassigned));
        state.trace(2,true);
        assert_eq!((state.history_cursor,state.history_work.flushes,
            state.history_work.previous_scan_rows,state.history_work.suffix_rows),(2,2,3,2));
        for tick in 3..=6{
            let next=state.ledger.reserve_stock(tick,&mandates,demand,7,key,true).unwrap();
            assert!(state.ledger.release_stock(tick,next,StockRelease::Reassigned));
        }
        state.trace(6,true);
        assert_eq!((state.history_cursor,state.history_work.flushes,state.history_work.previous_scan_rows,
            state.history_work.suffix_rows,state.history_work.gap_flushes),(10,3,7,6,1));
    }

    #[test]
    fn ap090_arrival_requires_exact_live_controlled_product() {
        let rules=RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n1=OTHER\n[TANK]\nStrength=300\nSpeed=5\n[OTHER]\nStrength=300\nSpeed=5\n"
        )).expect("synthetic rules");
        let mut sim=rival_arena(&rules,0xA90);
        sim.intern_rule_type_ids(&rules);sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let product=Provider{category:ObjectCategory::Vehicle,type_id:sim.interner.intern("TANK")};
        let other=Provider{type_id:sim.interner.intern("OTHER"),..product};
        let actor=sim.spawn_object("TANK","Americans",6,20,255,&rules).expect("own tank");
        let obs=Observation::new(&sim,owner);
        assert!(controlled_product(&obs,actor,product));
        assert!(!controlled_product(&obs,actor,other));
        let manual=BTreeSet::from([actor]);
        let obs=Observation::new(&sim,owner).with_manual_scope(&manual);
        assert!(present_product(&obs,actor,product));
        assert!(!controlled_product(&obs,actor,product));
    }

    #[test]
    fn ap032_native_queue_receipts_do_not_imply_delivery() {
        let owner=InternedId::from_index(1);
        let product=Provider{category:ObjectCategory::Vehicle,type_id:InternedId::from_index(7)};
        let key=NeedKey{capability:Capability::LineCombat,area:Area::Delivery};
        let mut mandates=Mandates::new(16);
        let decision=mandates.publish(0,DecisionCause::StrategicChoice,&[Requirement{
            slot:0,key,threshold:2,deadline:None,purpose:Purpose::StrategicReserve,
            production:Some(PurchaseAllowance{quantity:2,total_cost:1000})}]).unwrap();
        let demand=DemandRef{decision,slot:0};
        let mut state=State{owner:Some(owner),..State::default()};
        let mut budget=Budget{free:1000,committed:0,income:None};
        state.ledger.reserve_stock(0,&mandates,demand,8,key,true).unwrap();
        let id=state.ledger.propose(10,&mandates,demand,&BTreeSet::from([8]),key,
            Quote{product,line:ProductionCategory::Vehicle,producer:5,cost:500},
            true,0,&mut budget).unwrap();
        let command=Command::QueueProduction{type_id:product.type_id};
        state.intent_receipt(&IntentReceipt{tick:10,intent:Intent::QueueProduction{
            type_id:product.type_id},status:AdmissionStatus::Queued});
        assert_eq!(state.ledger.book().purchase(id).unwrap().state,demand::PurchaseState::Proposed);
        let attempt=NativeAttempt{id:AttemptId(1),owner,issued_at:9,authority:0};
        state.admitted(&Admission{attempt,command:command.clone()});
        assert_eq!(state.ledger.book().purchase(id).unwrap().state,demand::PurchaseState::Proposed);
        let attempt=NativeAttempt{issued_at:10,..attempt};
        state.admitted(&Admission{attempt,command:command.clone()});
        let _=state.executed(&Execution{attempt,tick:11,command,status:ExecutionStatus::Applied,product:Some(99)});
        assert!(state.ledger.product_pending(99));
        assert!(state.stock_owner(99).is_none());
        state.scope_changed(12);
        assert!(state.stock_owner(8).is_none());
        assert!(state.ledger.product_pending(99));
    }

    #[test]
    fn ap032_unapproved_assistant_native_expense_cannot_escape() {
        let rules=RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nSpeed=5\n"
        )).expect("synthetic rules");
        let mut sim=rival_arena(&rules,0xA32);
        sim.intern_rule_type_ids(&rules);sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let ty=sim.interner.intern("TANK");
        let obs=Observation::new(&sim,owner).with_work_scope(true,true,true);
        let mut brain=AssistBrain::new(0xA32);
        let mut out=Outbox::default();
        out.intent(Intent::QueueProduction{type_id:ty});
        out.command(Command::QueueProduction{type_id:ty});
        out.command(Command::ToggleRepair{entity_id:5});
        filter_output(&mut brain,&obs,&mut out);
        assert!(out.intents.is_empty());
        assert!(out.commands.is_empty());
    }
}
