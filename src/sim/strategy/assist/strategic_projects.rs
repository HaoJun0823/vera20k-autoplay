//! Native adapter for the portable strategic capital policy.
//!
//! Observation/RuleSet and native queue/site/authority checks live here, NOT
//! in vera20k-skylyn-core. Only the existing Outbox and Budget spend money.
//! The portable lease selects one quote; a paid or refused action is never
//! inferred from the quote. Operations and native receipt owners settle it.
use crate::rules::{
    combat_capability::{WeaponMatch, maritime_fire, weapon_match},
    object_type::{FactoryType, ObjectCategory, ObjectType},
    prerequisite::Prerequisite,
    ruleset::RuleSet,
};
use crate::sim::{
    control::{brain::Outbox, intent::Intent, observation::Observation},
    intern::InternedId,
    production::{CanBuild, ProductionCategory, category_for_object},
};
use vera20k_skylyn_core::{Funding, FundingLease, ProjectKind, Quote, ReviewClock, CapitalReadiness, continuity_priority,
    CROSS_UNIT_PRIORITY, CROSS_FACILITY_PRIORITY};
use super::{AssistBrain, build, composition, expand, plan::{self, Budget, Item}};

type NativeQuote = Quote<InternedId>;
const RECOVERY_ATTRIBUTION_TERM:u64=3600;

#[derive(Debug)]
struct Facility {
    started:u64,
    quote:NativeQuote,
    attempt:Option<crate::sim::command_feedback::AttemptId>,
    product:Option<u64>,
}

#[derive(Debug, Default)]
pub(super) struct Projects {
    clock: ReviewClock,
    lease: FundingLease<InternedId>,
    quotes: Vec<NativeQuote>,
    cross_target: Option<u64>,
    last_hold: Option<(ProjectKind, InternedId)>,
    facility: Option<Facility>,
    recovery_targets: std::collections::BTreeMap<u64,u64>,
}
impl Projects {
    pub(super) fn revoke(&mut self, now:u64) {
        self.invalidate(now);
        self.facility=None;
        self.recovery_targets.clear();
    }
    pub(super) fn recovery_requested(&mut self, now:u64, target:u64) {
        self.recovery_targets.entry(target).or_insert(now);
    }
    pub(super) fn recovery_landed(&mut self, now:u64, target:u64, engineering_claim:bool) {
        if let Some(start)=self.recovery_targets.remove(&target) {
            if engineering_claim && now.saturating_sub(start)<RECOVERY_ATTRIBUTION_TERM {
                log::info!("auto play: skylyn_recovery_capture_owned tick={now} target={target} age={} engineering_claim=true",now.saturating_sub(start));
            }
        }
    }
    pub(super) fn facility_proposed(&mut self,now:u64,quote:NativeQuote) {
        self.facility=Some(Facility{started:now,quote,attempt:None,product:None});
    }
    pub(super) fn admitted(&mut self,receipt:&crate::sim::command_feedback::Admission) {
        use crate::sim::command::Command;
        if let Some(f)=&mut self.facility {
            if f.attempt.is_none()&&f.started==receipt.attempt.issued_at
                &&matches!(receipt.command,Command::QueueProduction{type_id} if type_id==f.quote.key) {
                f.attempt=Some(receipt.attempt.id);
            }
        }
    }
    pub(super) fn executed(&mut self,receipt:&crate::sim::command_feedback::Execution) {
        use crate::sim::{command::Command,command_feedback::ExecutionStatus};
        let Some(f)=&mut self.facility else{return;};
        if f.attempt==Some(receipt.attempt.id)&&matches!(receipt.command,Command::QueueProduction{..}) {
            if receipt.status==ExecutionStatus::Applied {
                f.product=receipt.product;
                log::info!("auto play: skylyn_project_receipt tick={} kind={:?} type={} product={:?}",
                    receipt.tick,f.quote.kind,f.quote.key,f.product);
            }else{self.facility=None;}
        }else if matches!(receipt.command,Command::PlaceReadyBuilding{type_id,..} if type_id==f.quote.key)
            &&f.product.is_some()&&f.product==receipt.product&&receipt.status==ExecutionStatus::Applied {
            log::info!("auto play: skylyn_project_placed tick={} kind={:?} type={} product={:?}",
                receipt.tick,f.quote.kind,f.quote.key,f.product);
            self.facility=None;
        }
    }
    pub(super) fn observe(&mut self,obs:&Observation<'_>) {
        let now=obs.tick();
        self.recovery_targets.retain(|_,start|now.saturating_sub(*start)<RECOVERY_ATTRIBUTION_TERM);
        if self.facility.as_ref().is_some_and(|f|
            now.saturating_sub(f.started)>=if f.product.is_some(){5400}else{450}
            || f.product.is_some_and(|id| !obs.owns_object(id))) {
            if let Some(f)=self.facility.take(){
                log::info!("auto play: skylyn_project_unconfirmed tick={now} kind={:?} type={} product={:?}",f.quote.kind,f.quote.key,f.product);
            }
        }
    }
    pub(super) fn invalidate(&mut self, now:u64) {
        self.lease.interrupt(now);
        self.clock.invalidate();
        self.quotes.clear();
        self.cross_target=None;
        self.last_hold=None;
    }
}

