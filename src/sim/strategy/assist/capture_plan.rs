//! AP120: distinct pre-authorization engineer quotes. L1 may suggest an
//! existing actor or another stock-only capture; L2's one ledger alone
//! owns actual reservation. Authored locations are not live contacts.
use std::{cmp::Reverse,collections::{BTreeMap,BTreeSet}};
use crate::{rules::ruleset::RuleSet,sim::control::observation::{EnemyEntity,Observation}};
use vera20k_skylyn_core::{coordination::{CaptureRequest,plan_capture_stock},
    decision::{self,Asset,AssetKind,Facts,Goal,Need}};
use super::{AssistBrain,advance::cell_distance,supply};
type Cell=(u16,u16);
const SITE_LIMIT:usize=8;
const STOCK_LIMIT:usize=16;

#[derive(Debug,Default)]
pub(super) struct Plan{
    pub preferred:BTreeMap<u64,u64>,
    pub hints:BTreeMap<u64,u32>,
    pub incoming:BTreeSet<u64>,
}
/// Observed location first, historical/authored geography second. Never
/// ask for the current position/owner of a concealed actor.
pub(super) fn site_cell(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,site:u64)->Option<Cell>{
    obs.current_contact(rules,site).filter(|c|!c.own).map(|c|c.cell)
        .or_else(||brain.asset_intel.remembered(obs,site).map(|s|s.cell))
        .or_else(||brain.asset_intel.prior(obs,site).map(|s|s.cell))
}

