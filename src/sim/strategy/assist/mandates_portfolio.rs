//! AP036-038 native adapter. Build a finite set of quoted acquisition
//! sequences and preserve exact paid/leased obligations. Only the portable
//! selector's chosen first action may authorize a fresh purchase.
use super::*;
use vera20k_skylyn_core::{knowledge::portfolio::{self,Candidate,Intent,Project,Situation}};
use crate::sim::production::category_for_object;
type CandidateRow=Candidate<Choice,Goal,ProductionCategory>;

/// Host ids bind the portable sequence to an exact L1 revision and step.
type Choice=(Goal,Provider);
pub(super) type Plan=portfolio::Sequence<Choice,DemandRef>;
type ChainRow=(Goal,Provider,Goal,Product<Provider>,u64,u64);

pub(super) fn worker_follows(rules:&RuleSet,obs:&Observation<'_>,catalog:&[Catalog<'_>],bay:&Catalog<'_>)
    -> Option<(u64,u64)>{
    // FreeUnit/Enslaves is a rule declaration; verify that it supplies a
    // worker, not just a free scout or infantry in an arbitrary mod.
    // FreeUnit is spawned by the native construction path, not purchased
    // through the player's build catalog. Do not require that the free
    // worker itself is buildable or belongs to the owner's purchase roster.
    let free_worker=bay.ty.free_unit.as_deref().and_then(|name|rules.object(name))
        .is_some_and(|ty|ty.resource_gatherer);
    let enslaved=bay.ty.slaves_number>0&&bay.ty.enslaves.as_deref()
        .and_then(|name|rules.object(name)).is_some_and(|ty|ty.slaved||ty.resource_gatherer);
    if bay.ty.produce_cash_amount>0||free_worker||enslaved{return Some((0,0));}
    let mut q=Query::new(obs,rules,QueryBudget::new(100));
    let mut workers:Vec<_>=catalog.iter().filter(|r|r.traits.harvester).collect();
    workers.sort_by_key(|r|(r.price,r.key));
    workers.into_iter().take(8).find_map(|r|{
        let report=q.prerequisites_for(r.key).value?;
        let ready=report.build.eligibility==CanBuild::Yes&&report.build.producer.is_some();
        // Native production after placing the refinery is not guaranteed;
        // accept an explicitly explained single missing bay dependency only.
        let after_bay=report.negatives.iter().all(|c|c.observed==Condition::Missing)
            &&report.ordinary.branches.iter().any(|branch|branch.clauses.iter().all(|c|
                c.observed==Condition::Met||c.observed==Condition::Missing&&c.providers.contains(&bay.key)));
        (ready||after_bay&&report.ordinary.condition()==Condition::Missing)
            .then_some((r.price,report.base_build_ticks?))
    })
}

