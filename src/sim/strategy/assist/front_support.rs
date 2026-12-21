//! AP048 native L0 support tools. Anchor to observed protected ground stock,
//! not the enemy building or a base rally. No reservation or commands.
use std::{cmp::Reverse,collections::BTreeSet};
use crate::{rules::{combat_capability::{DirectFire,WeaponMatch},object_type::{ObjectCategory,ObjectType},
    ruleset::RuleSet},sim::control::observation::{EnemyEntity,Engage,Observation}};
use vera20k_skylyn_core::{combat_value::Fire,knowledge::{formation::{self,Position},risk,support::{Candidate,Threat}}};
use super::{AssistBrain,advance::cell_distance,census::Unit,orders,regional_advantage::{self,Field},safety};
pub(super) type Cell=(u16,u16);
pub(super) const FOLLOW_RADIUS:i32=vera20k_skylyn_core::knowledge::support::FOLLOW_RADIUS as i32;
pub(super) const CONTACT_RADIUS:i32=15;

#[derive(Debug,Clone)]
pub(super) struct Anchor{pub cell:Cell,pub members:BTreeSet<u64>}
#[derive(Debug,Clone,Copy)]
pub(super) struct Opponent{pub contact:EnemyEntity,pub quote:Threat,pub deadline:Option<u64>}

pub(super) fn anchor(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,ids:&BTreeSet<u64>,target:u64)->Option<Anchor>{
    let to=obs.observed_object_cell(target)?;
    let positions:Vec<_>=ids.iter().filter_map(|&id|brain.census.unit(id))
        .filter(|u|regional_advantage::usable(brain,obs,u)&&!brain.tasking.rotating(u.entity_id)
            &&obs.is_cell_visible(u.cell.0,u.cell.1))
        .map(|u|Position{actor:u.entity_id,cell:u.cell}).take(24).collect();
    formation::pods(&positions,5).into_iter().filter_map(|mut p|{
        p.members.retain(|&id|brain.census.unit(id).is_some_and(|u|
            u.cell==p.anchor||orders::reachable(rules,obs,id,p.anchor)));
        (!p.members.is_empty()).then_some(p)
    }).max_by_key(|p|(p.members.len(),Reverse(cell_distance(p.anchor,to)),Reverse(p.anchor)))
        .map(|p|Anchor{cell:p.anchor,members:p.members})
}