pub(super) fn plan(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],facts:&Facts,assets:&[Asset],goals:&mut Vec<Need>,
    blocked:&BTreeSet<Goal>)->Plan{
    let mut plan=Plan::default();
    if !facts.scope.forces||facts.emergency||visible.len()>512{return plan;}
    let chosen:BTreeMap<_,_>=goals.iter().filter_map(|n|match n.goal{
        Goal::Capture(site) if !blocked.contains(&n.goal)=>Some((site,*n)),_=>None}).collect();
    let mut occupied=BTreeSet::new();
    // Do not redistribute actual paid commitments or allocated specialists.
    // A temporarily unsafe actor remains the responsibility of its exact duty.
    for (&site,need) in &chosen{
        if let Some(demand)=brain.director.l1.council().demand(obs.tick(),need.goal){
            if let Some(lease)=brain.procurement.stock_leases().find(|l|l.demand==demand
                &&obs.owns_object(l.actor)&&!obs.owned_by_hand(l.actor)
                &&obs.health(l.actor).is_some_and(|hp|hp>0)){
                plan.preferred.insert(site,lease.actor);
                occupied.insert(lease.actor);
                if brain.census.unit(lease.actor).is_some_and(|u|supply::stock_qualified(brain,rules,obs,*need,u,visible)){
                    plan.hints.insert(site,1);
                }
            }else if brain.procurement.capture_incoming(rules,obs,demand,need.key){
                plan.incoming.insert(site);
            }
        }
    }
    let mut stock:Vec<_>=brain.census.units.iter().filter(|u|u.traits.engineer&&u.controllable()
        &&u.health_permille>=400&&obs.owns_object(u.entity_id)&&!obs.owned_by_hand(u.entity_id)
        &&!occupied.contains(&u.entity_id)&&!super::ferry_work::is_ferry(
            brain.tasking.goal(u.entity_id).unwrap_or(Goal::EngineerStandby))
        &&obs.inside_transport(u.entity_id).is_none()
        &&!brain.census.factory_handoffs.contains_key(&u.entity_id)).collect();
    stock.sort_by_key(|u|u.entity_id);
    stock.truncate(STOCK_LIMIT);

    let mut sites:Vec<_>=assets.iter().copied().filter(|a|!blocked.contains(&Goal::Capture(a.target))
        &&!plan.preferred.contains_key(&a.target)&&!plan.incoming.contains(&a.target)
        &&!obs.owns_object(a.target)&&(a.entry_candidate&&a.risk_known_acceptable||a.remembered))
        .filter_map(|a|a.rank(facts.recovery).or_else(||
            (a.kind==AssetKind::Income&&!facts.recovery).then_some((2,3,0,Reverse(a.distance),Reverse(a.target))))
            .map(|rank|(rank,a))).collect();
    sites.sort_by_key(|(rank,a)|(!chosen.contains_key(&a.target),Reverse(*rank)));
    // Keep existing selected projects ahead; allow unused stock to service
    // other eligible technology sites beyond the paid-project limit.
    let mut requests=Vec::new();
    for (_,asset) in sites.into_iter().take(SITE_LIMIT){
        let site=asset.target;
        let Some(at)=site_cell(brain,rules,obs,site)else{continue;};
        let need=chosen.get(&site).copied().unwrap_or_else(||decision::capture_stock_need(site));
        let candidates=stock.iter().filter_map(|u|{
            let actor=u.entity_id;
            if brain.tasking.goal(actor).is_some_and(|old|old!=need.goal&&old!=Goal::EngineerStandby
                &&brain.director.l1.council().demand(obs.tick(),old).is_some()){return None;}
            if !supply::stock_qualified(brain,rules,obs,need,u,visible){return None;}
            let ty=obs.object_type(rules,u.type_id)?;
            // Include the actual actor's speed, and only its known objective.
            // The route gate above checks legal native geometry independently.
            let eta=super::action_tools::travel_time(ty,u.cell,at)
                .map(|r|r.latest()).unwrap_or_else(||(cell_distance(u.cell,at).max(0) as u64).saturating_mul(20));
            let switch=if brain.tasking.goal(actor)==Some(Goal::EngineerStandby){90}else{0};
            let purpose=if brain.procurement.capture_origin(actor)==Some(site){60}else{0};
            Some((actor,eta.saturating_add(switch).saturating_sub(purpose)))
        }).collect::<Vec<_>>();
        if !candidates.is_empty(){requests.push(CaptureRequest{site,candidates});}
    }
    for (site,actor) in plan_capture_stock(&requests){
        if !chosen.contains_key(&site){
            if goals.iter().filter(|n|matches!(n.goal,Goal::Capture(_))).count()>=SITE_LIMIT{continue;}
            goals.push(decision::capture_stock_need(site));
        }
        plan.preferred.insert(site,actor);plan.hints.insert(site,1);
    }
    // Only missing income projects may gain a new one-unit quote because
    // a globally counted engineer actually belongs to another site. No
    // speculative purchase for remembered, unsafe or stock-only tech sites.
    let mut paid_projects=goals.iter().filter(|n|matches!(n.goal,Goal::Capture(site)
        if n.max_new>0&&!plan.preferred.contains_key(&site))).count();
    for need in goals.iter_mut(){
        let Goal::Capture(site)=need.goal else{continue;};
        if need.max_new==0&&!plan.preferred.contains_key(&site)&&!plan.incoming.contains(&site)
            &&paid_projects<4&&facts.scope.production&&!facts.field_only&&!facts.recovery
            &&assets.iter().any(|a|a.target==site&&a.kind==AssetKind::Income&&!a.remembered
                &&a.entry_candidate&&a.risk_known_acceptable&&a.rank(false).is_some()){
            need.max_new=1;paid_projects+=1;
        }
    }
    goals.retain(|n|!matches!(n.goal,Goal::Capture(site)
        if assets.iter().any(|a|a.target==site&&a.kind==AssetKind::ReserveService)
            &&!plan.preferred.contains_key(&site)&&!plan.incoming.contains(&site)));
    for n in goals.iter_mut(){
        if matches!(n.goal,Goal::Capture(site) if assets.iter().any(|a|a.target==site&&a.kind==AssetKind::ReserveService)){
            n.max_new=0;
        }
    }
    // No competing exact scout objective when a real engineer is already
    // assigned/prospectively matched. The general Survey duty remains.
    goals.retain(|n|!matches!(n.goal,Goal::SurveyAsset(site) if plan.preferred.contains_key(&site)));
    plan
}
