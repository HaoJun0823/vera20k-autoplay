//! AP044 native L0 adapter. Economic subjects are actual owned property or
//! currently observed rival units. Conditional proxies never enter the wallet.
//! L1 chooses the obligation; L2 reserves actual stock; L3 verifies each leg.
use std::collections::{BTreeMap,BTreeSet};
use crate::{rules::{object_type::{ObjectCategory,ObjectType},ruleset::RuleSet},
    sim::control::observation::{EnemyEntity,Observation}};
use vera20k_skylyn_core::{decision::{Capability,Goal},
    knowledge::{leverage::{self,Protection},economic_advantage::{self as model,Pressure,Services},economy::Periodic}};
use crate::sim::control::knowledge_query::{Query,QueryBudget};
use super::{AssistBrain,advance::cell_distance,census::Unit,orders,safety};

type Cell=(u16,u16);
const MAX_CONTACTS:usize=512;
const MAX_SITES:usize=24;
const MAX_ACTORS:usize=96;
pub(super) const GUARD_RADIUS:i32=8;

fn income_subject(ty:&ObjectType)->bool{
    ty.resource_gatherer||ty.resource_destination||ty.produce_cash_amount>0
}

/// An income building's *past* startup payment does not disappear if it is
/// lost. A recurring rule is only a conditional future receipt, not a known
/// operating timer. A miner or bay has a replacement/capability proxy.
pub(super) fn own_subject(rules:&RuleSet,obs:&Observation<'_>,id:u64)->Option<Cell>{
    let c=obs.current_contact(rules,id)?;
    if !c.own||c.health<=0||!income_subject(obs.object_type(rules,c.type_id)?){return None;}
    Some(c.cell)
}

/// Threats must be visible, compatible with the actual subject and near a
/// relevant firing/capture region. Distant armed objects alone are not a
/// reason to assign a guard. An enemy engineer may threaten a capturable oil
/// well without dealing ordinary direct damage.
pub(super) fn threats(rules:&RuleSet,obs:&Observation<'_>,id:u64,visible:&[EnemyEntity])->Vec<EnemyEntity>{
    let Some(at)=own_subject(rules,obs,id)else{return Vec::new();};
    let Some(subject)=obs.entity_type(rules,id)else{return Vec::new();};
    if visible.len()>MAX_CONTACTS{return Vec::new();}
    let mut rows:Vec<_>=visible.iter().copied().filter(|e|{
        if !obs.visible_enemy_contains(e.entity_id)||!obs.intelligence_contact(rules,e.entity_id){return false;}
        let Some(ty)=obs.object_type(rules,e.type_id)else{return false;};
        let d=cell_distance(at,e.cell);
        if ty.engineer&&subject.capturable&&d<=10{return true;}
        let occupied=obs.observed_occupied_reach(rules,e.entity_id);
        if ty.category==ObjectCategory::Building&&!obs.visible_enemy_building_operational(rules,e.entity_id)
            &&occupied.is_none(){return false;}
        let reach=super::tactics::actual_threat_reach(rules,obs,e.entity_id,id);
        (obs.can_hurt(rules,e.entity_id,id)&&reach>0&&d<=reach.saturating_add(4))
            ||super::tactics::actor_control_reach(rules,obs,e.entity_id).is_some_and(|r|
                d<=r.saturating_add(3)&&!super::tactics::psychic_immune(rules,obs,id))
            ||occupied.is_some_and(|r|d<=r.saturating_add(2))
            ||(ty.c4||ty.explodes)&&d<=5
    }).collect();
    rows.sort_by_key(|e|(obs.attack_target(e.entity_id)!=Some(id),cell_distance(at,e.cell),e.entity_id));
    rows.truncate(12);rows
}