/// Current witnessed direct danger against the protected cohort. Count the
/// largest individual exposure, not independent simultaneous full volleys
/// from one enemy against every friendly body. Unknown incoming effects
/// remain warnings for the native safety gate, not numeric purchase credit.
pub(super) fn opponents(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,a:&Anchor,
    primary:u64,visible:&[EnemyEntity])->Vec<Opponent>{
    if visible.len()>4096{return Vec::new();}
    let mut rows=Vec::new();let mut seen=BTreeSet::new();
    for &e in visible.iter().filter(|e|cell_distance(a.cell,e.cell)<=CONTACT_RADIUS){
        let id=e.entity_id;
        if id==primary||!seen.insert(id)||!obs.visible_enemy_contains(id)||!obs.is_hostile(id)
            ||obs.visible_enemy_invulnerable(id)||orders::active_capture_prize(brain,rules,obs,e){continue;}
        let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
        // Stationary secondary guns are threats only when operational;
        // unmodeled occupied weapons still count in native individual risk.
        if ty.category==ObjectCategory::Building&&!obs.visible_enemy_building_operational(rules,id){continue;}
        let mut exposed=0;let mut response=0u64;let mut deadline:Option<u64>=None;
        for u in a.members.iter().filter_map(|&id|brain.census.unit(id)){
            let victim=u.entity_id;
            let model=obs.fire_estimate(rules,id,victim);
            let hp=obs.health(victim).unwrap_or(0).max(0) as u64*1000;
            if hp>0&&!model.uncertain&&model.output90_milli>0&&obs.can_hurt(rules,id,victim)
                &&cell_distance(u.cell,e.cell)<=model.range_cells.saturating_add(if ty.category==ObjectCategory::Building{1}else{3}){
                let value=obs.object_type(rules,u.type_id).map_or(0,|t|obs.cost_of(rules,t).max(0) as u64);
                let damage=model.output90_milli.max(model.volley_milli).saturating_mul(2).min(hp);
                exposed=exposed.max(value.saturating_mul(damage)/hp);
                // A witnessed current ready shot at this exact victim is a
                // conditional loss deadline, not a prediction of movement.
                if obs.attack_target(id)==Some(victim)&&obs.engage(rules,id,victim)==Engage::Ready{
                    if let Some(t)=vera20k_skylyn_core::knowledge::support::exposure_window(
                        hp,model.volley_milli,model.output90_milli){
                        deadline=Some(deadline.map_or(t,|old|old.min(t)));
                    }
                }
            }
            if obs.attack_target(victim)==Some(id)&&obs.engage(rules,victim,id)==Engage::Ready{
                if let Some(f)=direct(rules,obs,u,e){response=response.saturating_add(f.output90_milli.saturating_mul(3)/4);}
            }
        }
        // An already firing, actually allocated economic guard is a
        // witnessed response. Do not claim planned future guard damage,
        // and never count the same protected primary twice.
        if exposed>0{
            for u in brain.census.units.iter().filter(|u|!a.members.contains(&u.entity_id)
                &&cell_distance(u.cell,a.cell)<=CONTACT_RADIUS
                &&regional_advantage::usable(brain,obs,u)
                &&matches!(brain.tasking.goal(u.entity_id),Some(vera20k_skylyn_core::decision::Goal::ProtectIncome(site))
                    if brain.director.l1.income_stock(site,u.entity_id))
                &&obs.attack_target(u.entity_id)==Some(id)&&obs.engage(rules,u.entity_id,id)==Engage::Ready).take(16){
                if let Some(f)=direct(rules,obs,u,e){response=response.saturating_add(f.output90_milli.saturating_mul(3)/4);}
            }
        }
        let hp=obs.health(id).unwrap_or(0).max(0) as u64*1000;
        if exposed>0&&hp>0{rows.push(Opponent{contact:e,quote:Threat{target:id,hp,exposed,responding90:response},deadline});}
    }
    rows.sort_by_key(|r|(Reverse(r.quote.exposed),cell_distance(a.cell,r.contact.cell),r.quote.target));
    rows.truncate(8);rows
}

/// Known direct weapon profile only. Deployed/occupying infantry may use
/// their verified undeployed primary; do not invent a deployed weapon.
pub(super) fn direct(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity)->Option<DirectFire>{
    if !obs.can_hurt(rules,u.entity_id,e.entity_id){return None;}
    if let Some(f)=obs.selected_direct_fire(rules,u.entity_id,e.entity_id).filter(|f|f.output90_milli>0){return Some(f);}
    let ty=obs.object_type(rules,u.type_id)?;
    if obs.is_deployed(u.entity_id)||regional_advantage::mobile_primary(rules,obs,ty,e).is_none(){return None;}
    let victim=obs.object_type(rules,e.type_id)?;
    let airborne=victim.category==ObjectCategory::Aircraft||victim.balloon_hover||victim.jumpjet&&!obs.is_deployed(e.entity_id);
    match obs.cached_weapon_match(rules,rules.weapon(ty.weapon_at(0)?)?,victim,airborne){
        WeaponMatch::Direct(f) if f.output90_milli>0=>Some(f),_=>None,
    }
}
pub(super) fn product_direct(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,e:EnemyEntity,fire:Fire)->Option<DirectFire>{
    if fire.unknown||fire.per90==0||ty.gunner||ty.open_topped||ty.spawns.is_some()
        ||ty.naval||ty.c4||ty.explodes{return None;}
    let victim=obs.object_type(rules,e.type_id)?;
    let air=victim.category==ObjectCategory::Aircraft||victim.balloon_hover||victim.jumpjet&&!obs.is_deployed(e.entity_id);
    let slots=if ty.deploy_fire||ty.can_occupy_fire{1}else{ty.weapon_record_count()};
    (0..slots).filter_map(|i|rules.weapon(ty.weapon_at(i)?)).filter_map(|w|
        match obs.cached_weapon_match(rules,w,victim,air){
            WeaponMatch::Direct(f) if f.output90_milli==fire.per90&&f.volley_milli==fire.volley=>Some(f),
            _=>None
        }).min_by_key(|f|(f.range_cells(),Reverse(f.minimum_range_leptons)))
}

