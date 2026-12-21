//! AP050 L1 joint protection adapter. Quote every selected, actually leased
//! parent first, then compete for physical stock in the portable selector.
//! No reservation, order, fictional damage or speculative capture purchase.
use super::*;
use super::super::{front_support as host,regional_advantage::{self,Field}};
use vera20k_skylyn_core::{demand::Purpose,knowledge::support::{self,MAX_GUARDS}};

pub(super) fn need(plan:&host::Plan,buy:bool)->Need{
    Need{goal:Goal::SupportFront(plan.front),key:decision::NeedKey{
        capability:C::CombatSupport,area:Area::Target(plan.front)},purpose:Purpose::Defense,
        threshold:plan.required,max_new:u32::from(buy),priority:match plan.parent{Goal::Capture(_)=>100,Goal::Breach(_)=>94,_=>89},
        window:Some(plan.duration),requires_forces:true}
}

fn available(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&super::super::census::Unit,
    front:u64,primary:&BTreeSet<u64>)->bool{
    !primary.contains(&u.entity_id)&&regional_advantage::usable(brain,obs,u)&&u.health_permille>=650
        &&brain.tracked.tasks.get(u.entity_id).is_none()&&!brain.joint_ops.reserves(u.entity_id)
        &&brain.tasking.goal(u.entity_id).is_none_or(|g|g==Goal::SupportFront(front)
            ||matches!(g,Goal::Muster|Goal::Reserve|Goal::MobileStandby|Goal::Rebuild|Goal::SupportFront(_)|Goal::ProtectIncome(_))
                &&obs.attack_target(u.entity_id).is_none())
        &&(obs.attack_target(u.entity_id).is_none()||brain.tasking.matches(u.entity_id,Goal::SupportFront(front)))
        &&obs.object_type(rules,u.type_id).is_some_and(|t|fits(rules,t,u.traits,C::CombatSupport))
}