/// Only free patrol stock or lower-priority flexible stock can be assigned.
/// Paid exact assaults, siege screens and player actors are left alone.
fn field_available(brain:&AssistBrain,obs:&Observation<'_>,u:&Unit,goal:Goal)->bool{
    field_available_with_stock(brain,obs,u,goal,brain.procurement.stock_owner(u.entity_id).is_some())
}
fn field_available_with_stock(brain:&AssistBrain,obs:&Observation<'_>,u:&Unit,goal:Goal,leased:bool)->bool{
    if !super::regional_advantage::usable(brain,obs,u)||!obs.owns_object(u.entity_id)
        ||brain.joint_ops.reserves(u.entity_id)||brain.tracked.tasks.get(u.entity_id).is_some(){return false;}
    let assigned=brain.tasking.goal(u.entity_id);
    if assigned==Some(goal){return true;}
    if obs.attack_target(u.entity_id).is_some(){return false;}
    match assigned{
        Some(Goal::MobileStandby|Goal::Reserve|Goal::Muster|Goal::Rebuild|Goal::ProtectIncome(_)|Goal::SupportFront(_))=>true,
        None=>!brain.census.exclusive.contains(&u.entity_id)&&!leased,
        _=>false,
    }
}

fn post_geometry(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,anchor:Cell,at:Cell)->bool{
    cell_distance(anchor,at)<=GUARD_RADIUS&&obs.has_zone_grid()
        &&(at==u.cell||!obs.is_deployed(u.entity_id))&&obs.is_cell_visible(at.0,at.1)
        &&obs.is_ground_walkable(at.0,at.1)&&orders::reachable(rules,obs,u.entity_id,at)
}
pub(super) fn valid_post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,anchor:Cell,
    at:Cell,visible:&[EnemyEntity])->bool{
    visible.len()<=MAX_CONTACTS&&post_geometry(rules,obs,u,anchor,at)
        &&safety::safe_attack_leg(rules,obs,u,at,visible)
}

/// Do not use the generic rally's fallback to another base: it would falsely
/// count an unreachable island as an adequately protected economic site.
/// Keep the previous post when still legal; choose spread deterministic cells.
pub(super) fn guard_post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,anchor:Cell,
    opponents:&[EnemyEntity],visible:&[EnemyEntity],excluded:Option<Cell>)->Option<Cell>{
    if visible.len()>MAX_CONTACTS||cell_distance(u.cell,anchor)>24{return None;}
    let offsets=[(0,0),(3,0),(-3,0),(0,3),(0,-3),(4,4),(-4,4),(4,-4),(-4,-4),
        (6,0),(-6,0),(0,6),(0,-6)];
    let start=u.entity_id as usize%offsets.len();
    let candidates=std::iter::once(u.cell).chain((0..offsets.len()).filter_map(|i|{
        let (dx,dy)=offsets[(i+start)%offsets.len()];
        Some((u16::try_from(i32::from(anchor.0)+dx).ok()?,
            u16::try_from(i32::from(anchor.1)+dy).ok()?))
    }));
    let guns=safety::envelopes(rules,obs,u.entity_id,visible,true);
    let reaches:Vec<_>=opponents.iter().filter(|e|obs.can_hurt(rules,u.entity_id,e.entity_id))
        .map(|e|(e.cell,super::tactics::actual_threat_reach(rules,obs,u.entity_id,e.entity_id)))
        .filter(|&(_,r)|r>0).collect();
    candidates.enumerate().filter(|&(_,at)|Some(at)!=excluded&&post_geometry(rules,obs,u,anchor,at)
        &&safety::safe_leg(&guns,u.cell,at,false))
        .min_by_key(|&(i,at)|{
            let covered=reaches.iter().filter(|&&(cell,reach)|cell_distance(at,cell)<=reach).count();
            (std::cmp::Reverse(covered),cell_distance(u.cell,at),cell_distance(anchor,at),i)
        }).map(|(_,at)|at)
}