fn project(rules:&RuleSet,obs:&Observation<'_>,facts:&Facts,assets:&[Asset],catalog:&[Catalog<'_>],
    first:Choice,first_price:u64,root:Goal,product:Product<Provider>,mut cost:u64,mut ticks:u64)
    ->Option<Project<Choice>>{
    let row=catalog.iter().find(|r|r.key==product.key)?;
    let mut renewable=false;
    let mut conditional=false;
    let mut net=None;
    let (intent,utility)=match root{
        Goal::Foundation(C::Refinery)=>{
            if facts.active_miners==0||facts.expansion_bay{
                let (price,time)=worker_follows(rules,obs,catalog,row)?;
                cost=cost.saturating_add(price);ticks=ticks.saturating_add(time);
            }
            renewable=true;
            // Native collection is conditional on usable ore/route. This is
            // not a synthetic cash forecast; avoid valuing an extra bay as a
            // first revenue channel.
            (if facts.refineries==0||facts.active_miners==0{Intent::RestoreIncome}else{Intent::ExpandIncome},
                if facts.refineries==0{1500}else if facts.expansion_bay{1600}else if facts.refinery_pressure{750}else{400})
        }
        Goal::Foundation(C::Harvester)=>{
            if facts.refineries==0{return None;}
            renewable=true;
            (if facts.active_miners==0{Intent::RestoreIncome}else{Intent::ExpandIncome},
                if facts.active_miners==0{1300}else if facts.expansion_worker{1500}else if facts.income_strained{900}else{350})
        }
        Goal::Capture(id)=>{
            let asset=assets.iter().find(|a|a.target==id&&!a.remembered&&a.entry_candidate&&a.risk_known_acceptable&&a.kind!=AssetKind::ReserveService)?;
            let mut query=Query::new(obs,rules,QueryBudget::new(24));
            let terms=if asset.authored{query.authored_capture_income(id)}else{query.capture_income(id)}.value?;
            renewable=matches!(terms.base_terms.periodic,Periodic::Known{amount,..} if amount>0)
                ||matches!(terms.if_operating,Periodic::Known{amount,..} if amount>0);
            conditional=true;
            net=asset.own_net.map(|m|m.low().saturating_sub(i64::try_from(cost.saturating_sub(product.price)).unwrap_or(i64::MAX)));
            ticks=ticks.saturating_add(u64::from(asset.distance).saturating_mul(20)).saturating_add(90);
            (if asset.kind==AssetKind::Income||asset.kind==AssetKind::Recovery{Intent::CaptureIncome}else{Intent::Service},
                match asset.kind{
                    // A neutral startup receipt is a one-time time-sensitive
                    // opportunity. Do not book possible enemy denial as cash.
                    AssetKind::Income=>900+if terms.passive{
                        terms.base_terms.startup.unwrap_or(0).max(0) as u64
                    }else{0},
                    AssetKind::Recovery=>1300,AssetKind::ImmediateCapability=>650,AssetKind::NeededService=>150,AssetKind::ReserveService=>0})
        }
        Goal::Foundation(C::PowerPlant) if facts.power_short=>(Intent::Protect,800),
        Goal::Foundation(C::YardMaker)=>(Intent::Protect,1200),
        Goal::Foundation(C::InfantryFactory)=>{
            let useful=facts.survey_needed&&facts.existing_scouts==0||assets.iter().any(|a|a.entry_candidate&&a.risk_known_acceptable);
            (Intent::EnableProduction,if useful{800}else{400})
        }
        Goal::Foundation(C::VehicleFactory)=>(Intent::EnableProduction,if facts.offensive_target.is_some()||facts.breach_target.is_some(){1000}else{650}),
        // Explicitly modeled AP082 follow-up technology: the first quote
        // is the building, product is the conditional improved field unit.
        Goal::Infrastructure{capability:C::LineCombat,..}=>{
            conditional=true;
            (Intent::EnableProduction,1400u64.saturating_add(product.suitability.saturating_mul(3)).min(4000))
        },
        goal if super::super::branch_defense::goal_target(goal).is_some()=>{
            (Intent::Protect,product.suitability.min(1800))
        },
        // Preventative investment remains discretionary for the real
        // income replacement contingency. Actual core defense is Protect.
        Goal::Defense|Goal::AirDefense if facts.forecast_only(root)=>
            (Intent::Force,if root==Goal::AirDefense&&facts.forecast_air>=2{1700}else{850}),
        Goal::Defense|Goal::AirDefense=>(Intent::Protect,if facts.emergency{2500}else{950}),
        Goal::Survey|Goal::SurveyAsset(_)=>{
            if matches!(root,Goal::Survey)&&facts.existing_scouts>=facts.mobile_control.max(u32::from(facts.survey_needed))
                ||matches!(root,Goal::SurveyAsset(_))&&facts.existing_scouts>0{return None;}
            (Intent::Information,if matches!(root,Goal::SurveyAsset(_)){1800}else if facts.survey_needed{1800/u64::from(facts.observed_opponents.max(1).min(4))}else{250})
        }
        Goal::Contest(_)|Goal::Raid(_)|Goal::Intercept(_)=>(Intent::Force,900),
        Goal::Breach(_)|Goal::Attack(_)|Goal::ScreenBreach(_)=>(Intent::Force,950),
        Goal::SupportFront(_)=>(Intent::Protect,500),
        Goal::Garrison(site)=>{
            let at=obs.observed_object_cell(site)?;
            let producer=obs.current_producer(rules,row.ty)?;
            let from=obs.observed_object_cell(producer)?;
            let travel=super::super::action_tools::travel_time(row.ty,from,at)?.latest();
            ticks=ticks.saturating_add(travel);
            conditional=true;
            // Territorial protection is conditional utility, not cash income.
            // Treat as discretionary so the existing income contingency stays.
            (Intent::Force,650u64.saturating_add(product.suitability.min(1600)))
        }
        Goal::Muster|Goal::Rebuild=>(Intent::Force,if facts.rebuild_force{850}else if facts.offensive_target.is_some()||facts.raid_target.is_some()||facts.breach_target.is_some(){900}else{500}),
        Goal::Expansion=>{
            let (follow_cost,follow_ticks,ordinary,free)=facts.expansion_followup?;
            cost=cost.checked_add(follow_cost)?;
            ticks=ticks.checked_add(follow_ticks)?;
            if !vera20k_skylyn_core::knowledge::economic_advantage::expansion_time_affordable(free,cost,ticks,ordinary){return None;}
            conditional=true;renewable=true;
            (Intent::ExpandIncome,2400)
        },
        Goal::Reserve=>(Intent::Force,250),
        _=>(Intent::Service,200),
    };
    let time=TickRange::new(ticks.max(1),ticks.max(1).saturating_mul(3)/2+1)?;
    Some(Project{first,first_cost:first_price,total_cost:cost,time,intent,utility,
        net_receipts:net,renewable,conditional})
}