fn posts(anchor:Cell)->impl Iterator<Item=Cell>{
    [(0,0),(2,0),(-2,0),(0,2),(0,-2),(3,3),(-3,3),(3,-3),(-3,-3),
        (5,0),(-5,0),(0,5),(0,-5)].into_iter().filter_map(move |(dx,dy)|
        Some((u16::try_from(i32::from(anchor.0)+dx).ok()?,u16::try_from(i32::from(anchor.1)+dy).ok()?)))
}
fn valid(obs:&Observation<'_>,ty:&ObjectType,from:Cell,at:Cell)->bool{
    obs.has_zone_grid()&&obs.is_cell_visible(at.0,at.1)&&obs.is_ground_walkable(at.0,at.1)
        &&(from==at||obs.can_reach(ty.movement_zone,from,at))
}
pub(super) fn route(obs:&Observation<'_>,ty:&ObjectType,from:Cell,anchor:Cell)->bool{
    posts(anchor).any(|at|valid(obs,ty,from,at))
}
fn in_range(at:Cell,e:EnemyEntity,f:DirectFire)->bool{
    let d=cell_distance(at,e.cell);
    d<=f.range_cells()&&d>=f.minimum_range_leptons.max(0).saturating_add(255)/256
}
fn loss(current:Fire,entry:Fire,hp:u64,travel:u64)->Option<u16>{
    if hp==0{return None;}
    let a=risk::damage(current,travel.min(60))?;
    let b=risk::damage(entry,vera20k_skylyn_core::knowledge::support::WINDOW.saturating_add(travel.min(60)))?;
    u16::try_from(a.max(b).saturating_mul(1000)/hp).ok().filter(|&n|n<=450)
}
/// Quote the support role at a visible connected point near the protected
/// group, not at a hypothetical post by the enemy outside the tether.
pub(super) fn candidate(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,a:&Anchor,
    e:Opponent,field:&Field,visible:&[EnemyEntity])->Option<(Candidate,Cell)>{
    if !regional_advantage::usable(brain,obs,u)||a.members.contains(&u.entity_id){return None;}
    let ty=obs.object_type(rules,u.type_id)?;
    let f=direct(rules,obs,u,e.contact)?;
    let current=field.pressure(rules,obs,u.entity_id,u.cell)?;
    let hp=obs.health(u.entity_id)?.max(0) as u64*1000;
    let cost=obs.cost_of(rules,ty).max(0) as u64;
    let mut choices:Vec<_>=std::iter::once(u.cell).chain(posts(a.cell)).filter(|&at|
        cell_distance(at,a.cell)<=FOLLOW_RADIUS&&valid(obs,ty,u.cell,at)&&in_range(at,e.contact,f)).collect();
    choices.sort_by_key(|&at|(cell_distance(u.cell,at),at));choices.dedup();
    choices.into_iter().take(4).filter_map(|at|
        quote_post(rules,obs,u,e,field,visible,ty,f,current,hp,cost,at))
        .min_by_key(|(r,at)|(r.loss_permille,r.travel,*at))
}

fn quote_post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:Opponent,field:&Field,
    visible:&[EnemyEntity],ty:&ObjectType,f:DirectFire,current:Fire,hp:u64,cost:u64,at:Cell)->Option<(Candidate,Cell)>{
    if at==u.cell{
        if obs.engage(rules,u.entity_id,e.contact.entity_id)!=Engage::Ready{return None;}
    }else if !safety::safe_attack_leg(rules,obs,u,at,visible){return None;}
    let travel=super::action_tools::travel_time(ty,u.cell,at)?.latest();
    let loss=loss(current,field.pressure(rules,obs,u.entity_id,at)?,hp,travel)?;
    Some((Candidate{actor:u.entity_id,target:e.quote.target,rate90:f.output90_milli,
        loss_permille:loss,travel,cost},at))
}

/// Requote one actual ongoing post without searching the whole neighborhood.
/// Preserve it only when it remains a useful firing location for the same
/// current threat within the current physical tether.
pub(super) fn continuing_post(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,a:&Anchor,
    e:Opponent,field:&Field,visible:&[EnemyEntity],at:Cell)->Option<Candidate>{
    if !regional_advantage::usable(brain,obs,u)||a.members.contains(&u.entity_id)
        ||cell_distance(at,a.cell)>FOLLOW_RADIUS{return None;}
    let ty=obs.object_type(rules,u.type_id)?;
    let f=direct(rules,obs,u,e.contact)?;
    if !valid(obs,ty,u.cell,at)||!in_range(at,e.contact,f){return None;}
    let current=field.pressure(rules,obs,u.entity_id,u.cell)?;
    let hp=obs.health(u.entity_id)?.max(0) as u64*1000;
    let cost=obs.cost_of(rules,ty).max(0) as u64;
    quote_post(rules,obs,u,e,field,visible,ty,f,current,hp,cost,at).map(|(c,_)|c)
}