pub(super) fn guard_actor(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    id:u64,opponents:&[EnemyEntity],visible:&[EnemyEntity],leased:bool)->bool{
    let Some(at)=own_subject(rules,obs,id)else{return false;};
    if !field_available_with_stock(brain,obs,u,Goal::ProtectIncome(id),leased)||!obs.object_type(rules,u.type_id).is_some_and(|ty|
        super::mandates::fits(rules,ty,u.traits,Capability::Screen)){return false;}
    // Ability to protect THIS subject, not nominal ground combat points.
    if !opponents.iter().any(|e|obs.can_hurt(rules,u.entity_id,e.entity_id)){return false;}
    if guard_post(rules,obs,u,at,opponents,visible,None).is_some(){return true;}
    if cell_distance(u.cell,at)>GUARD_RADIUS||!obs.is_cell_visible(u.cell.0,u.cell.1){return false;}
    let field=super::regional_advantage::Field::read(rules,obs,visible);
    opponents.iter().take(4).any(|e|obs.engage(rules,u.entity_id,e.entity_id)
        ==crate::sim::control::observation::Engage::Ready
        &&{
            let q=super::regional_advantage::quote(brain,rules,obs,*e,std::slice::from_ref(u),&field,|_|true);
            q.verdict==vera20k_skylyn_core::knowledge::region::Verdict::Favorable&&q.eligible(u.entity_id)
        })
}

/// AP050: compare several endangered income channels using one exact
/// stock pool. Never assign the same enemy twice just because it threatens
/// nearby miners, and never buy a reserve army for an observed snapshot.
pub(super) fn protection_joint(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],blocked:impl Fn(Goal)->bool)->BTreeMap<u64,BTreeSet<u64>>{
    if visible.len()>MAX_CONTACTS{return BTreeMap::new();}
    let mut subjects:Vec<_>=obs.own_entities().filter_map(|e|{
        let ty=obs.object_type(rules,e.type_id)?;
        if !income_subject(ty)||e.health<=0{return None;}
        let at=own_subject(rules,obs,e.entity_id)?;
        let capital=obs.cost_of(rules,ty).max(0) as u64;
        let receipts=if ty.produce_cash_amount>0&&ty.produce_cash_delay>1{
            (ty.produce_cash_amount as u64).saturating_mul(1800)/(ty.produce_cash_delay as u64)
        }else{0};
        let critical=ty.resource_gatherer&&brain.census.harvesters<=1
            ||ty.resource_destination&&brain.census.refineries<=1;
        Some((e.entity_id,at,capital,receipts,critical))
    }).take(128).collect();
    subjects.sort_by_key(|&(id,at,capital,receipts,critical)|(
        !critical,std::cmp::Reverse(capital.saturating_add(receipts)),at,id));
    let mut offers=Vec::new();let mut rows=Vec::new();
    let field=super::regional_advantage::Field::read(rules,obs,visible);
    // Bound actual spatial queries, not the number of goals an arbitrary
    // site is entitled to own. Every offer is evaluated with current rules.
    for (id,at,capital,future_receipts,critical) in subjects.into_iter().take(MAX_SITES){
        if blocked(Goal::ProtectIncome(id)){continue;}
        let hostile=threats(rules,obs,id,visible);
        if hostile.is_empty(){continue;}
        let mut suspects:Vec<_>=brain.census.units.iter().filter(|u|field_available(brain,obs,u,Goal::ProtectIncome(id))
            &&cell_distance(u.cell,at)<=24).collect();
        suspects.sort_by_key(|u|(!brain.tasking.matches(u.entity_id,Goal::ProtectIncome(id)),
            cell_distance(u.cell,at),u.entity_id));
        let mut actors=BTreeSet::new();
        let mut distance=u32::MAX;
        let hp=obs.health(id).unwrap_or(0).max(0) as u64*1000;
        for u in suspects.into_iter().take(12){
            let actor=u.entity_id;
            let Some(ty)=obs.object_type(rules,u.type_id)else{continue;};
            if !super::mandates::fits(rules,ty,u.traits,Capability::Screen)
                ||!hostile.iter().any(|e|obs.can_hurt(rules,actor,e.entity_id)){continue;}
            let post=guard_post(rules,obs,u,at,&hostile,visible,None);
            for e in &hostile{
                if !obs.can_hurt(rules,actor,e.entity_id){continue;}
                let ready=obs.engage(rules,actor,e.entity_id)==crate::sim::control::observation::Engage::Ready
                    &&cell_distance(u.cell,at)<=GUARD_RADIUS
                    &&{let q=super::regional_advantage::quote(brain,rules,obs,*e,std::slice::from_ref(u),&field,|_|true);
                        q.verdict==vera20k_skylyn_core::knowledge::region::Verdict::Favorable&&q.eligible(actor)};
                let Some(travel)=(if ready{Some(0)}else{post.filter(|&p|p!=u.cell&&
                    cell_distance(p,e.cell)<=super::tactics::actual_threat_reach(rules,obs,actor,e.entity_id).saturating_add(1))
                    .and_then(|p|super::action_tools::travel_time(ty,u.cell,p)).map(|t|t.latest())})else{continue;};
                let model=obs.fire_estimate(rules,e.entity_id,id);
                let horizon=if !model.uncertain&&obs.attack_target(e.entity_id)==Some(id)
                    &&obs.engage(rules,e.entity_id,id)==crate::sim::control::observation::Engage::Ready{
                    vera20k_skylyn_core::knowledge::support::exposure_window(hp,model.volley_milli,model.output90_milli)
                        .unwrap_or(180)
                }else{180};
                if travel>=horizon{continue;}
                rows.push(leverage::GuardOffer{site:id,actor,contact:e.entity_id,travel,horizon,
                    incumbent:brain.tasking.matches(actor,Goal::ProtectIncome(id)),ready});
                actors.insert(actor);distance=distance.min(cell_distance(u.cell,at).max(0) as u32);
            }
        }
        offers.push(Protection{site:id,capital,future_receipts,critical,
            threats:hostile.len() as u32,aimed:hostile.iter().any(|e|obs.attack_target(e.entity_id)==Some(id)),
            available:actors.len() as u32,distance});
    }
    let chosen=leverage::allocate_protection(&offers,&rows,&BTreeSet::new(),8);
    let mut out:BTreeMap<u64,BTreeSet<u64>>=BTreeMap::new();
    for c in &chosen{out.entry(c.site).or_default().insert(c.actor);}
    if !offers.is_empty(){log::info!("auto play: ap050_income_joint {}",serde_json::json!({
        "tick":obs.tick(),"house":obs.house().index(),
        "plans":out,"choices":chosen.iter().map(|c|serde_json::json!({
            "site":c.site,"actor":c.actor,"target":c.contact,"score":c.score,
            "travel":rows.iter().find(|r|r.site==c.site&&r.actor==c.actor&&r.contact==c.contact).map(|r|r.travel),
            "horizon":rows.iter().find(|r|r.site==c.site&&r.actor==c.actor&&r.contact==c.contact).map(|r|r.horizon)
        })).collect::<Vec<_>>()
    }));}
    out
}

