//! AP046 L1/L0 adapter. Native observations -> relative strategic quotes.
//! One front selection, no actor reservation, movement or production here.
use super::*;
use vera20k_skylyn_core::{demand::Purpose,knowledge::{formation,region,initiative::{self as model,Funding,Preparation,Quote as PreparationQuote,Stock,Value,Window}}};

const TARGET_LIMIT:usize=8;
const FIGHTER_SCAN:usize=24;
const FIGHTER_QUOTE:usize=16;
const PREP_LIMIT:usize=4;
const PREP_HORIZON:u64=5400;
const EXCHANGE_WINDOW:u64=2700;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) enum Phase { Exploit, Assemble, Continue }

#[derive(Clone,Debug)]
pub(super) struct Front{
    pub(super) target:u64,
    pub(super) phase:Phase,
    pub(super) required:u32,
    pub(super) stock:BTreeSet<u64>,
    pub(super) provider:Option<Provider>,
    pub(super) product:Option<Product<Provider>>,
    pub(super) quote:Option<PreparationQuote>,
    pub(super) window:Window,
    pub(super) value:Value,
    pub(super) score:u64,
    pub(super) paid:u32,
    pub(super) last_seen:u64,
    // A temporary missing route/quote is not a permanent stock-only front.
    pub(super) unquoted_since:Option<u64>,
}
impl Front{
    pub(super) fn qualified(&self,target:u64,actor:u64,product:Provider)->bool{
        self.target==target&&(self.stock.contains(&actor)
            ||self.phase==Phase::Assemble&&self.provider==Some(product))
    }
    pub(super) fn preparing(&self)->bool{self.phase==Phase::Assemble}
    pub(super) fn buy(&self)->bool{self.preparing()&&self.product.is_some()&&self.quote.is_some()}
}

pub(super) fn witnessed_income(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,signals:Signals)->bool{
    if !signals.income_per_minute.is_some_and(|v|v>0){return false;}
    if signals.alternate_income{return true;}
    // The manager owns slave mining; its loaded -> deposit transition is
    // an independent channel, not a truck mission or an inferred cash source.
    if super::super::advantage::managed_income_witness(brain,rules,obs){return true;}
    let native=brain.census.units.iter().any(|u|u.traits.harvester
        &&obs.observed_object_cell(u.entity_id).is_some()
        &&obs.object_type(rules,u.type_id).is_some_and(|ty|ty.enslaves.is_none()&&!ty.slaved)
        &&matches!(u.mission.known(),Some(crate::sim::mission::MissionType::Harvest|
            crate::sim::mission::MissionType::Unload|crate::sim::mission::MissionType::Enter)));
    let witnessed=super::super::advantage::ordinary_income_witness(brain)
        .unwrap_or(native&&!super::super::advantage::mining_stalled(brain));
    let recurring=obs.own_entities().any(|e|e.health>0&&obs.observed_object_cell(e.entity_id).is_some()
        &&obs.object_type(rules,e.type_id).is_some_and(|t|t.produce_cash_amount>0&&t.produce_cash_delay>0));
    recurring||signals.refineries>0&&witnessed
}
/// AP118: positive completed collection is distinct from a usable rate
/// estimate. Keep witnessed_income's historical measured-rate contract;
/// only cash-backed capital reviews use this stronger receipt fallback.
pub(super) fn cash_backed_income(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,signals:Signals)->bool{
    witnessed_income(brain,rules,obs,signals)
        ||super::super::advantage::managed_income_witness(brain,rules,obs)
        ||signals.refineries>0&&super::super::advantage::ordinary_income_witness(brain)==Some(true)
}
fn funding(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,signals:Signals,free:i32)->Funding{
    Funding{free:u64::try_from(free.max(0)).unwrap_or(0),income_per_900:
        witnessed_income(brain,rules,obs,signals).then_some(signals.income_per_minute)
            .flatten().and_then(|v|u64::try_from(v).ok()).filter(|&n|n>0)}
}

fn value(rules:&RuleSet,obs:&Observation<'_>,e:EnemyEntity)->Value{
    super::super::economic_control::target_value(rules,obs,e)
}

