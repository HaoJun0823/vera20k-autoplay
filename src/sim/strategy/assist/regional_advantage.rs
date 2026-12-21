//! AP043 native L0 adapter. Current observed contacts and authored pairwise
//! weapons only. Conditional firing posts are not native paths/admission.
use crate::{rules::{object_type::ObjectCategory,ruleset::RuleSet},
    sim::control::observation::{EnemyEntity,Engage,Observation}};
use vera20k_skylyn_core::{combat_value::Fire,knowledge::region::{self,Actor,Entry,Policy,Quote}};
use super::{AssistBrain,advance::cell_distance,census::Unit,orders,safety,tactics};
type Cell=(u16,u16);
pub(super) const LIMIT:usize=24;
pub(super) const POLICY:Policy=Policy{horizon:270,useful_permille:250,loss_permille:450,uptime_permille:650};

fn fire(estimate:crate::rules::combat_capability::FireEstimate)->Fire{
    Fire{volley:estimate.volley_milli,per90:estimate.output90_milli,unknown:estimate.uncertain}
}

/// Precompute current rule geometry once per exchange. Regional bounds
/// scale with the observed front, not the number of opponents on the map.
struct Threat{
    contact:EnemyEntity,margin:i32,broad:i32,control:Option<i32>,occupied:Option<i32>,special:bool,
}
pub(super) struct Field{threats:Vec<Threat>,contacts:Vec<EnemyEntity>,incomplete:bool}
impl Field{
    pub(super) fn read(rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity])->Self{
        let mut out=Self{threats:Vec::new(),contacts:visible.iter().take(4096).copied().collect(),incomplete:visible.len()>4096};
        let mut seen=std::collections::BTreeSet::new();
        for &e in visible.iter().take(4096){
            if !seen.insert(e.entity_id)||!obs.visible_enemy_contains(e.entity_id)||!obs.is_hostile(e.entity_id){continue;}
            let Some(ty)=obs.object_type(rules,e.type_id)else{out.incomplete=true;continue;};
            let occupied=obs.observed_occupied_reach(rules,e.entity_id);
            if ty.category==ObjectCategory::Building&&!obs.visible_enemy_building_operational(rules,e.entity_id)
                &&occupied.is_none(){continue;}
            let (reach,control)=obs.observed_weapon_ranges(rules,e.entity_id);
            let special=ty.open_topped||ty.bunker||ty.can_occupy_fire||ty.spawns.is_some()
                ||ty.c4||ty.explodes||ty.naval;
            let broad=reach.max(control.unwrap_or(0)).max(occupied.unwrap_or(0)).max(if special{12}else{0});
            if broad==0{continue;}
            let margin=if ty.category==ObjectCategory::Building{1}else{3};
            out.threats.push(Threat{contact:e,margin,broad,control,occupied,special});
        }
        out
    }
    pub(super) fn pressure(&self,rules:&RuleSet,obs:&Observation<'_>,actor:u64,at:Cell)->Option<Fire>{
        if !obs.is_cell_visible(at.0,at.1)||!obs.owns_object(actor){return None;}
        let mut total=Fire{unknown:self.incomplete,..Fire::default()};
        let mut local=0;
        for t in &self.threats{
            let e=t.contact;let d=cell_distance(at,e.cell);
            if d>t.broad.saturating_add(t.margin){continue;}
            local+=1;
            if local>128{total.unknown=true;break;}
            if t.occupied.is_some_and(|r|d<=r.saturating_add(1)){total.unknown=true;}
            let model=obs.fire_estimate(rules,e.entity_id,actor);
            let mut one=Fire::default();
            if model.output90_milli>0&&d<=model.range_cells.saturating_add(t.margin){
                one=fire(model);
            }else if model.output90_milli>0&&d<=model.direct_reach_cells.saturating_add(t.margin){
                one.unknown=true;
            }
            if model.uncertain&&(d<=model.special_reach_cells.saturating_add(t.margin)
                ||t.special&&d<=t.broad.saturating_add(t.margin)){one.unknown=true;}
            if t.control.is_some_and(|r|d<=r.saturating_add(t.margin))&&!tactics::psychic_immune(rules,obs,actor){
                one.unknown=true;
            }
            total=total.plus(one);
        }
        Some(total)
    }
    pub(super) fn prospective_pressure(&self,rules:&RuleSet,obs:&Observation<'_>,
        ty:&crate::rules::object_type::ObjectType,at:Cell)->Option<Fire>{
        if self.incomplete{return None;}
        if !obs.is_cell_visible(at.0,at.1){return None;}
        let contacts:Vec<_>=self.threats.iter().filter(|t|
            cell_distance(t.contact.cell,at)<=t.broad.saturating_add(t.margin))
            .map(|t|t.contact).take(129).collect();
        if contacts.len()>128{return None;}
        let mut p=super::combat_value::exposure(rules,obs,ty,at,&contacts);
        // Unmodeled occupied weapons, specialist/psychic effects are not zero.
        if self.threats.iter().any(|t|{
            let d=cell_distance(t.contact.cell,at);
            t.occupied.is_some_and(|r|d<=r.saturating_add(1))
                ||t.control.is_some_and(|r|d<=r.saturating_add(t.margin))
        }){p.unknown=true;}
        (!p.unknown).then_some(p)
    }
}