/// In particular, no project is allowed to starve the first miner, vehicle,
/// generator, an active raid counter, or a campaign's limited field operation.
fn operating(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,budget:&Budget)->bool {
    // Reject cheap decisive facts before asking the native affordability
    // and composition owners for detailed evidence.
    let mut context=CapitalReadiness {
        authorized: obs.production_enabled() && obs.forces_enabled(),
        sovereign_economy: brain.census.yards>0 && brain.census.refineries>0 && brain.census.harvesters>0,
        critical_work: brain.director.field_operation() || brain.director.emergency_spending(obs)
            || brain.director.under_attack_now() || brain.board.core_at_risk()
            || brain.director.recovering_income() || brain.director.recovering_under_fire()
            || brain.mobilization.active(),
        power_ready: !obs.power_blackout_active() && !plan::power_short(rules,obs,&brain.census),
        essential_production_ready: true,
        available_fighters: brain.census.available_fighters(),
    };
    if !context.permits_projects(){return false;}
    context.power_ready &= !plan::needs_power_reserve(rules,obs,&brain.census,budget.free);
    context.essential_production_ready = composition::basic_miner_floor(brain,rules,obs).is_none()
        && composition::core_armour_floor(brain,rules,obs).is_none();
    context.permits_projects()
}
fn eligible_line(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&Outbox,
                 ty:&ObjectType,id:InternedId)->bool {
    let cat=category_for_object(ty);
    !brain.census.line(cat).busy() && !plan::line_proposed(rules,obs,out,cat)
        && obs.can_build(rules,ty,true)==CanBuild::Yes && obs.has_producer(rules,ty)
        && !obs.in_production(rules,id)
        && !obs.intent_on_cooldown(&Intent::QueueProduction{type_id:id})
        && composition::air_stock_allows(rules,obs,ty)
        && (ty.category!=ObjectCategory::Building
            ||(build::available_structure(brain,rules,obs,ty,id)
                &&plan::power_deficit(rules,obs,&brain.census,ty.power.min(0))==0))
}

fn quote(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,id:InternedId,
         kind:ProjectKind,priority:u16,floor:i32)->NativeQuote {
    Quote {kind,key:id,price:obs.cost_of(rules,ty),operating_floor:floor.max(0),priority}
}

fn continuity_needed(brain:&AssistBrain)->bool {
    brain.census.yards==1 && !expand::owns_yard_maker(&brain.census)
        && !brain.operations.backup_pending()
}
fn continuity_quotes(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&Outbox,
                     floor:i32)->Option<NativeQuote> {
    if !super::p3_continuity_enabled() || !continuity_needed(brain) {return None;}
    // A vulnerable sole builder is a priority even if it has not yet been
    // attacked. Otherwise require a mature screen before buying redundancy.
    let vulnerable=brain.census.units.iter().any(|u|u.traits.yard&&u.health_permille<900);
    let priority=continuity_priority(vulnerable,brain.census.available_fighters(),brain.census.harvesters)?;
    if let Some((ty,id))=expand::yard_maker(rules,obs)
        .filter(|(ty,id)|eligible_line(brain,rules,obs,out,ty,*id))
    {
        // Same actual plot witness used by the native home deployment owner.
        // No spending on an MCV that cannot use a currently known plot.
        if expand::continuity_site_available(brain,rules,obs,ty) {
            return Some(quote(rules,obs,ty,id,ProjectKind::BackupYard,priority,floor));
        }
    }
    let (ty,id)=expand::yard_maker_support(rules,obs,&brain.census)?;
    eligible_line(brain,rules,obs,out,ty,id)
        .then(||quote(rules,obs,ty,id,ProjectKind::ContinuitySupport,priority,floor))
}