/// The same read-only eligibility that used to be recomputed for every
/// possible enemy contact and every target shortlist row. Target-specific
/// ownership and active native attack checks still apply on each use.
#[derive(Clone,Copy)]
struct Available<'a>{
    ordinal:usize,unit:&'a super::super::census::Unit,
    goal:Option<Goal>,native_target:Option<u64>,
}
impl Available<'_>{
    fn for_target(self,target:u64)->bool{
        self.goal.is_none_or(|g|g==Goal::Attack(target)
            ||matches!(g,Goal::Muster|Goal::Reserve|Goal::MobileStandby|Goal::Rebuild)&&self.native_target.is_none())
            &&self.native_target.is_none_or(|id|id==target)
    }
}
fn available_rows<'a>(brain:&'a AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->Vec<Available<'a>>{
    brain.census.units.iter().enumerate().filter_map(|(ordinal,u)|{
        if brain.director.l1.income_reserved(u.entity_id)
            ||!super::super::regional_advantage::usable(brain,obs,u)||u.health_permille<650
            ||brain.tracked.tasks.get(u.entity_id).is_some()||brain.joint_ops.reserves(u.entity_id)
            ||!obs.object_type(rules,u.type_id).is_some_and(|ty|fits(rules,ty,u.traits,C::LineCombat)){
            return None;
        }
        Some(Available{ordinal,unit:u,goal:brain.tasking.goal(u.entity_id),native_target:obs.attack_target(u.entity_id)})
    }).collect()
}

fn exact_need(target:u64)->Need{
    Need{goal:Goal::Attack(target),key:decision::NeedKey{capability:C::LineCombat,area:Area::Target(target)},
        purpose:Purpose::ImmediateTask,threshold:1,max_new:1,priority:90,
        window:Some(PREP_HORIZON),requires_forces:true}
}

fn building_target(rules:&RuleSet,obs:&Observation<'_>,e:EnemyEntity)->bool{
    obs.object_type(rules,e.type_id).is_some_and(|t|t.category==ObjectCategory::Building
        &&(t.resource_destination||t.factory_type().is_some()||t.produce_cash_amount>0
            ||t.build_const_eligible()||t.power>0))
}

