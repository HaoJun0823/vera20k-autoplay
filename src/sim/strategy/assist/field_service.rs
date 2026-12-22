//! Native L0 garrison opportunity. Read-only terrain/port/stock evidence;
//! L1 nominates, L2 assigns actual stock, L3 chooses native Capture.
use crate::{rules::{ruleset::RuleSet,object_type::{ObjectType,ObjectCategory}},
    sim::{control::observation::{EnemyEntity,Observation},production::CanBuild}};
use vera20k_skylyn_core::{decision::Goal,combat_value::Verdict,
    integration::{garrison_capacity_entry,garrison_option,GarrisonEntry}};
use super::{AssistBrain,advance::cell_distance,census::Unit,orders,safety};
type Cell=(u16,u16);
const SITE_LIMIT:usize=24;
const STOCK_LIMIT:usize=24;

/// Actual building's occupied range constrains prospective terrain utility.
/// Do not give an empty house the range of every possible occupant.
pub(super) fn site_range(rules:&RuleSet,obs:&Observation<'_>,site:u64,ty:&ObjectType)->i32{
    if !obs.owns_object(site)&&!obs.visible_passive_structure(site){return 0;}
    obs.entity_type(rules,site).map_or(0,|b|
        crate::sim::combat::combat_weapon::occupied_reach_cells(b,rules)
            .min(orders::occupier_range(rules,ty)).clamp(0,24))
}

/// An actual traffic witness is a known native route of a mobile stock
/// member, not an enemy path, terrain guess, or predicted incoming attack.
fn traffic(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,at:Cell,range:i32)->usize{
    if range<=0||brain.census.base_cell.or(brain.census.rally)
        .is_none_or(|home|cell_distance(home,at)<=10){return 0;}
    // Do not open redundant traffic-only posts beside an existing own garrison.
    if brain.garrison_managed.values().any(|&(site,_,installed)|installed
        &&obs.owns_object(site)&&obs.observed_object_cell(site)
            .is_some_and(|p|p!=at&&cell_distance(p,at)<=range)){return 0;}
    let mut actors:Vec<_>=brain.census.units.iter().filter(|u|
        brain.census.available(u)&&!u.traits.occupier&&super::census::ground_combatant(rules,obs,u)
        &&cell_distance(u.cell,at)<=24
        &&!matches!(brain.tracked.live_kind(obs.tick(),u.entity_id),Some(
            super::tracked::TrackedKind::Dodge|super::tracked::TrackedKind::Kite|super::tracked::TrackedKind::Avoid))
        &&brain.tasking.goal(u.entity_id).is_some_and(|g|matches!(g,
            Goal::Attack(_)|Goal::Muster|Goal::MobileStandby|Goal::SupportFront(_)))).collect();
    actors.sort_unstable_by_key(|u|(cell_distance(u.cell,at),u.entity_id));
    actors.into_iter().take(16).filter(|u|{
        let route=obs.own_route_prefix(u.entity_id);
        route.last().is_some_and(|&last|cell_distance(u.cell,last)>=5)
            &&route.iter().filter(|&&p|super::squared_distance(p,at)<=range*range).take(2).count()==2
    }).take(4).count()
}

pub(super) fn quiet_for(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    site:u64,at:Cell,ty:&ObjectType,visible:&[EnemyEntity])->Option<super::map_value::QuietCover>{
    let range=site_range(rules,obs,site,ty);
    if range<=0||visible.len()>512||visible.iter().any(|e|cell_distance(e.cell,at)<=18){return None;}
    super::map_value::quiet_cover_at(brain,rules,obs,at,range,visible,0).or_else(||{
        let traffic=traffic(brain,rules,obs,at,range);
        (traffic>=2).then(||super::map_value::quiet_cover_at(brain,rules,obs,at,range,visible,traffic)).flatten()
    })
}
fn intact_site(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,site:u64,at:Cell)->bool{
    obs.is_cell_visible(at.0,at.1)&&(obs.owns_object(site)||obs.visible_passive_structure(site))
        &&!brain.garrison_release_after.get(&site).is_some_and(|&until|obs.tick()<until)
        &&obs.entity_type(rules,site).is_some_and(|ty|ty.can_be_occupied&&ty.strength>0
            &&obs.health(site).is_some_and(|hp|i64::from(hp)*1000>=i64::from(ty.strength)*700))
        &&obs.own_occupants(site).len()==obs.passengers(site)
}