/// Conditional replacement capital for a currently threatened last ore
/// link. Only a currently quoteable product supplies a price. This is a
/// reserve for reviewing discretionary projects, not a purchase order.
fn income_contingency(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,facts:&Facts,
    catalog:&[Catalog<'_>],working_income:bool)->(bool,bool,Option<u64>){
    if !working_income||facts.emergency||facts.alternate_income{return (false,false,None);}
    let mut worker=false;let mut bay=false;
    for &(site,threat) in &brain.director.l1.income_threats{
        if !obs.owns_object(site)||!obs.visible_enemy_contains(threat)||!obs.is_hostile(threat){continue;}
        let Some(ty)=obs.entity_type(rules,site)else{continue;};
        worker|=facts.active_miners<=1&&ty.resource_gatherer;
        bay|=facts.refineries<=1&&ty.resource_destination;
    }
    if !worker&&!bay{return (false,false,None);}
    let ready=|r:&&Catalog<'_>|obs.can_build(rules,r.ty,true)==CanBuild::Yes
        &&obs.current_producer(rules,r.ty).is_some();
    let worker_price=||catalog.iter().filter(|r|r.traits.harvester).filter(ready).map(|r|r.price).min();
    let hold=if bay{
        catalog.iter().filter(|r|r.traits.refinery).filter(ready).filter_map(|r|{
            if worker{
                let (cost,_)=worker_follows(rules,obs,catalog,r)?;
                Some(r.price.saturating_add(cost))
            }else{Some(r.price)}
        }).min()
    }else{worker_price()};
    (worker,bay,hold)
}

pub(super) fn apply_portfolio(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,facts:&Facts,
    assets:&[Asset],signals:Signals,catalog:&[Catalog<'_>],funds:u64,chains:&[ChainRow],
    proposals:&mut Vec<Proposal<Provider>>){
    let now=obs.tick();
    let measured=signals.income_per_minute.is_some_and(|v|v>0);
    let working_income=initiative_adapter::cash_backed_income(brain,rules,obs,signals);
    // Advance prior projects only on exact L2 receipts. The root must still
    // be demanded, and a delivered step is re-quoted, not charged twice.
    let mut plans=std::mem::take(&mut brain.director.l1.plans);
    let mut tail_hold=0u64;
    let mut in_flight_roots=BTreeSet::new();
    let mut recovery_in_flight=false;
    plans.retain(|root,plan|{
        let root_needed=proposals.iter().any(|p|p.need.goal==*root
            &&p.stock_hint<p.need.threshold&&p.need.max_new>0);
        let (flight,delivered)=plan.demand.map_or((false,false),|d|
            brain.procurement.purchase_progress(d,plan.first.1,plan.since,obs));
        let review=plan.observe(now,root_needed,portfolio::ReceiptProgress{in_flight:flight,delivered},180);
        tail_hold=tail_hold.saturating_add(review.hold);
        if review.in_flight{in_flight_roots.insert(*root);}
        recovery_in_flight|=review.recovery;
        review.keep
    });
    // A completed refinery with a witnessed first native mining trip is
    // beyond the construction phase but not yet measured income. Protect
    // replacement capital; allow other explicit L1 projects from surplus
    // cash without treating an anticipated ore receipt as money.
    let managed_progress=super::super::advantage::managed_startup_progress(brain,rules,obs);
    let truck_progress=brain.mining.startup_progress(now)&&!super::super::advantage::mining_stalled(brain);
    let startup_hold=if !working_income&&!facts.emergency&&!facts.recovery
        &&facts.refineries>0&&facts.active_miners>0&&(truck_progress||managed_progress){
        catalog.iter().filter(|r|r.traits.refinery
            // For a managed startup the protected replacement has to be
            // an actual rule-backed, currently buildable managed refinery.
            &&(truck_progress||r.ty.enslaves.is_some()&&native_ready(rules,obs,r.key,1).is_some()))
            .filter_map(|r|
            worker_follows(rules,obs,catalog,r).map(|(worker,_)|r.price.saturating_add(worker)))
            .filter(|&cost|cost>0).min().and_then(|cost|
                vera20k_skylyn_core::knowledge::continuity::startup_hold(true,true,false,funds,cost))
    }else{None};
    if let Some(hold)=startup_hold{
        tail_hold=tail_hold.max(hold);
        recovery_in_flight=true;
        log::info!("auto play: ap052_income_startup tick={now} hold={hold} free={funds} managed={managed_progress}");
    }
    let mut projects:Vec<CandidateRow>=Vec::new();
    let mut tails=Vec::new();
    let mut full_costs=Vec::new();
    let mut phased=Vec::new();
    let mut incremental_released=BTreeSet::new();
    for p in proposals.iter(){
        if !facts.scope.production||p.need.max_new==0||p.stock_hint>=p.need.threshold{continue;}
        // A different candidate on an occupied infantry line must not
        // suppress a viable vehicle/structure alternative. Exact per-line
        // ownership and one-root batch admission remain below.
        let mut line_quotes:BTreeMap<ProductionCategory,usize>=BTreeMap::new();
        let multi_line=matches!(p.need.goal,Goal::Muster|Goal::Reserve|Goal::Rebuild|Goal::Defense|Goal::AirDefense);
        for product in p.products.iter().filter(|c|c.readiness==Readiness::Ready)
            .take(if multi_line{MAX_PRODUCTS}else{4}){
            if obs.in_production(rules,product.key.type_id){continue;}
            let Some(ty)=super::super::supply::exact_type(rules,obs,product.key)else{
                bootstrap_trace(obs,p.need,Some(product.key),"Portfolio","ExactTypeUnavailable");continue;
            };
            let line=category_for_object(ty);
            let blocked=if !brain.procurement.retry_allowed(now,p.need.key,product.key){
                Some("NativeRefusalBackoff")
            }else if !super::super::procurement::line_available(&brain.procurement,obs,line){
                Some("LineUnavailable")
            }else if obs.intent_on_cooldown(&crate::sim::control::intent::Intent::QueueProduction{type_id:product.key.type_id}){
                Some("IntentCooldown")
            }else if !super::super::composition::air_stock_allows(rules,obs,ty){
                Some("AirStockLimit")
            }else if ty.category==ObjectCategory::Building&&!build::available_structure(brain,rules,obs,ty,product.key.type_id){
                Some("StructureUnavailable")
            }else{None};
            if let Some(reason)=blocked{
                bootstrap_trace(obs,p.need,Some(product.key),"Portfolio",reason);continue;
            }
            let Some(ticks)=product.base_ticks else{
                bootstrap_trace(obs,p.need,Some(product.key),"Portfolio","UnknownBuildTime");continue;
            };
            if p.need.window.is_some_and(|w|ticks>=w){
                bootstrap_trace(obs,p.need,Some(product.key),"Portfolio","WindowTooShort");continue;
            }
            // Limit expensive project construction per viable line, not
            // per original candidate order. Preserve alternate active lines.
            let first=(p.need.goal,product.key);
            let incremental_readiness=matches!(p.need.goal,Goal::Muster|Goal::Reserve)
                &&facts.readiness_size.is_some()
                ||p.need.goal==Goal::Muster&&facts.capacity_muster.is_some_and(|r|
                    r.purchase&&r.threshold==p.need.threshold);
            if product.price>funds||incremental_readiness
                &&!vera20k_skylyn_core::knowledge::initiative::single_response_affordable(
                    funds,product.price,working_income,measured){
                if incremental_readiness{bootstrap_trace(obs,p.need,Some(product.key),"Portfolio","CurrentLiquidity");}
                continue;
            }
            // Distinguish the particular historical exclusion from the
            // later aggregate selection/native receipt. No special grant.
            if incremental_readiness&&product.price.saturating_mul(2)>funds{
                incremental_released.insert(first);
            }
            let n=line_quotes.entry(line).or_default();
            if multi_line&&*n>=2{continue;}
            *n+=1;
            // Early warning buys one currently affordable responder at a
            // time. Do not delay the first counter until the whole forecast
            // quota is financeable, or create a speculative tail obligation.
            let forecast_only=facts.forecast_only(p.need.goal);
            let extra_air=p.need.goal==Goal::AirDefense&&facts.forecast_air>facts.air_threats;
            let quantity=if forecast_only||extra_air||incremental_readiness||matches!(p.need.goal,Goal::Survey|Goal::SurveyAsset(_))||facts.emergency&&matches!(p.need.goal,Goal::Defense|Goal::AirDefense){1}
                else{u64::from(p.need.threshold.saturating_sub(p.stock_hint).max(1))};
            // Pure support rows cannot become stand-alone speculation.
            if (!matches!(p.need.goal,Goal::Infrastructure{..}|Goal::Technology{..})
                ||super::super::branch_defense::target(p.need).is_some())&&!in_flight_roots.contains(&p.need.goal){
                if let Some(mut x)=project(rules,obs,facts,assets,catalog,first,product.price,
                    p.need.goal,*product,
                    product.price.saturating_mul(quantity),ticks.saturating_mul(quantity)){
                    // Match prospective weapons/known targets from the L0
                    // product query; do not make lowest sticker price the only
                    // criterion for a real combat requirement.
                    x.utility=if incremental_readiness{
                        // Quality is a bounded broad-response estimate, not
                        // cash or guaranteed combat outcome. Preserve capital
                        // and build-time costs in the portfolio denominator.
                        product.suitability.max(1).saturating_add(if p.need.goal==Goal::Muster
                            &&(facts.offensive_target.is_some()||facts.raid_target.is_some()||facts.breach_target.is_some()){
                            450}else{0}).min(4000)
                    }else{x.utility.saturating_add(product.suitability.min(240))};
                    if forecast_only{x.conditional=true;}
                    let root=p.need.goal;
                    let remaining=product.price.saturating_mul(quantity.saturating_sub(1));
                    let mut tail=x.total_cost.saturating_sub(x.first_cost).saturating_sub(remaining);
                    let attack=matches!(root,Goal::Attack(_));
                    if let Goal::Attack(id)=root{
                        // Exact AP046 quote prices the complete remaining
                        // physical deficit. Do not phase away its cost/time.
                        let Some(front)=brain.director.l1.front.as_ref().filter(|f|
                            f.target==id&&f.buy()&&f.provider==Some(product.key))else{continue;};
                        let Some(q)=front.quote else{continue;};
                        x.total_cost=q.new_cost;x.time=q.time;
                        x.utility=600u64.saturating_add(front.value.useful().min(2400))
                            .saturating_add(product.suitability.min(240));
                        tail=q.tail_hold.min(x.total_cost.saturating_sub(x.first_cost));
                    }
                    if let Goal::Raid(_)=root{
                        let Some(plan)=brain.director.l1.pressure_plan(root).filter(|p|
                            p.product==Some(product.key)&&p.quote.qualified&&p.quote.cost==product.price)else{continue;};
                        let Some(time)=TickRange::new(ticks.max(1),plan.quote.arrival.saturating_add(60).max(ticks.max(1)))else{continue;};
                        x.time=time;
                        x.utility=plan.quote.utility().saturating_mul(2).min(2400).max(1);
                        x.net_receipts=None;x.conditional=true;
                    }
                    if let Goal::SupportFront(id)=root{
                        let Some(plan)=brain.director.l1.support_plan(id,now).filter(|p|!p.paid
                            &&p.product.is_some_and(|p|p.key==product.key))else{continue;};
                        let Some(arrival)=plan.arrival else{continue;};
                        let Some(time)=TickRange::new(ticks,arrival.max(ticks))else{continue;};
                        x.time=time;x.utility=plan.utility.min(2000);
                        x.conditional=true;
                    }
                    let staged=!attack&&!incremental_readiness
                        &&working_income&&measured&&quantity>1&&matches!(x.intent,Intent::Force|Intent::Protect);
                    full_costs.push(x.total_cost);phased.push(staged);
                    if staged{
                        x.total_cost=x.total_cost.saturating_sub(remaining);
                        let t=ticks.max(1);
                        if let Some(time)=TickRange::new(t,t.saturating_mul(3)/2+1){x.time=time;}
                    }
                    tails.push(tail);
                    projects.push(Candidate{project:x,root,authority:first.0,line,
                        continuing:plans.get(&root).is_some_and(|p|p.operation_continues(first,|d|
                            brain.director.l1.council().demand(now,first.0)==Some(d)
                            &&brain.director.l1.council().allows_product(now,d,first.1,product.price)))});
                }else{
                    bootstrap_trace(obs,p.need,Some(product.key),"Portfolio","ProjectEvidenceUnavailable");
                }
            }
            for &(g,k,parent,root,cost,time) in chains{
                if first!=(g,k)||in_flight_roots.contains(&parent)||matches!(parent,Goal::Attack(_)){continue;}
                let forecast_parent=facts.forecast_only(parent);
                let extra_air=parent==Goal::AirDefense&&facts.forecast_air>facts.air_threats;
                let remainder=if forecast_parent||extra_air||facts.emergency&&matches!(parent,Goal::Defense|Goal::AirDefense){0}else{
                    proposals.iter().find(|p|p.need.goal==parent).map_or(0,|p|
                        u64::from(p.need.threshold.saturating_sub(p.stock_hint).saturating_sub(1))) };
                if let Some(mut x)=project(rules,obs,facts,assets,catalog,first,product.price,parent,root,
                    cost.saturating_add(root.price.saturating_mul(remainder)),
                    time.saturating_add(root.base_ticks.unwrap_or(0).saturating_mul(remainder))){
                    if forecast_parent{x.conditional=true;}
                    x.utility=x.utility.saturating_add(root.suitability.min(240));
                    let extra=root.price.saturating_mul(remainder);
                    let tail=x.total_cost.saturating_sub(x.first_cost).saturating_sub(extra);
                    let staged=working_income&&measured&&remainder>0&&matches!(x.intent,Intent::Force|Intent::Protect|Intent::Information);
                    full_costs.push(x.total_cost);phased.push(staged);
                    if staged{
                        x.total_cost=x.total_cost.saturating_sub(extra);
                        let t=time.max(1);
                        if let Some(range)=TickRange::new(t,t.saturating_mul(3)/2+1){x.time=range;}
                    }
                    tails.push(tail);
                    projects.push(Candidate{project:x,root:parent,authority:first.0,line,
                        continuing:plans.get(&parent).is_some_and(|p|p.operation_continues(first,|d|
                            brain.director.l1.council().demand(now,first.0)==Some(d)
                            &&brain.director.l1.council().allows_product(now,d,first.1,product.price)))});
                }else{
                    bootstrap_trace(obs,p.need,Some(product.key),"Portfolio","ChainProjectEvidenceUnavailable");
                }
            }
        }
    }
    let measured_rate=signals.income_per_minute.and_then(|v|u64::try_from(v).ok()).map(|v|(v,900));
    let (worker_risk,bay_risk,contingency)=income_contingency(brain,rules,obs,facts,catalog,working_income);
    let expansion_hold=if !facts.emergency&&!facts.recovery&&(facts.expand&&facts.yard_maker||facts.expansion_bay){
        catalog.iter().filter(|r|r.traits.refinery&&native_ready(rules,obs,r.key,1).is_some()
            &&!obs.in_production(rules,r.key.type_id))
            .filter_map(|r|worker_follows(rules,obs,catalog,r).map(|(worker,_)|r.price.saturating_add(worker)))
            .min().unwrap_or(0)
    }else{0};
    let contingency=Some(contingency.unwrap_or(0).saturating_add(expansion_hold)).filter(|&n|n>0);
    if expansion_hold>0&&now%600<REVIEW_TICKS{
        log::info!("auto play: ap118_expansion_hold {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"hold":expansion_hold,
            "maker":facts.yard_maker,"unserved_yard":facts.expansion_bay}));
    }
    let result=portfolio::select_batch_with_contingency(Situation{free:funds,working_income,core_danger:facts.emergency,measured_rate},
        &projects,portfolio::Commitment{tail:tail_hold,recovery_in_flight},contingency.unwrap_or(0),6);
    let protected=result.held.saturating_add(contingency.unwrap_or(0));
    let capital=vera20k_skylyn_core::knowledge::map_advantage::capital(funds,protected,working_income);
    log::info!("auto play: ap070_capital_review {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"free":capital.free,"protected_advisory":capital.protected,
        "deployable_advisory":capital.deployable,"selected_first_cost":result.first_cost,
        "unassigned_after_first":capital.deployable.saturating_sub(result.first_cost),
        "working_income":working_income,"options":projects.len(),"selected":result.indices.len(),
        "rejected":result.rejected.iter().map(|r|r.map(|v|format!("{v:?}"))).collect::<Vec<_>>()
    }));
    if worker_risk||bay_risk{log::info!("auto play: ap066_income_contingency {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"worker_risk":worker_risk,"bay_risk":bay_risk,
        "quote":contingency,"free":funds,"existing_tail":result.held,
        "chain_cost":result.chain_cost,"selected":result.indices.iter().map(|&i|{
            let p=&projects[i].project;serde_json::json!({"intent":format!("{:?}",p.intent),"cost":p.total_cost})
        }).collect::<Vec<_>>()
    }));}
    let chosen:BTreeSet<Choice>=result.indices.iter().map(|&i|projects[i].project.first).collect();
    for &i in &result.indices{
        let row=&projects[i];let p=&row.project;
        if proposals.iter().any(|n|n.need.goal==row.authority){
            let prior=plans.get(&row.root).copied();
            // A re-selection before receipt retains exact correspondence.
            // A new prerequisite or completed step receives a fresh epoch.
            let same=prior.filter(|old|old.first==p.first&&!old.executed);
            plans.insert(row.root,portfolio::Sequence{first:p.first,demand:same.and_then(|old|old.demand),
                since:same.map_or(now,|old|old.since),
                until:if let Goal::Attack(id)=row.root{
                    brain.director.l1.front.as_ref().filter(|f|f.target==id)
                        .map_or(now,|f|f.window.until)
                }else{now.saturating_add(p.time.latest().max(180)).saturating_add(180)},
                tail:tails[i],executed:false,recovery:p.intent==Intent::RestoreIncome&&p.renewable&&!p.conditional});
        }
    }
    brain.director.l1.plans=plans;
    brain.director.l1.tail_hold=result.held;
    brain.director.l1.selected_purchases=chosen.clone();
    if !incremental_released.is_empty(){
        log::info!("auto play: ap104_incremental_quote {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"free":funds,"working_income":working_income,
            "measured_income":signals.income_per_minute,"tail":result.held,"income_contingency":contingency,
            "products":incremental_released.iter().map(|&(goal,key)|serde_json::json!({
                "goal":format!("{goal:?}"),"type_id":key.type_id.index(),
                "admitted_to_portfolio":projects.iter().any(|p|p.project.first==(goal,key)),
                "selected":chosen.contains(&(goal,key))
            })).collect::<Vec<_>>()
        }));
    }
    // AP069: a deferred first step is not a different strategic duty.
    // Preserve the L0 candidate set and the policy's max_new on unselected
    // rows. The portable council gates *grants* on chosen, and the native
    // broker additionally gates the exact product. The selection must not
    // revoke L3 leases every time a production line becomes occupied.
    for p in proposals.iter_mut(){
        let goal=p.need.goal;
        let previous=brain.director.l1.council.records().find(|r|r.need.goal==goal);
        let live=brain.director.l1.council.demand(now,goal).is_some_and(|d|
            brain.procurement.has_commitment(d,p.need.key,obs));
        if let Some(r)=previous.filter(|_|live){
            // A real alarm vs a forecast is a meaningful authority change,
            // not ordinary quote churn. Never preserve emergency recall
            // priority on a mere forecast (or hide a real escalation).
            if p.need.forecast_readiness()==r.need.forecast_readiness(){p.need.priority=r.need.priority;}
            // Preserve informational identity for a genuinely held product
            // whose current quote disappeared (e.g. a long native build).
            // It is not an additional selectable Ready substitute.
            for c in &r.candidates{
                if obs.in_production(rules,c.key.type_id)&&!p.products.iter().any(|v|v.key==c.key){
                    p.products.push(Product{readiness:Readiness::Unavailable,..*c});
                }
            }
        }
    }
    // Only keep a prerequisite step if selected or physically committed.
    // The root keeps its own unmet need for the next strategic review.
    proposals.retain(|p|!matches!(p.need.goal,Goal::Infrastructure{..}|Goal::Technology{..})
        ||chosen.iter().any(|(goal,_)|*goal==p.need.goal)
        ||brain.director.l1.council.demand(now,p.need.goal).is_some_and(|d|
            brain.procurement.has_commitment(d,p.need.key,obs)));
    let evidence:Vec<_>=projects.iter().enumerate().map(|(i,c)|{
        let p=&c.project;let e=&result.evaluations[i];
        serde_json::json!({
            "goal":format!("{:?}",p.first.0),"root":format!("{:?}",c.root),
            "line":format!("{:?}",c.line),"product":p.first.1.type_id.index(),
            "intent":format!("{:?}",p.intent),"first_cost":p.first_cost,"chain_cost":p.total_cost,
            "full_chain_cost":full_costs[i],"phased":phased[i],"ticks_low":p.time.earliest(),"ticks_high":p.time.latest(),"continuing":c.continuing,
            "conditional":p.conditional,"net":p.net_receipts,"score":e.score,
            "reject":result.rejected[i].map(|r|format!("{r:?}"))
        })
    }).collect();
    log::info!("auto play: ap042_portfolio {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"free":funds,"working_income":working_income,
        "emergency":facts.emergency,"measured_income":signals.income_per_minute,"reserve":result.reserve,"tail_hold":result.held,
        "recovery_protected":result.recovery_protected,"aggregate_first_cost":result.first_cost,"aggregate_chain_cost":result.chain_cost,"forecast":result.forecast,
        "selected_indices":result.indices,"options":evidence
    }));
}