fn local_target(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,e:EnemyEntity,field_only:bool,available:&[Available<'_>])->bool{
    let ground=obs.object_type(rules,e.type_id).is_some_and(|t|
        matches!(t.category,ObjectCategory::Vehicle|ObjectCategory::Infantry)
            &&!flying(t)&&!t.naval&&(t.resource_gatherer||super::super::orders::is_combat_unit(rules,t)));
    ground&&(field_only||near_home(brain,e.cell)||available.iter().take_while(|u|u.ordinal<256).any(|u|
        u.for_target(e.entity_id)&&cell_distance(u.unit.cell,e.cell)<=14))
}

pub(super) fn committed(brain:&AssistBrain,obs:&Observation<'_>,target:u64)->bool{
    let goal=Goal::Attack(target);
    brain.director.l1.council.demand(obs.tick(),goal).is_some_and(|d|
        brain.director.l1.council.records().find(|r|r.need.goal==goal)
            .is_some_and(|r|brain.procurement.has_commitment(d,r.need.key,obs)))
}

fn retained_stock(brain:&AssistBrain,obs:&Observation<'_>,front:&Front)->BTreeSet<u64>{
    let mut stock=front.stock.iter().copied().filter(|&id|!brain.director.l1.income_reserved(id)&&obs.owns_object(id)
        &&!obs.owned_by_hand(id)&&obs.observed_object_cell(id).is_some()).collect::<BTreeSet<_>>();
    if let Some(d)=brain.director.l1.council.demand(obs.tick(),Goal::Attack(front.target)){
        stock.extend(brain.procurement.stock_leases().filter(|l|l.demand==d)
            .map(|l|l.actor).filter(|&id|obs.owns_object(id)&&!obs.owned_by_hand(id)));
    }
    stock
}


/// Conditional time until the slowest selected physical contributor can
/// reach its quoted position. Ready local actors have no travel charge.
fn cohort_travel(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    rows:&[region::Actor],selected:&BTreeSet<u64>)->Option<u64>{
    let mut latest=0;
    for a in rows.iter().filter(|a|selected.contains(&a.id)&&!a.ready){
        let distance=a.entry?.distance;
        let ty=obs.object_type(rules,brain.census.unit(a.id)?.type_id)?;
        let eta=super::super::action_tools::travel_cells(ty,distance)?;
        latest=latest.max(eta.latest());
    }
    Some(latest)
}

fn assembly_quote(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,e:EnemyEntity,
    row:Catalog<'_>,catalog_product:Product<Provider>,region:&super::super::regional_advantage::Field,
    visible:&[EnemyEntity],fire:vera20k_skylyn_core::combat_value::Fire,
    existing:&[region::Actor],f:Funding,old:Option<&Front>)->Option<Front>{
    if catalog_product.readiness!=Readiness::Ready{return None;}
    let producer=super::super::supply::strategic_producer(brain,rules,obs,exact_need(e.entity_id),row.key,visible)?;
    // A factory's origin is a structure footprint, not a walkable unit
    // spawn. Quote verified visible perimeter exits instead.
    let mut exits=super::super::orders::building_perimeter(rules,obs,producer);
    exits.retain(|&at|obs.is_cell_visible(at.0,at.1)&&obs.is_ground_walkable(at.0,at.1)
        &&super::super::supply::route_from(brain,rules,obs,row.ty,exact_need(e.entity_id),at));
    exits.sort_by_key(|&at|(cell_distance(at,e.cell),at));
    let hp=obs.health(e.entity_id)?.max(0) as u64*1000;
    let recovery=brain.tasking.observed_recovery(e.entity_id,obs.tick());
    let (plan,from)=exits.into_iter().take(2).flat_map(|at|
        super::super::regional_advantage::prospective_rows(rules,obs,row.ty,at,e,fire,region)
            .into_iter().map(move |template|(template,at)))
        .filter_map(|(template,at)|formation::reinforce(existing,template,hp,recovery,
            super::super::regional_advantage::POLICY,16).map(|m|(m,at)))
        .min_by_key(|(m,at)|(m.future,m.useful,m.exposed_value,m.distance,*at))?;
    let n=count(plan.physical.len()).saturating_add(plan.future);
    // Re-quote a changed effective composition inside the existing
    // absolute window. A stronger/repaired target can need more actors.
    let stock=plan.physical;
    let paid=u32::from(old.filter(|p|p.provider==Some(row.key)&&p.target==e.entity_id)
        .and_then(|p|brain.director.l1.council.demand(obs.tick(),Goal::Attack(p.target)).map(|d|(p,d)))
        .is_some_and(|(p,d)|brain.procurement.purchase_progress(d,row.key,p.window.started,obs).0)).min(plan.future);
    let now=obs.tick();
    let same=old.filter(|p|p.target==e.entity_id&&p.provider==Some(row.key)&&p.preparing());
    let window=same.map_or_else(||Window::new(now,PREP_HORIZON),|p|p.window);
    let time=window.remaining(now);
    let travel=cohort_travel(brain,rules,obs,existing,&stock)?
        .max(super::super::action_tools::travel_time(row.ty,from,e.cell)?.latest());
    let p=Preparation{required:n,physical:count(stock.len()),paid,unit_cost:catalog_product.price,
        unit_ticks:catalog_product.base_ticks?,line_wait:super::super::action_tools::production_wait(rules,obs,row.ty)?,
        travel,useful:plan.useful,horizon:time};
    let val=value(rules,obs,e);
    let mut quote=model::preparation(val,p,f).ok()?;
    // An inexpensive but exposed composition is not equivalent to an
    // equally timely low-risk one. These are conditional exposure proxies.
    quote.score=quote.score.saturating_mul(1024)/(1024u64.saturating_add(plan.exposed_value/2));
    if quote.score==0{return None;}
    // Time to useful effect plus a bounded margin. Never extend an existing
    // plan merely because the quote was repeated at a later tick.
    let window=same.map_or_else(||Window::new(now,
        quote.time.latest().saturating_add(300).min(PREP_HORIZON)),|p|p.window);
    Some(Front{target:e.entity_id,phase:Phase::Assemble,required:n,stock,provider:Some(row.key),
        product:Some(catalog_product),quote:Some(quote),window,value:val,score:quote.score,paid,last_seen:now,unquoted_since:None})
}

/// Read all opportunity evidence without selecting a second purchase owner.
pub(super) fn review(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,signals:Signals,
    visible:&[EnemyEntity],catalog:&[Catalog<'_>],region:&super::super::regional_advantage::Field,
    free:i32,stock_allowed:bool,buy_allowed:bool)->Option<Front>{
    let now=obs.tick();
    if !stock_allowed{return None;}
    let past=brain.director.l1.front.as_ref();
    let blocked=|id|brain.director.l1.goal_paused(now,Goal::Attack(id));
    let held=past.filter(|p|p.window.live(now)&&!blocked(p.target)&&!obs.owns_object(p.target)
        &&committed(brain,obs,p.target)
        &&!visible.iter().find(|e|e.entity_id==p.target).is_some_and(|e|
            super::super::orders::active_capture_prize(brain,rules,obs,*e)));
    let f=funding(brain,rules,obs,signals,free);
    let available=if visible.is_empty(){Vec::new()}else{available_rows(brain,rules,obs)};
    let candidates:Vec<_>=visible.iter().take(4096).copied().filter(|e|!blocked(e.entity_id)
        &&obs.visible_enemy_contains(e.entity_id)&&obs.is_hostile(e.entity_id)
        &&!obs.visible_enemy_invulnerable(e.entity_id)
        &&!super::super::orders::active_capture_prize(brain,rules,obs,*e)
        &&(building_target(rules,obs,*e)||local_target(brain,rules,obs,*e,signals.field_without_builder,&available)))
        .collect();
    let base=home(brain);
    let mobile:Vec<_>=brain.census.units.iter().filter(|u|
        super::super::regional_advantage::usable(brain,obs,u)&&u.health_permille>=650
        &&brain.tasking.goal(u.entity_id).is_none_or(|g|matches!(g,Goal::Muster|Goal::Reserve|Goal::MobileStandby|Goal::Attack(_)))
        &&obs.object_type(rules,u.type_id).is_some_and(|ty|fits(rules,ty,u.traits,C::LineCombat)))
        .map(|u|u.cell).take(64).collect();
    let mut ranked:Vec<_>=candidates.into_iter().map(|e|{
        let distance=mobile.iter().map(|&at|cell_distance(at,e.cell)).min().unwrap_or_else(||
            base.map_or(i32::MAX,|at|cell_distance(at,e.cell))).max(0) as u32;
        let rank=value(rules,obs,e).useful().saturating_mul(64)/(32+u64::from(distance));
        (e,distance,rank)
    }).collect();
    ranked.sort_by_key(|&(e,distance,rank)|(held.is_none_or(|p|p.target!=e.entity_id),
        Reverse(rank),distance,e.entity_id));
    let distances:Vec<_>=ranked.iter().map(|&(_,d,_)|d).collect();
    let shortlist=model::local_target_indices(&distances,TARGET_LIMIT,
        if held.is_some()||mobile.is_empty(){0}else{3},18);
    let local_added=shortlist.iter().filter(|&&i|i>=TARGET_LIMIT).count();
    let candidates:Vec<_>=shortlist.iter().map(|&i|ranked[i].0).collect();
    let mut stock_options=Vec::new();
    // The same screened pairs feed the quote and a compact decision-local
    // audit. No extra target scans or danger/route queries for logging.
    let mut screen_rejections=[0u32;7];
    let mut ready_stock_access=0u32;
    let mut approach_stock_access=0u32;
    let mut physical_rows=BTreeMap::new();
    let mut best:Option<Front>=None;
    for &e in &candidates{
        if held.is_some_and(|p|p.target!=e.entity_id){continue;}
        let mut fighters:Vec<_>=available.iter().filter(|a|a.for_target(e.entity_id)).map(|a|*a.unit).collect();
        fighters.sort_by_key(|u|(cell_distance(u.cell,e.cell),u.entity_id));
        // Nearest bodies are not necessarily usable guns. Check a bounded
        // extra tail only until the original 16 qualified actors are found.
        // A gun already in native firing range does not need a route to the
        // target's perimeter (a wall, cliff or river can separate them).
        let considered=fighters.len().min(FIGHTER_SCAN);
        let mut checked=0usize;
        fighters=fighters.into_iter().take(FIGHTER_SCAN).filter(|u|{
            checked+=1;
            use super::super::{advance::ordinary::{route_check,AttackRouteCheck as Check},
                supply::{attack_stock_access,AttackStockAccess as Access}};
            let check=route_check(brain,rules,obs,u,e);
            let reason=match check{
                Check::Allowed=>None,Check::NativeIneligible=>Some(0),
                Check::Deployed=>Some(1),Check::TargetRoute=>Some(2),
                Check::ApproachDanger=>Some(3),Check::RegionalRisk=>Some(4),
                Check::UnsupportedTrade=>Some(5),
            };
            if let Some(reason)=reason{
                screen_rejections[reason]+=1;
                return false;
            }
            match obs.object_type(rules,u.type_id).map(|ty|
                attack_stock_access(brain,rules,obs,ty,exact_need(e.entity_id),u)){
                Some(Access::Ready)=>{ready_stock_access+=1;true}
                Some(Access::Approach)=>{approach_stock_access+=1;true}
                _=>{screen_rejections[6]+=1;false}
            }
        }).take(FIGHTER_QUOTE).collect();
        let val=value(rules,obs,e);
        let rows=super::super::regional_advantage::actor_rows(brain,rules,obs,e,&fighters,region,|_|true);
        let hp=obs.health(e.entity_id).unwrap_or(0).max(0) as u64*1000;
        let recovery=brain.tasking.observed_recovery(e.entity_id,now);
        let evaluate=|roster:&[region::Actor]|{
            let q=region::assess(roster,hp,recovery,super::super::regional_advantage::POLICY);
            let eligible:BTreeSet<_>=q.members.iter().filter(|m|q.eligible(m.id)).map(|m|m.id).collect();
            let ready=count(roster.iter().filter(|a|eligible.contains(&a.id)&&a.ready).count());
            let score=if q.verdict==vera20k_skylyn_core::knowledge::region::Verdict::Favorable{
                q.useful_ticks.and_then(|useful|cohort_travel(brain,rules,obs,roster,&eligible)
                    .and_then(|travel|model::stock_score(val,Stock{count:count(eligible.len()),
                        in_range:ready,travel,useful,exposure_value:q.value_at_risk})))
            }else{None};
            (q,eligible,ready,score)
        };
        let (mut q,mut eligible,mut ready,mut score)=evaluate(&rows);
        // One smaller real cohort comparison keeps cheap local opportunities
        // from monopolizing all 16 candidates. Preserve active commitments.
        if held.is_none()&&score.is_some()&&eligible.len()>2{
            let subset:Vec<_>=rows.iter().copied().filter(|a|eligible.contains(&a.id))
                .take((eligible.len()/2).max(2)).collect();
            // Compare one complementary subset, still subject to the same
            // native exchange/travel evaluation. Never change held fronts.
            let mut profiles=BTreeMap::new();
            for u in fighters.iter().filter(|u|eligible.contains(&u.entity_id)){
                let mut m=super::Mix::default();
                super::add_live_profile(&mut m,rules,obs,u);
                profiles.insert(u.entity_id,m);
            }
            let combine=|a:super::Mix,b:super::Mix|super::Mix{
                soft:a.soft.saturating_add(b.soft),hard:a.hard.saturating_add(b.hard),..a
            };
            let plain=subset.iter().fold(super::Mix::default(),|m,a|
                combine(m,profiles.get(&a.id).copied().unwrap_or_default())).balance();
            let mut mixed=Vec::<region::Actor>::new();
            let mut covered=super::Mix::default();
            while mixed.len()<subset.len(){
                let next=rows.iter().filter(|a|eligible.contains(&a.id)&&!mixed.iter().any(|b|a.id==b.id))
                    .max_by_key(|a|(combine(covered,profiles.get(&a.id).copied().unwrap_or_default()).balance(),Reverse(a.id)));
                let Some(a)=next else{break;};
                covered=combine(covered,profiles.get(&a.id).copied().unwrap_or_default());
                mixed.push(*a);
            }
            let (alt,ids,r,s)=evaluate(&subset);
            if s.is_some()&&s>=score{q=alt;eligible=ids;ready=r;score=s;}
            if mixed.len()==subset.len()&&covered.balance()>plain{
                let (alt,ids,r,s)=evaluate(&mixed);
                let accepted=s.is_some()&&s>=score;
                if accepted{q=alt;eligible=ids;ready=r;score=s;}
                log::info!("auto play: ap098_cohort_mix {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"target":e.entity_id,"members":mixed.len(),
                    "ordinary_balance":plain,"mixed_balance":covered.balance(),
                    "accepted_quote":accepted,"candidate_score":s,"retained_score":score
                }));
            }
        }
        let entry_count=rows.iter().filter(|a|a.entry.is_some()).count();
        let known_entries=rows.iter().filter(|a|a.entry.is_some_and(|v|!v.pressure.unknown)
            &&a.current.is_some_and(|v|!v.unknown)&&!a.outgoing.unknown&&a.outgoing.per90>0).count();
        physical_rows.insert(e.entity_id,rows);
        stock_options.push(serde_json::json!({"target":e.entity_id,"verdict":format!("{:?}",q.verdict),
            "fighter_scan_limit":considered,"fighters_checked":checked,"route_qualified":fighters.len(),
            "entry_count":entry_count,"known_entries":known_entries,
            "eligible":q.admitted,"ready":ready,"rate":q.modeled_rate,"repair":q.repair_rate,
            "ticks":q.useful_ticks,"risk_value":q.value_at_risk,"score":score,
            "travel_upper":cohort_travel(brain,rules,obs,physical_rows.get(&e.entity_id)
                .map(Vec::as_slice).unwrap_or(&[]),&eligible)}));
        let Some(score)=score.filter(|&s|s>0) else{continue;};
        let window=past.filter(|p|p.target==e.entity_id&&p.window.live(now)).map_or_else(||
            Window::new(now,EXCHANGE_WINDOW),|p|p.window);
        // A local defensive response can temporarily remove a member
        // from the primary quote. Keep its exact live stock duty while the
        // existing front remains useful; L3 decides its local method.
        if held.is_some_and(|p|!p.preparing()){
            if let Some(d)=brain.director.l1.council.demand(now,Goal::Attack(e.entity_id)){
                let mut retained:BTreeSet<_>=brain.procurement.stock_leases().filter(|l|l.demand==d)
                    .map(|l|l.actor).filter(|&id|obs.owns_object(id)&&!obs.owned_by_hand(id)
                        &&obs.observed_object_cell(id).is_some()).collect();
                for actor in eligible.iter().copied(){if retained.len()<16{retained.insert(actor);}}
                // A quote's actual contributors cannot be replaced by
                // stale leased actors just to preserve an old headcount.
                if eligible.is_subset(&retained){eligible=retained;}
            }
        }
        let candidate=Front{target:e.entity_id,phase:Phase::Exploit,required:count(eligible.len()),
            stock:eligible,provider:None,product:None,quote:None,window,value:val,score,paid:0,last_seen:now,unquoted_since:None};
        if best.as_ref().is_none_or(|p|(score,Reverse(e.entity_id))>(p.score,Reverse(p.target))){best=Some(candidate);}
    }
    let screen_rejections:BTreeMap<_,_>=["NativeIneligible","Deployed","TargetRoute",
        "ApproachDanger","RegionalRisk","UnsupportedTrade","StockRoute"].into_iter()
        .zip(screen_rejections).filter(|&(_,n)|n>0).collect();
    log::info!("auto play: ap043_offensive_review {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"options":stock_options,
        "selected":best.as_ref().map(|p|(p.target,p.required)),"committed":held.map(|p|(p.target,p.required)),
        "visible_target_candidates":ranked.len(),"local_slots_outside_old_shortlist":local_added,
        "ap111_screen":{"rejections":screen_rejections,"ready_stock":ready_stock_access,
            "approach_stock":approach_stock_access}}));
    if local_added>0{
        log::info!("auto play: ap105_target_review {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"ranked":ranked.len(),
            "local_replacements":local_added,"assessed":candidates.len(),
            "selected":best.as_ref().map(|p|p.target),
            "selected_from_local_tail":best.as_ref().is_some_and(|p|shortlist.iter().any(|&i|
                i>=TARGET_LIMIT&&ranked[i].0.entity_id==p.target))
        }));
    }
    if best.is_some(){return best;}
    // An already committed, released front is reviewed by L3, not converted
    // into speculative replacement purchases because the local quote fell.
    if let Some(old)=held.filter(|p|!p.preparing()){
        let mut p=old.clone();p.phase=Phase::Continue;p.stock=retained_stock(brain,obs,old);
        p.product=None;p.quote=None;return Some(p);
    }
    if buy_allowed{
        let mut query=Query::new(obs,rules,QueryBudget::new(512));
        let mut types:Vec<_>=catalog.iter().copied().filter(|r|fits(rules,r.ty,r.traits,C::LineCombat)
            &&obs.can_build(rules,r.ty,true)==CanBuild::Yes).collect();
        // Diverse bounded shortlist: inexpensive, long reach, and higher
        // strength-per-credit; current weapon/route quote is decisive later.
        types.sort_by_key(|r|(r.price,r.key));
        let mut shortlist:Vec<_>=types.iter().take(12).copied().collect();
        types.sort_by_key(|r|(Reverse(r.reach),r.price,r.key));
        for row in types.iter().take(8){if !shortlist.iter().any(|r|r.key==row.key){shortlist.push(*row);}}
        types.sort_by_key(|r|(Reverse(u64::try_from(r.ty.strength.max(0)).unwrap_or(0).saturating_mul(1000)/r.price.max(1)),r.key));
        for row in types.iter().take(8){if !shortlist.iter().any(|r|r.key==row.key){shortlist.push(*row);}}
        if let Some(key)=held.and_then(|p|p.provider){
            if let Some(row)=catalog.iter().find(|r|r.key==key){
                if !shortlist.iter().any(|r|r.key==key){shortlist.insert(0,*row);}
            }
        }
        for &e in candidates.iter().filter(|e|building_target(rules,obs,**e)
            &&held.is_none_or(|p|p.target==e.entity_id)
            &&brain.director.l1.exhausted_front.is_none_or(|(id,until)|id!=e.entity_id||now>=until))
            .take(PREP_LIMIT){
            for row in &shortlist{
                if held.is_some_and(|p|p.provider!=Some(row.key)){continue;}
                let Some(mut fire)=query.prospective_fire_for(row.key,e.entity_id).value else{continue;};
                if fire.unknown||fire.per90==0{
                    let Some(mobile)=super::super::regional_advantage::mobile_primary(rules,obs,row.ty,e)else{continue;};
                    fire=mobile;
                }
                let Some(report)=query.prerequisites_for(row.key).value else{continue;};
                let product=read_product(row.key,fire.per90.saturating_mul(100)/row.price.max(1),&report);
                let Some(p)=assembly_quote(brain,rules,obs,e,*row,product,region,visible,fire,physical_rows.get(&e.entity_id).map_or(&[][..],|rows|rows.as_slice()),f,past.filter(|p|p.window.live(now)))else{continue;};
                let key=(p.score,Reverse(p.quote.map_or(u64::MAX,|q|q.time.latest())),Reverse(p.target),Reverse(row.key));
                if best.as_ref().is_none_or(|old|key>(old.score,Reverse(old.quote.map_or(u64::MAX,|q|q.time.latest())),
                    Reverse(old.target),Reverse(old.provider.expect("prepared candidate")))){best=Some(p);}
            }
        }
    }
    if best.is_none(){
        // Continue a bounded existing assembly even if funding/visibility is
        // temporarily missing. This is stock-only: do not authorize purchase
        // and do not move the absolute window.
        if let Some(old)=held.filter(|p|p.preparing()){
            let in_flight=old.provider.and_then(|key|
                brain.director.l1.council.demand(now,Goal::Attack(old.target)).map(|d|
                    brain.procurement.purchase_progress(d,key,old.window.started,obs).0)).unwrap_or(false);
            // Quoted assembly becomes a deliberate bounded wait, not a
            // frozen one-unit "army". A real paid delivery can continue
            // inside the original window; no speculative extension.
            let since=model::unquoted_wait(old.window,old.unquoted_since,now,in_flight)?;
            let mut p=old.clone();p.stock=retained_stock(brain,obs,old);
            p.product=None;p.quote=None;p.unquoted_since=Some(since);return Some(p);
        }
    }
    best
}