pub(super) fn projected(rules:&RuleSet,obs:&Observation<'_>,ty:&ObjectType,from:Cell,a:&Anchor,
    e:Opponent,f:DirectFire,field:&Field)->Option<(u16,u64)>{
    let current=field.prospective_pressure(rules,obs,ty,from)?;
    let hp=ty.strength.max(0) as u64*1000;
    let mut choices:Vec<_>=posts(a.cell).filter(|&at|valid(obs,ty,from,at)&&in_range(at,e.contact,f)).collect();
    choices.sort_by_key(|&at|(cell_distance(from,at),at));
    choices.into_iter().take(4).filter_map(|at|{
            let travel=super::action_tools::travel_time(ty,from,at)?.latest();
            Some((loss(current,field.prospective_pressure(rules,obs,ty,at)?,hp,travel)?,travel))
        }).min()
}

/// Local escort waypoint, always toward a real ally, never a strategic
/// target. No fallback to home: the caller handles recovery explicitly.
pub(super) fn follow_post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,a:&Anchor,
    visible:&[EnemyEntity],excluded:Option<Cell>)->Option<Cell>{
    let ty=obs.object_type(rules,u.type_id)?;
    let d=cell_distance(u.cell,a.cell);
    let center=if d>10{safety::approach_post(u.cell,a.cell,d.saturating_sub(8).max(1))}else{a.cell};
    posts(center).filter(|&at|Some(at)!=excluded&&vera20k_skylyn_core::knowledge::support::tether_step(u.cell,at,a.cell)
        &&valid(obs,ty,u.cell,at)
        &&safety::safe_attack_leg(rules,obs,u,at,visible))
        .min_by_key(|&at|(cell_distance(at,a.cell)<2,cell_distance(at,a.cell),cell_distance(u.cell,at),at))
}

/// A small forward screen around the observed parent, not a capture
/// prerequisite. The engineer keeps its independent route and safety veto.
pub(super) fn screen_post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,a:&Anchor,site:Cell,
    visible:&[EnemyEntity],excluded:Option<Cell>)->Option<Cell>{
    let ty=obs.object_type(rules,u.type_id)?;
    posts(a.cell).filter_map(|at|{
        let gain=vera20k_skylyn_core::knowledge::scouting::escort_screen_gain(u.cell,at,a.cell,site)?;
        (Some(at)!=excluded&&valid(obs,ty,u.cell,at)
            &&safety::safe_attack_leg(rules,obs,u,at,visible)).then_some((Reverse(gain),cell_distance(u.cell,at),at))
    }).min().map(|(_,_,at)|at)
}

/// Stock-only escort readiness. This is a safe physical tether, not
/// prospective damage credit or a requirement for the engineer to wait.
pub(super) fn quiet_capture_guard(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    u:&Unit,a:&Anchor,visible:&[EnemyEntity],remaining:u64)->bool{
    if remaining<=60||a.members.contains(&u.entity_id)||u.health_permille<650
        ||!regional_advantage::usable(brain,obs,u)||obs.is_deployed(u.entity_id)
        ||cell_distance(u.cell,a.cell)>24||visible.len()>512{return false;}
    let Some(ty)=obs.object_type(rules,u.type_id)else{return false;};
    if !super::mandates::fits(rules,ty,u.traits,vera20k_skylyn_core::decision::Capability::CombatSupport)
        ||!super::census::ground_combatant(rules,obs,u)
        ||!safety::safe_attack_leg(rules,obs,u,u.cell,visible){return false;}
    let d=cell_distance(u.cell,a.cell);
    if d<=FOLLOW_RADIUS+2{return route(obs,ty,u.cell,a.cell);}
    super::action_tools::travel_time(ty,u.cell,a.cell).is_some_and(|eta|eta.latest()<remaining)
        &&follow_post(rules,obs,u,a,visible,None).is_some()
}