struct Draft{
    plan:host::Plan,
    opponents:Vec<host::Opponent>,
    rows:Vec<support::Candidate>,
    scouts:Vec<u64>,
    quiet:Vec<u64>,
    joining:Vec<u64>,
    residual:BTreeMap<u64,u64>,
}
fn purchase(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,catalog:&[Catalog<'_>],
    field:&Field,free:i32,plan:&mut host::Plan,opponents:&[host::Opponent],residual:&BTreeMap<u64,u64>){
    let now=obs.tick();
        let mut query=Query::new(obs,rules,QueryBudget::new(320));
        let mut types:Vec<_>=catalog.iter().copied().filter(|r|
            !r.traits.scout&&fits(rules,r.ty,r.traits,C::CombatSupport)&&obs.can_build(rules,r.ty,true)==CanBuild::Yes
            &&r.price>0&&r.price<=free as u64
            &&super::super::procurement::line_available(&brain.procurement,obs,
                crate::sim::production::category_for_object(r.ty))).collect();
        types.sort_by_key(|r|(r.price,r.key));
        let mut shortlist:Vec<_>=types.iter().take(16).copied().collect();
        types.sort_by_key(|r|(Reverse(r.reach),r.price,r.key));
        for &r in types.iter().take(8){if !shortlist.iter().any(|s|s.key==r.key){shortlist.push(r);}}
        // Pure AA must not be lost behind a long cheap ground-unit list.
        for &r in types.iter().filter(|r|positive_air(rules,r.ty)).take(8){
            if !shortlist.iter().any(|s|s.key==r.key){shortlist.push(r);}
        }
        let mut best=None;
        for r in shortlist{
            let mut exits:Vec<_>=obs.eligible_producers(rules,r.ty).into_iter().take(8)
                .filter(|&producer|obs.owns_object(producer)&&!obs.owned_by_hand(producer))
                .flat_map(|producer|super::super::orders::building_perimeter(rules,obs,producer)).collect();
            exits.retain(|&at|obs.is_cell_visible(at.0,at.1)&&obs.is_ground_walkable(at.0,at.1)
                &&host::route(obs,r.ty,at,plan.anchor.cell));
            exits.sort_by_key(|&at|(cell_distance(at,plan.anchor.cell),at));
            if exits.is_empty(){continue;}
            let Some(q)=query.prerequisites_for(r.key).value else{continue;};
            let mut product=read_product(r.key,0,&q);
            if product.readiness!=Readiness::Ready||product.price>free as u64{continue;}
            let Some(ticks)=product.base_ticks else{continue;};
            for &e in opponents{
                let left=residual.get(&e.quote.target).copied().unwrap_or(0);
                if left<e.quote.hp.div_ceil(3){continue;}
                let Some(mut fire)=query.prospective_fire_for(r.key,e.quote.target).value else{continue;};
                if fire.unknown||fire.per90==0{
                    let Some(f)=regional_advantage::mobile_primary(rules,obs,r.ty,e.contact)else{continue;};fire=f;
                }
                let Some(f)=host::product_direct(rules,obs,r.ty,e.contact,fire)else{continue;};
                let Some((loss,travel))=exits.iter().take(2).filter_map(|&at|
                    host::projected(rules,obs,r.ty,at,&plan.anchor,e,f,field)).min()else{continue;};
                let arrival=(ticks.saturating_mul(3)/2).saturating_add(travel).saturating_add(30);
                if arrival>900||e.deadline.is_some_and(|t|arrival.saturating_add(support::WINDOW)>t){continue;}
                let Some(score)=support::purchase(e.quote,left,f.output90_milli,loss,product.price,
                    arrival,plan.until.saturating_sub(now))else{continue;};
                if score==0{continue;}
                product.suitability=score;
                let key=(score,Reverse(product.price),Reverse(arrival),Reverse(r.key));
                if best.as_ref().is_none_or(|(old,_,_,_,_)|key>*old){
                    best=Some((key,product,arrival,e.quote.exposed,e.quote.target));
                }
            }
        }
        if let Some((_,p,arrival,utility,target))=best{
            plan.required+=1;plan.product=Some(p);plan.arrival=Some(arrival);plan.utility=utility;plan.purchase_target=Some(target);
        }
}

/// Prepare exact parent evidence only after current L1 base goals are known.
/// The parent demand is the live revision which actually owns the anchor.
pub(super) fn review_all(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity],
    catalog:&[Catalog<'_>],field:&Field,free:i32,buy_allowed:bool,goals:&[Need],assets:&[Asset],
    reserved_primary:&BTreeSet<u64>)->BTreeMap<u64,host::Plan>{
    let now=obs.tick();
    let council=brain.director.l1.council();
    let mut drafts=Vec::new();
    // Do not borrow actual members of any selected primary, nor a newly
    // modeled attack actor or an exact planned income guard.
    let mut reserved=reserved_primary.clone();
    if let Some(f)=brain.director.l1.front.as_ref(){reserved.extend(f.stock.iter().copied());}
    let primary_demands:BTreeSet<_>=council.records().filter(|r|
        !matches!(r.need.goal,Goal::Muster|Goal::Reserve|Goal::MobileStandby|Goal::Rebuild
            |Goal::Survey|Goal::SupportFront(_)))
        .filter_map(|r|council.demand(now,r.need.goal)).collect();
    reserved.extend(brain.procurement.stock_leases().filter(|l|primary_demands.contains(&l.demand)
        &&!matches!(brain.tasking.goal(l.actor),Some(Goal::ProtectIncome(_)))
        ||reserved_primary.contains(&l.actor)).map(|l|l.actor));
    for need in goals.iter().filter(|n|matches!(n.goal,Goal::Breach(_))){
        let mut stock:Vec<_>=brain.census.units.iter().filter(|u|
            super::super::supply::stock_qualified(brain,rules,obs,*need,u,visible)).collect();
        let Goal::Breach(target)=need.goal else{continue;};
        stock.sort_by_key(|u|(!super::super::siege_work::ready(rules,obs,u,target,visible),
            super::super::siege_work::post(rules,obs,u,target,visible,None)
                .map_or(i32::MAX,|at|cell_distance(u.cell,at)),Reverse(u.health_permille),u.entity_id));
        reserved.extend(stock.into_iter().take(need.threshold as usize).map(|u|u.entity_id));
    }
    let mut parents:Vec<_>=goals.iter().filter_map(|n|{
        let site=match n.goal{
            Goal::Attack(site)=>site,
            Goal::Breach(site)=>site,
            Goal::Capture(site) if !obs.owns_object(site)&&obs.observed_object_cell(site).is_some()
                &&obs.entity_type(rules,site).is_some_and(|t|t.produce_cash_amount>0||t.produce_cash_startup>0
                    ||super::super::asset_ops::immediate_public(rules,t))=>site,
            _=>return None
        };
        let parent=council.demand(now,n.goal)?;
        let record=council.records().find(|r|r.need.goal==n.goal)?;
        let (started,until)=if let Goal::Attack(_)=n.goal{
            let f=brain.director.l1.front.as_ref().filter(|f|f.target==site&&!f.preparing()&&f.window.live(now))?;
            (f.window.started,f.window.until)
        }else{
            let until=record.deadline?;
            (until.saturating_sub(record.need.window.unwrap_or(360)),until)
        };
        if now>=until||brain.director.l1.goal_paused(now,Goal::SupportFront(site)){return None;}
        Some((Reverse(n.priority),site,n.goal,parent,started,until))
    }).collect();
    // Parent order bounds work, not allocation priority.
    parents.sort_by_key(|p|(p.0,p.1));
    let mut sites=BTreeSet::new();
    for (_,site,parent,parent_demand,started,until) in parents.into_iter().take(support::MAX_DUTIES){
        if !sites.insert(site){continue;}
        let primary:BTreeSet<_>=brain.procurement.stock_leases().filter(|l|l.demand==parent_demand).map(|l|l.actor).collect();
        if primary.is_empty(){continue;}
        let Some(a)=host::anchor_for(brain,rules,obs,&primary,parent,site)else{continue;};
        if matches!(parent,Goal::Attack(_))&&a.members.len()<2
            &&brain.director.l1.front.as_ref().is_some_and(|f|f.required>1){continue;}
        let opponents=host::opponents(brain,rules,obs,&a,site,visible);
        // Quiet capture escort is an independently justified stock-only
        // tether to an existing engineer, never a fictional threat row.
        let quiet_capture=opponents.is_empty()&&matches!(parent,Goal::Capture(_))
            &&brain.census.base_cell.or(brain.census.rally).is_some_and(|base|
                obs.observed_object_cell(site).is_some_and(|at|cell_distance(base,at)>12));
        if opponents.is_empty()&&!quiet_capture{continue;}
        let stake=if matches!(parent,Goal::Capture(_)){
            assets.iter().find(|a|a.target==site).map_or(0,|a|{
                let own=a.own_net.map_or(0,|v|v.low().max(0) as u64);
                let denial=a.denial.map_or(0,|v|v.low().max(0) as u64);
                own.saturating_add(denial)
            })
        }else{0};
        let old=brain.director.l1.support.get(&site).filter(|p|p.parent==parent
            &&p.parent_demand==parent_demand&&p.started==started&&p.live(site,now));
        let demand=council.demand(now,Goal::SupportFront(site));
        let arrived=old.and_then(|p|p.product).zip(demand).map_or_else(BTreeSet::new,|(prod,d)|
            brain.procurement.arrivals_for(d,prod.key,started,obs));
        let pending=old.and_then(|p|p.product).filter(|prod|
            demand.is_some_and(|d|brain.procurement.purchase_progress(d,prod.key,started,obs).0)
            ||arrived.iter().any(|&id|brain.census.factory_handoffs.contains_key(&id)
                ||brain.census.unit(id).is_none_or(|u|!u.controllable()||u.in_service())));
        let mut joining:Vec<_>=arrived.iter().copied().chain(old.into_iter()
            .flat_map(|p|p.stock.iter().copied()).filter(|&id|demand.is_some_and(|d|
                brain.procurement.stock_owner(id)==Some(d)))).collect();
        joining.sort_by_key(|id|(!arrived.contains(id),*id));joining.dedup();
        let mut units:Vec<_>=brain.census.units.iter().filter(|u|!reserved.contains(&u.entity_id)
            &&cell_distance(u.cell,a.cell)<=24&&(available(brain,rules,obs,u,site,&primary)
                ||matches!(parent,Goal::Capture(_))&&u.traits.scout
                    &&cell_distance(u.cell,a.cell)<=host::FOLLOW_RADIUS+2
                    &&brain.tasking.goal(u.entity_id)==Some(Goal::Survey)
                    &&regional_advantage::usable(brain,obs,u)&&u.health_permille>=700
                    &&brain.tracked.tasks.get(u.entity_id).is_none()
                    &&!brain.joint_ops.reserves(u.entity_id)&&obs.attack_target(u.entity_id).is_none())).collect();
        units.sort_by_key(|u|(!old.is_some_and(|p|p.stock.contains(&u.entity_id)),
            cell_distance(u.cell,a.cell),u.entity_id));units.truncate(32);
        let mut rows=Vec::new();let mut scouts=Vec::new();let mut quiet=Vec::new();
        for u in units{
            let idle_scout=u.traits.scout&&brain.tasking.goal(u.entity_id)==Some(Goal::Survey)
                &&!brain.recon.sweeping(u.entity_id)&&obs.attack_target(u.entity_id).is_none()
                &&u.health_permille>=700&&cell_distance(u.cell,a.cell)<=host::FOLLOW_RADIUS+2;
            if quiet_capture&&(available(brain,rules,obs,u,site,&primary)||idle_scout)
                &&host::quiet_capture_guard(brain,rules,obs,u,&a,visible,until.saturating_sub(now)){
                quiet.push(u.entity_id);
            }
            for &e in &opponents{
                if let Some((c,_))=host::candidate(brain,rules,obs,u,&a,e,field,visible){rows.push(c);}
            }
            if matches!(parent,Goal::Capture(_))&&u.traits.scout
                &&cell_distance(u.cell,a.cell)<=host::FOLLOW_RADIUS+2
                &&super::super::safety::safe_attack_leg(rules,obs,u,u.cell,visible)
                &&opponents.iter().any(|e|host::scout_escort(rules,obs,u,e.contact)){
                scouts.push(u.entity_id);
            }
        }
        let plan=host::Plan{parent,parent_demand,stake,front:site,started,until,
            duration:old.map_or(until.saturating_sub(now).max(1),|p|p.duration),
            primary,anchor:a,threats:opponents.iter().map(|t|t.quote.target).collect(),required:0,
            stock:BTreeSet::new(),product:pending,paid:pending.is_some(),arrival:None,utility:0,
            purchase_target:old.and_then(|p|p.purchase_target).filter(|_|pending.is_some())};
        drafts.push(Draft{plan,opponents,rows,scouts,quiet,joining,residual:BTreeMap::new()});
    }
    let mut duties=Vec::new();let mut threats=Vec::new();let mut offers=Vec::new();
    for d in &drafts{
        let p=&d.plan;
        duties.push(support::Duty{site:p.front,remaining:p.until.saturating_sub(now),
            seats:MAX_GUARDS-usize::from(p.paid),stake:p.stake});
        for e in &d.opponents{
            threats.push(support::LocalThreat{site:p.front,threat:e.quote,horizon:e.deadline.unwrap_or(support::WINDOW)});
        }
        for &c in &d.rows{
            offers.push(support::Offer{site:p.front,candidate:c,
                incumbent:brain.director.l1.support.get(&p.front).is_some_and(|old|old.parent_demand==p.parent_demand&&old.stock.contains(&c.actor))});
        }
    }
    let paid=drafts.iter().filter(|d|d.plan.paid).count();
    let cap=support::MAX_JOINT_GUARDS.saturating_sub(paid);
    let coverage=support::select_joint(&duties,&threats,&offers,&reserved,cap);
    let mut used=reserved.clone();
    for choice in &coverage.assigned{
        if let Some(d)=drafts.iter_mut().find(|d|d.plan.front==choice.site){
            d.plan.stock.insert(choice.choice.actor);used.insert(choice.choice.actor);
        }
    }
    let mut allocated=coverage.assigned.len();
    // Non-DPS scout work is an independent local ability quote, never an
    // extra contribution to direct pressure. Consider the most valuable
    // remaining capture first, and never duplicate the same hostile response.
    drafts.sort_by_key(|d|(Reverse(d.plan.stake),d.plan.front));
    let mut special_contacts=BTreeSet::new();
    for d in &mut drafts{
        let p=&mut d.plan;
        d.residual=d.opponents.iter().map(|e|(e.quote.target,
            coverage.residual.get(&e.quote.target).copied().unwrap_or(0).min(
                coverage.local_residual.get(&(p.front,e.quote.target)).copied().unwrap_or(0)))).collect();
        if allocated<cap&&p.stock.len()+usize::from(p.paid)<MAX_GUARDS{
            if let Some((id,target))=d.scouts.iter().filter(|id|!used.contains(*id)).find_map(|&id|{
                let u=brain.census.unit(id)?;
                d.opponents.iter().filter(|e|!special_contacts.contains(&e.quote.target)
                    &&d.residual.get(&e.quote.target).copied().unwrap_or(0)>0
                    &&host::scout_escort(rules,obs,u,e.contact)).find_map(|e|{
                        // A dog may close only a safe tethered leg; require
                        // a plausible arrival before current exposure ends.
                        let ty=obs.object_type(rules,u.type_id)?;
                        let local=obs.engage(rules,id,e.quote.target)==crate::sim::control::observation::Engage::Ready;
                        let travel=if local{0}else{super::super::action_tools::travel_time(ty,u.cell,p.anchor.cell)?.latest()};
                        (travel<e.deadline.unwrap_or(support::WINDOW).min(p.until.saturating_sub(now)))
                            .then_some((id,e.quote.target))
                    })
            }){
                p.stock.insert(id);used.insert(id);special_contacts.insert(target);allocated+=1;
            }
        }
        // Existing paid/delivered or leased transit stock has a place only
        // for a still-uncovered compatible threat. Walking is not pressure.
        for &id in &d.joining{
            if allocated>=cap||p.stock.len()+usize::from(p.paid)>=MAX_GUARDS{break;}
            if used.contains(&id){continue;}
            let Some(u)=brain.census.unit(id)else{continue;};
            let Some(ty)=obs.object_type(rules,u.type_id)else{continue;};
            let Some(eta)=super::super::action_tools::travel_time(ty,u.cell,p.anchor.cell)else{continue;};
            if !available(brain,rules,obs,u,p.front,&p.primary)||cell_distance(u.cell,p.anchor.cell)<=host::FOLLOW_RADIUS
                ||eta.latest()>=p.until.saturating_sub(now)||!host::route(obs,ty,u.cell,p.anchor.cell)
                ||!d.opponents.iter().any(|e|d.residual.get(&e.quote.target).copied().unwrap_or(0)>0
                    &&eta.latest()<e.deadline.unwrap_or(u64::MAX)&&host::direct(rules,obs,u,e.contact).is_some()){continue;}
            p.stock.insert(id);used.insert(id);allocated+=1;
        }
        p.required=count(p.stock.len())+u32::from(p.paid);
    }
    // Only after every witnessed threat has competed for stock may a
    // quiet engineering trip borrow a guard. Maintain a shared floor of
    // two uncommitted conventional bodies; no escort purchase, no duplicate
    // actor, no extension of the parent deadline.
    let free_line_ids:BTreeSet<_>=brain.census.units.iter().filter(|u|!used.contains(&u.entity_id)
        &&regional_advantage::usable(brain,obs,u)&&u.health_permille>=650
        &&brain.tracked.tasks.get(u.entity_id).is_none()&&!brain.joint_ops.reserves(u.entity_id)
        &&obs.attack_target(u.entity_id).is_none()
        &&brain.tasking.goal(u.entity_id).is_none_or(|g|
            matches!(g,Goal::Muster|Goal::Reserve|Goal::MobileStandby|Goal::Rebuild))
        &&obs.object_type(rules,u.type_id).is_some_and(|ty|fits(rules,ty,u.traits,C::LineCombat)))
        .map(|u|u.entity_id).collect();
    let mut spare=free_line_ids.len();
    for d in &mut drafts{
        let p=&mut d.plan;
        if allocated>=cap||p.required>0||d.quiet.is_empty(){continue;}
        // Quiet escorts may reuse their own previous physical lease even
        // with exactly two free line bodies, but a new conventional escort
        // must leave both in the pool. Scouts are not counted as line stock.
        let incumbent=brain.director.l1.support.get(&p.front).filter(|old|
            old.parent_demand==p.parent_demand&&old.started==p.started);
        let Some((id,consumes_line,scout_only))=d.quiet.iter().filter(|id|!used.contains(*id)).filter_map(|&id|{
            let occupies_free_line=free_line_ids.contains(&id);
            let u=brain.census.unit(id)?;
            // An idle scout is not a conventional line body. Keep an exact
            // active survey or other native task untouched; a nearby idle
            // scout or existing escort may help even before two tanks exist.
            let scout_only=u.traits.scout&&!occupies_free_line&&!brain.recon.sweeping(id)
                &&brain.tasking.goal(id).is_none_or(|g|g==Goal::SupportFront(p.front)
                    ||matches!(g,Goal::Survey|Goal::MobileStandby|Goal::Muster|Goal::Reserve))
                &&u.health_permille>=700&&p.until.saturating_sub(now)>60
                &&cell_distance(u.cell,p.anchor.cell)<=host::FOLLOW_RADIUS+2;
            (scout_only||support::quiet_escort_allowed(spare,occupies_free_line,p.until.saturating_sub(now)))
                .then_some((id,occupies_free_line,scout_only))
        }).min_by_key(|&(id,_,scout_only)|(!incumbent.is_some_and(|old|old.stock.contains(&id)),!scout_only,
            brain.census.unit(id).map_or(i32::MAX,|u|cell_distance(u.cell,p.anchor.cell)),id))else{continue;};
        p.stock.insert(id);p.required=1;used.insert(id);allocated+=1;
        spare=spare.saturating_sub(usize::from(consumes_line));
        if scout_only&&spare<2{
            log::info!("auto play: ap083_scout_escort {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"site":p.front,"actor":id,
                "protected":p.anchor.members,"started":p.started,"free_line_after":spare,
                "consumes_line":false}));
        }else{
        log::info!("auto play: ap080_quiet_escort {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"site":p.front,
            "actor":id,"protected":p.anchor.members,"anchor":p.anchor.cell,
            "started":p.started,"remaining":p.until.saturating_sub(now),"free_line_after":spare,
            "incumbent":incumbent.is_some_and(|old|old.stock.contains(&id))}));
        }
    }
    // AP048's one optional ordinary-front paid tranche stays separate.
    // No buying for engineering/siege escorts or for another already-covered contact.
    for d in &mut drafts{
        let p=&mut d.plan;
        if allocated<cap&&matches!(p.parent,Goal::Attack(_))&&!p.paid&&buy_allowed&&free>0
            &&brain.director.l1.support_purchase_window!=Some((p.front,p.started))
            &&p.stock.len()<MAX_GUARDS{
            purchase(brain,rules,obs,catalog,field,free,p,&d.opponents,&d.residual);
        }
    }
    if !drafts.is_empty(){log::info!("auto play: ap050_support_joint {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"reserved":reserved,"cap":cap,"used":allocated,
        "choices":coverage.assigned.iter().map(|c|serde_json::json!({"site":c.site,"actor":c.choice.actor,
            "target":c.choice.target,"pressure":c.choice.pressure,"score":c.choice.score,"travel":c.travel,
            "horizon":c.horizon})).collect::<Vec<_>>(),
        "contacts":threats.iter().map(|t|serde_json::json!({"site":t.site,"target":t.threat.target,
            "hp":t.threat.hp,"responding90":t.threat.responding90,"exposed":t.threat.exposed,
            "horizon":t.horizon.min(support::WINDOW).min(duties.iter().find(|d|d.site==t.site).map_or(0,|d|d.remaining)),
            "residual":coverage.residual.get(&t.threat.target)})).collect::<Vec<_>>(),
        "plans":drafts.iter().filter(|d|d.plan.required>0).map(|d|serde_json::json!({
            "site":d.plan.front,"parent":format!("{:?}",d.plan.parent),"primary":d.plan.primary,
            "protected":d.plan.anchor.members,"stock":d.plan.stock,"stake":d.plan.stake,
            "required":d.plan.required,"paid":d.plan.paid,"purchase":d.plan.product.is_some()&&!d.plan.paid,
            "until":d.plan.until,"started":d.plan.started
        })).collect::<Vec<_>>()
    }));}
    drafts.into_iter().filter(|d|d.plan.required>0).map(|d|(d.plan.front,d.plan)).collect()
}