fn direct_air_output(rules:&RuleSet,ty:&ObjectType,enemy:&ObjectType)->i32 {
    (0..ty.weapon_record_count()).filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .filter_map(|w|match weapon_match(rules,w,enemy,false) {
            WeaponMatch::Direct(fire)=>Some(fire.output90()), _=>None
        }).max().unwrap_or(0)
}
fn direct_air_type(rules:&RuleSet,ty:&ObjectType,enemy:&ObjectType)->bool {
    !ty.spawned && super::orders::is_combat_unit(rules,ty)
        && !super::census::Traits::of(rules,ty).suicide
        && super::orders::ferry_mode(rules,ty).is_none()
        && direct_air_output(rules,ty,enemy)>0
}
fn direct_ship_type(rules:&RuleSet,ty:&ObjectType,enemy:&ObjectType)->bool {
    ty.naval && !ty.spawned && !ty.harvester
        && !super::census::Traits::of(rules,ty).suicide
        && super::orders::ferry_mode(rules,ty).is_none()
        && {let fire=maritime_fire(rules,ty,enemy,false);fire.reach_cells>=12&&fire.output90_milli>0}
}

/// Explicit, conservative hypothetical prerequisite check for a new facility.
/// No custom prerequisite group or override is interpreted. It is not a
/// promise that native CanBuild will become Yes; the next review checks it.
fn support_suffices(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
                    ty:&ObjectType,facility:&ObjectType)->bool {
    if !ty.prerequisite_override.is_empty(){return false;}
    let supplied=|index:i32|rules.type_array_at(ObjectCategory::Building,index)
        .is_some_and(|p|p.id==facility.id || obs.type_id(&p.id)
            .is_some_and(|id|brain.census.type_count(id)>0));
    vera20k_skylyn_core::knowledge::requirements::all_clauses(
        ty.prerequisite.iter().map(|req|match *req{
            Prerequisite::Building(_)=>std::slice::from_ref(req),
            Prerequisite::Group(group)=>rules.prerequisite_list(group),
            Prerequisite::GenericGroup(_)=>&[],
        }),|req|match *req{Prerequisite::Building(i)=>supplied(i),_=>false})
}

/// Candidate facility has a real legal building line and at least one
/// compatible, faction/tech-eligible prospective product. Actual native
/// placement, line acquisition, routes and product legality remain separate.
fn cross_facility(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&Outbox,
                  target:u64,floor:i32)->Option<NativeQuote> {
    let (cell,target_type)=obs.object_cell_and_type(target)?;
    let enemy=obs.object_type(rules,target_type)?;
    let coast=composition::known_coast(obs,cell);
    let has_sea=composition::has_naval_factory(rules,obs);
    let has_air=obs.own_entities().any(|e|obs.object_type(rules,e.type_id)
        .is_some_and(|ty|ty.factory_type()==Some(FactoryType::AircraftType)));
    let class=|sea|if sea{ObjectCategory::Vehicle}else{ObjectCategory::Aircraft};
    build::class_types(rules,obs,ObjectCategory::Building)
        .filter(|(ty,_)|matches!(ty.factory_type(),Some(FactoryType::UnitType|FactoryType::AircraftType)))
        .filter(|(ty,id)|eligible_line(brain,rules,obs,out,ty,*id))
        .filter_map(|(ty,id)|{
            let sea=ty.factory_type()==Some(FactoryType::UnitType)
                &&(ty.naval||rules.shipyard_types.iter().any(|name|name==&ty.id));
            let air=ty.factory_type()==Some(FactoryType::AircraftType);
            if (!sea&&!air) || (sea&&(!coast||has_sea||!obs.naval_site_exists(rules,id)))
                || (air&&has_air) {return None;}
            let product_price=build::all_class_types(rules,obs,class(sea))
                .filter(|(unit,_)|build::house_owns(rules,obs,unit)
                    &&!build::explicit_tech_exclusion(obs.tech_level(),obs.object_tech_level(unit))
                    && support_suffices(brain,rules,obs,unit,ty)
                    && (if sea {direct_ship_type(rules,unit,enemy)} else {direct_air_type(rules,unit,enemy)}))
                .map(|(unit,_)|obs.cost_of(rules,unit)).filter(|price|*price>0).min()?;
            Some(quote(rules,obs,ty,id,ProjectKind::CrossFacility,CROSS_FACILITY_PRIORITY,
                floor.saturating_add(product_price)))
        }).min_by_key(|q|(q.funding_target(),q.key))
}

