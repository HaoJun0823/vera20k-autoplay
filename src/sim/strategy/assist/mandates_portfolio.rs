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

fn worker_follows(rules:&RuleSet,obs:&Observation<'_>,catalog:&[Catalog<'_>],bay:&Catalog<'_>)
    -> Option<(u64,u64)>{
    // FreeUnit/Enslaves is a rule declaration; verify that it supplies a
    // worker, not just a free scout or infantry in an arbitrary mod.
    if bay.ty.produce_cash_amount>0||[bay.ty.free_unit.as_deref(),bay.ty.enslaves.as_deref()]
        .into_iter().flatten().any(|name|catalog.iter().any(|r|
            r.traits.harvester&&r.ty.id.eq_ignore_ascii_case(name))){
        return Some((0,0));
    }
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
            if facts.active_miners==0{
                let (price,time)=worker_follows(rules,obs,catalog,row)?;
                cost=cost.saturating_add(price);ticks=ticks.saturating_add(time);
            }
            renewable=true;
            // Native collection is conditional on usable ore/route. This is
            // not a synthetic cash forecast; avoid valuing an extra bay as a
            // first revenue channel.
            (if facts.refineries==0||facts.active_miners==0{Intent::RestoreIncome}else{Intent::ExpandIncome},
                if facts.refineries==0{1500}else if facts.refinery_pressure{750}else{400})
        }
        Goal::Foundation(C::Harvester)=>{
            if facts.refineries==0{return None;}
            renewable=true;
            (if facts.active_miners==0{Intent::RestoreIncome}else{Intent::ExpandIncome},
                if facts.active_miners==0{1300}else if facts.income_strained{900}else{350})
        }
        Goal::Capture(id)=>{
            let asset=assets.iter().find(|a|a.target==id&&!a.remembered&&a.entry_candidate&&a.risk_known_acceptable)?;
            let mut query=Query::new(obs,rules,QueryBudget::new(24));
            let terms=query.capture_income(id).value?;
            renewable=matches!(terms.base_terms.periodic,Periodic::Known{amount,..} if amount>0)
                ||matches!(terms.if_operating,Periodic::Known{amount,..} if amount>0);
            conditional=true;
            net=asset.own_net.map(|m|m.low().saturating_sub(i64::try_from(cost.saturating_sub(product.price)).unwrap_or(i64::MAX)));
            ticks=ticks.saturating_add(u64::from(asset.distance).saturating_mul(20)).saturating_add(90);
            (if asset.kind==AssetKind::Income||asset.kind==AssetKind::Recovery{Intent::CaptureIncome}else{Intent::Service},
                match asset.kind{AssetKind::Income=>900,AssetKind::Recovery=>1300,AssetKind::ImmediateCapability=>650,AssetKind::NeededService=>150})
        }
        Goal::Foundation(C::PowerPlant) if facts.power_short=>(Intent::Protect,800),
        Goal::Foundation(C::YardMaker)=>(Intent::Protect,1200),
        Goal::Foundation(C::InfantryFactory)=>{
            let useful=facts.survey_needed&&facts.existing_scouts==0||assets.iter().any(|a|a.entry_candidate&&a.risk_known_acceptable);
            (Intent::EnableProduction,if useful{800}else{400})
        }
        Goal::Foundation(C::VehicleFactory)=>(Intent::EnableProduction,if facts.offensive_target.is_some()||facts.breach_target.is_some(){1000}else{650}),
        Goal::Defense|Goal::AirDefense=>(Intent::Protect,if facts.emergency{2500}else{950}),
        Goal::Survey|Goal::SurveyAsset(_)=>{
            if facts.existing_scouts>0{return None;}
            (Intent::Information,if matches!(root,Goal::SurveyAsset(_)){1800}else if facts.survey_needed{1800/u64::from(facts.observed_opponents.max(1).min(4))}else{250})
        }
        Goal::Contest(_)|Goal::Raid(_)|Goal::Intercept(_)=>(Intent::Force,900),
        Goal::Breach(_)|Goal::Attack(_)|Goal::ScreenBreach(_)=>(Intent::Force,950),
        Goal::SupportFront(_)=>(Intent::Protect,500),
        Goal::Muster|Goal::Rebuild=>(Intent::Force,if facts.rebuild_force{850}else{500}),
        Goal::Expansion=>(Intent::ExpandIncome,300),
        Goal::Reserve=>(Intent::Force,250),
        _=>(Intent::Service,200),
    };
    let time=TickRange::new(ticks.max(1),ticks.max(1).saturating_mul(3)/2+1)?;
    Some(Project{first,first_cost:first_price,total_cost:cost,time,intent,utility,
        net_receipts:net,renewable,conditional})
}