/// Rival engineer near a *currently visible* income prize. A neutral oil
/// startup is a counterfactual contest value, not a prediction of its owner
/// or a second deposit in our wallet.
pub(super) fn contested_income(rules:&RuleSet,obs:&Observation<'_>,at:Cell)->u64{
    obs.visible_map_structures().filter(|e|cell_distance(e.cell,at)<=12
        &&!obs.owns_object(e.entity_id)&&obs.visible_passive_structure(e.entity_id))
        .filter_map(|e|obs.object_type(rules,e.type_id))
        .filter(|ty|ty.capturable&&(ty.produce_cash_startup>0||ty.produce_cash_amount>0))
        .map(|ty|(ty.produce_cash_startup.max(0) as u64).saturating_add(
            if ty.produce_cash_delay>1{(ty.produce_cash_amount.max(0) as u64)
                .saturating_mul(900)/(ty.produce_cash_delay as u64)}else{0}))
        .take(32).max().unwrap_or(0)
}

/// Shared visible economic value for ordinary fronts and specialist pressure.
pub(super) fn target_value(rules:&RuleSet,obs:&Observation<'_>,e:EnemyEntity)
    ->vera20k_skylyn_core::knowledge::initiative::Value{
    let Some(ty)=obs.object_type(rules,e.type_id)else{return Default::default();};
    let operational=ty.category!=ObjectCategory::Building||obs.visible_enemy_building_operational(rules,e.entity_id);
    let recurring=if operational&&ty.produce_cash_amount>0{
        let mut q=Query::new(obs,rules,QueryBudget::new(3));
        q.capture_income(e.entity_id).value.and_then(|terms|match terms.if_operating{
            Periodic::Known{amount,period,..} if amount>0&&period>0=>Some((amount as u64,period)),
            _=>None})
    }else{None};
    model::target_value(Services{replacement:obs.cost_of(rules,ty).max(0) as u64,operational,
        worker:ty.resource_gatherer,refinery:ty.resource_destination,production:ty.factory_type().is_some(),
        construction:ty.build_const_eligible(),power:ty.power>0,recurring})
}

#[derive(Debug,Clone,Copy)]
pub(super) struct Raid<'r>{
    pub target:u64,pub actor:Option<u64>,pub stock:usize,pub stock_only:bool,
    pub product:Option<(&'r ObjectType,crate::sim::intern::InternedId)>,
    pub quote:Pressure,pub committed:bool,
}

/// Enumerate qualified exact actor alternatives and separately quote a new
/// parasite. L1 will compare these with the front; L2 is still the lease owner.
pub(super) fn pressure_options<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],free:i32,allow_purchase:bool,intercept:bool,
    protected:&BTreeSet<u64>,blocked:impl Fn(Goal)->bool)->Vec<Raid<'r>>{
    if visible.len()>MAX_CONTACTS{return Vec::new();}
    let goal_for=|target|if intercept{Goal::Intercept(target)}else{Goal::Raid(target)};
    let committed_for=|goal|brain.director.l1.council().records().find(|r|r.need.goal==goal)
        .and_then(|r|brain.director.l1.council().demand(obs.tick(),goal)
            .filter(|&d|brain.procurement.has_commitment(d,r.need.key,obs)).map(|d|(r,d)));
    let mut candidates:Vec<_>=visible.iter().copied().filter(|e|{
        !blocked(goal_for(e.entity_id))&&obs.visible_enemy_contains(e.entity_id)&&obs.is_hostile(e.entity_id)
            &&!obs.visible_enemy_invulnerable(e.entity_id)&&obs.object_type(rules,e.type_id).is_some_and(|ty|
                if intercept{ty.category==ObjectCategory::Infantry
                    &&(ty.engineer||contested_income(rules,obs,e.cell)>0)}
                else{ty.resource_gatherer&&ty.category==ObjectCategory::Vehicle&&!obs.has_parasite(e.entity_id)})
    }).collect();
    let units:Vec<_>=brain.census.units.iter().filter(|u|!protected.contains(&u.entity_id)
        &&super::regional_advantage::usable(brain,obs,u)&&(u.traits.combat||u.traits.scout
            ||obs.object_type(rules,u.type_id).is_some_and(|t|super::advantage::parasite_stock(rules,t,u.traits))))
        .take(MAX_ACTORS).collect();
    candidates.sort_by_cached_key(|e|(!committed_for(goal_for(e.entity_id)).is_some(),
        units.iter().map(|u|cell_distance(u.cell,e.cell)).min().unwrap_or(i32::MAX),e.entity_id));
    let mut rows=Vec::new();
    for e in candidates.into_iter().take(12){
        let goal=goal_for(e.entity_id);
        let commitment=committed_for(goal);
        let committed=commitment.is_some();
        let stock_only=intercept||commitment.is_some_and(|(r,_)|r.need.max_new==0);
        let val=target_value(rules,obs,e);
        let contested=if intercept{contested_income(rules,obs,e.cell)}else{0};
        let mut exact=BTreeSet::new();
        if let Some((r,d))=commitment{
            exact.extend(brain.procurement.stock_leases().filter(|l|l.demand==d&&obs.owns_object(l.actor)
                &&!obs.owned_by_hand(l.actor)).map(|l|l.actor));
            if exact.is_empty(){exact.extend(brain.procurement.pressure_arrivals(d,r.need.key,obs));}
        }
        let mut usable=0;
        for u in super::advantage::raid_witnesses_for(brain,rules,obs,e.entity_id,protected,committed.then_some(&exact)){
            // Do not replace an admitted purchase or a recovering exact
            // member with an unrelated flexible actor before handoff.
            if committed&&!exact.contains(&u.entity_id){continue;}
            let Some(ty)=obs.object_type(rules,u.type_id)else{continue;};
            let arrival=if obs.engage(rules,u.entity_id,e.entity_id)==crate::sim::control::observation::Engage::Ready{Some(0)}
                else{super::action_tools::travel_time(ty,u.cell,e.cell).map(|t|t.latest())};
            let Some(arrival)=arrival else{continue;};
            let quote=Pressure{value:val,contested,arrival,cost:0,
                actor_value:obs.cost_of(rules,ty).max(0) as u64,qualified:true};
            rows.push(Raid{target:e.entity_id,actor:Some(u.entity_id),stock:1,
                stock_only:true,product:None,quote,committed});
            usable+=1;
        }
        if usable==0&&committed{
            // Held physical or paid pipeline is not ready stock.
            rows.push(Raid{target:e.entity_id,actor:exact.iter().copied().next(),stock:0,stock_only,
                product:None,quote:Pressure{value:val,contested,arrival:0,cost:0,actor_value:0,qualified:false},committed:true});
        }
        if usable==0&&!committed&&!intercept&&allow_purchase{
            if let Some((ty,id))=super::advantage::raid_purchase_for(brain,rules,obs,free,e.entity_id){
                let arrival=obs.current_producer(rules,ty).filter(|&producer|
                    super::regional_production::ground_route(rules,obs,ty,producer,e.cell,None,visible,true))
                    .and_then(|producer|obs.observed_object_cell(producer))
                    .and_then(|at|super::action_tools::travel_time(ty,at,e.cell))
                    .and_then(|t|u64::try_from(obs.base_build_ticks(rules,ty)).ok().map(|b|
                        t.latest().saturating_add(b.max(1).saturating_mul(3)/2)))
                    .and_then(|t|super::action_tools::production_wait(rules,obs,ty).map(|wait|t.saturating_add(wait)));
                if let Some(arrival)=arrival.filter(|&t|t<=1200){
                    let cost=obs.cost_of(rules,ty).max(0) as u64;
                    let quote=Pressure{value:val,contested,arrival,cost,actor_value:cost,qualified:true};
                    rows.push(Raid{target:e.entity_id,actor:None,stock:0,stock_only:false,
                        product:Some((ty,id)),quote,committed:false});
                }
            }
        }
    }
    if !rows.is_empty(){log::info!("auto play: ap066_pressure_options {}",serde_json::json!({
        "tick":obs.tick(),"house":obs.house().index(),"intercept":intercept,
        "options":rows.iter().map(|r|serde_json::json!({"target":r.target,"actor":r.actor,"stock":r.stock,
            "utility":r.quote.utility(),"arrival":r.quote.arrival,"cost":r.quote.cost,"contested":r.quote.contested,
            "qualified":r.quote.qualified,"committed":r.committed,"score":r.quote.score()})).collect::<Vec<_>>()
    }));}
    // The old per-lane diagnostics are retained by the joint chooser.
    rows
}