pub(super) fn can_stage(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    u:&Unit,site:u64,at:Cell,visible:&[EnemyEntity])->bool{
    let id=u.entity_id;
    if visible.len()>512||!u.controllable()||!u.traits.occupier||u.health_permille<700
        ||obs.owned_by_hand(id)||brain.census.factory_handoffs.contains_key(&id)
        ||obs.inside_transport(id).is_some()||cell_distance(u.cell,at)>40
        ||!intact_site(brain,rules,obs,site,at)||!obs.can_garrison(rules,id,site)
        ||brain.tasking.rotating(id){return false;}
    let Some(ty)=obs.entity_type(rules,id)else{return false;};
    let same=brain.tasking.matches(id,Goal::Garrison(site));
    if !same&&(brain.tasking.goal(id).is_some_and(|g|!matches!(g,Goal::Muster|Goal::MobileStandby))
        ||brain.director.l1.reserved_front_stock(id)||u.in_service()||brain.tracked.tasks.get(id).is_some()
        ||obs.attack_target(id).is_some()&&!super::tasking::open_attack_interruptible(brain,rules,obs,id)
        ||brain.joint_ops.reserves(id)){return false;}
    let quiet=quiet_for(brain,rules,obs,site,at,ty,visible).is_some();
    // Collision is a separate hazard even for weaponless harvesters.
    let crush_clear=visible.iter().filter(|e|obs.visible_enemy_contains(e.entity_id)
        &&obs.is_hostile(e.entity_id)&&cell_distance(u.cell,e.cell)<=44)
        .filter(|e|obs.crushes(rules,e.entity_id,id)).all(|e|{
            let speed=obs.object_type(rules,e.type_id).map_or(0,|t|
                crate::util::fixed_math::ra2_speed_to_leptons_per_frame(t.speed).max(0) as u64);
            let to=brain.belief.visible_projection(e.entity_id,e.cell,obs.tick(),speed);
            !safety::crosses_mobile_range(u.cell,at,e.cell,2)
                &&!safety::crosses_mobile_range(u.cell,at,to,2)
        });
    crush_clear&&orders::building_perimeter_reachable(rules,obs,ty.movement_zone,u.cell,site)
        &&safety::CaptureRisk::with_control(&brain.safety,rules,obs,id,u.cell,visible).route(u.cell,at)
        &&(quiet||cell_distance(u.cell,at)<=12
            &&super::combat_value::occupied_contacts(rules,obs,site,at,ty,obs.own_elite(id),visible)>0
            &&super::combat_value::billet(rules,obs,site,at,ty,obs.own_elite(id),
                (cell_distance(u.cell,at).max(0) as u64).saturating_mul(12),visible)==Verdict::Useful)
}

pub(super) fn local_screen(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    entrants:&[&Unit],at:Cell,visible:&[EnemyEntity])->usize{
    brain.census.units.iter().filter(|u|cell_distance(u.cell,at)<=12&&u.health_permille>=550
        &&brain.census.available(u)&&super::census::ground_combatant(rules,obs,u)
        &&!entrants.iter().any(|e|e.entity_id==u.entity_id)
        &&visible.iter().any(|e|cell_distance(e.cell,at)<=18
            &&obs.can_contribute_attack(rules,u.entity_id,e.entity_id)
            &&obs.engage(rules,u.entity_id,e.entity_id)==crate::sim::control::observation::Engage::Ready)).take(4).count()
}

