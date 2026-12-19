//! AP036-038 native adapter. Build a finite set of quoted acquisition
//! sequences and preserve exact paid/leased obligations. Only the portable
//! selector's chosen first action may authorize a fresh purchase.
use super::*;
use vera20k_skylyn_core::knowledge::portfolio::{self,Intent,Project,Situation};

type Choice=(Goal,Provider);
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
                if facts.refineries==0{1500}else{400})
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
    let working_miners=brain.census.units.iter().any(|u|u.traits.harvester&&u.controllable()
        &&matches!(u.mission.known(),Some(crate::sim::mission::MissionType::Harvest|
            crate::sim::mission::MissionType::Unload|crate::sim::mission::MissionType::Enter)));
    let recurring=obs.own_entities().any(|e|obs.object_type(rules,e.type_id).is_some_and(|t|t.produce_cash_amount>0));
    let measured=signals.income_per_minute.is_some_and(|v|v>0);
    let working_income=signals.alternate_income||measured&&(recurring||
        facts.refineries>0&&working_miners&&!facts.mining_stalled);
    let mut projects=Vec::new();
    for p in proposals.iter(){
        if p.need.max_new==0||p.stock_hint>=p.need.threshold
            ||p.products.iter().any(|c|obs.in_production(rules,c.key.type_id)){continue;}
        for product in p.products.iter().filter(|c|c.readiness==Readiness::Ready).take(4){
            if obs.in_production(rules,product.key.type_id)
                ||product.key.category==ObjectCategory::Building&&obs.building_in_production().is_some(){continue;}
            let Some(ticks)=product.base_ticks else{continue;};
            let first=(p.need.goal,product.key);
            let quantity=if facts.emergency&&matches!(p.need.goal,Goal::Defense|Goal::AirDefense){1}
                else{u64::from(p.need.threshold.saturating_sub(p.stock_hint).max(1))};
            // Pure support rows cannot become stand-alone speculation.
            if !matches!(p.need.goal,Goal::Infrastructure{..}|Goal::Technology{..}){
                if let Some(mut x)=project(rules,obs,facts,assets,catalog,first,product.price,
                    p.need.goal,*product,
                    product.price.saturating_mul(quantity),ticks.saturating_mul(quantity)){
                    // Match prospective weapons/known targets from the L0
                    // product query; do not make lowest sticker price the only
                    // criterion for a real combat requirement.
                    x.utility=x.utility.saturating_add(product.suitability.min(240));
                    projects.push(x);
                }
            }
            for &(g,k,parent,root,cost,time) in chains{
                if first!=(g,k){continue;}
                let remainder=if facts.emergency&&matches!(parent,Goal::Defense|Goal::AirDefense){0}else{
                    proposals.iter().find(|p|p.need.goal==parent).map_or(0,|p|
                        u64::from(p.need.threshold.saturating_sub(p.stock_hint).saturating_sub(1))) };
                if let Some(mut x)=project(rules,obs,facts,assets,catalog,first,product.price,parent,root,
                    cost.saturating_add(root.price.saturating_mul(remainder)),
                    time.saturating_add(root.base_ticks.unwrap_or(0).saturating_mul(remainder))){
                    x.utility=x.utility.saturating_add(root.suitability.min(240));
                    projects.push(x);
                }
            }
        }
    }
    let measured_rate=signals.income_per_minute.and_then(|v|u64::try_from(v).ok()).map(|v|(v,900));
    let result=portfolio::select(Situation{free:funds,working_income,core_danger:facts.emergency,measured_rate},&projects);
    let chosen=result.selected;
    brain.director.l1.selected_purchase=chosen;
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
        if let Some((g,k))=chosen.filter(|(g,_)|*g==goal){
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
    let evidence:Vec<_>=projects.iter().zip(result.evaluations.iter()).map(|(p,e)|serde_json::json!({
        "goal":format!("{:?}",p.first.0),"product":p.first.1.type_id.index(),"intent":format!("{:?}",p.intent),
        "first_cost":p.first_cost,"chain_cost":p.total_cost,"ticks_low":p.time.earliest(),"ticks_high":p.time.latest(),
        "conditional":p.conditional,"net":p.net_receipts,"score":e.score,"reject":e.rejection.map(|r|format!("{r:?}"))
    })).collect();
    log::info!("auto play: ap041_portfolio {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"free":funds,"working_income":working_income,
        "measured_income":signals.income_per_minute,"reserve":result.reserve,
        "selected_index":result.selected_index,"selected":chosen.map(|(g,k)|serde_json::json!({"goal":format!("{g:?}"),"product":k.type_id.index()})),
        "options":evidence
    }));
}