/// Cheap bounded trigger for a new visible economic threat or its departure.
/// Expensive L1 selection still has its own full qualification.
pub(super) fn threat_signal(rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity])
    ->std::collections::BTreeSet<(u64,u64)>{
    if visible.len()>MAX_CONTACTS{return Default::default();}
    let mut result=std::collections::BTreeSet::new();
    for e in obs.own_entities().filter(|e|e.health>0&&obs.object_type(rules,e.type_id)
        .is_some_and(income_subject)).take(MAX_SITES){
        for threat in threats(rules,obs,e.entity_id,visible){
            result.insert((e.entity_id,threat.entity_id));
        }
    }
    result
}

/// Choose a real threat distinct from the prize. An armed fixed defender
/// is a valid obstruction, never the oil well itself or another prize.
pub(super) fn contest_defender(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    prize:u64,visible:&[EnemyEntity])->Option<EnemyEntity>{
    let at=obs.current_contact(rules,prize).filter(|c|!c.own)?.cell;
    visible.iter().copied().filter(|e|e.entity_id!=prize&&obs.intelligence_contact(rules,e.entity_id)
        &&!obs.visible_enemy_invulnerable(e.entity_id)
        &&!orders::active_capture_prize(brain,rules,obs,*e)
        &&obs.object_type(rules,e.type_id).is_some_and(|ty|{
            let (reach,control)=obs.observed_weapon_ranges(rules,e.entity_id);
            let occupied=obs.observed_occupied_reach(rules,e.entity_id);
            let r=reach.max(control.unwrap_or(0)).max(occupied.unwrap_or(0));
            r>0&&cell_distance(at,e.cell)<=r.saturating_add(5).max(12)
                &&(ty.category!=ObjectCategory::Building||obs.visible_enemy_building_operational(rules,e.entity_id)
                    ||occupied.is_some())
        })).min_by_key(|e|(cell_distance(at,e.cell),e.entity_id))
}