/// One exact, bounded stock-first proposal. A mineral site may nominate
/// one genuinely missing occupant if the existing purchase gate permits.
pub(super) fn opportunity(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],allow_buy:bool)->Option<(u64,u32,bool)>{
    if visible.len()>512||!obs.has_zone_grid(){return None;}
    let free_mobile=brain.census.available_ground_fighters(rules,obs);
    if free_mobile<2{return None;}
    let reach=super::build::all_class_types(rules,obs,ObjectCategory::Infantry)
        .filter(|(ty,_)|ty.occupier&&super::build::house_owns(rules,obs,ty))
        .map(|(ty,_)|orders::occupier_range(rules,ty)).max().unwrap_or(0).max(0) as u16;
    let prior=obs.initial_map_intel();
    let mut sites:Vec<_>=obs.occupiable_buildings(rules).filter(|b|
        intact_site(brain,rules,obs,b.building_id,b.cell)
        &&!brain.director.l1.goal_paused(obs.tick(),Goal::Garrison(b.building_id))).collect();
    // Cache bounded native route geometry once for shortlist ranking. Full
    // quiet quote still rechecks local traffic and actual occupied range.
    let route_witnesses:Vec<_>=brain.census.units.iter().filter(|u|brain.census.available(u)
        &&!u.traits.occupier&&super::census::ground_combatant(rules,obs,u)
        &&brain.tasking.goal(u.entity_id).is_some_and(|g|matches!(g,
            Goal::Attack(_)|Goal::Muster|Goal::MobileStandby|Goal::SupportFront(_))))
        .take(24).map(|u|obs.own_route_prefix(u.entity_id)).filter(|p|p.len()>=5).collect();
    sites.sort_by_cached_key(|b|{
        let value=vera20k_skylyn_core::knowledge::map_advantage::mineral_cover(
            &brain.ore_known,b.cell,reach,|p|prior.and_then(|m|m.ore_unit_value.get(&p).copied()));
        let continued=brain.census.units.iter().any(|u|brain.tasking.matches(u.entity_id,Goal::Garrison(b.building_id))
            &&safety::native_capture_target(obs,u)==Some(b.building_id));
        (std::cmp::Reverse(continued),std::cmp::Reverse(visible.iter().any(|e|cell_distance(e.cell,b.cell)<=18)),
            std::cmp::Reverse(value.control_value(0)),
            std::cmp::Reverse(route_witnesses.iter().filter(|path|path.iter().any(|&p|
                cell_distance(p,b.cell)<=i32::from(reach))).take(4).count()),cell_distance(brain.census.rally.or(brain.census.base_cell)
                .unwrap_or(b.cell),b.cell),b.building_id)
    });
    let mut best=None;
    let mut deferred=None;
    for b in sites.into_iter().take(SITE_LIMIT){
        let id=b.building_id;
        let installed=obs.own_occupants(id).len();
        let mut candidates:Vec<_>=brain.census.units.iter().filter(|u|u.traits.occupier
            &&u.controllable()&&cell_distance(u.cell,b.cell)<=40
            &&(!brain.tasking.owns(u.entity_id)||brain.tasking.matches(u.entity_id,Goal::MobileStandby)
                ||brain.tasking.matches(u.entity_id,Goal::Muster)
                ||brain.tasking.matches(u.entity_id,Goal::Garrison(id)))).collect();
        candidates.sort_unstable_by_key(|u|(!brain.tasking.matches(u.entity_id,Goal::Garrison(id)),
            cell_distance(u.cell,b.cell),u.entity_id));
        let ready:Vec<_>=candidates.into_iter().take(STOCK_LIMIT)
            .filter(|u|can_stage(brain,rules,obs,u,id,b.cell,visible)).collect();
        let mobile=mobile_before(brain,rules,obs,&ready);
        let contacts=contacts(rules,obs,&ready,id,b.cell,visible);
        let screen=if contacts>0{local_screen(brain,rules,obs,&ready,b.cell,visible)}else{0};
        let mut cover=quiet_value(brain,rules,obs,&ready,id,b.cell,visible);
        let mut plan=garrison_capacity_entry(installed,b.room as usize,ready.len(),mobile,contacts,
            cover.is_some_and(|q|q.mineral.meaningful()),cover.map_or(0,|q|q.protected_assets),
            cover.map_or(0,|q|q.traffic),screen);
        if plan.is_none()&&allow_buy&&contacts==0&&b.room>0&&ready.is_empty()
            &&mobile>=mobile.div_ceil(4).max(2){
            let prospective=super::build::all_class_types(rules,obs,ObjectCategory::Infantry)
                .filter(|(ty,_)|ty.occupier)
                .filter_map(|(ty,_)|purchase_cover(brain,rules,obs,ty,id,b.cell,visible))
                .max_by_key(|q|(q.score(),q.mineral.known_weight,q.mineral.cells));
            if let Some(q)=prospective{cover=Some(q);plan=Some((1,GarrisonEntry::QuietSingle));}
        }
        let Some((need,mode))=plan else{continue;};
        let shortage=need.saturating_sub(ready.len());
        let distance=ready.iter().take(need).map(|u|cell_distance(u.cell,b.cell)).sum::<i32>();
        let continuing=ready.iter().any(|u|safety::native_capture_target(obs,u)==Some(id));
        let neutral=obs.visible_passive_structure(id)&&!obs.owns_object(id);
        let per_seat=cover.map_or(100,|q|q.score().max(100));
        let option=garrison_option(installed.saturating_add(b.room as usize),installed,need,
            per_seat,neutral,shortage>0);
        // Actual contact and existing native movement remain higher priority.
        // Do not burn a quiet neutral option for a token presence.
        if neutral&&installed==0&&contacts==0&&!continuing&&option.net<=0{
            if deferred.as_ref().is_none_or(|(value,_)|option.latent>*value){
                deferred=Some((option.latent,serde_json::json!({
                    "tick":obs.tick(),"house":obs.house().index(),"site":id,
                    "capacity":installed.saturating_add(b.room as usize),"ready":ready.len(),
                    "required":need,"shortage":shortage,"latent":option.latent,
                    "activation_cost":option.activation_cost,"net":option.net.to_string()
                })));
            }
            continue;
        }
        let rank=(std::cmp::Reverse(continuing),std::cmp::Reverse(contacts>0),shortage>0,
            std::cmp::Reverse(option.net),std::cmp::Reverse(cover.map_or(0,|q|q.score())),std::cmp::Reverse(screen),
            shortage, distance,installed,id);
        if best.as_ref().is_none_or(|(old,_,_)|rank<*old){
            best=Some((rank,(id,need as u32,shortage>0&&allow_buy),serde_json::json!({
                "tick":obs.tick(),"house":obs.house().index(),"site":id,"installed":installed,
                "capacity":installed.saturating_add(b.room as usize),"room":b.room,"required":need,"shortage":shortage,"contacts":contacts,"screen":screen,
                "mode":format!("{:?}",mode),"quiet_control":cover.is_some(),
                "quiet_cells":cover.map(|q|q.mineral.cells),"ore_weight":cover.map(|q|q.mineral.known_weight),
                "protected_assets":cover.map(|q|q.protected_assets),"traffic":cover.map_or(0,|q|q.traffic),
                "free_mobile":free_mobile,"purchase_considered":shortage>0&&allow_buy,
                "neutral":neutral,"ready":ready.len(),"realized":option.realized,"latent":option.latent,
                "activation_cost":option.activation_cost,"net":option.net.to_string()
            })));
        }
    }
    if let Some((_,evidence))=deferred{
        log::info!("auto play: ap119_neutral_reserve {}",evidence);
    }
    best.map(|(_,goal,evidence)|{
        log::info!("auto play: ap119_neutral_option {}",evidence);
        log::info!("auto play: ap070_garrison_choice {}",evidence);
        log::info!("auto play: ap097_garrison_choice {}",evidence);
        log::info!("auto play: ap118_garrison_capacity {}",evidence);
        goal
    })
}