/// The native adapter's L1 quote. Only its exact published mandate can
/// reserve stock or a product; an Anchor is explicitly observed, never a
/// new remote objective. The portable selector knows no host types.
#[derive(Debug,Clone)]
pub(super) struct Plan{
    pub parent:vera20k_skylyn_core::decision::Goal,
    pub parent_demand:vera20k_skylyn_core::contracts::DemandRef,
    pub stake:u64,
    pub front:u64,pub started:u64,pub until:u64,pub duration:u64,
    pub primary:BTreeSet<u64>,pub anchor:Anchor,pub threats:BTreeSet<u64>,
    pub stock:BTreeSet<u64>,
    pub product:Option<vera20k_skylyn_core::decision::Product<crate::sim::control::knowledge_query::Provider>>,
    pub required:u32,pub paid:bool,pub arrival:Option<u64>,pub utility:u64,pub purchase_target:Option<u64>,
}
impl Plan{
    pub(super) fn live(&self,front:u64,now:u64)->bool{self.front==front&&now<self.until}
    pub(super) fn stock_or_product(&self,actor:u64,p:crate::sim::control::knowledge_query::Provider)->bool{
        !self.primary.contains(&actor)&&(self.stock.contains(&actor)||self.product.is_some_and(|x|x.key==p))
    }
}


/// An engineering duty is a protected actor, including while its native
/// Capture mission is in progress. Do not mistake service for absence.
pub(super) fn anchor_for(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    ids:&BTreeSet<u64>,parent:vera20k_skylyn_core::decision::Goal,site:u64)->Option<Anchor>{
    use vera20k_skylyn_core::decision::Goal;
    if parent!=Goal::Capture(site){return anchor(brain,rules,obs,ids,site);}
    if obs.owns_object(site)||obs.observed_object_cell(site).is_none(){return None;}
    let u=ids.iter().filter_map(|&id|brain.census.unit(id)).filter(|u|
        u.traits.engineer&&u.controllable()&&obs.owns_object(u.entity_id)
        &&!obs.owned_by_hand(u.entity_id)&&u.health_permille>=400
        &&obs.is_cell_visible(u.cell.0,u.cell.1)&&obs.inside_transport(u.entity_id).is_none())
        .min_by_key(|u|(cell_distance(u.cell,obs.observed_object_cell(site).unwrap_or(u.cell)),u.entity_id))?;
    Some(Anchor{cell:u.cell,members:BTreeSet::from([u.entity_id])})
}

/// An animal's native anti-infantry attack can be legal without a known
/// direct-fire rate. This is a local ability check, not DPS credit.
pub(super) fn scout_escort(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity)->bool{
    u.traits.scout&&u.traits.armed&&!u.traits.suicide&&obs.can_hurt(rules,u.entity_id,e.entity_id)
        &&obs.object_type(rules,e.type_id).is_some_and(|t|t.category==ObjectCategory::Infantry)
}
pub(super) fn compatible_guard(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,e:EnemyEntity,
    parent:vera20k_skylyn_core::decision::Goal)->bool{
    direct(rules,obs,u,e).is_some()||matches!(parent,vera20k_skylyn_core::decision::Goal::Capture(_))
        &&scout_escort(rules,obs,u,e)
}

/// Actual parent lease membership, not the hypothetical L1 roster.
pub(super) fn live_anchor(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,front:u64)->Option<Anchor>{
    anchor_from_leases(brain,rules,obs,front,brain.procurement.stock_leases())
}

/// Same dependency query for the allocator (which temporarily owns the
/// broker) and actor execution. No prior anchor/virtual primary may satisfy
/// a current parent relationship.
pub(super) fn anchor_from_leases(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,front:u64,
    leases:impl Iterator<Item=vera20k_skylyn_core::demand::StockLease>)->Option<Anchor>{
    use vera20k_skylyn_core::decision::Goal;
    let plan=brain.director.l1.support_plan(front,obs.tick())?;
    let target_live=if plan.parent==Goal::Capture(front){
        !obs.owns_object(front)&&obs.observed_object_cell(front).is_some()
    }else{obs.visible_enemy_contains(front)&&obs.is_hostile(front)};
    if !obs.forces_enabled()||!target_live{return None;}
    let parent=brain.director.l1.council().demand(obs.tick(),plan.parent)?;
    let ids:BTreeSet<_>=leases.filter(|l|l.demand==parent&&plan.primary.contains(&l.actor))
        .map(|l|l.actor).collect();
    // Follow the same real pod as the assault adapter when that group
    // still exists. Recompute positions; never expose its previous cell
    // as a current ally or assume withdrawn actors remain in the line.
    if let Some(pod)=brain.tasking.active_pod(parent,front){
        let selected=ids.intersection(&pod.members).copied().collect();
        if let Some(a)=anchor_for(brain,rules,obs,&selected,plan.parent,front).filter(|a|a.members.len()>=2){return Some(a);}
    }
    anchor_for(brain,rules,obs,&ids,plan.parent,front)
}