fn cross_unit(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&Outbox,
              target:u64,floor:i32)->Option<NativeQuote> {
    let (cell,target_type)=obs.object_cell_and_type(target)?;
    let enemy=obs.object_type(rules,target_type)?;
    let mut candidates=Vec::new();
    if let Some((ty,id))=composition::cross_aircraft(brain,rules,obs,target,i32::MAX)
        .filter(|(ty,id)|eligible_line(brain,rules,obs,out,ty,*id))
    {
        candidates.push(quote(rules,obs,ty,id,ProjectKind::CrossUnit,CROSS_UNIT_PRIORITY,floor));
    }
    let guns=brain.safety.control_envelopes();
    if composition::known_coast(obs,cell) && !brain.census.line(ProductionCategory::Ship).busy() {
        for (ty,id) in build::class_types(rules,obs,ObjectCategory::Vehicle)
            .filter(|(ty,id)|direct_ship_type(rules,ty,enemy)
                &&eligible_line(brain,rules,obs,out,ty,*id)
                &&brain.census.type_count(*id)<3).take(16)
        {
            let Some(producer)=obs.current_producer(rules,ty) else{continue;};
            if super::naval::prospective_shore_range(rules,obs,ty,producer,enemy,cell,-1,&guns).is_some() {
                candidates.push(quote(rules,obs,ty,id,ProjectKind::CrossUnit,CROSS_UNIT_PRIORITY,floor));
            }
        }
    }
    candidates.into_iter().min_by_key(|q|(q.funding_target(),q.key))
}

fn survey(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&Outbox,target:Option<u64>)
    ->Vec<NativeQuote> {
    let floor=super::economy::line_vehicle_floor(rules,obs).unwrap_or(900).saturating_mul(2);
    let mut candidates=Vec::new();
    if let Some(q)=continuity_quotes(brain,rules,obs,out,floor){candidates.push(q);}
    if let Some(target)=target.filter(|t|brain.operations.cross_ready(*t,obs.tick())) {
        if let Some(q)=cross_unit(brain,rules,obs,out,target,floor)
            .or_else(||cross_facility(brain,rules,obs,out,target,floor))
        {candidates.push(q);}
    }
    candidates
}

fn release_optional_banks(brain:&mut AssistBrain,now:u64) {
    brain.quality_reserve=0;
    brain.plan_hold=None;
    brain.research_bank.interrupt(now);
    brain.quality_bank.interrupt(now);
    brain.income_bank.interrupt(now);
    brain.expansion_bank.interrupt(now);
}