pub(super) fn usable(brain:&AssistBrain,obs:&Observation<'_>,u:&Unit)->bool{
    u.controllable()&&!obs.owned_by_hand(u.entity_id)&&u.health_permille>=550&&!u.in_service()
        &&!brain.tasking.rotating(u.entity_id)
        &&!brain.census.factory_handoffs.contains_key(&u.entity_id)&&!obs.out_of_ammo(u.entity_id)
}

/// Alternate cells around the first firing position, bounded to the actual
/// selected weapon's Euclidean firing annulus. Geometry is not admission.
/// Keep the original straight witness when it works; never invent a route
/// across an unseen/blocked cell or treat a hypothetical post as ready fire.
fn alternate_posts(from:Cell,target:Cell,range:i32,minimum:i32)->Vec<Cell>{
    if range<=0||minimum>range{return Vec::new();}
    let center=safety::approach_post(from,target,range.saturating_add(255)/256);
    let squared=|a:Cell,b:Cell|{
        let dx=(i64::from(a.0)-i64::from(b.0))*256;
        let dy=(i64::from(a.1)-i64::from(b.1))*256;
        dx*dx+dy*dy
    };
    let outer=i64::from(range).pow(2);
    let inner=i64::from(minimum.max(0)).pow(2);
    let mut cells:Vec<_>=[(1i32,0i32),(-1,0),(0,1),(0,-1),(2,2),(-2,2),(2,-2),(-2,-2)]
        .into_iter().filter_map(|(dx,dy)|Some((
            u16::try_from(i32::from(center.0)+dx).ok()?,
            u16::try_from(i32::from(center.1)+dy).ok()?)))
        .filter(|&at|at!=from&&at!=target&&squared(at,target)<=outer&&squared(at,target)>=inner).collect();
    cells.sort_by_key(|&at|(cell_distance(from,at),squared(at,target),at));
    cells.dedup();cells
}
fn alternate_entry(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,target:EnemyEntity,
    gun:crate::rules::combat_capability::DirectFire,field:&Field)->Option<Entry>{
    if field.incomplete||obs.is_deployed(u.entity_id)||!obs.has_zone_grid(){return None;}
    let cells=alternate_posts(u.cell,target.cell,gun.range_leptons,gun.minimum_range_leptons);
    if cells.is_empty(){return None;}
    // Compute actor-specific hazard envelopes only on a failed straight
    // quote. Each alternative must pass the existing safe-leg rules.
    let guns=safety::envelopes(rules,obs,u.entity_id,&field.contacts,true);
    cells.into_iter().filter(|&at|obs.is_cell_visible(at.0,at.1)&&obs.is_ground_walkable(at.0,at.1)
        &&orders::reachable(rules,obs,u.entity_id,at)&&safety::safe_leg(&guns,u.cell,at,false))
        .find_map(|post|{
            let pressure=field.pressure(rules,obs,u.entity_id,post).filter(|p|!p.unknown)?;
            let distance=cell_distance(u.cell,post).max(0) as u32;
            Some(Entry{pressure,approach:u64::from(distance).saturating_mul(8).clamp(15,60),distance})
        })
}

