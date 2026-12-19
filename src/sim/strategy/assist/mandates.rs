//! AP031 native L1 adapter. Reads the existing director, census and current
//! observation; publishes actual AP029 mandates before L2's spending phase.
//! Does not place, queue, reserve actors, debit funds or issue orders.
use std::{cmp::Reverse,collections::{BTreeMap,BTreeSet}};
use crate::rules::object_type::{FactoryType,ObjectCategory,ObjectType};
use crate::rules::locomotor_type::MovementZone;
use crate::rules::ruleset::RuleSet;
use crate::sim::control::knowledge_query::{Provider,Query,QueryBudget,PrerequisiteQuote};
use crate::sim::control::observation::{EnemyEntity,Observation};
use crate::sim::production::{CanBuild,ProductionCategory};
use vera20k_skylyn_core::{contracts::{DecisionRef,DemandRef},decision::{self,Area,Asset,AssetKind,Capability as C,Council,Facts,Goal,Need,Product,Proposal,Readiness,Scope},
    knowledge::{economy::{CaptureScenario,MoneyRange,Periodic,project_capture},requirements::{Acquisition,Condition,Recipe,routes},
        time::TickRange,Coverage}};
use super::{AssistBrain,advance::cell_distance,build,census::{Slot,Traits},strategy::{Objective,Signals}};

#[path="mandates_portfolio.rs"]
mod portfolio_adapter;
use portfolio_adapter::apply_portfolio;
#[path="mandates_initiative.rs"]
mod initiative_adapter;
#[path="mandates_support.rs"]
mod support_adapter;

const REVIEW_TICKS:u64=120;
const MAX_VISIBLE_ASSETS:usize=32;
const MAX_PRODUCTS:usize=12;
const MAX_RISK_CONTACTS:usize=512;

#[derive(Debug,Default)]
pub(super) struct State {
    council:Council<Provider>,
    last:Option<u64>,
    signal:Option<(Scope,Objective,bool,bool,usize,usize,usize)>,
    seen_public:BTreeSet<u64>,
    income_threats:BTreeSet<(u64,u64)>,
    pressure_contacts:BTreeSet<u64>,
    owned_income_sites:Option<BTreeSet<u64>>,
    // L2 may submit facts about an exact blocked mandate, but cannot supply
    // a new product, priority, purpose, quantity or purchasing authorization.
    reviews:BTreeMap<Goal,decision::Review>,
    // L1's exact alternate-primary decision, not a native queue command.
    producers:BTreeMap<(DecisionRef,Provider),u64>,
    maintenance:Option<MaintenanceGrant>,
    task_blocked:BTreeMap<Goal,u64>,
    task_review_dirty:bool,
    selected_purchases:BTreeSet<(Goal,Provider)>,
    plans:BTreeMap<Goal,portfolio_adapter::Plan>,
    tail_hold:u64,
    available_lines:Option<[bool;6]>,
    front:Option<initiative_adapter::Front>,
    exhausted_front:Option<(u64,u64)>,
    support:BTreeMap<u64,super::front_support::Plan>,
    income_guards:BTreeMap<u64,BTreeSet<u64>>,
    support_purchase_window:Option<(u64,u64)>,
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(super) struct MaintenanceGrant{
    pub(super) epoch:u64,pub(super) actor:u64,pub(super) max_cost:i32,pub(super) until:u64,pub(super) urgent:bool,
}

impl State {
    /// AP032 receives only this immutable view. The mutable council remains
    /// within the L1 adapter and Director's strategic review path.
    pub(super) fn council(&self)->&Council<Provider>{&self.council}
    /// Purchase selection is separate from the standing duty. Older live
    /// tranches may finish but cannot begin another speculative purchase.
    pub(super) fn purchase_selected(&self,goal:Goal,product:Provider)->bool{
        self.selected_purchases.contains(&(goal,product))
    }
    /// Actual front qualification is read-only L1 evidence, not an actor
    /// lease. L2 independently validates current compatibility and scope.
    pub(super) fn front_stock(&self,target:u64,actor:u64,product:Provider,health:u16)->bool{
        self.front.as_ref().filter(|p|p.target==target).is_some_and(|p|
            p.qualified(target,actor,product)&&(p.stock.contains(&actor)||health>=650))
    }
    pub(super) fn front_preferred(&self,target:u64,actor:u64)->bool{
        self.front.as_ref().is_some_and(|p|p.target==target&&p.stock.contains(&actor))
    }
    pub(super) fn front_assembly(&self,target:u64,now:u64)->Option<(u64,bool)>{
        self.front.as_ref().filter(|p|p.target==target&&p.window.live(now))
            .map(|p|(p.window.until,p.preparing()))
    }
    pub(super) fn support_plan(&self,front:u64,now:u64)->Option<&super::front_support::Plan>{
        self.support.get(&front).filter(|p|p.live(front,now)
            &&self.council.demand(now,p.parent)==Some(p.parent_demand)
            &&if p.parent==Goal::Attack(front){
                self.front.as_ref().is_some_and(|f|f.target==front&&f.window.live(now)&&f.window.started==p.started)
            }else{true})
    }
    pub(super) fn income_stock(&self,site:u64,actor:u64)->bool{
        self.income_guards.get(&site).is_some_and(|stock|stock.contains(&actor))
    }
    pub(super) fn income_reserved(&self,actor:u64)->bool{
        self.income_guards.values().any(|stock|stock.contains(&actor))
    }
    /// Exact cross-patrol handoff permitted by the new joint quote. L2
    /// still releases the donor lease before allocating and verifies the
    /// actor is interruptible; this is never general-purpose recall.
    pub(super) fn support_handoff(&self,from:Goal,to:Goal,actor:u64,now:u64)->bool{
        let former=match from{
            Goal::SupportFront(site)=>self.support_plan(site,now).is_some_and(|p|p.stock.contains(&actor)),
            Goal::ProtectIncome(site)=>self.income_stock(site,actor),
            _=>return false
        };
        let next=match to{
            Goal::SupportFront(site)=>self.support_plan(site,now).is_some_and(|p|p.stock.contains(&actor)),
            Goal::ProtectIncome(site)=>self.income_stock(site,actor),
            _=>false
        };
        from!=to&&!former&&next
    }
    pub(super) fn approved_producer(&self,demand:DemandRef,product:Provider)->Option<u64>{
        self.producers.get(&(demand.decision,product)).copied()
    }
    pub(super) fn maintenance(&self,now:u64)->Option<MaintenanceGrant>{
        self.maintenance.filter(|g|now<g.until)
    }
    pub(super) fn report_task_blocked(&mut self,now:u64,goal:Goal,demand:DemandRef)->bool{
        if self.council.demand(now,goal)!=Some(demand){return false;}
        if !matches!(goal,Goal::Capture(_)|Goal::Contest(_)|Goal::SurveyAsset(_)|Goal::Attack(_)
            |Goal::Breach(_)|Goal::Raid(_)|Goal::Intercept(_)|Goal::BridgeRepair(_)|Goal::Garrison(_)|Goal::ProtectIncome(_)|Goal::SupportFront(_)){return false;}
        if self.task_blocked.len()>=32&&!self.task_blocked.contains_key(&goal){return false;}
        if !self.task_blocked.contains_key(&goal){
            self.task_blocked.insert(goal,now.saturating_add(360));
            self.task_review_dirty=true;
        }
        true
    }
    pub(super) fn request_review(&mut self,goal:Goal,request:decision::Review)->bool{
        if !self.council.review_identity(goal,request.expected)
            ||(!self.reviews.contains_key(&goal)&&self.reviews.len()>=16){return false;}
        self.reviews.insert(goal,request);
        true
    }
}

fn count(n:usize)->u32{u32::try_from(n).unwrap_or(u32::MAX)}
fn scope(obs:&Observation<'_>)->Scope{Scope{
    production:obs.production_enabled(),forces:obs.forces_enabled(),abilities:obs.abilities_enabled()}}