pub(super) fn contest_actor(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    prize:u64,defender:EnemyEntity)->bool{
    contest_actor_with_stock(brain,rules,obs,u,prize,defender,brain.procurement.stock_owner(u.entity_id).is_some())
}
pub(super) fn contest_actor_with_stock(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    prize:u64,defender:EnemyEntity,leased:bool)->bool{
    let Some(at)=obs.observed_object_cell(prize)else{return false;};
    field_available_with_stock(brain,obs,u,Goal::Contest(prize),leased)&&cell_distance(u.cell,at)<=24
        &&obs.has_zone_grid()&&obs.object_type(rules,u.type_id).is_some_and(|ty|
            super::mandates::fits(rules,ty,u.traits,Capability::Screen)
            &&orders::building_perimeter_reachable(rules,obs,ty.movement_zone,u.cell,prize))
        &&obs.can_hurt(rules,u.entity_id,defender.entity_id)
        &&super::advance::ordinary::route_ok(brain,rules,obs,u,defender)
}

/// Use the same AP043 conditional exchange as an assault, but bound the
/// diversion and do not reserve new capital just because an oil site is red.
pub(super) fn contest_stock(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,prize:u64,
    visible:&[EnemyEntity],field:&super::regional_advantage::Field)->u32{
    let Some(defender)=contest_defender(brain,rules,obs,prize,visible)else{return 0;};
    let mut units:Vec<_>=brain.census.units.iter().filter(|u|
        field_available(brain,obs,u,Goal::Contest(prize))&&cell_distance(u.cell,defender.cell)<=32)
        .take(MAX_ACTORS).collect();
    units.sort_by_key(|u|(cell_distance(u.cell,defender.cell),u.entity_id));
    let actors:Vec<_>=units.into_iter().take(12)
        .filter(|u|contest_actor(brain,rules,obs,u,prize,defender)).take(4).copied().collect();
    let q=super::regional_advantage::quote(brain,rules,obs,defender,&actors,field,|_|true);
    if q.verdict==vera20k_skylyn_core::knowledge::region::Verdict::Favorable{q.admitted as u32}else{0}
}

pub(super) fn pressure_signal(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity])
    ->std::collections::BTreeSet<u64>{
    if visible.len()>MAX_CONTACTS{return Default::default();}
    let units:Vec<_>=brain.census.units.iter().filter(|u|super::regional_advantage::usable(brain,obs,u)
        &&(u.traits.combat||u.traits.scout)).take(MAX_ACTORS).collect();
    visible.iter().filter(|e|obs.object_type(rules,e.type_id).is_some_and(|ty|
        (ty.engineer&&units.iter().any(|u|cell_distance(u.cell,e.cell)<=8))
        ||(ty.resource_gatherer&&units.iter().any(|u|cell_distance(u.cell,e.cell)<=24))
        ||(ty.category==ObjectCategory::Infantry&&units.iter().any(|u|u.traits.scout&&cell_distance(u.cell,e.cell)<=8)
            &&contested_income(rules,obs,e.cell)>0)))
        .map(|e|e.entity_id).take(128).collect()
}