pub(super) fn actor_rows(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,target:EnemyEntity,
    units:&[Unit],field:&Field,allowed:impl Fn(&Unit)->bool)->Vec<Actor>{
    let mut roster:Vec<_>=units.iter().filter(|u|usable(brain,obs,u)).collect();
    roster.sort_by_key(|u|(cell_distance(u.cell,target.cell),u.entity_id));
    let mut rows=Vec::new();
    for u in roster.into_iter().take(LIMIT){
        let id=u.entity_id;
        let current=field.pressure(rules,obs,id,u.cell);
        let health=obs.health(id).unwrap_or(0).max(0) as u64*1000;
        let cost=obs.object_type(rules,u.type_id).map_or(0,|t|obs.cost_of(rules,t).max(0) as u64);
        let ready=obs.engage(rules,id,target.entity_id)==Engage::Ready;
        let can=obs.can_contribute_attack(rules,id,target.entity_id);
        let model=if can{obs.fire_estimate(rules,id,target.entity_id)}else{Default::default()};
        let selected=if can{obs.selected_direct_fire(rules,id,target.entity_id)}else{None};
        let outgoing=if let Some(f)=selected{Fire{volley:f.volley_milli,per90:f.output90_milli,unknown:false}}
            else if model.uncertain{Fire{unknown:true,..Fire::default()}}else{fire(model)};
        let reach=selected.map_or_else(||tactics::actual_threat_reach(rules,obs,id,target.entity_id),|f|f.range_cells()).max(1);
        let post=if ready{u.cell}else{safety::approach_post(u.cell,target.cell,reach)};
        let distance=cell_distance(u.cell,post).max(0) as u32;
        let entry=if can&&allowed(u){
            let straight=if ready||obs.is_ground_walkable(post.0,post.1)&&orders::reachable(rules,obs,id,post){
                (if ready{current}else{field.pressure(rules,obs,id,post)}).map(|pressure|
                    Entry{pressure,approach:if ready{0}else{u64::from(distance).saturating_mul(8).clamp(15,60)},distance})
            }else{None};
            if !ready&&straight.is_none_or(|e|e.pressure.unknown)&&current.is_some_and(|p|!p.unknown){
                selected.and_then(|gun|alternate_entry(rules,obs,u,target,gun,field)).or(straight)
            }else{straight}
        }else{None};
        rows.push(Actor{id,health,replacement:cost,ready,outgoing,entry,current});
    }
    rows
}

pub(super) fn quote(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,target:EnemyEntity,
    units:&[Unit],field:&Field,allowed:impl Fn(&Unit)->bool)->Quote{
    let rows=actor_rows(brain,rules,obs,target,units,field,allowed);
    let hp=obs.health(target.entity_id).unwrap_or(0).max(0) as u64*1000;
    let recovery=brain.tasking.observed_recovery(target.entity_id,obs.tick());
    region::assess(&rows,hp,recovery,POLICY)
}

/// A short, visible approach step around a known blocked or unquoted route.
/// No full native Attack and no blind direct Move through fog.
pub(super) fn staging_post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,target:EnemyEntity,
    visible:&[EnemyEntity],excluded:Option<Cell>)->Option<Cell>{
    let from=u.cell;let base=cell_distance(from,target.cell);
    if base<=2||obs.is_deployed(u.entity_id)||!obs.has_zone_grid(){return None;}
    let ty=obs.object_type(rules,u.type_id)?;
    let target_ty=obs.object_type(rules,target.type_id)?;
    let connected=if target_ty.category==ObjectCategory::Building{
        orders::building_perimeter_reachable(rules,obs,ty.movement_zone,from,target.entity_id)
    }else{obs.can_reach(ty.movement_zone,from,target.cell)};
    if !connected{return None;}
    let offsets=[(0,0),(2,0),(-2,0),(0,2),(0,-2),(3,3),(-3,3),(-3,-3),(3,-3)];
    [4i32,7,10].into_iter().flat_map(|d|{
        let center=safety::approach_post(from,target.cell,base.saturating_sub(d).max(1));
        offsets.into_iter().filter_map(move |(dx,dy)|Some((
            u16::try_from(i32::from(center.0)+dx).ok()?,u16::try_from(i32::from(center.1)+dy).ok()?)))
    }).filter(|&at|Some(at)!=excluded&&at!=from&&cell_distance(at,target.cell)<base
        &&obs.is_cell_visible(at.0,at.1)&&obs.is_ground_walkable(at.0,at.1)
        &&orders::reachable(rules,obs,u.entity_id,at)&&safety::safe_attack_leg(rules,obs,u,at,visible))
        .min_by_key(|&at|(cell_distance(at,target.cell),cell_distance(from,at),at))
}

/// For deployable/occupying infantry, a verified ordinary mobile primary
/// is useful independently of any unknown deployed or garrison effect.
/// Never infer the secondary weapon, a future deployment, or passengers.
pub(super) fn mobile_primary(rules:&RuleSet,obs:&Observation<'_>,ty:&crate::rules::object_type::ObjectType,
    target:EnemyEntity)->Option<Fire>{
    use crate::rules::combat_capability::WeaponMatch;
    if ty.category!=ObjectCategory::Infantry||!(ty.deploy_fire||ty.can_occupy_fire)
        ||ty.gunner||ty.open_topped||ty.bunker||ty.spawns.is_some()||ty.c4||ty.explodes||ty.naval{return None;}
    let victim=obs.object_type(rules,target.type_id)?;
    if victim.underwater{return None;}
    let air=victim.category==ObjectCategory::Aircraft||victim.balloon_hover
        ||victim.jumpjet&&!obs.is_deployed(target.entity_id);
    let w=rules.weapon(ty.weapon_at(0)?)?;
    match obs.cached_weapon_match(rules,w,victim,air){
        WeaponMatch::Direct(f) if f.output90_milli>0=>Some(Fire{volley:f.volley_milli,per90:f.output90_milli,unknown:false}),
        _=>None,
    }
}