fn home(brain:&AssistBrain)->Option<(u16,u16)>{brain.census.base_cell.or(brain.census.rally)}
fn near_home(brain:&AssistBrain,cell:(u16,u16))->bool {
    brain.census.home_cells.iter().any(|&at|cell_distance(at,cell)<=18)
}
fn flying(ty:&ObjectType)->bool{ty.category==ObjectCategory::Aircraft||ty.balloon_hover||ty.jumpjet}
fn positive_ground(rules:&RuleSet,ty:&ObjectType)->bool{
    (0..ty.weapon_record_count()).filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .any(|w|!w.never_use&&w.damage>0&&rules.weapon_projectile(w).is_some_and(|p|p.ag))
}
fn positive_air(rules:&RuleSet,ty:&ObjectType)->bool{
    (0..ty.weapon_record_count()).filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .any(|w|!w.never_use&&w.damage>0&&rules.weapon_projectile(w).is_some_and(|p|p.aa))
}
fn basic_combat(ty:&ObjectType,tr:Traits)->bool{
    tr.combat&&tr.armed&&!tr.suicide&&!tr.irreplaceable&&!tr.captures&&!tr.spawned
        &&!tr.carries&&!ty.naval&&!flying(ty)&&!tr.harvester&&!tr.yard_maker
        &&!tr.scout&&matches!(ty.category,ObjectCategory::Infantry|ObjectCategory::Vehicle)
}
pub(super) fn fits(rules:&RuleSet,ty:&ObjectType,tr:Traits,c:C)->bool{
    match c {
        C::YardMaker=>tr.yard_maker,
        C::PowerPlant=>ty.category==ObjectCategory::Building&&ty.power>0,
        C::Refinery=>tr.refinery,
        C::Harvester=>tr.harvester,
        C::InfantryFactory=>ty.category==ObjectCategory::Building&&ty.factory_type()==Some(FactoryType::InfantryType),
        C::VehicleFactory=>ty.category==ObjectCategory::Building&&ty.factory_type()==Some(FactoryType::UnitType)&&!ty.naval,
        C::Scout=>tr.scout&&!tr.suicide&&!tr.spawned&&!tr.irreplaceable,
        C::Engineer=>tr.engineer,
        C::Occupier=>tr.occupier&&basic_combat(ty,tr)&&super::orders::occupier_range(rules,ty)>0,
        C::AntiAir=>basic_combat(ty,tr)&&positive_air(rules,ty),
        C::CombatSupport=>(basic_combat(ty,tr)&&(positive_ground(rules,ty)||positive_air(rules,ty)))
            ||(tr.scout&&tr.armed&&!tr.suicide&&!tr.irreplaceable&&!tr.spawned&&!tr.carries
                &&positive_ground(rules,ty)),
        C::Escort=>basic_combat(ty,tr)&&positive_ground(rules,ty)
            &&super::siege_counter::ground_reach(rules,ty)<7,
        C::Screen|C::LineCombat|C::Raider=>basic_combat(ty,tr)&&positive_ground(rules,ty),
        C::Siege=>basic_combat(ty,tr)&&super::siege_counter::ground_reach(rules,ty)>=7,
        C::Naval=>tr.combat&&ty.naval&&!tr.spawned&&!tr.suicide,
        C::Technology=>false, // exact provider, not a general stock category
    }
}

fn stock_hint(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,need:Need,visible:&[EnemyEntity])->u32{
    if matches!(need.goal,Goal::Capture(_)|Goal::Breach(_)){
        return count(brain.census.units.iter().filter(|u|super::supply::stock_qualified(brain,rules,obs,need,u,visible)).count());
    }
    // Coarse hint for authorizing a tranche only. L2 must qualify reachability,
    // task reservations, delivery and current human scope independently.
    count(brain.census.units.iter().filter(|u|{
        if !obs.owns_object(u.entity_id)||obs.observed_object_cell(u.entity_id).is_none(){return false;}
        let Some(ty)=obs.object_type(rules,u.type_id)else{return false;};
        if !fits(rules,ty,u.traits,need.key.capability){return false;}
        if u.slot==Slot::Building{return true;}
        if !u.controllable()||u.health_permille<400||obs.owned_by_hand(u.entity_id){return false;}
        if brain.tasking.matches(u.entity_id,need.goal){return true;}
        if let Goal::Capture(target)=need.goal {
            if brain.tracked.pending_captures(obs.tick(),target).any(|id|id==u.entity_id){return true;}
        }
        if u.in_service()||brain.tracked.tasks.get(u.entity_id).is_some()
            ||brain.census.exclusive.contains(&u.entity_id){return false;}
        match need.key.area {
            Area::Home if matches!(need.key.capability,C::Screen|C::AntiAir)=>near_home(brain,u.cell),
            Area::Target(target)=>obs.current_contact(rules,target).is_some_and(|e|
                cell_distance(u.cell,e.cell)<=24),
            Area::Delivery=>obs.attack_target(u.entity_id).is_none() && !brain.joint_ops.reserves(u.entity_id),
            Area::Support{..}|Area::Infrastructure{..}=>false,
            _=>true,
        }
    }))
}

#[derive(Clone,Copy)]
struct Catalog<'r> {ty:&'r ObjectType,key:Provider,traits:Traits,price:u64,reach:i32}
fn catalog<'r>(rules:&'r RuleSet,obs:&Observation<'_>)->Vec<Catalog<'r>>{
    // Bounded by category so a large mod building registry cannot consume the
    // entire vehicle/infantry sample. No persisted rules pointers.
    let mut rows=Vec::new();
    for category in [ObjectCategory::Building,ObjectCategory::Infantry,ObjectCategory::Vehicle,ObjectCategory::Aircraft]{
        for (ty,id) in build::all_class_types(rules,obs,category).take(192){
            if !build::house_owns(rules,obs,ty)||ty.tech_level<0{continue;}
            let Ok(price)=u64::try_from(obs.cost_of(rules,ty))else{continue;};
            rows.push(Catalog{ty,key:Provider{category,type_id:id},traits:Traits::of(rules,ty),
                price,reach:super::siege_counter::ground_reach(rules,ty)});
        }
    }
    rows
}