pub(super) fn mobile_before(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,ready:&[&Unit])->usize{
    brain.census.available_ground_fighters(rules,obs).saturating_add(
        ready.iter().filter(|u|!brain.census.available(u)).count())
}

pub(super) fn purchase_cover(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    ty:&ObjectType,site:u64,at:Cell,visible:&[EnemyEntity])->Option<super::map_value::QuietCover>{
    if !ty.occupier||!super::build::house_owns(rules,obs,ty)
        ||obs.can_build(rules,ty,true)!=CanBuild::Yes||!intact_site(brain,rules,obs,site,at){return None;}
    let cover=quiet_for(brain,rules,obs,site,at,ty,visible)?;
    if !cover.mineral.meaningful(){return None;}
    let producer=obs.current_producer(rules,ty)?;
    if !obs.owns_object(producer)||obs.owned_by_hand(producer){return None;}
    let reachable=orders::building_perimeter(rules,obs,producer).into_iter().any(|from|
        obs.is_cell_visible(from.0,from.1)&&obs.is_ground_walkable(from.0,from.1)
        &&cell_distance(from,at)<=40
        &&orders::building_perimeter_reachable(rules,obs,ty.movement_zone,from,site)
        &&super::site_risk::prospective_ground_leg(rules,obs,ty,visible,from,at));
    reachable.then_some(cover)
}

pub(super) fn quiet_value(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,units:&[&Unit],
    site:u64,at:Cell,visible:&[EnemyEntity])->Option<super::map_value::QuietCover>{
    units.iter().filter_map(|u|obs.object_type(rules,u.type_id))
        .filter_map(|ty|quiet_for(brain,rules,obs,site,at,ty,visible))
        .max_by_key(|c|(c.score(),c.mineral.known_weight,c.mineral.cells))
}

pub(super) fn contacts(rules:&RuleSet,obs:&Observation<'_>,units:&[&Unit],site:u64,at:Cell,
    visible:&[EnemyEntity])->usize{
    units.iter().filter_map(|u|obs.object_type(rules,u.type_id).map(|ty|(ty,u.entity_id)))
        .map(|(ty,id)|super::combat_value::occupied_contacts(rules,obs,site,at,ty,obs.own_elite(id),visible))
        .max().unwrap_or(0)
}