/// A hypothetical compatible product in up to two best known firing-post
/// scenarios. The producer and post are current visible native observations.
/// Projected actors are not physical stock, and their IDs never escape L0.
pub(super) fn prospective_rows(rules:&RuleSet,obs:&Observation<'_>,ty:&crate::rules::object_type::ObjectType,
    from:Cell,target:EnemyEntity,fire:Fire,field:&Field)->Vec<Actor>{
    use crate::rules::combat_capability::WeaponMatch;
    if field.incomplete||fire.unknown||fire.per90==0||ty.gunner||ty.open_topped
        ||ty.spawns.is_some()||ty.naval||ty.c4||ty.explodes{return Vec::new();}
    let Some(victim)=obs.object_type(rules,target.type_id)else{return Vec::new();};
    let air=victim.category==ObjectCategory::Aircraft||victim.balloon_hover
        ||victim.jumpjet&&!obs.is_deployed(target.entity_id);
    let slots=if ty.deploy_fire||ty.can_occupy_fire{1}else{ty.weapon_record_count()};
    let Some((reach,minimum))=(0..slots).filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .filter_map(|w|match obs.cached_weapon_match(rules,w,victim,air){
            WeaponMatch::Direct(f) if f.output90_milli==fire.per90&&f.volley_milli==fire.volley=>
                Some((f.range_cells().max(1),f.minimum_range_leptons.max(0).saturating_add(255)/256)),
            _=>None}).min_by_key(|&(reach,minimum)|(reach,std::cmp::Reverse(minimum)))else{return Vec::new();};
    let center=safety::approach_post(from,target.cell,reach);
    let pressure=|at:Cell|field.prospective_pressure(rules,obs,ty,at);
    let Some(current)=pressure(from)else{return Vec::new();};
    let offsets=[(0,0),(1,0),(-1,0),(0,1),(0,-1),(2,2),(-2,2),(2,-2),(-2,-2)];
    let mut rows:Vec<_>=offsets.into_iter().filter_map(|(dx,dy)|{
        let post=(u16::try_from(i32::from(center.0)+dx).ok()?,u16::try_from(i32::from(center.1)+dy).ok()?);
        if !obs.is_ground_walkable(post.0,post.1)||cell_distance(post,target.cell)>reach
            ||cell_distance(post,target.cell)<minimum||!obs.has_zone_grid()||!obs.can_reach(ty.movement_zone,from,post){return None;}
        let p=pressure(post)?;
        let distance=cell_distance(from,post).max(0) as u32;
        Some(Actor{id:0,health:ty.strength.max(0) as u64*1000,
            replacement:obs.cost_of(rules,ty).max(0) as u64,ready:false,outgoing:fire,
            entry:Some(Entry{pressure:p,approach:u64::from(distance).saturating_mul(8).clamp(15,60),distance}),
            current:Some(current)})
    }).collect();
    rows.sort_by_key(|a|a.entry.map(|e|(e.pressure.per90,e.pressure.volley,e.distance)));
    rows.truncate(2);rows
}

#[cfg(test)]
mod ap105_tests{
    use super::*;
    #[test]
    fn alternate_firing_posts_do_not_cross_minimum_range_or_maximum_range(){
        let target=(10,10);let from=(2,10);
        let posts=alternate_posts(from,target,5*256,2*256);
        assert!(!posts.is_empty());
        for (x,y) in posts{
            let dx=i32::from(x)-10;let dy=i32::from(y)-10;
            let d=dx*dx+dy*dy;
            assert!((4..=25).contains(&d));
            assert_ne!((x,y),target);assert_ne!((x,y),from);
        }
        assert!(alternate_posts(from,target,0,0).is_empty());
        assert!(alternate_posts(from,target,256,512).is_empty());
    }
    #[test]
    fn alternate_firing_posts_at_map_edge_remain_valid_and_stably_ranked(){
        let a=alternate_posts((0,8),(0,0),4*256,0);
        assert!(!a.is_empty());
        assert_eq!(a,alternate_posts((0,8),(0,0),4*256,0));
        assert!(a.iter().all(|&(x,y)|x<=4&&y<=4));
    }
}