pub(super) fn apply_portfolio(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,facts:&Facts,
    assets:&[Asset],signals:Signals,catalog:&[Catalog<'_>],funds:u64,chains:&[ChainRow],
    proposals:&mut Vec<Proposal<Provider>>){
    let now=obs.tick();
    let measured=signals.income_per_minute.is_some_and(|v|v>0);
    let working_income=initiative_adapter::witnessed_income(brain,rules,obs,signals);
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
    let mut projects:Vec<CandidateRow>=Vec::new();
    let mut tails=Vec::new();
    let mut full_costs=Vec::new();
    let mut phased=Vec::new();
    for p in proposals.iter(){
        if !facts.scope.production||p.need.max_new==0||p.stock_hint>=p.need.threshold
            ||p.products.iter().any(|c|obs.in_production(rules,c.key.type_id)){continue;}
        for product in p.products.iter().filter(|c|c.readiness==Readiness::Ready).take(4){
            if obs.in_production(rules,product.key.type_id){continue;}
            let Some(ty)=super::super::supply::exact_type(rules,obs,product.key)else{continue;};
            let line=category_for_object(ty);
            if !super::super::procurement::line_available(&brain.procurement,obs,line)
                ||obs.intent_on_cooldown(&crate::sim::control::intent::Intent::QueueProduction{type_id:product.key.type_id})
                ||!super::super::composition::air_stock_allows(rules,obs,ty)
                ||ty.category==ObjectCategory::Building&&!build::available_structure(brain,rules,obs,ty,product.key.type_id){continue;}
            let Some(ticks)=product.base_ticks else{continue;};
            if p.need.window.is_some_and(|w|ticks>=w){continue;}
            let first=(p.need.goal,product.key);
            let quantity=if facts.emergency&&matches!(p.need.goal,Goal::Defense|Goal::AirDefense){1}
                else{u64::from(p.need.threshold.saturating_sub(p.stock_hint).max(1))};
            // Pure support rows cannot become stand-alone speculation.
            if !matches!(p.need.goal,Goal::Infrastructure{..}|Goal::Technology{..})&&!in_flight_roots.contains(&p.need.goal){
                if let Some(mut x)=project(rules,obs,facts,assets,catalog,first,product.price,
                    p.need.goal,*product,
                    product.price.saturating_mul(quantity),ticks.saturating_mul(quantity)){
                    // Match prospective weapons/known targets from the L0
                    // product query; do not make lowest sticker price the only
                    // criterion for a real combat requirement.
                    x.utility=x.utility.saturating_add(product.suitability.min(240));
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
                    if let Goal::SupportFront(id)=root{
                        let Some(plan)=brain.director.l1.support_plan(id,now).filter(|p|!p.paid
                            &&p.product.is_some_and(|p|p.key==product.key))else{continue;};
                        let Some(arrival)=plan.arrival else{continue;};
                        let Some(time)=TickRange::new(ticks,arrival.max(ticks))else{continue;};
                        x.time=time;x.utility=plan.utility.min(2000);
                        x.conditional=true;
                    }
                    let staged=!attack&&!(matches!(root,Goal::Muster|Goal::Reserve)&&facts.readiness_size.is_some())
                        &&working_income&&measured&&quantity>1&&matches!(x.intent,Intent::Force|Intent::Protect);
                    full_costs.push(x.total_cost);phased.push(staged);
                    if staged{
                        x.total_cost=x.total_cost.saturating_sub(remaining);
                        let t=ticks.max(1);
                        if let Some(time)=TickRange::new(t,t.saturating_mul(3)/2+1){x.time=time;}
                    }
                    tails.push(tail);
                    projects.push(Candidate{project:x,root,authority:first.0,line,
                        continuing:plans.get(&root).is_some_and(|p|p.executed)});
                }
            }
            for &(g,k,parent,root,cost,time) in chains{
                if first!=(g,k)||in_flight_roots.contains(&parent)||matches!(parent,Goal::Attack(_)){continue;}
                let remainder=if facts.emergency&&matches!(parent,Goal::Defense|Goal::AirDefense){0}else{
                    proposals.iter().find(|p|p.need.goal==parent).map_or(0,|p|
                        u64::from(p.need.threshold.saturating_sub(p.stock_hint).saturating_sub(1))) };
                if let Some(mut x)=project(rules,obs,facts,assets,catalog,first,product.price,parent,root,
                    cost.saturating_add(root.price.saturating_mul(remainder)),
                    time.saturating_add(root.base_ticks.unwrap_or(0).saturating_mul(remainder))){
                    x.utility=x.utility.saturating_add(root.suitability.min(240));
                    let extra=root.price.saturating_mul(remainder);
                    let tail=x.total_cost.saturating_sub(x.first_cost).saturating_sub(extra);
                    let staged=working_income&&measured&&remainder>0&&matches!(x.intent,Intent::Force|Intent::Protect);
                    full_costs.push(x.total_cost);phased.push(staged);
                    if staged{
                        x.total_cost=x.total_cost.saturating_sub(extra);
                        let t=time.max(1);
                        if let Some(range)=TickRange::new(t,t.saturating_mul(3)/2+1){x.time=range;}
                    }
                    tails.push(tail);
                    projects.push(Candidate{project:x,root:parent,authority:first.0,line,
                        continuing:plans.get(&parent).is_some_and(|p|p.executed)});
                }
            }
        }
    }
    let measured_rate=signals.income_per_minute.and_then(|v|u64::try_from(v).ok()).map(|v|(v,900));
    let result=portfolio::select_batch(Situation{free:funds,working_income,core_danger:facts.emergency,measured_rate},
        &projects,portfolio::Commitment{tail:tail_hold,recovery_in_flight},6);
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
    // Keep actual commitments and existing units, not a fresh allowance for
    // every candidate. The selected key also gates L2 even if an older tranche
    // remains live. Exact quote restricts substitutes to the selected product.
    for p in proposals.iter_mut(){
        let goal=p.need.goal;
        let previous=brain.director.l1.council.records().find(|r|r.need.goal==goal);
        let live=brain.director.l1.council.demand(now,goal).is_some_and(|d|
            brain.procurement.has_commitment(d,p.need.key,obs));
        let queued=p.products.iter().any(|c|obs.in_production(rules,c.key.type_id))
            ||previous.is_some_and(|r|r.substitutes.iter().any(|s|obs.in_production(rules,s.product.type_id)));
        if let Some((g,k))=chosen.iter().copied().find(|(g,_)|*g==goal){
            debug_assert_eq!(g,goal);
            p.products.retain(|c|c.key==k);
            p.need.max_new=p.need.max_new.min(1);
            // Keep contract priority stable if this precise project already
            // has an actor or queued product; only its purchasing gate moves.
            if let Some(r)=previous.filter(|_|live){p.need.priority=r.need.priority;}
        }else if live&&queued{
            if let Some(r)=previous{
                p.need=r.need;
                p.products.retain(|c|r.substitutes.iter().any(|s|s.product==c.key));
            }
            // The committed line is allowed to finish, never issue again.
        }else{
            p.need.max_new=0;p.products.clear();
            if let Some(r)=previous.filter(|_|live){p.need.priority=r.need.priority;}
        }
    }
    // Keep stock-only goals even if the coarse stock hint is zero: L2 can
    // prove a recall or qualifying unit that the L1 hint did not count.
    proposals.retain(|p|!matches!(p.need.goal,Goal::Infrastructure{..}|Goal::Technology{..})
        ||p.need.max_new>0||brain.director.l1.council.demand(now,p.need.goal).is_some_and(|d|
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