/// Final support-fire check independent of the local planned request. All
/// attacks are stationary ready fire at a real local threat (or immediate
/// self defence). A native Attack click cannot become a support expedition.
pub(super) fn legal_fire(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,front:u64,
    target:u64,visible:&[EnemyEntity])->bool{
    if target==front||!obs.visible_enemy_contains(target)||!obs.is_hostile(target)
        ||obs.engage(rules,u.entity_id,target)!=Engage::Ready{return false;}
    let Some(a)=live_anchor(brain,rules,obs,front)else{return false;};
    let field=Field::read(rules,obs,visible);
    legal_fire_at(brain,rules,obs,u,front,target,visible,&a,&field,||
        opponents(brain,rules,obs,&a,front,visible).iter().any(|e|e.quote.target==target))
}

/// Same ready-fire proof using current per-pass shared observations. The
/// independently called final gate above refreshes them before submission.
pub(super) fn legal_fire_at(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,front:u64,
    target:u64,visible:&[EnemyEntity],a:&Anchor,field:&Field,is_threat:impl FnOnce()->bool)->bool{
    if target==front||!obs.visible_enemy_contains(target)||!obs.is_hostile(target)
        ||obs.visible_enemy_invulnerable(target)||!obs.can_hurt(rules,u.entity_id,target)
        ||obs.engage(rules,u.entity_id,target)!=Engage::Ready{return false;}
    let Some(e)=visible.iter().find(|e|e.entity_id==target).copied()else{return false;};
    let Some(plan)=brain.director.l1.support_plan(front,obs.tick())else{return false;};
    if orders::active_capture_prize(brain,rules,obs,e)||!compatible_guard(rules,obs,u,e,plan.parent){return false;}
    if !obs.can_contribute_attack(rules,u.entity_id,target)&&!matches!(plan.parent,
        vera20k_skylyn_core::decision::Goal::Capture(_)){return false;}
    let hp=obs.health(u.entity_id).unwrap_or(0).max(0) as u64*1000;
    if hp==0||field.pressure(rules,obs,u.entity_id,u.cell).and_then(|p|risk::damage(p,90))
        .is_none_or(|n|n>hp.saturating_mul(450)/1000){return false;}
    let self_defense=obs.can_hurt(rules,target,u.entity_id)&&obs.engage(rules,target,u.entity_id)==Engage::Ready;
    self_defense||cell_distance(u.cell,a.cell)<=FOLLOW_RADIUS+2
        &&is_threat()
}


/// A primary actor can prefer its own objective when a *real* nearby leased
/// support gun is already in ready range and targeting the same threat.
pub(super) fn standing_response(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    front:u64,near:&Unit,e:EnemyEntity)->u64{
    use vera20k_skylyn_core::decision::Goal;
    if brain.director.l1.support_plan(front,obs.tick()).is_none_or(|p|p.parent!=Goal::Attack(front)){return 0;}
    let Some(d)=brain.director.l1.council().demand(obs.tick(),Goal::SupportFront(front))else{return 0;};
    brain.procurement.stock_leases().filter(|l|l.demand==d).filter_map(|l|brain.census.unit(l.actor))
        .filter(|u|regional_advantage::usable(brain,obs,u)&&cell_distance(u.cell,near.cell)<=10
            &&obs.attack_target(u.entity_id)==Some(e.entity_id)&&obs.engage(rules,u.entity_id,e.entity_id)==Engage::Ready)
        .filter_map(|u|direct(rules,obs,u,e)).take(3)
        .fold(0u64,|n,f|n.saturating_add(f.output90_milli.saturating_mul(3)/4))
}
