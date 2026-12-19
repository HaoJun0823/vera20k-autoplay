//! L0 opportunity projection and L2 adapter for the first-income chain.
//! No second wallet/production queue or hidden capture. Actual purchases go
//! through the existing composition owner. Public map priors only permit a
//! survey engineer; the existing capture controller must reveal the prize.
use crate::rules::{object_type::{ObjectCategory,ObjectType},prerequisite::PrerequisiteGroup as Group,ruleset::RuleSet};
use crate::sim::{control::{brain::Outbox,intent::Intent,observation::{EnemyEntity,Observation}},intern::InternedId,
    production::{CanBuild,ProductionCategory}};
use vera20k_skylyn_core::opportunity::{self as policy,OpeningEvidence};
use super::{AssistBrain,advance::cell_distance,asset_ops,build,census,orders,plan::{self,Budget}};

#[derive(Clone,Copy)]
pub(super) struct Interest<'r>{
    pub engineer:&'r ObjectType,
    pub type_id:InternedId,
    pub evidence:OpeningEvidence,
    pub target:Option<EnemyEntity>,
}

pub(super) fn eligible(brain:&AssistBrain,obs:&Observation<'_>)->bool{
    super::opportunity_enabled()&&obs.production_enabled()&&obs.forces_enabled()
        &&brain.director.establishing_income()&&brain.census.yards>0
        &&brain.census.refineries==0&&brain.census.harvesters==0
        &&!brain.census.alternate_income&&!obs.power_blackout_active()
        &&!brain.board.core_at_risk()
}

/// For prospective facility selection, house ownership and tech exclusions
/// are only potential capabilities. For an actual unit purchase, native
/// producer and CanBuild must already exist. The route is re-evaluated from
/// that actual producer before committing anything.
pub(super) fn interest<'r>(brain:&AssistBrain,rules:&'r RuleSet,obs:&Observation<'_>,
    require_producer:bool)->Option<Interest<'r>> {
    if !eligible(brain,obs)||!obs.has_zone_grid(){return None;}
    let home=brain.census.rally.or_else(||brain.census.base_cell.and_then(|cell|
        census::rally_near(obs,cell,&brain.census.home_cells)))?;
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let mut engineers:Vec<_>=build::all_class_types(rules,obs,ObjectCategory::Infantry)
        .filter(|(ty,_)|ty.engineer&&obs.cost_of(rules,ty)>0
            &&(if require_producer {obs.can_build(rules,ty,true)==CanBuild::Yes&&obs.has_producer(rules,ty)}
            else {build::house_owns(rules,obs,ty)&&!build::explicit_tech_exclusion(obs.tech_level(),obs.object_tech_level(ty))}))
        .collect();
    engineers.sort_unstable_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id));
    let mut best=None;
    for (engineer,type_id) in engineers.into_iter().take(4){
        let from=if require_producer {
            let Some(from)=obs.current_producer(rules,engineer).and_then(|id|obs.observed_object_cell(id))
                .and_then(|at|census::rally_near(obs,at,&brain.census.home_cells))else{continue;};
            from
        }else{home};
        let mut sites:Vec<_>=obs.capturable_buildings(rules).filter(|site|
            obs.is_cell_visible(site.cell.0,site.cell.1)&&!obs.is_hostile(site.entity_id)
            &&obs.visible_passive_structure(site.entity_id)
            &&cell_distance(from,site.cell)<=40
            &&obs.object_type(rules,site.type_id).is_some_and(|ty|
                ty.capturable&&orders::strategic_public_asset(ty)&&!ty.can_be_occupied)
            &&brain.tracked.capture_purchase_due(obs.tick(),site.entity_id)
            &&brain.asset_ops.purchase_ready(site.entity_id)
            &&brain.tracked.tasks.pending_at(super::tasks::JobKind::Engineer,site.entity_id)==0
            &&brain.tracked.pending_captures(obs.tick(),site.entity_id).next().is_none()
            ).collect();
        sites.sort_unstable_by_key(|site|(
            std::cmp::Reverse(asset_ops::capture_priority(rules,obs,site,from,true)),site.entity_id));
        for site in sites.into_iter().take(8) {
            if !asset_ops::capture_opportunity(brain,rules,obs,&site,&visible)
                ||!brain.safety.specialist_route(false,from,site.cell)
                ||!super::site_risk::prospective_ground_leg(rules,obs,engineer,&visible,from,site.cell)
                ||!(if require_producer {orders::engineer_recruitment_route(rules,obs,engineer,&site,&visible)}
                    else{orders::building_perimeter_reachable(rules,obs,engineer.movement_zone,from,site.entity_id)})
            {continue;}
            let income=obs.object_type(rules,site.type_id).is_some_and(|ty|ty.produce_cash_amount>0
                ||(super::commitment_enabled()&&ty.produce_cash_startup>0));
            let evidence=if income{OpeningEvidence::VisibleIncome}else{OpeningEvidence::VisibleUtility};
            let rank=(if income{0}else{1},
                if super::commitment_enabled(){asset_ops::capture_priority(rules,obs,&site,from,true).saturating_neg()}
                else{cell_distance(from,site.cell)},obs.cost_of(rules,engineer),site.entity_id,type_id);
            if best.as_ref().is_none_or(|(old,_)|rank<*old){
                best=Some((rank,Interest{engineer,type_id,evidence,target:Some(site)}));
            }
        }
        // No live owner or HP query on a prior; never reserve a hidden target.
        if let Some((site,post))=asset_ops::initial_public_post(rules,obs,from,engineer.movement_zone,40,
            |_,post|brain.safety.specialist_route(false,from,post)
                &&super::site_risk::prospective_ground_leg(rules,obs,engineer,&visible,from,post)){
            let rank=(2,cell_distance(from,post),obs.cost_of(rules,engineer),site.entity_id,type_id);
            if best.as_ref().is_none_or(|(old,_)|rank<*old){
                best=Some((rank,Interest{engineer,type_id,evidence:OpeningEvidence::PublicSurvey,target:None}));
            }
        }
    }
    best.map(|(_,interest)|interest)
}

