//! AP044 native L0 adapter. Economic subjects are actual owned property or
//! currently observed rival units. Conditional proxies never enter the wallet.
//! L1 chooses the obligation; L2 reserves actual stock; L3 verifies each leg.
use std::collections::{BTreeMap,BTreeSet};
use crate::{rules::{object_type::{ObjectCategory,ObjectType},ruleset::RuleSet},
    sim::control::observation::{EnemyEntity,Observation}};
use vera20k_skylyn_core::{decision::{Capability,Goal},
    knowledge::leverage::{self,Pressure,Protection}};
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
    if !super::regional_advantage::usable(brain,obs,u)||!obs.owns_object(u.entity_id)
        ||brain.joint_ops.reserves(u.entity_id)||brain.tracked.tasks.get(u.entity_id).is_some(){return false;}
    let assigned=brain.tasking.goal(u.entity_id);
    if assigned==Some(goal){return true;}
    if obs.attack_target(u.entity_id).is_some(){return false;}
    match assigned{
        Some(Goal::MobileStandby|Goal::Reserve|Goal::Muster|Goal::Rebuild|Goal::ProtectIncome(_)|Goal::SupportFront(_))=>true,
        None=>!brain.census.exclusive.contains(&u.entity_id)&&brain.procurement.stock_lease(u.entity_id).is_none(),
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
    id:u64,opponents:&[EnemyEntity],visible:&[EnemyEntity])->bool{
    let Some(at)=own_subject(rules,obs,id)else{return false;};
    if !field_available(brain,obs,u,Goal::ProtectIncome(id))||!obs.object_type(rules,u.type_id).is_some_and(|ty|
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

#[derive(Debug,Clone,Copy)]
pub(super) struct Raid<'r>{
    pub target:u64,pub stock:usize,pub stock_only:bool,
    pub product:Option<(&'r ObjectType,crate::sim::intern::InternedId)>,
}

/// Select actual qualified raiders first; an economy-funded new parasite
/// remains optional, with its own legal and safe producer-to-target witness.
pub(super) fn pressure<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],free:i32,allow_purchase:bool,intercept:bool,
    blocked:impl Fn(Goal)->bool)->Option<Raid<'r>>{
    if visible.len()>MAX_CONTACTS{return None;}
    let mut candidates:Vec<_>=visible.iter().copied().filter(|e|{
        let goal=if intercept{Goal::Intercept(e.entity_id)}else{Goal::Raid(e.entity_id)};
        !blocked(goal)&&obs.visible_enemy_contains(e.entity_id)&&obs.is_hostile(e.entity_id)
            &&!obs.visible_enemy_invulnerable(e.entity_id)&&obs.object_type(rules,e.type_id).is_some_and(|ty|
                if intercept{ty.category==ObjectCategory::Infantry
                    &&(ty.engineer||contested_income(rules,obs,e.cell)>0)}
                else{ty.resource_gatherer&&ty.category==ObjectCategory::Vehicle&&!obs.has_parasite(e.entity_id)})
    }).collect();
    // Sort by actual nearby flexible assets, not distance from our yard.
    // Limit cost of actor/route qualification in large team battles.
    let units:Vec<_>=brain.census.units.iter().filter(|u|super::regional_advantage::usable(brain,obs,u)
        &&(u.traits.combat||u.traits.scout)).take(MAX_ACTORS).collect();
    let distance=|e:&EnemyEntity|units.iter().map(|u|cell_distance(u.cell,e.cell)).min().unwrap_or(i32::MAX);
    candidates.sort_by_key(|e|{
        let goal=if intercept{Goal::Intercept(e.entity_id)}else{Goal::Raid(e.entity_id)};
        let live=brain.director.l1.council().records().any(|r|r.need.goal==goal
            &&brain.director.l1.council().demand(obs.tick(),goal).is_some_and(|d|
                brain.procurement.has_commitment(d,r.need.key,obs)));
        (!live,distance(e),e.entity_id)
    });
    let mut rows=Vec::new();
    let mut offers=Vec::new();
    for e in candidates.into_iter().take(12){
        let goal=if intercept{Goal::Intercept(e.entity_id)}else{Goal::Raid(e.entity_id)};
        let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
        let d=super::advantage::raid_witness_for(brain,rules,obs,e.entity_id);
        let stock=usize::from(d.is_some());
        let committed_record=brain.director.l1.council().records().find(|r|r.need.goal==goal)
            .filter(|r|brain.director.l1.council().demand(obs.tick(),goal).is_some_and(|d|
                brain.procurement.has_commitment(d,r.need.key,obs)));
        let committed=committed_record.is_some();
        let product=if stock==0&&!intercept&&allow_purchase&&!committed{
            super::advantage::raid_purchase_for(brain,rules,obs,free,e.entity_id).filter(|(ty,_)|
                obs.current_producer(rules,ty).is_some_and(|producer|
                    super::regional_production::ground_route(rules,obs,ty,producer,e.cell,None,visible,true)))
        }else{None};
        let actual_distance=d.or_else(||product.and_then(|(ty,_)|obs.current_producer(rules,ty)
            .and_then(|id|obs.observed_object_cell(id)).map(|p|cell_distance(p,e.cell).max(0) as u32)));
        let p=Pressure{target:e.entity_id,value:obs.cost_of(rules,ty).max(1) as u64,
            contested_receipts:if intercept{contested_income(rules,obs,e.cell)}else{0},
            distance:actual_distance.unwrap_or(u32::MAX),
            cost:product.map_or(0,|(ty,_)|obs.cost_of(rules,ty).max(0) as u64),
            committed,qualified:actual_distance.is_some()&&(stock>0||product.is_some())};
        let stock_only=intercept||committed_record.map_or(stock>0,|r|r.need.max_new==0);
        offers.push(p);rows.push(Raid{target:e.entity_id,stock,stock_only,product});
    }
    // A live compatible committed appointment survives cheaper alternatives.
    let selected=offers.iter().filter(|p|p.committed).max_by_key(|p|(p.score(),std::cmp::Reverse(p.target)))
        .copied().or_else(||leverage::pressure(&offers));
    if !offers.is_empty(){log::info!("auto play: ap044_pressure_review {}",serde_json::json!({
        "tick":obs.tick(),"house":obs.house().index(),"intercept":intercept,"selected":selected.map(|p|p.target),
        "options":offers.iter().map(|p|serde_json::json!({"target":p.target,"value":p.value,
            "contested":p.contested_receipts,"distance":p.distance,"cost":p.cost,"qualified":p.qualified,
            "committed":p.committed,"score":p.score()})).collect::<Vec<_>>()
    }));}
    let selected=selected?;
    rows.into_iter().find(|r|r.target==selected.target)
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
    let Some(at)=obs.observed_object_cell(prize)else{return false;};
    field_available(brain,obs,u,Goal::Contest(prize))&&cell_distance(u.cell,at)<=24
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
