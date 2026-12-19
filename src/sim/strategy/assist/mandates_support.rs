//! AP048 L1 selection: support is its own bounded, exact demand. It does not
//! raise the primary attack threshold or promise suppression of enemy guns.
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
            ||matches!(g,Goal::Muster|Goal::Reserve|Goal::MobileStandby|Goal::Rebuild)
                &&obs.attack_target(u.entity_id).is_none())
        &&(obs.attack_target(u.entity_id).is_none()||brain.tasking.matches(u.entity_id,Goal::SupportFront(front)))
        &&obs.object_type(rules,u.type_id).is_some_and(|t|fits(rules,t,u.traits,C::CombatSupport))
}

pub(super) fn review(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity],
    catalog:&[Catalog<'_>],field:&Field,free:i32,buy_allowed:bool)->Option<host::Plan>{
    let now=obs.tick();let front=brain.director.l1.front.as_ref()?;
    // A preparation quote prices the *whole* line gap. Do not quietly
    // consume that capital on a second purchase or count projected allies.
    if front.preparing()||!front.window.live(now)||!obs.visible_enemy_contains(front.target)
        ||brain.director.l1.task_blocked.get(&Goal::SupportFront(front.target)).is_some_and(|&until|now<until){return None;}
    let mut primary=front.stock.clone();
    let parent=brain.director.l1.council.demand(now,Goal::Attack(front.target));
    if let Some(d)=parent{
        primary.extend(brain.procurement.stock_leases().filter(|l|l.demand==d).map(|l|l.actor));
    }
    let a=host::anchor(brain,rules,obs,&primary,front.target)?;
    if a.members.len()<2&&front.required>1{return None;}
    let opponents=host::opponents(brain,rules,obs,&a,front.target,visible);
    if opponents.is_empty(){return None;}
    let threats:Vec<_>=opponents.iter().map(|e|e.quote).collect();
    let old=brain.director.l1.support.as_ref().filter(|p|
        p.parent==Goal::Attack(front.target)&&p.front==front.target&&p.started==front.window.started&&p.live(front.target,now));
    let same_window=brain.director.l1.support_purchase_window==Some((front.target,front.window.started));
    let demand=brain.director.l1.council.demand(now,Goal::SupportFront(front.target));
    let arrived=old.and_then(|p|p.product).zip(demand).map_or_else(BTreeSet::new,|(prod,d)|
        brain.procurement.arrivals_for(d,prod.key,front.window.started,obs));
    let pending=old.and_then(|p|p.product).filter(|prod|
        demand.is_some_and(|d|brain.procurement.purchase_progress(d,prod.key,front.window.started,obs).0)
        ||arrived.iter().any(|&id|brain.census.factory_handoffs.contains_key(&id)
            ||brain.census.unit(id).is_none_or(|u|!u.controllable()||u.in_service())));
    let mut units:Vec<_>=brain.census.units.iter().filter(|u|
        available(brain,rules,obs,u,front.target,&primary)&&cell_distance(u.cell,a.cell)<=24).collect();
    units.sort_by_key(|u|(!old.is_some_and(|p|p.stock.contains(&u.entity_id)),
        cell_distance(u.cell,a.cell),u.entity_id));units.truncate(32);
    let mut rows=Vec::new();
    for u in units{for &e in &opponents{
        if let Some((c,_))=host::candidate(brain,rules,obs,u,&a,e,field,visible){rows.push(c);}
    }}
    let coverage=support::select(&threats,&rows,&primary,MAX_GUARDS-usize::from(pending.is_some()));
    let mut stock:BTreeSet<_>=coverage.assigned.iter().map(|r|r.actor).collect();
    // Keep an exact already delivered or previously leased guard which
    // must travel to its ally. This is inventory only, never projected
    // coverage of the threat while it is walking.
    let mut transit=BTreeSet::new();
    let mut joining:Vec<_>=arrived.iter().copied().chain(old.into_iter()
        .flat_map(|p|p.stock.iter().copied()).filter(|&id|demand.is_some_and(|d|
            brain.procurement.stock_owner(id)==Some(d)))).collect();
    joining.sort_by_key(|id|(!arrived.contains(id),*id));joining.dedup();
    for id in joining{
        if stock.len()+usize::from(pending.is_some())>=MAX_GUARDS{break;}
        if stock.contains(&id){continue;}
        let Some(u)=brain.census.unit(id)else{continue;};
        if !available(brain,rules,obs,u,front.target,&primary)
            ||cell_distance(u.cell,a.cell)<=host::FOLLOW_RADIUS
            ||cell_distance(u.cell,a.cell).max(0) as u64*24>=front.window.remaining(now)
            ||!obs.object_type(rules,u.type_id).is_some_and(|ty|host::route(obs,ty,u.cell,a.cell))
            ||!opponents.iter().any(|e|coverage.residual.get(&e.quote.target).copied().unwrap_or(0)>0
                &&host::direct(rules,obs,u,e.contact).is_some()){continue;}
        stock.insert(id);transit.insert(id);
    }
    let mut plan=host::Plan{parent:Goal::Attack(front.target),front:front.target,started:front.window.started,until:front.window.until,
        duration:old.map_or_else(||front.window.remaining(now).max(1),|p|p.duration),
        primary,anchor:a,threats:threats.iter().map(|t|t.target).collect(),required:count(stock.len())+u32::from(pending.is_some()),stock,
        product:pending,
        paid:pending.is_some(),arrival:None,utility:0,purchase_target:old.and_then(|p|p.purchase_target).filter(|_|pending.is_some())};
    if pending.is_none()&&buy_allowed&&!same_window&&plan.stock.len()<MAX_GUARDS
        &&parent.is_some()&&free>0{
        // One observed threat, one spare product, at most one selected
        // acquisition per primary window. The common portfolio must still
        // select it. No prerequisite chain or alternate factory speculation.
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
            let Some(producer)=obs.current_producer(rules,r.ty)else{continue;};
            if !obs.owns_object(producer)||obs.owned_by_hand(producer){continue;}
            let mut exits=super::super::orders::building_perimeter(rules,obs,producer);
            exits.retain(|&at|obs.is_cell_visible(at.0,at.1)&&obs.is_ground_walkable(at.0,at.1)
                &&host::route(obs,r.ty,at,plan.anchor.cell));
            exits.sort_by_key(|&at|(cell_distance(at,plan.anchor.cell),at));
            if exits.is_empty(){continue;}
            let Some(q)=query.prerequisites_for(r.key).value else{continue;};
            let mut product=read_product(r.key,0,&q);
            if product.readiness!=Readiness::Ready||product.price>free as u64{continue;}
            let Some(ticks)=product.base_ticks else{continue;};
            for &e in &opponents{
                let left=coverage.residual.get(&e.quote.target).copied().unwrap_or(0);
                if left<e.quote.hp.div_ceil(3){continue;}
                let Some(mut fire)=query.prospective_fire_for(r.key,e.quote.target).value else{continue;};
                if fire.unknown||fire.per90==0{
                    let Some(f)=regional_advantage::mobile_primary(rules,obs,r.ty,e.contact)else{continue;};fire=f;
                }
                let Some(f)=host::product_direct(rules,obs,r.ty,e.contact,fire)else{continue;};
                let Some((loss,travel))=exits.iter().take(2).filter_map(|&at|
                    host::projected(rules,obs,r.ty,at,&plan.anchor,e,f,field)).min()else{continue;};
                let arrival=(ticks.saturating_mul(3)/2).saturating_add(travel).saturating_add(30);
                if arrival>900{continue;}
                let Some(score)=support::purchase(e.quote,left,f.output90_milli,loss,product.price,
                    arrival,front.window.remaining(now))else{continue;};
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
    if plan.required==0{return None;}
    log::info!("auto play: ap048_support_review {}",serde_json::json!({
        "tick":now,"house":obs.house().index(),"front":plan.front,"started":plan.started,
        "until":plan.until,"anchor":plan.anchor.cell,"protected":plan.anchor.members,
        "primary":plan.primary,"required":plan.required,"stock":plan.stock,"transit":transit,"paid":plan.paid,
        "threats":threats.iter().map(|t|serde_json::json!({"target":t.target,"hp":t.hp,
            "exposed":t.exposed,"responding90":t.responding90,
            "residual":coverage.residual.get(&t.target)})).collect::<Vec<_>>(),
        "choices":coverage.assigned.iter().map(|r|serde_json::json!({"actor":r.actor,
            "target":r.target,"pressure":r.pressure,"score":r.score})).collect::<Vec<_>>(),
        "product":plan.product.map(|p|p.key.type_id.index()),"price":plan.product.map(|p|p.price),"arrival":plan.arrival,
        "utility":plan.utility,"purchase_target":plan.purchase_target,"purchase":plan.product.is_some()&&!plan.paid
    }));
    Some(plan)
}

/// Stock-only support for a live exact engineer or siege duty. This never
/// buys a second army; no support is published before the parent has stock.
pub(super) fn specialist(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],field:&Field,breach:Option<u64>)->Option<host::Plan>{
    let now=obs.tick();
    // Positive economic captures first. A nearby idle/observing scout may
    // be explicitly recalled for a real capture threat, not a crate job.
    let mut parents:Vec<_>=brain.director.l1.council.records().filter_map(|r|{
        let (site,priority)=match r.need.goal{
            Goal::Capture(site) if !obs.owns_object(site)&&obs.observed_object_cell(site).is_some()
                &&obs.entity_type(rules,site).is_some_and(|t|t.produce_cash_amount>0||t.produce_cash_startup>0
                    ||super::super::asset_ops::immediate_public(rules,t))=>(site,2),
            Goal::Breach(site) if breach==Some(site)=>(site,1),
            _=>return None,
        };
        let d=brain.director.l1.council.demand(now,r.need.goal)?;
        let until=r.deadline.unwrap_or(now.saturating_add(360));
        let started=until.saturating_sub(r.need.window.unwrap_or(360));
        (now<until).then_some((Reverse(priority),site,r.need.goal,d,started,until))
    }).collect();
    parents.sort_by_key(|p|(p.0,p.1));
    for (_,site,parent,d,started,until) in parents{
        if brain.director.l1.task_blocked.get(&Goal::SupportFront(site)).is_some_and(|&t|now<t){continue;}
        let primary:BTreeSet<_>=brain.procurement.stock_leases().filter(|l|l.demand==d).map(|l|l.actor).collect();
        let Some(a)=host::anchor_for(brain,rules,obs,&primary,parent,site)else{continue;};
        let opponents=host::opponents(brain,rules,obs,&a,site,visible);
        if opponents.is_empty(){continue;}
        let threats:Vec<_>=opponents.iter().map(|e|e.quote).collect();
        let mut units:Vec<_>=brain.census.units.iter().filter(|u|
            cell_distance(u.cell,a.cell)<=18&&(available(brain,rules,obs,u,site,&primary)
                ||matches!(parent,Goal::Capture(_))&&u.traits.scout
                    &&cell_distance(u.cell,a.cell)<=host::FOLLOW_RADIUS+2
                    &&brain.tasking.goal(u.entity_id)==Some(Goal::Survey)
                    &&regional_advantage::usable(brain,obs,u)&&u.health_permille>=700
                    &&brain.tracked.tasks.get(u.entity_id).is_none()
                    &&!brain.joint_ops.reserves(u.entity_id)&&obs.attack_target(u.entity_id).is_none()
                    &&!primary.contains(&u.entity_id))).collect();
        units.sort_by_key(|u|(cell_distance(u.cell,a.cell),u.entity_id));units.truncate(32);
        let mut rows=Vec::new();
        for u in &units{
            for &e in &opponents{
                if let Some((c,_))=host::candidate(brain,rules,obs,u,&a,e,field,visible){rows.push(c);}
            }
        }
        let coverage=support::select(&threats,&rows,&primary,MAX_GUARDS);
        let mut stock:BTreeSet<_>=coverage.assigned.iter().map(|r|r.actor).collect();
        // One witnessed native anti-infantry response if ordinary direct
        // coverage did not answer it. A dog can follow, but no remote Attack
        // and no guessed rate for limbo/parasite weapons.
        if matches!(parent,Goal::Capture(_))&&stock.len()<MAX_GUARDS{
            if let Some(u)=units.into_iter().filter(|u|!stock.contains(&u.entity_id)&&u.traits.scout
                &&cell_distance(u.cell,a.cell)<=host::FOLLOW_RADIUS+2
                &&super::super::safety::safe_attack_leg(rules,obs,u,u.cell,visible))
                .find(|u|opponents.iter().any(|e|coverage.residual.get(&e.quote.target).copied().unwrap_or(0)>0
                    &&host::scout_escort(rules,obs,u,e.contact))){
                stock.insert(u.entity_id);
            }
        }
        if stock.is_empty(){continue;}
        let duration=brain.director.l1.support.as_ref().filter(|p|p.parent==parent&&p.started==started)
            .map_or(until.saturating_sub(now).max(1),|p|p.duration);
        log::info!("auto play: ap049_specialist_support {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"parent":format!("{parent:?}"),
            "front":site,"primary":primary,"protected":a.members,"stock":stock,"threats":threats.iter().map(|t|t.target).collect::<Vec<_>>(),
            "purchase":false,"until":until}));
        return Some(host::Plan{parent,front:site,started,until,duration,primary,anchor:a,
            threats:threats.iter().map(|t|t.target).collect(),required:count(stock.len()),stock,
            product:None,paid:false,arrival:None,utility:0,purchase_target:None});
    }
    None
}