/// No viable exact front: allow a deliberate response reserve if there is
/// an exposed income commitment and enough real measured cash/funding.
pub(super) fn readiness_evidence(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,signals:Signals,
    visible:&[EnemyEntity],catalog:&[Catalog<'_>],free:i32,existing:u32,front_threats:u32,mix:super::Mix)->Option<model::Readiness>{
    let f=funding(brain,rules,obs,signals,free);
    let sites=count(obs.own_entities().filter(|e|e.health>0&&obs.observed_object_cell(e.entity_id).is_some()
        &&obs.object_type(rules,e.type_id).is_some_and(|ty|ty.category==ObjectCategory::Building
            &&(ty.resource_destination||ty.produce_cash_amount>0))).count());
    let threats=count(visible.iter().filter(|e|obs.is_hostile(e.entity_id)
        &&obs.object_type(rules,e.type_id).is_some_and(|ty|
            matches!(ty.category,ObjectCategory::Infantry|ObjectCategory::Vehicle)&&!ty.naval&&!flying(ty)
            &&super::super::orders::is_combat_unit(rules,ty))
        &&brain.census.home_cells.iter().any(|&at|cell_distance(at,e.cell)<=36)).take(6).count());
    let mut prices:Vec<_>=catalog.iter().filter(|r|r.price>0&&super::ordinary_profile(r.ty)&&fits(rules,r.ty,r.traits,C::LineCombat)
        &&obs.can_build(rules,r.ty,true)==CanBuild::Yes&&obs.current_producer(rules,r.ty).is_some())
        .map(|r|r.price).collect();
    prices.sort_unstable();
    let price=*prices.get(prices.len()/2)?;
    let (foot,mobile)=(mix.foot,mix.mobile);
    let mobility_gap=foot>=3&&mobile.saturating_mul(2)<foot&&catalog.iter().any(|r|{
        let (soft,hard,_)=super::response_profile(rules,r.ty);
        super::ordinary_profile(r.ty)&&r.price.saturating_mul(3)<=f.free&&super::mobile_response(rules,r.ty,soft,hard)
            &&fits(rules,r.ty,r.traits,C::LineCombat)&&obs.can_build(rules,r.ty,true)==CanBuild::Yes
            &&obs.current_producer(rules,r.ty).is_some()
    });
    Some(model::Readiness{sites,threats:threats.saturating_add(if f.income_per_900.is_some(){front_threats}else{0}).min(6),existing,unit_cost:price,
        working_income:cash_backed_income(brain,rules,obs,signals),measured_income:f.income_per_900.is_some(),funding:f,mobility_gap})
}


// AP109: only currently legal ordinary products on a witnessed spare
// ground line may express a one-unit capital opportunity. L1 does not
// assume per-factory mod capacity, speculative prerequisite chains, or
// the success of any future command. Existing product ranking and producer
// route/admission checks still run in the common portfolio and L2.
pub(super) fn capacity_products(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    catalog:&[Catalog<'_>],evidence:model::Readiness,delivery_pending:bool)
    ->(Option<u32>,BTreeSet<Provider>){
    use crate::sim::production::{category_for_object,ProductionCategory};
    let mut threshold=None;
    let mut products=BTreeSet::new();
    if rules.general.per_factory_queues||!obs.forces_enabled()||!obs.production_enabled()
        ||obs.power_blackout_active()||obs.power_balance()<0||delivery_pending{return (None,products);}
    let key=super::decision::NeedKey{capability:C::LineCombat,area:super::Area::Field};
    let spare=|line|brain.investment.observed_idle(obs.tick(),line)
        &&super::super::procurement::line_available(&brain.procurement,obs,line);
    let infantry=spare(ProductionCategory::Infantry);
    let vehicle=spare(ProductionCategory::Vehicle);
    if !infantry&&!vehicle{return (None,products);}
    for r in catalog.iter().filter(|r|super::ordinary_profile(r.ty)&&fits(rules,r.ty,r.traits,C::LineCombat)){
        let idle=match category_for_object(r.ty){
            ProductionCategory::Infantry=>infantry,
            ProductionCategory::Vehicle=>vehicle,
            _=>false,
        };
        if !idle{continue;}
        if obs.in_production(rules,r.key.type_id)
            ||!brain.procurement.retry_allowed(obs.tick(),key,r.key){continue;}
        let Some(quote)=super::native_ready(rules,obs,r.key,1)else{continue;};
        if quote.price!=r.price{continue;}
        let Some(ticks)=quote.base_ticks else{continue;};
        let line=category_for_object(r.ty);
        let Some(n)=model::capacity_increment(evidence,r.price,brain.investment.underused(obs.tick(),line),delivery_pending)
            .or_else(||model::idle_production_increment(evidence,r.price,ticks,idle,delivery_pending))else{continue;};
        let (soft,hard,_)=super::response_profile(rules,r.ty);
        if soft==0&&hard==0{continue;}
        threshold=Some(n);
        products.insert(r.key);
    }
    (threshold,products)
}