/// First refinery quote from a real native option or an already committed
/// facility. No imaginary deposit from the prospective capture.
fn refinery_quote(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&Outbox)
    ->Option<(i32,i32,bool)> {
    let pending=|id|obs.object_type(rules,id).is_some_and(|ty|ty.resource_destination);
    let planned=out.intents.iter().find_map(|i|match i{
        Intent::QueueProduction{type_id}|Intent::PlaceBuilding{type_id,..} if pending(*type_id)=>Some(*type_id),
        _=>None,
    });
    let line=brain.census.line(ProductionCategory::Building);
    let committed_id=planned.or_else(||line.product.filter(|id|pending(*id)))
        .or_else(||line.ready.filter(|id|pending(*id)));
    let (ty,committed)=if let Some(id)=committed_id {(obs.object_type(rules,id)?,true)}
        else{(build::available_core(rules,obs,&rules.build_refinery_types,Group::Proc,&|ty,id|
            build::available_structure(brain,rules,obs,ty,id))?.0,false)};
    // Native planned drain sees an existing queue, but not the same-frame
    // proposal; include that draw if it has not been observed yet.
    let draw=if committed&&planned.is_none(){0}else{ty.power.min(0)};
    let power=if plan::power_deficit(rules,obs,&brain.census,draw)>0{
        let (plant,_)=build::available_core(rules,obs,&rules.build_power_types,Group::Power,&|_,_|true)?;
        obs.cost_of(rules,plant)
    }else{0};
    Some((obs.cost_of(rules,ty),power,committed))
}

/// Used exclusively inside the first-refinery hold. The caller has already
/// deducted real building debt/yard reserves; return the actual budget with
/// only this proposal charged, and preserve the original all-surplus hold
/// for every other mobile purchase. One field/paid engineer at a time.
pub(super) fn purchase(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    budget:&mut Budget,out:&mut Outbox) {
    if !eligible(brain,obs)||obs.tick()%15!=0||obs.power_balance()<0
        ||brain.census.line(ProductionCategory::Infantry).busy()
        ||plan::line_proposed(rules,obs,out,ProductionCategory::Infantry){return;}
    let Some((refinery,power,committed))=refinery_quote(brain,rules,obs,out) else{return;};
    let Some(allowance)=policy::opening_detail_allowance(budget.free,refinery,power,committed) else{return;};
    let stock=brain.census.units.iter().any(|u|u.traits.engineer&&!u.hand);
    let stock_price=brain.census.units.iter().filter(|u|u.traits.engineer&&!u.hand)
        .filter_map(|u|obs.object_type(rules,u.type_id))
        .map(|ty|obs.cost_of(rules,ty)).filter(|price|*price>0).min();
    // A paid first engineer can be covered by one inexpensive ground
    // infantry. No speculative mass infantry while the refinery is pending.
    if stock && !brain.census.units.iter().any(|u|u.traits.combat&&!u.hand) {
        let guard=build::class_types(rules,obs,ObjectCategory::Infantry).filter(|(ty,_)|{
            let traits=census::Traits::of(rules,ty);
            traits.combat&&traits.armed&&!traits.irreplaceable&&!traits.suicide&&!traits.captures
                &&!traits.aircraft&&obs.can_build(rules,ty,true)==CanBuild::Yes
                &&obs.has_producer(rules,ty)&&obs.cost_of(rules,ty)>0
                &&stock_price.is_some_and(|price|allowance>=obs.cost_of(rules,ty).saturating_add(price))
        }).min_by_key(|(ty,id)|(obs.cost_of(rules,ty),*id));
        if super::composition::queue_unit(rules,obs,budget,out,guard){
            log::info!("auto play: skylyn_opening_screen_proposed tick={} type={} free={} allowance={}",
                obs.tick(),guard.map_or("?",|(ty,_)|ty.id.as_str()),budget.free,allowance);
            return;
        }
    }
    let Some(interest)=interest(brain,rules,obs,true) else{return;};
    let price=obs.cost_of(rules,interest.engineer);
    if stock||!brain.engineers.may_buy(obs.tick())||price<=0||allowance<price.saturating_mul(2){
        if obs.tick()%300==0{
            log::info!("auto play: skylyn_opening_detail_wait tick={} evidence={:?} stock={} free={} allowance={} quote={} refinery={} power={} committed={}",
                obs.tick(),interest.evidence,stock,budget.free,allowance,price,refinery,power,committed);
        }
        return;
    }
    if super::composition::queue_unit(rules,obs,budget,out,Some((interest.engineer,interest.type_id))){
        let proposal=brain.engineers.propose(interest.type_id,obs.tick());
        if let Some(site)=interest.target.filter(|_|proposal){
            // Exact current producer route was just validated; use the
            // existing purchase reservation and native task/capture owners.
            brain.tracked.begin_capture_proposal();
            let distance=brain.census.rally.map_or(40,|at|cell_distance(at,site.cell)).max(0) as u64;
            brain.tracked.reserve_capture_purchase(obs.tick(),site.entity_id,900u64.saturating_add(distance.saturating_mul(12)));
        }
        log::info!("auto play: skylyn_opening_detail_proposed tick={} type={} evidence={:?} target={:?} quote={} free={} allowance={}",
            obs.tick(),interest.engineer.id,interest.evidence,interest.target.map(|s|s.entity_id),price,budget.free,allowance);
    }
}