fn read_product(key:Provider,score:u64,q:&PrerequisiteQuote)->Product<Provider>{
    let readiness=if q.build.eligibility==CanBuild::Yes&&q.build.producer.is_some()&&q.build.price>=0 {
        Readiness::Ready
    }else if q.ordinary.condition()==Condition::Missing&&q.ordinary.providers_complete() {
        // Missing is a request for review, not proof that fixing it makes
        // the product legal. Other native restrictions are still authoritative.
        Readiness::Prerequisites
    }else if q.build.eligibility==CanBuild::No{Readiness::Unavailable}
    else{Readiness::Unknown};
    Product{key,price:u64::try_from(q.build.price).unwrap_or(u64::MAX),base_ticks:q.base_build_ticks,
        suitability:score,readiness}
}
fn target_for(need:Need,primary:Option<u64>,air:Option<u64>)->Option<u64>{
    match need.goal{
        Goal::Defense=>primary,Goal::AirDefense=>air,
        Goal::Breach(id)|Goal::Raid(id)|Goal::Attack(id)=>Some(id),
        // AP044 control projects are stock-only. Their prize is never a
        // production fire target; the L0/L3 shared defender query owns it.
        _=>None,
    }
}
fn products(rules:&RuleSet,obs:&Observation<'_>,need:Need,opening:bool,
    catalog:&[Catalog<'_>],primary:Option<u64>,air:Option<u64>)->Vec<Product<Provider>>{
    let target=target_for(need,primary,air);
    let mut rows:Vec<_>=catalog.iter().copied()
        .filter(|r|fits(rules,r.ty,r.traits,need.key.capability)).collect();
    // Limit expensive native queries, not the number of displayed options.
    // Initial sort is role-specific: price for a first line/engineer, range
    // for siege. A cheap incompatible weapon cannot win the target match.
    rows.sort_by_key(|r|(
        if need.key.capability==C::Siege {Reverse(r.reach)}else{Reverse(0)},
        r.price,r.key));
    let mut query=Query::new(obs,rules,QueryBudget::new(256));
    let mut result=Vec::new();
    for row in rows.into_iter().take(MAX_PRODUCTS){
        let cost=row.price.max(1);
        let mut quality=100_000/cost;
        if matches!(need.key.capability,C::LineCombat|C::Screen|C::Escort|C::Siege|C::Raider|C::AntiAir){
            // With no target, prefer inexpensive ordinary useful ground
            // weapon/strength during opening, not a high-tech anti-tank name.
            quality=quality.saturating_add(if opening {0}else{
                (u64::try_from(row.ty.strength.max(0)).unwrap_or(0)*20/cost)
                    .saturating_add(u64::try_from(row.reach.max(0)).unwrap_or(0))});
            if let Some(target)=target {
                if matches!(need.goal,Goal::Breach(_)){
                    // Geometric standoff and real rule interaction, not a
                    // fabricated direct-fire estimate for spawned missiles.
                    let Some(ring)=super::siege_work::product_ring(rules,obs,row.ty,target)else{continue;};
                    // Quote all bounded eligible producer exits. L2 still
                    // asks L1 before switching a primary or buying a unit.
                    if !obs.eligible_producers(rules,row.ty).into_iter().take(8)
                        .filter(|&producer|obs.owns_object(producer)&&!obs.owned_by_hand(producer))
                        .any(|producer|super::orders::building_perimeter(rules,obs,producer).into_iter()
                            .filter(|&(x,y)|obs.is_cell_visible(x,y)&&obs.is_ground_walkable(x,y)).take(8)
                            .any(|at|super::siege_work::product_post(rules,obs,row.ty,target,at).is_some())){continue;}
                    quality=100_000u64.saturating_mul(ring.outer as u64)/cost;
                }else{
                let fire=query.prospective_fire_for(row.key,target);
                let Some(fire)=fire.value else{continue;};
                if fire.unknown||fire.per90==0{continue;}
                quality=fire.per90.saturating_mul(100)/cost;
                }
            }
        }
        if need.key.capability==C::Scout||need.key.capability==C::Raider {
            quality=quality.saturating_add(u64::try_from(row.ty.speed.max(0)).unwrap_or(0));
        }
        if opening&&target.is_none()&&row.ty.category==ObjectCategory::Infantry
            &&matches!(need.key.capability,C::LineCombat|C::Screen){
            let soft=(0..row.ty.weapon_record_count()).filter_map(|slot|rules.weapon(row.ty.weapon_at(slot)?))
                .map(|w|super::composition::weapon_output(rules,w,false,&["none","flak","plate"])).max().unwrap_or(0);
            if soft<=0{continue;}
            quality=u64::try_from(vera20k_skylyn_core::tempo::infantry_value(
                i32::try_from(row.price).unwrap_or(i32::MAX),obs.base_build_ticks(rules,row.ty),
                soft,row.ty.strength)).unwrap_or(0);
        }
        let quote=query.prerequisites_for(row.key);
        let Some(q)=quote.value else{
            if quote.coverage==Coverage::BudgetExhausted{break;}
            continue;
        };
        result.push(read_product(row.key,quality,&q));
    }
    result.sort_by_key(|p|(Reverse(p.suitability),p.price,p.key));
    result
}

fn assets(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],catalog:&[Catalog<'_>],recovery:bool,
    region_field:&super::regional_advantage::Field)->Vec<super::asset_intel::Sighting>{
    let Some(base)=home(brain)else{return Vec::new();};
    let engineer=catalog.iter().filter(|r|r.traits.engineer).min_by_key(|r|(r.price,r.key));
    let engineer_cost=engineer.map(|r|r.price);
    // A new engineer's route begins at a real barracks exit, not at an
    // unrelated dog or an unavailable rally anchor.
    let mut starts:Vec<_>=brain.census.units.iter().filter(|u|u.controllable()&&u.traits.engineer
        &&obs.is_ground_walkable(u.cell.0,u.cell.1)).map(|u|u.cell).take(8).collect();
    for u in brain.census.units.iter().filter(|u|u.slot==Slot::Building
        &&obs.owns_object(u.entity_id)&&obs.object_type(rules,u.type_id)
            .is_some_and(|t|t.factory_type()==Some(FactoryType::InfantryType))).take(4){
        starts.extend(super::orders::building_perimeter(rules,obs,u.entity_id).into_iter()
            .filter(|&(x,y)|obs.is_ground_walkable(x,y)).take(8));
    }
    starts.extend(brain.census.units.iter().filter(|u|u.controllable()
        &&matches!(u.slot,Slot::Infantry|Slot::Vehicle)&&obs.is_ground_walkable(u.cell.0,u.cell.1))
        .map(|u|u.cell).take(12));
    starts.extend(brain.census.rally.filter(|p|obs.is_ground_walkable(p.0,p.1)));
    starts.sort_unstable();starts.dedup();
    // Use the very same visible non-repair site list as L3. A mere
    // Capturable rule tag is not a currently legal engineering objective.
    let mut sites:Vec<_>=obs.engineering_sites(rules).filter_map(|(e,repair)|(!repair).then_some(e)).filter_map(|e|{
        let contact=obs.current_contact(rules,e.entity_id)?;
        if contact.own{return None;}
        let ty=obs.object_type(rules,e.type_id)?;
        if !ty.capturable||(!obs.visible_passive_structure(e.entity_id)&&!obs.is_hostile(e.entity_id)){return None;}
        let kind=if recovery&&((ty.resource_destination&&brain.census.refineries==0)
            ||(ty.build_const_eligible()&&brain.census.yards==0)){AssetKind::Recovery}
            else if ty.produce_cash_amount>0||ty.produce_cash_startup>0{AssetKind::Income}
            else if super::asset_ops::immediate_public(rules,ty){AssetKind::ImmediateCapability}
            else if (ty.hospital||ty.unit_repair)&&super::asset_ops::worthwhile_public(rules,obs,ty){
                // Need actual damaged relevant units; do not monetize a
                // hospital merely because the map has one.
                if brain.census.units.iter().any(|u|u.slot==Slot::Building&&obs.owns_object(u.entity_id)
                    &&obs.object_type(rules,u.type_id).is_some_and(|service|
                        (ty.hospital&&service.hospital)||(ty.unit_repair&&service.unit_repair)))
                    ||!brain.census.units.iter().any(|u|u.controllable()&&u.health_permille<750
                    &&((ty.hospital&&u.slot==Slot::Infantry)||(ty.unit_repair&&u.slot==Slot::Vehicle))){return None;}
                AssetKind::NeededService
            }else{return None;};
        Some((e,kind,ty))
    }).take(256).collect();
    sites.sort_by_key(|(e,kind,ty)|(
        Reverse(matches!(kind,AssetKind::Recovery)),Reverse(ty.produce_cash_startup.max(0)),
        Reverse(ty.produce_cash_amount.max(0)),cell_distance(base,e.cell),e.entity_id));
    let mut query=Query::new(obs,rules,QueryBudget::new(192));
    let mut result=Vec::new();
    let mut detour_queries=4usize;
    let mut control_quotes=4usize;
    for (e,kind,_) in sites.into_iter().take(MAX_VISIBLE_ASSETS){
        let distance=cell_distance(base,e.cell).max(0) as u32;
        let perimeter=super::orders::building_perimeter(rules,obs,e.entity_id);
        let has_entry=|from|obs.has_zone_grid()&&perimeter.iter().any(|&post|
            obs.is_cell_visible(post.0,post.1)&&obs.can_reach(MovementZone::Infantry,from,post));
        let entry=starts.iter().copied().any(|from|has_entry(from));
        // Site pressure is a fact, not a universal veto on the strategic goal.
        // If contested, L1 asks for control/escort before new engineers.
        let risk_complete=visible.len()<=MAX_RISK_CONTACTS;
        let safe=risk_complete&&super::site_risk::capture_site_safe(&brain.census,rules,obs,e.entity_id,visible);
        let pressure=visible.iter().take(MAX_RISK_CONTACTS).any(|v|cell_distance(v.cell,e.cell)<=16
            &&obs.object_type(rules,v.type_id).is_some_and(|t|super::orders::is_combat_unit(rules,t)));
        let direct_risk=risk_complete&&engineer.is_some_and(|r|starts.iter().any(|&from|
            has_entry(from)&&super::site_risk::engineer_route_risk(rules,obs,r.ty,visible,from,e.cell)<=2));
        let mut detour=false;
        if safe&&!direct_risk&&detour_queries>0{
            for u in brain.census.units.iter().filter(|u|u.traits.engineer&&u.controllable()).take(2){
                if detour_queries==0{break;}
                detour_queries-=1;
                if super::action_tools::capture_detour(rules,obs,u,&perimeter,visible,None).is_some(){detour=true;break;}
            }
        }
        let route_risk=direct_risk||detour;
        // AP034 authority comes from present L0 route and danger evidence,
        // not the old independent coalition phase. L1 owns blocked cooldown.
        let mut own_net=None;let mut denial=None;
        if let (Some(cost),Some(q))=(engineer_cost,query.capture_income(e.entity_id).value){
            let rival=visible.iter().take(MAX_RISK_CONTACTS).any(|v|cell_distance(v.cell,e.cell)<=12
                &&obs.object_type(rules,v.type_id).is_some_and(|t|t.engineer));
            // A near rival engineer permits a counterfactual range, never
            // a guaranteed extra 1000 credits in the spendable wallet.
            if rival&&q.passive {
                denial=MoneyRange::new(0,q.base_terms.startup.unwrap_or(0).max(0));
            }
            if let Ok(cost)=i64::try_from(cost){
                // Explicit planning scenario, not a native travel ETA:
                // distance-scaled range plus conservative procurement/entry
                // margin, using native simulation ticks.
                let d=u64::from(distance);
                let arrival=TickRange::new(d.saturating_mul(8),d.saturating_mul(20).saturating_add(180)).unwrap();
                let mut terms=q.base_terms;
                if terms.periodic==Periodic::Unknown{terms.periodic=q.if_operating;}
                own_net=project_capture(terms,CaptureScenario{horizon:1800,arrival,
                    hold:TickRange::exact(1800),costs:MoneyRange::exact(cost),denied:denial}).own_net;
            }
        }
        let contestable=!(safe&&route_risk)&&risk_complete&&(pressure
            ||super::economic_control::contest_defender(brain,rules,obs,e.entity_id,visible).is_some());
        let control_stock=if contestable&&risk_complete&&control_quotes>0{
            control_quotes-=1;
            super::economic_control::contest_stock(brain,rules,obs,e.entity_id,visible,region_field)
        }else{0};
        result.push(super::asset_intel::Sighting{asset:Asset{target:e.entity_id,kind,own_net,denial,distance,
            entry_candidate:entry,risk_known_acceptable:safe&&route_risk,
            contestable,control_stock,remembered:false},cell:e.cell,posts:perimeter,seen_at:obs.tick()});
    }
    result
}

/// AP030 route tool provides a bounded conditional technology proposal for
/// a chosen siege product. Only an immediately producible support step is
/// selected; a native No on the final product is never treated as admission.
/// Unknown nested, override or negative conditions leave the product blocked.
struct Chain { first:Proposal<Provider>, parent:Goal, root:Product<Provider>, cost:u64, ticks:u64 }
fn support(rules:&RuleSet,obs:&Observation<'_>,p:&Proposal<Provider>,funds:u64)->Option<Chain>{
    if !matches!(p.need.goal,Goal::Breach(_)|Goal::Foundation(_)|Goal::Capture(_)|Goal::SurveyAsset(_)|Goal::Survey|Goal::Defense|Goal::AirDefense)||p.need.max_new==0||p.stock_hint>=p.need.threshold
        ||p.products.iter().any(|x|x.readiness==Readiness::Ready){return None;}
    let mut q=Query::new(obs,rules,QueryBudget::new(128));
    for root in p.products.iter().filter(|x|x.readiness==Readiness::Prerequisites).take(2){
        let Some(report)=q.prerequisites_for(root.key).value else{continue;};
        if report.negatives.iter().any(|c|c.observed!=Condition::Missing)
            ||!report.ordinary.providers_complete(){continue;}
        let mut alternatives=Vec::new();
        for branch in &report.ordinary.branches {
            if branch.clauses.iter().any(|c|c.observed==Condition::Unknown){continue;}
            alternatives.push(branch.clauses.iter().filter(|c|c.observed==Condition::Missing)
                .map(|c|c.providers.clone()).collect());
        }
        let Some(serial_ticks)=root.base_ticks else{continue;};
        let recipe=Recipe{alternatives,price:root.price,serial_ticks};
        let mut budget=QueryBudget::new(128);
        let search=routes(&[root.key],&mut budget,4,|key|{
            if key==root.key {return Acquisition::Modeled(recipe.clone());}
            let Some(candidate)=q.prerequisites_for(key).value else{return Acquisition::Unknown;};
            let (Ok(price),Some(serial_ticks))=(u64::try_from(candidate.build.price),candidate.base_build_ticks)
                else{return Acquisition::Unknown;};
            let alternatives=if candidate.build.eligibility==CanBuild::Yes&&candidate.build.producer.is_some(){
                vec![vec![]]
            }else if candidate.ordinary.condition()==Condition::Missing&&candidate.ordinary.providers_complete()
                &&candidate.negatives.iter().all(|c|c.observed==Condition::Missing){
                candidate.ordinary.branches.iter().filter(|b|b.clauses.iter().all(|c|c.observed!=Condition::Unknown))
                    .map(|b|b.clauses.iter().filter(|c|c.observed==Condition::Missing)
                        .map(|c|c.providers.clone()).collect()).collect()
            }else{return Acquisition::Unknown;};
            Acquisition::Modeled(Recipe{alternatives,price,serial_ticks})
        });
        // Do not buy unrelated speculative labs on a truncated search or a
        // route that cannot be paid with the present envelope.
        if search.coverage!=Coverage::Complete{continue;}
        let Some(path)=search.routes.iter().find(|r|r.steps.len()>1&&r.quoted_cost<=funds
            &&p.need.window.is_none_or(|w|r.serial_ticks<w))else{continue;};
        let step=*path.steps.first()?;
        let Some(real)=q.prerequisites_for(step).value else{continue;};
        let product=read_product(step,1,&real);
        if product.readiness!=Readiness::Ready{continue;}
        let opaque=super::supply::provider_step(step);
        let need=decision::technology_step(p.need,opaque)
            .or_else(||decision::infrastructure_step(p.need,opaque))?;
        return Some(Chain{first:Proposal{need,stock_hint:0,products:vec![product]},parent:p.need.goal,root:*root,cost:path.quoted_cost,ticks:path.serial_ticks});
    }
    None
}

// Maintenance has its own exact L1 permission: one potentially costly
// native wrench per review epoch, never a phantom purchased actor. Actual
// remaining repair debt is included by native plan::budget next think.
fn maintenance_grant(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    scope:Scope,emergency:bool,stable:bool,free:i32)->Option<MaintenanceGrant>{
    if !scope.production||(!emergency&&!stable)||free<=0{return None;}
    let now=obs.tick();
    let ceiling=if emergency{free.min(900)}else{free.min(350)};
    let mut candidates=Vec::new();
    for e in obs.own_entities(){
        let id=e.entity_id;
        if obs.owned_by_hand(id)||brain.repairing.get(&id).is_some_and(|&until|now<until){continue;}
        let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
        if ty.category!=ObjectCategory::Building||!ty.repairable||ty.can_be_occupied{continue;}
        let core=ty.build_const_eligible()||ty.factory_type().is_some()||ty.resource_destination||ty.power>0;
        if !core||ty.strength<=0{continue;}
        let hp=i64::from(e.health.max(0))*1000/i64::from(ty.strength);
        let targeted=brain.board.core_targeted(id);
        let threshold=if emergency&&targeted{950}else{850};
        if hp>=threshold{continue;}
        if emergency&&!targeted{continue;}
        let Some((false,cost))=obs.own_repair_quote(rules,id)else{continue;};
        if cost<0||cost>ceiling{continue;}
        candidates.push((!targeted,!ty.build_const_eligible(),hp,id,cost));
    }
    let (_,_,_,actor,max_cost)=candidates.into_iter().min()?;
    let grant=MaintenanceGrant{epoch:now,actor,max_cost,until:now.saturating_add(REVIEW_TICKS),urgent:emergency&&brain.board.core_targeted(actor)};
    log::info!("auto play: ap032_l1_maintenance tick={now} actor={actor} max_cost={max_cost}");
    Some(grant)
}

pub(super) fn observe(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    signals:Signals,visible:&[EnemyEntity],free:i32){
    let now=obs.tick();
    let scope=scope(obs);
    let objective=brain.director.objective();
    // The legacy director also counts an unarmed rival engineer as a raid.
    // L1 separates an interception opportunity from a genuinely damaging
    // home threat; the native tactical/safety owners keep their own alarms.
    let harmful={
        visible.iter().filter(|e|(near_home(brain,e.cell)||super::convergence::near_income(&brain.census,e.cell))
            &&obs.object_type(rules,e.type_id).is_some_and(|ty|{
                let armed=super::advance::weapon_range_cells(rules,ty,obs.is_deployed(e.entity_id))>0
                    ||super::tactics::mind_control_reach(rules,ty).is_some()||ty.c4||ty.agent||ty.explodes;
                armed&&(ty.category!=ObjectCategory::Building||obs.visible_enemy_building_operational(rules,e.entity_id))
            })).count()
    };
    let emergency=signals.core_at_risk;
    let recovery=!signals.field_without_builder&&(brain.director.recovering_income()||objective==Objective::RecoverYard
        ||brain.director.rebuilding_force());
    if brain.director.l1.council.scope()!=scope {brain.director.l1.plans.clear();brain.director.l1.tail_hold=0;brain.director.l1.income_threats.clear();brain.director.l1.pressure_contacts.clear();brain.director.l1.owned_income_sites=None;
        brain.director.l1.front=None;brain.director.l1.exhausted_front=None;
        brain.director.l1.support.clear();brain.director.l1.income_guards.clear();brain.director.l1.support_purchase_window=None;}
    let lines=[ProductionCategory::Building,ProductionCategory::Defense,ProductionCategory::Infantry,
        ProductionCategory::Vehicle,ProductionCategory::Aircraft,ProductionCategory::Ship]
        .map(|line|super::procurement::line_available(&brain.procurement,obs,line));
    let line_released=now%15==0&&brain.director.l1.available_lines.is_some_and(|old|
        old.iter().zip(lines).any(|(&was,available)|!was&&available));
    if now%15==0{brain.director.l1.available_lines=Some(lines);}
    let stamp=(scope,objective,emergency,recovery,brain.census.counts[0],signals.refineries,signals.harvesters);
    // A brief dog sighting or a completed foundation should wake L1 without
    // requiring the next full periodic strategic review. Disappearing
    // visibility does NOT create a new mandate by itself.
    let new_asset=if scope.forces&&(now%15==0||brain.director.l1.last.is_none()){
        let seen:BTreeSet<_>=obs.visible_map_structures().filter(|e|
            !obs.owns_object(e.entity_id)&&obs.object_type(rules,e.type_id).is_some_and(|t|
                t.capturable&&(t.produce_cash_startup>0||t.produce_cash_amount>0
                    ||super::asset_ops::immediate_public(rules,t))))
            .map(|e|e.entity_id).take(256).collect();
        let changed=seen.iter().any(|id|!brain.director.l1.seen_public.contains(id));
        brain.director.l1.seen_public=seen;changed
    }else{false};
    let income_threat_changed=if scope.forces&&(now%30==0||brain.director.l1.last.is_none()){
        let signal=super::economic_control::threat_signal(rules,obs,visible);
        let changed=signal!=brain.director.l1.income_threats;
        brain.director.l1.income_threats=signal;changed
    }else{false};
    let pressure_changed=if scope.forces&&(now%15==0||brain.director.l1.last.is_none()){
        let signal=super::economic_control::pressure_signal(brain,rules,obs,visible);
        let changed=signal.iter().any(|id|!brain.director.l1.pressure_contacts.contains(id));
        brain.director.l1.pressure_contacts=signal;changed
    }else{false};
    let asset_satisfied=brain.director.l1.council.records().any(|r|match r.need.goal{
        Goal::Capture(id)|Goal::Contest(id)|Goal::SurveyAsset(id)=>obs.owns_object(id),
        Goal::ProtectIncome(id)=>!obs.owns_object(id)||obs.observed_object_cell(id).is_none(),_=>false});
    // Observe the current target even between full strategic reviews.
    // Missing contact is not death. After a short absence release the
    // exact objective (also when no physical actors have arrived yet).
    let mut front_changed=None;
    if let Some(p)=brain.director.l1.front.as_mut(){
        if obs.owns_object(p.target)||obs.current_contact(rules,p.target).is_some()&&!obs.is_hostile(p.target){
            front_changed=Some("OwnershipChanged");
        }else if obs.visible_enemy_contains(p.target)&&obs.is_hostile(p.target){
            p.last_seen=now;
        }else if now.saturating_sub(p.last_seen)>=120{
            front_changed=Some("ContactUnconfirmed");
        }
    }
    let front_expired=brain.director.l1.front.as_ref().is_some_and(|p|!p.window.live(now));
    if !front_expired&&front_changed.is_none()&&!new_asset&&!income_threat_changed&&!pressure_changed&&!asset_satisfied&&!line_released&&!brain.director.l1.task_review_dirty&&brain.director.l1.signal==Some(stamp)&&brain.director.l1.last
        .is_some_and(|at|now>=at&&now-at<REVIEW_TICKS){return;}
    brain.director.l1.last=Some(now);brain.director.l1.signal=Some(stamp);brain.director.l1.task_review_dirty=false;
    let complete:Vec<_>=brain.director.l1.council.records().filter_map(|r|{
        let id=match r.need.goal{Goal::Capture(id)|Goal::Contest(id)|Goal::SurveyAsset(id)=>id,_=>return None};
        obs.owns_object(id).then_some(r.need.goal)
    }).collect();
    // Actual ownership transitions are evidence, unlike a capture click or
    // a rule-defined income forecast. The first observation is a baseline.
    if scope.forces||scope.production{
        let sites:BTreeSet<_>=obs.own_entities().filter(|e|e.health>0
            &&obs.object_type(rules,e.type_id).is_some_and(|t|t.category==ObjectCategory::Building
                &&(t.produce_cash_startup>0||t.produce_cash_amount>0)))
            .map(|e|e.entity_id).collect();
        let previous=brain.director.l1.owned_income_sites.replace(sites.clone());
        let gained:Vec<_>=previous.as_ref().map_or_else(Vec::new,|old|sites.difference(old).copied().collect());
        let lost:Vec<_>=previous.as_ref().map_or_else(Vec::new,|old|old.difference(&sites).copied()
            .filter(|&id|!obs.owns_object(id)).collect());
        let observed_capture:Vec<_>=complete.iter().filter_map(|g|match *g{
            Goal::Capture(id) if sites.contains(&id)=>Some(id),_=>None}).collect();
        if previous.is_none()||!gained.is_empty()||!lost.is_empty()||!observed_capture.is_empty()||now%600<REVIEW_TICKS{
            log::info!("auto play: ap044_income_snapshot {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"baseline":previous.is_none(),
                "owned":sites,"gained":gained,"lost":lost,"capture_goal_owned":observed_capture,
                "miners":signals.harvesters,"refineries":signals.refineries,
                "cash":obs.credits(),"spent":obs.spent_credits()}));
        }
    }
    let catalog=if scope.production||scope.forces{catalog(rules,obs)}else{Vec::new()};
    let mut primary=None;let mut air=None;let mut air_count=0u32;
    let base=home(brain);
    for e in visible {
        let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
        let d=base.map_or(i32::MAX,|at|cell_distance(at,e.cell));
        if near_home(brain,e.cell)&&super::orders::is_combat_unit(rules,ty){
            let pick=if flying(ty){air_count=air_count.saturating_add(1);&mut air}else{&mut primary};
            if pick.is_none_or(|old:(i32,u64)|(d,e.entity_id)<old){*pick=Some((d,e.entity_id));}
        }
    }
    // L1 chooses an actual exchange, a bounded mixed acquisition,
    // or a previously committed exact objective. Cash/time and present
    // combat stock are different evidence, not a phase script.
    let region_field=super::regional_advantage::Field::read(rules,obs,visible);
    if let Some(reason)=front_changed{
        if let Some(old)=brain.director.l1.front.take(){
            log::info!("auto play: ap047_front_release {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"target":old.target,
                "reason":reason,"last_seen":old.last_seen,"stock":old.stock.len()
            }));
        }
    }
    if front_expired{
        if let Some(old)=brain.director.l1.front.take(){
            if old.preparing(){
                brain.director.l1.exhausted_front=Some((old.target,now.saturating_add(360)));
            }
            log::info!("auto play: ap046_front_expired {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"target":old.target,"phase":format!("{:?}",old.phase),
                "started":old.window.started,"until":old.window.until
            }));
        }
    }
    let economy_stable=signals.yards>0&&(signals.alternate_income||(signals.refineries>0&&signals.harvesters>0))
        &&!brain.director.recovering_income()&&!emergency;
    let breach_commitment=brain.director.l1.council.records().any(|r|
        matches!(r.need.goal,Goal::Breach(_))&&brain.director.l1.council.demand(now,r.need.goal)
            .is_some_and(|d|brain.procurement.has_commitment(d,r.need.key,obs)));
    let stock_allowed=scope.forces&&!emergency
        &&(signals.field_without_builder||objective!=Objective::RecoverYard&&!brain.director.rebuilding_force());
    let purchase_allowed=stock_allowed&&harmful==0&&scope.production&&economy_stable&&!recovery&&!signals.field_without_builder
        &&!breach_commitment;
    let income_guards=if scope.forces&&!emergency{
        super::economic_control::protection_joint(brain,rules,obs,visible,|goal|
            brain.director.l1.task_blocked.get(&goal).is_some_and(|&until|now<until))
    }else{BTreeMap::new()};
    brain.director.l1.income_guards=income_guards;
    let front=initiative_adapter::review(brain,rules,obs,signals,visible,&catalog,&region_field,
        free,stock_allowed,purchase_allowed);
    let valid_breach=|id:u64|obs.visible_enemy_contains(id)&&obs.is_hostile(id)
        &&!obs.visible_enemy_invulnerable(id)&&obs.entity_type(rules,id)
            .is_some_and(|ty|ty.category==ObjectCategory::Building)
        &&brain.director.l1.task_blocked.get(&Goal::Breach(id)).is_none_or(|&until|now>=until);
    let breach=if scope.forces&&economy_stable&&front.is_none()&&!recovery {
        brain.tasking.stalemate(now).filter(|&id|valid_breach(id))
            .or_else(||super::advance::ordinary::strategic_stalemate(&brain.ordinary,rules,obs).filter(|&id|valid_breach(id)))
            .or_else(||brain.campaign.preparation().map(|p|p.target).filter(|&id|valid_breach(id)))
            .or_else(||super::siege_counter::local_obstruction(brain,rules,obs).map(|(e,_)|e.entity_id).filter(|&id|valid_breach(id)))
    }else{None};
    brain.director.l1.front=front;
    let offensive=brain.director.l1.front.as_ref().map(|p|p.target);
    if brain.director.l1.support_purchase_window.is_some_and(|(id,start)|
        brain.director.l1.front.as_ref().is_none_or(|p|p.target!=id||p.window.started!=start)){
        brain.director.l1.support_purchase_window=None;
    }
    let power_plants=count(brain.census.units.iter().filter(|u|u.slot==Slot::Building&&obs.owns_object(u.entity_id)
        &&obs.observed_object_cell(u.entity_id).is_some()&&obs.object_type(rules,u.type_id).is_some_and(|t|t.power>0)).count());
    let factory=|kind|brain.census.units.iter().any(|u|u.slot==Slot::Building&&obs.owns_object(u.entity_id)
        &&obs.observed_object_cell(u.entity_id).is_some()&&obs.object_type(rules,u.type_id).is_some_and(|t|t.factory_type()==Some(kind)&&!t.naval));
    let blocked_now=|goal|brain.director.l1.task_blocked.get(&goal).is_some_and(|&until|now<until);
    let protect_income=brain.director.l1.income_guards.iter().next()
        .map(|(&site,stock)|(site,count(stock.len())));
    let raid=if scope.forces&&!emergency{
        super::economic_control::pressure(brain,rules,obs,visible,free,
            scope.production&&economy_stable&&!recovery,false,blocked_now)
    }else{None};
    let intercept=if scope.forces&&!emergency{
        super::economic_control::pressure(brain,rules,obs,visible,free,false,true,blocked_now)
    }else{None};
    let raid_target=raid.map(|r|r.target);
    let raid_stock=raid.map_or(0,|r|r.stock);
    let raid_product=raid.and_then(|r|r.product);
    let raid_stock_only=raid.is_some_and(|r|r.stock_only);
    let intercept_target=intercept.map(|r|r.target);
    let preferred_asset=brain.director.l1.council.records().find_map(|r|match r.need.goal{
        Goal::Capture(id)|Goal::Contest(id)|Goal::SurveyAsset(id) if r.decision.is_some()=>Some(id),_=>None});
    let committed_capture=brain.director.l1.council.records().find_map(|r|{
        let Goal::Capture(id)=r.need.goal else{return None;};
        let demand=brain.director.l1.council.demand(now,r.need.goal)?;
        brain.procurement.has_commitment(demand,r.need.key,obs).then_some((id,r.need.max_new))
    });
    let committed_contest=brain.director.l1.council.records().find_map(|r|{
        let Goal::Contest(id)=r.need.goal else{return None;};
        let demand=brain.director.l1.council.demand(now,r.need.goal)?;
        brain.procurement.stock_leases().any(|l|l.demand==demand&&obs.owns_object(l.actor)
            &&!obs.owned_by_hand(l.actor)&&obs.observed_object_cell(l.actor).is_some())
            .then_some((id,r.need.threshold))
    });
    brain.director.l1.task_blocked.retain(|_,until|now<*until);
    let blocked=|goal|brain.director.l1.task_blocked.contains_key(&goal);
    let existing_engineers=count(brain.census.units.iter().filter(|u|u.traits.engineer&&u.controllable()
        &&obs.observed_object_cell(u.entity_id).is_some()).count());
    let existing_scouts=count(brain.census.units.iter().filter(|u|u.traits.scout&&u.controllable()
        &&obs.observed_object_cell(u.entity_id).is_some()).count());
    // Repair only a seen damaged hut linked to an actual blocked combat
    // or assigned mining route. Preserve a legal live repair appointment.
    let bridge_target=if scope.forces&&!emergency&&existing_engineers>0{
        brain.tracked.tasks.entries().find_map(|(_,job)|(job.kind==super::tasks::JobKind::Bridge)
            .then_some(job.target).flatten().filter(|&id|obs.visible_bridge_needs_repair(rules,id)==Some(true)))
            .or_else(||obs.visible_damaged_bridges(rules).take(32).filter_map(|site|
                super::advantage::bridge_score(brain,rules,obs,site.cell).map(|score|(score,site.building_id)))
                .max_by_key(|&(score,id)|(score,Reverse(id))).map(|(_,id)|id))
            .filter(|&id|!blocked(Goal::BridgeRepair(id)))
    }else{None};
    let existing_line=count(brain.census.units.iter().filter(|u|u.controllable()
        &&obs.object_type(rules,u.type_id).is_some_and(|ty|fits(rules,ty,u.traits,C::LineCombat))).count());
    let existing_support=count(brain.census.units.iter().filter(|u|u.controllable()
        &&obs.object_type(rules,u.type_id).is_some_and(|ty|fits(rules,ty,u.traits,C::CombatSupport))).count());
    let reserve_allowed=scope.production&&economy_stable&&!recovery&&!emergency&&harmful==0
        &&!brain.director.rebuilding_force()&&!signals.field_without_builder;
    let readiness_size=if reserve_allowed&&offensive.is_none()&&breach.is_none(){
        initiative_adapter::readiness(brain,rules,obs,signals,visible,&catalog,free,existing_line)
    }else{None};
    let garrison=if scope.forces&&!emergency&&!recovery{
        super::field_service::opportunity(brain,rules,obs,visible).filter(|(id,_)|!blocked(Goal::Garrison(*id)))
    }else{None};
    let mut facts=Facts{scope,field_only:signals.field_without_builder,opening:!brain.opening_enemy_developed&&harmful==0&&signals.fighters<4,emergency,recovery,
        alternate_income:signals.alternate_income,yard:signals.yards>0,yard_maker:signals.yard_makers>0,
        power_short:obs.power_balance()<0&&!obs.power_blackout_active(),power_plants,refineries:count(signals.refineries),
        active_miners:count(signals.harvesters),mining_capacity:brain.census.ore_targets.map(|t|count(t.harvesters)),
        refinery_capacity:brain.census.ore_targets.map(|t|count(t.refineries)),
        mining_stalled:super::advantage::mining_stalled(brain),
        miner_growth_ready:super::advantage::optional_miner_allowed(brain),
        income_strained:super::advantage::income_priority(brain,rules,obs),
        refinery_pressure:super::advantage::refinery_pressure(brain,now),
        observed_opponents:count(visible.iter().filter_map(|e|obs.visible_enemy_house(e.entity_id)).collect::<BTreeSet<_>>().len()),
        infantry_factory:factory(FactoryType::InfantryType),vehicle_factory:factory(FactoryType::UnitType),
        home_raiders:count(harmful),air_threats:air_count,economy_stable,
        survey_needed:scope.forces&&harmful==0&&(visible.is_empty()||brain.asset_ops.recon_request(obs).is_some()),
        expand:objective==Objective::ExpandOre,rebuild_force:brain.director.rebuilding_force(),
        offensive_target:offensive.filter(|&id|!blocked(Goal::Attack(id))),
        offensive_size:brain.director.l1.front.as_ref().map_or_else(||count(brain.campaign.wanted()),|p|p.required),
        offensive_preparation:brain.director.l1.front.as_ref().is_some_and(|p|p.buy()),
        offensive_window:brain.director.l1.front.as_ref().map(|p|p.window.until.saturating_sub(p.window.started).max(1)),
        readiness_size,
        existing_engineers,existing_scouts,bridge_target,existing_line,existing_support,garrison,preferred_asset,
        committed_capture:committed_capture.filter(|(id,_)|!blocked(Goal::Capture(*id))),
        intercept_target:intercept_target.filter(|&id|!blocked(Goal::Intercept(id))),
        breach_target:breach.filter(|&id|!blocked(Goal::Breach(id))),
        raid_target:raid_target.filter(|&id|!blocked(Goal::Raid(id))),
        raid_stock_only,protect_income,committed_contest:committed_contest.filter(|(id,_)|!blocked(Goal::Contest(*id)))};
    // Maintain L0 evidence even during a home defense. Only L1 decides
    // whether it can act on it, never the memory itself.
    let fresh=if scope.forces{assets(brain,rules,obs,visible,&catalog,recovery,&region_field)}else{Vec::new()};
    let mut assets=brain.asset_intel.update(obs,fresh);
    if !scope.forces||emergency{assets.clear();}
    let remembered=assets.iter().filter(|a|a.remembered).count();
    // A failed entry does not forbid scouting or securing the same oil
    // site. Suppress only the failed method, not all value of the asset.
    assets.retain_mut(|a|{
        if blocked(Goal::Capture(a.target)){
            a.entry_candidate=false;a.risk_known_acceptable=false;a.remembered=false;
        }
        if blocked(Goal::Contest(a.target)){a.contestable=false;a.control_stock=0;}
        !blocked(Goal::SurveyAsset(a.target))
            ||a.entry_candidate&&a.risk_known_acceptable||a.remembered||a.contestable
    });
    let mut goals=decision::choose(facts,&assets);
    let mut siege_products=Vec::new();
    let mut no_siege_method=false;
    for need in goals.iter_mut().filter(|n|matches!(n.goal,Goal::Breach(_))){
        let stock=stock_hint(brain,rules,obs,*need,visible);
        if stock>0{
            // Every separately qualified existing gun may work immediately.
            // Three is a bounded work budget, not a release threshold.
            need.threshold=stock.min(3);
            need.max_new=0;
        }else if need.max_new>0{
            siege_products=products(rules,obs,*need,facts.opening,&catalog,primary.map(|t|t.1),air.map(|t|t.1));
        }
        // No actual stock, safe producer geometry, or existing commitment:
        // do not monopolize strategic initiative with an impossible siege.
        no_siege_method=stock==0&&siege_products.is_empty()
            &&!brain.director.l1.council.demand(now,need.goal).is_some_and(|d|
                brain.procurement.has_commitment(d,need.key,obs));
        log::info!("auto play: ap049_siege_review {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"goal":format!("{:?}",need.goal),
            "stock":stock,"threshold":need.threshold,"max_new":need.max_new,
            "products":siege_products.len(),"no_method":no_siege_method
        }));
    }
    if no_siege_method{
        facts.breach_target=None;
        goals=decision::choose(facts,&assets);
    }

    // The portable base chooser retains the original single-site contract.
    // Add every other exact joint protection obligation, no new purchases.
    for (&site,stock) in &brain.director.l1.income_guards{
        if !goals.iter().any(|n|n.goal==Goal::ProtectIncome(site)){
            goals.push(decision::protect_income_need(site,count(stock.len())));
        }
    }
    let income_reserved=brain.director.l1.income_guards.values()
        .flat_map(|s|s.iter().copied()).collect::<BTreeSet<_>>();
    let supports=if stock_allowed{
        support_adapter::review_all(brain,rules,obs,visible,&catalog,&region_field,free,
            purchase_allowed,&goals,&assets,&income_reserved)
    }else{BTreeMap::new()};
    for old in brain.director.l1.support.values().filter(|old|
        supports.get(&old.front).is_none_or(|p|p.parent_demand!=old.parent_demand||p.started!=old.started)){
        log::info!("auto play: ap048_support_release {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"front":old.front,"started":old.started,
            "stock":old.stock,"paid":old.paid,"reason":if goals.iter().any(|n|n.goal==old.parent){"NoCurrentSupportQuote"}else{"PrimaryChanged"}
        }));
    }
    brain.director.l1.support=supports;
    for p in brain.director.l1.support.values(){
        goals.push(support_adapter::need(p,p.product.is_some()&&!p.paid));
    }
    let front_review=brain.director.l1.front.as_ref().map(|p|serde_json::json!({
        "target":p.target,"phase":format!("{:?}",p.phase),"required":p.required,
        "physical":p.stock.len(),"actors":p.stock,"paid":p.paid,
        "provider":p.provider.map(|k|k.type_id.index()),"purchase":p.buy(),
        "new_cost":p.quote.map(|q|q.new_cost),"missing":p.quote.map(|q|q.missing),
        "ticks_low":p.quote.map(|q|q.time.earliest()),"ticks_high":p.quote.map(|q|q.time.latest()),
        "saving":p.quote.map(|q|q.saving),"tail_hold":p.quote.map(|q|q.tail_hold),
        "score":p.score,"useful_value":p.value.useful(),"started":p.window.started,"until":p.window.until
    }));
    if let Some(p)=brain.director.l1.front.as_ref(){
        let mut composition=BTreeMap::new();
        for &actor in &p.stock{
            if let Some(u)=brain.census.unit(actor){
                *composition.entry(u.type_id.index()).or_insert(0u32)+=1;
            }
        }
        log::info!("auto play: ap047_composition {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"target":p.target,"required":p.required,
            "physical":p.stock.len(),"types":composition,"paid":p.paid,
            "provider":p.provider.map(|k|k.type_id.index()),"missing":p.quote.map(|q|q.missing),
            "new_cost":p.quote.map(|q|q.new_cost),"until":p.window.until,
            "purchase":p.buy()
        }));
    }
    log::info!("auto play: ap046_initiative {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"free":free,"income":signals.income_per_minute,
        "working_income":initiative_adapter::witnessed_income(brain,rules,obs,signals),
        "emergency":emergency,"recovery":recovery,"harmful":harmful,"front":front_review,
        "breach":facts.breach_target,"existing_line":existing_line,"readiness_size":readiness_size,
        "mandates":goals.iter().filter(|n|matches!(n.goal,Goal::Attack(_)|Goal::Breach(_)|Goal::Muster|Goal::Reserve))
            .map(|n|serde_json::json!({"goal":format!("{:?}",n.goal),"threshold":n.threshold,"max_new":n.max_new})).collect::<Vec<_>>()
    }));
    if now%600<REVIEW_TICKS || new_asset || committed_capture.is_some(){
        let options:Vec<_>=assets.iter().map(|a|serde_json::json!({
            "id":a.target,"kind":format!("{:?}",a.kind),"remembered":a.remembered,
            "entry":a.entry_candidate,"safe":a.risk_known_acceptable,"contestable":a.contestable,"control_stock":a.control_stock,
            "net_low":a.own_net.map(|m|m.low()),"net_high":a.own_net.map(|m|m.high()),
            "rule":obs.current_contact(rules,a.target).and_then(|e|obs.object_type(rules,e.type_id))
                .map(|t|serde_json::json!({"type":&t.id,"startup":t.produce_cash_startup,"periodic":t.produce_cash_amount}))
        })).collect();
        log::info!("auto play: ap035_asset_review {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"remembered":remembered,"committed":committed_capture,"committed_contest":facts.committed_contest,
            "emergency":emergency,"options":options,
            "selected":goals.iter().filter(|n|matches!(n.goal,Goal::Capture(_)|Goal::Contest(_)|Goal::SurveyAsset(_)))
                .map(|n|format!("{:?}",n.goal)).collect::<Vec<_>>()
        }));
        log::info!("auto play: ap035_opening_review {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"opening":facts.opening,
            "barracks":facts.infantry_factory,"vehicle_factory":facts.vehicle_factory,
            "refineries":facts.refineries,"miners":facts.active_miners,"stalled":facts.mining_stalled,
            "miner_growth_ready":facts.miner_growth_ready,"refinery_pressure":facts.refinery_pressure,
            "foundations":goals.iter().filter(|n|matches!(n.goal,Goal::Foundation(_)))
                .map(|n|serde_json::json!({"goal":format!("{:?}",n.goal),"threshold":n.threshold,
                    "max_new":n.max_new,"priority":n.priority})).collect::<Vec<_>>()
        }));
    }
    let mut proposals=Vec::new();
    let mut support_steps=Vec::new();
    let funds=u64::try_from(free.max(0)).unwrap_or(0);
    for need in goals{
        let p=if let Goal::Attack(id)=need.goal{
            let plan=brain.director.l1.front.as_ref().filter(|p|p.target==id);
            Proposal{need,stock_hint:plan.map_or(0,|p|count(p.stock.len())),
                products:if need.max_new>0{plan.and_then(|p|p.product).into_iter().collect()}else{Vec::new()}}
        }else if matches!(need.goal,Goal::Breach(_)){
            Proposal{need,stock_hint:stock_hint(brain,rules,obs,need,visible),
                products:std::mem::take(&mut siege_products)}
        }else if let Goal::SupportFront(id)=need.goal{
            let plan=brain.director.l1.support_plan(id,now);
            Proposal{need,stock_hint:plan.map_or(0,|p|count(p.stock.len())),
                products:plan.and_then(|p|p.product).into_iter().collect()}
        }else if let Goal::Intercept(id)=need.goal{
            Proposal{need,stock_hint:count(intercept.filter(|r|r.target==id).map_or(0,|r|r.stock)),products:Vec::new()}
        }else if matches!(need.goal,Goal::Raid(_)){
            // Parasite is a specialist capability with no direct-fire DPS.
            // Only the existing exact-target native-compatible purchase
            // predicate can qualify this substitute; do not invent damage.
            let mut products=Vec::new();
            if let Some((ty,id))=raid_product{
                let key=Provider{category:ty.category,type_id:id};
                let mut query=Query::new(obs,rules,QueryBudget::new(32));
                if let Some(q)=query.prerequisites_for(key).value{
                    products.push(read_product(key,1,&q));
                }
            }
            Proposal{need,stock_hint:count(raid_stock),products}
        }else if let Goal::ProtectIncome(site)=need.goal{
            Proposal{need,stock_hint:brain.director.l1.income_guards.get(&site).map_or(0,|s|count(s.len())),products:Vec::new()}
        }else if let Goal::Contest(site)=need.goal{
            Proposal{need,stock_hint:assets.iter().find(|a|a.target==site).map_or(0,|a|a.control_stock),products:Vec::new()}
        }else{
            Proposal{need,stock_hint:stock_hint(brain,rules,obs,need,visible),products:if scope.production&&need.max_new>0{
                products(rules,obs,need,facts.opening,&catalog,primary.map(|t|t.1),air.map(|t|t.1))}
                else{Vec::new()}}
        };
        if scope.production {
            if let Some(tech)=support(rules,obs,&p,funds){support_steps.push(tech);}
        }
        proposals.push(p);
    }
    // A prerequisite already demanded as foundation infrastructure is not
    // a second purchase project. Deduplicate exact steps across objectives
    // before allocating budget / AP029 exclusive stock.
    support_steps.sort_by_key(|p|(Reverse(p.first.need.priority),p.first.need.goal));
    // Preserve the root goal and full modeled cost/time of every conditional
    // chain. If the same immediate structure already has a direct proposal,
    // reuse its exact authority rather than purchasing it twice.
    let mut chains=Vec::new();
    for chain in support_steps {
        let step=chain.first.clone();
        let Some(product)=step.products.first().map(|c|c.key)else{continue;};
        if obs.in_production(rules,product.type_id)||obs.own_entities().any(|e|
            e.type_id==product.type_id&&e.health>0&&obs.object_type(rules,e.type_id)
                .is_some_and(|ty|ty.category==product.category)){continue;}
        let first=if let Some(p)=proposals.iter().find(|p|p.stock_hint<p.need.threshold&&p.need.max_new>0
            &&p.products.iter().any(|c|c.key==product&&c.readiness==Readiness::Ready)){
            p.need.goal
        }else{
            let goal=step.need.goal;
            if !proposals.iter().any(|p|p.need.goal==goal){proposals.push(step);}
            goal
        };
        chains.push((first,product,chain.parent,chain.root,chain.cost,chain.ticks));
    }
    // Normal current producer or explicit alternate approved by L1. A
    // native-ready product on the wrong island is not a ready delivery.
    let mut producer_rows=BTreeMap::new();
    for proposal in &mut proposals{
        for product in &mut proposal.products{
            if product.readiness!=Readiness::Ready{continue;}
            if let Some(actor)=super::supply::strategic_producer(brain,rules,obs,proposal.need,product.key,visible){
                producer_rows.insert((proposal.need.goal,product.key),actor);
            }else{
                product.readiness=Readiness::Unavailable;
            }
        }
    }
    apply_portfolio(brain,rules,obs,&facts,&assets,signals,&catalog,funds,&chains,&mut proposals);
    // Mark a selected support authorization even before a native receipt.
    // No second purchase tranche in this exact primary window; a rejected
    // ticket is a research result, not permission to spam another.
    for p in brain.director.l1.support.values_mut(){
        if let Some(product)=p.product.filter(|_|!p.paid){
            if brain.director.l1.selected_purchases.contains(&(Goal::SupportFront(p.front),product.key)){
                brain.director.l1.support_purchase_window=Some((p.front,p.started));
                log::info!("auto play: ap048_support_authority {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"front":p.front,"started":p.started,
                    "until":p.until,"product":product.key.type_id.index(),"cost":product.price,
                    "arrival":p.arrival,"target":p.purchase_target,"quantity":1
                }));
            }else{
                // A portfolio rejection must not leave a fictitious gap.
                p.product=None;p.arrival=None;p.purchase_target=None;p.required=count(p.stock.len());
                for proposal in proposals.iter_mut().filter(|r|r.need.goal==Goal::SupportFront(p.front)){
                    proposal.need.threshold=p.required;proposal.need.max_new=0;proposal.products.clear();
                }
            }
        }
    }
    proposals.retain(|p|p.need.threshold>0);
    brain.director.l1.support.retain(|_,p|p.required>0);
    let usage=brain.procurement.authorization_usage();
    let chosen_goals=brain.director.l1.selected_purchases.iter().map(|&(goal,_)|goal).collect();
    let mut changes=brain.director.l1.council.reconcile_batch(now,scope,&proposals,funds,&complete,&usage,&chosen_goals);
    let mut requests=std::mem::take(&mut brain.director.l1.reviews);
    let mut priorities:Vec<_>=proposals.iter().collect();
    priorities.sort_by_key(|p|(Reverse(p.need.priority),p.need.goal));
    for p in priorities{
        let Some(request)=requests.remove(&p.need.goal)else{continue;};
        // Authorize only from this review's still-valid L1 proposal. Keep
        // other currently needed tranches within the authorization envelope;
        // actual cash/debt remains owned by native L2 and its shared Budget.
        let other=brain.director.l1.council.records().filter(|r|r.need.goal!=p.need.goal
            &&r.stock_hint<r.need.threshold)
            .fold(0u64,|sum,r|sum.saturating_add(decision::remaining_ceiling(r,&usage)));
        let renewed=if request.reason==decision::ReviewReason::Deadline
            &&(request.unallocated>0||request.pending>0||p.need.max_new==0){
            brain.director.l1.council.renew_duty(now,scope,p,request)
        }else{
            brain.director.l1.council.authorize_review(now,scope,p,request,funds.saturating_sub(other))
        };
        match renewed{
            Ok(change)=>changes.push(change),
            Err(reason)=>log::info!("auto play: ap031_l1_review tick={now} goal={:?} request={:?} rejected={reason:?}",p.need.goal,request.reason),
        }
    }
    for (goal,request) in requests {
        log::info!("auto play: ap031_l1_review tick={now} goal={goal:?} request={:?} rejected=no_live_objective",request.reason);
    }
    // Bind selected sequences to the actual resulting L1 revision, after
    // all review requests have been processed. Never attribute a new order
    // to a merely selected or historical capability.
    let bindings:Vec<_>=brain.director.l1.plans.iter().filter(|(_,p)|
        brain.director.l1.selected_purchases.contains(&p.first))
        .map(|(&root,p)|(root,brain.director.l1.council.demand(now,p.first.0))).collect();
    for (root,demand) in bindings{
        if let Some(p)=brain.director.l1.plans.get_mut(&root){p.demand=demand;}
    }
    // Approval is tied to the resulting exact revision and allowed product.
    // A changed/cleared route is not itself a new purchase authorization.
    let mut approvals=BTreeMap::new();
    for r in brain.director.l1.council.records(){
        let Some(id)=r.decision else{continue;};
        for p in &r.substitutes{
            if let Some(&actor)=producer_rows.get(&(r.need.goal,p.product)){
                approvals.insert((id,p.product),actor);
            }
        }
    }
    for (&(id,p),&producer) in &approvals{
        if brain.director.l1.producers.get(&(id,p))!=Some(&producer){
            log::info!("auto play: ap032_l1_producer tick={now} decision={}:{} product={:?} producer={producer}",id.id.0,id.revision,p);
        }
    }
    brain.director.l1.producers=approvals;
    // Maintenance cannot consume the unused tail of a selected capital
    // sequence. Emergency maintenance still has its own explicit authority.
    brain.director.l1.maintenance=if (!brain.director.l1.selected_purchases.is_empty()||brain.director.l1.tail_hold>0)&&!emergency{None}
        else{maintenance_grant(brain,rules,obs,scope,emergency,economy_stable,free)};
    for change in changes {
        let record=brain.director.l1.council.records().find(|r|r.need.goal==change.goal&&r.decision==change.current);
        let detail=record.map(|r|serde_json::json!({
            "need":format!("{:?}",r.need.key),"threshold":r.need.threshold,"purpose":format!("{:?}",r.need.purpose),
            "priority":r.need.priority,"deadline":r.deadline,"stock_hint":r.stock_hint,
            "allowance":r.allowance.map(|a|serde_json::json!({"quantity":a.quantity,"total_cost":a.total_cost})),
            "substitutes":r.substitutes.iter().map(|s|serde_json::json!({
                "type_id":s.product.type_id.index(),"category":format!("{:?}",s.product.category),
                "max_price":s.max_price})).collect::<Vec<_>>()
        }));
        log::info!("auto play: ap031_l1_decision {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"goal":format!("{:?}",change.goal),
            "previous":change.previous.map(|d|(d.id.0,d.revision)),
            "current":change.current.map(|d|(d.id.0,d.revision)),
            "cause":format!("{:?}",change.cause),"detail":detail
        }));
    }
    if now%600<REVIEW_TICKS {
        let council=brain.director.l1.council();
        log::info!("auto play: ap031_l1_epoch tick={now} scope={scope:?} objective={objective:?} free={funds} goals={} assets={} breach={breach:?} stalled={} procurement_authority=true",
            council.records().count(),assets.len(),facts.mining_stalled);
    }
}