/// Called once at the existing build/production budget boundary. A survey is
/// bounded by deterministic ticks and never grants authority. Revalidate
/// scope, current target, prices and native legality before applying a quote.
#[cfg(all(test,tests_sim_p_s))]
pub(super) fn run(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
                  budget:&Budget,out:&mut Outbox)->bool {
    let now=obs.tick();
    if !operating(brain,rules,obs,budget) {
        brain.projects.invalidate(now);
        return false;
    }
    let target=composition::cross_region_target(brain,rules,obs);
    if target!=brain.projects.cross_target {
        brain.projects.cross_target=target;
        brain.projects.clock.invalidate();
    }
    if brain.projects.clock.due(now,120) {
        brain.projects.quotes=survey(brain,rules,obs,out,target);
        if now%600==0 || target.is_some() {
            log::info!("auto play: skylyn_project_survey tick={now} target={target:?} quotes={:?} batch={:?}",
                brain.projects.quotes,brain.operations.cross_status());
        }
    }
    let valid:Vec<_>=brain.projects.quotes.iter().copied().filter(|q|{
        let Some(ty)=obs.object_type(rules,q.key)else{return false;};
        obs.cost_of(rules,ty)==q.price && eligible_line(brain,rules,obs,out,ty,q.key)
            && match q.kind {
                ProjectKind::BackupYard=>continuity_needed(brain),
                ProjectKind::ContinuitySupport=>continuity_needed(brain)&&brain.projects.facility.is_none(),
                ProjectKind::CrossUnit=>target.is_some_and(|t|brain.operations.cross_ready(t,now)),
                ProjectKind::CrossFacility=>brain.projects.facility.is_none()
                    &&target.is_some_and(|t|brain.operations.cross_ready(t,now)),
            }
    }).collect();
    let free=budget.after_commitment(plan::proposed_cost(rules,obs,out));
    if !valid.is_empty() && composition::local_air_emergency(brain,rules,obs,free.free) {
        brain.projects.invalidate(now);return false;
    }
    match brain.projects.lease.decide(now,free.free,free.income,&valid) {
        Funding::Idle=>{brain.projects.last_hold=None;false}
        Funding::Hold{quote,amount}=>{
            release_optional_banks(brain,now);
            brain.yard_reserve=amount;
            if brain.projects.last_hold!=Some((quote.kind,quote.key))||now%600==0{
                log::info!("auto play: skylyn_project_hold tick={now} kind={:?} type={} hold={amount} required={} target={target:?}",
                    quote.kind,quote.key,quote.funding_target());
                brain.projects.last_hold=Some((quote.kind,quote.key));
            }
            true
        }
        Funding::Purchase(q)=>{
            let Some(ty)=obs.object_type(rules,q.key)else{return false;};
            // Expensive spatial witnesses are rechecked on real purchase,
            // not trusted just because the limited survey once passed.
            if q.kind==ProjectKind::BackupYard
                && !expand::continuity_site_available(brain,rules,obs,ty) {
                brain.projects.lease.finish_attempt(now);return false;
            }
            if q.kind==ProjectKind::CrossUnit
                && !target.and_then(|t|cross_unit(brain,rules,obs,out,t,q.operating_floor))
                    .is_some_and(|current|current.key==q.key) {
                brain.projects.lease.finish_attempt(now);return false;
            }
            if q.kind==ProjectKind::CrossFacility
                && !target.and_then(|t|cross_facility(brain,rules,obs,out,t,
                    super::economy::line_vehicle_floor(rules,obs).unwrap_or(900).saturating_mul(2)))
                    .is_some_and(|current|current==q) {
                brain.projects.lease.finish_attempt(now);return false;
            }
            release_optional_banks(brain,now);
            let cat=category_for_object(ty);
            let proposed=if cat==ProductionCategory::Building {
                let item=if q.kind==ProjectKind::CrossFacility {
                    if ty.factory_type()==Some(FactoryType::AircraftType){Item::Aircraft}else{Item::Shipyard}
                }else{Item::Support};
                build::build_next(brain,rules,obs,&free,out,Some(plan::Chosen{step:None,item,ty,type_id:q.key}));
                out.intents.iter().any(|i|matches!(i,Intent::QueueProduction{type_id} if *type_id==q.key))
            }else{
                let mut funds=free;
                composition::queue_unit(rules,obs,&mut funds,out,Some((ty,q.key)))
            };
            brain.projects.lease.finish_attempt(now);
            brain.projects.last_hold=None;
            if proposed {
                match q.kind {
                    ProjectKind::BackupYard=>{
                        brain.operations.reserve_backup(now,q.key);
                        log::info!("auto play: skylyn_backup_proposed tick={now} type={} reserve={}",ty.id,q.operating_floor);
                    }
                    ProjectKind::CrossUnit=>{
                        brain.operations.propose(now,cat,q.key);
                        if let Some(target)=target {
                            log::info!("auto play: p3_cross_purchase tick={now} target={target} category={cat:?} type={}",ty.id);
                        }
                    }
                    ProjectKind::ContinuitySupport=>{
                        brain.projects.facility_proposed(now,q);
                        log::info!("auto play: skylyn_continuity_support tick={now} type={} reserve={}",ty.id,q.operating_floor);
                    }
                    ProjectKind::CrossFacility=>brain.projects.facility_proposed(now,q),
                }
            }
            log::info!("auto play: skylyn_project_attempt tick={now} kind={:?} type={} target={target:?} proposed={proposed} price={}",q.kind,ty.id,q.price);
            // A power splice may have proposed a legal generator instead.
            // Preserve that purchase in the same native Budget accounting.
            proposed||plan::line_proposed(rules,obs,out,ProductionCategory::Building)||brain.yard_reserve>0
        }
    }
}

#[cfg(all(test,tests_sim_p_s))]
#[test]
fn ap023_facility_receipt_requires_original_product_identity() {
    use crate::sim::{command::Command,command_feedback::{Admission,Attempt,AttemptId,Execution,ExecutionStatus}};
    let mut p=Projects::default();
    let id=InternedId::from_index(1);
    let q=Quote{kind:ProjectKind::CrossFacility,key:id,price:1000,operating_floor:500,priority:70};
    let attempt=Attempt{id:AttemptId(1),owner:InternedId::from_index(2),issued_at:10,authority:1};
    p.facility_proposed(10,q);
    p.admitted(&Admission{attempt,command:Command::QueueProduction{type_id:id}});
    p.executed(&Execution{attempt,tick:11,command:Command::QueueProduction{type_id:id},status:ExecutionStatus::Applied,product:Some(7)});
    assert_eq!(p.facility.as_ref().unwrap().product,Some(7));
    let place=Command::PlaceReadyBuilding{type_id:id,rx:1,ry:2};
    p.executed(&Execution{attempt,tick:12,command:place.clone(),status:ExecutionStatus::Applied,product:Some(8)});
    assert!(p.facility.is_some());
    p.executed(&Execution{attempt,tick:13,command:place,status:ExecutionStatus::Applied,product:Some(7)});
    assert!(p.facility.is_none());
}