#[cfg(all(test,tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini,rival_arena};
    #[test]
    fn ap031_native_director_publishes_and_scope_change_retires_without_waiting() {
        let rules=RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nSpeed=5\n"
        )).expect("synthetic rules");
        let mut sim=rival_arena(&rules,0xA31);
        sim.intern_rule_type_ids(&rules);sim.resolve_type_handles(&rules);
        let owner=sim.interner.intern("Americans");
        let obs=Observation::new(&sim,owner).with_work_scope(true,true,true);
        let mut brain=AssistBrain::new(0xA31);
        let signals=Signals::default();
        observe(&mut brain,&rules,&obs,signals,&[],1000);
        let goal=Goal::Foundation(C::YardMaker);
        let old=brain.director.l1.council().demand(obs.tick(),goal).expect("recover yard mandate");
        let request=decision::Review{expected:old.decision,reason:decision::ReviewReason::Blocked,
            actual_gap:1,pending:0,unallocated:0};
        assert!(brain.director.l1.request_review(goal,request));
        // Same tick: authority change must not wait for the 120-tick review.
        let off=Observation::new(&sim,owner).with_work_scope(false,false,false);
        observe(&mut brain,&rules,&off,signals,&[],1000);
        assert!(brain.director.l1.council().mandates().requirement(off.tick(),old).is_none());
        assert!(!brain.director.l1.request_review(goal,request));
        assert_eq!(brain.director.l1.council().records().count(),0);
    }

    #[test]
    fn ap031_contest_never_treats_its_own_prize_as_fire_target() {
        let f=Facts{scope:Scope{production:true,forces:true,abilities:true},yard:true,
            refineries:1,active_miners:2,economy_stable:true,..Facts::default()};
        let a=Asset{target:9,kind:AssetKind::Income,own_net:Some(MoneyRange::exact(1000)),
            denial:None,distance:10,entry_candidate:true,risk_known_acceptable:false,contestable:true,control_stock:3,remembered:false};
        let n=decision::choose(f,&[a]).into_iter().find(|n|n.goal==Goal::Contest(9)).unwrap();
        assert_eq!(target_for(n,Some(11),Some(12)),None);
        assert_eq!(n.max_new,0);
        assert_eq!(n.key.capability,C::Screen);
    }
}
