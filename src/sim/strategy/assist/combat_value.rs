//! L2/L0 adapter. Translate current rules/observation into the portable L4/L1
//! combat-value inputs. No mission writes, world access or hidden enemy facts.
use crate::rules::combat_capability::{DirectFire, WeaponMatch};
use crate::rules::object_type::{ObjectCategory,ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::control::observation::{EnemyEntity,Observation,Engage};
use super::{AssistBrain,advance::cell_distance};
use vera20k_skylyn_core::combat_value::{Fire,Verdict,deployment};

fn direct(f:DirectFire)->Fire {
    Fire{volley:f.volley_milli,per90:f.output90_milli,unknown:false}
}
fn hp(obs:&Observation<'_>,actor:u64)->u64 {
    obs.health(actor).unwrap_or(0).max(0) as u64*1000
}
fn airborne(obs:&Observation<'_>,ty:&ObjectType,id:u64)->bool {
    ty.category==ObjectCategory::Aircraft||ty.balloon_hover||(ty.jumpjet&&!obs.is_deployed(id))
}
fn in_reach(f:DirectFire,d:i32,margin:i32)->bool {
    d<=f.range_cells().saturating_add(margin)
        && d.saturating_add(1)>=f.minimum_range_leptons.max(0)/256
}

/// Selected, current ordinary direct shot. Unknown specialist effects are not
/// credited as a numerical contribution; legacy specialist owners remain.
pub(super) fn ready_fire(rules:&RuleSet,obs:&Observation<'_>,actor:u64,target:u64)->Fire {
    if obs.engage(rules,actor,target)!=Engage::Ready || !obs.can_hurt(rules,actor,target)
        || obs.out_of_ammo(actor) {return Fire::default();}
    obs.selected_direct_fire(rules,actor,target).map_or_else(Fire::default,direct)
}

/// A future disembarked ordinary passenger. Ignore deploy-only slots until
/// deployed in reality; take one alternative, not a sum of the weapon array.
fn passenger_fire(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    victim:&ObjectType,air:bool,distance:i32)->Fire {
    if !obs.owns_object(actor){return Fire::default();}
    let Some(ty)=obs.entity_type(rules,actor)else{return Fire::default();};
    if ty.engineer||ty.gunner||ty.open_topped||ty.spawns.is_some()||ty.naval {
        return Fire::default();
    }
    let mut best=Fire::default();
    let slots=if ty.deploy_fire{1}else{ty.weapon_record_count()};
    for slot in 0..slots {
        let name=if obs.own_elite(actor){ty.elite_weapon_at(slot).or_else(||ty.weapon_at(slot))}
            else{ty.weapon_at(slot)};
        let Some(w)=name.and_then(|n|rules.weapon(n))else{continue;};
        if let WeaponMatch::Direct(f)=obs.cached_weapon_match(rules,w,victim,air)
            && in_reach(f,distance,3) && f.output90_milli>best.per90 {best=direct(f);}
    }
    best
}

/// Each visible enemy is charged at most one alternative weapon. A projected
/// position is not native fire admission, so uncertain threatening special
/// effects make a new irreversible exposure inadmissible.
fn exposure(rules:&RuleSet,obs:&Observation<'_>,victim:&ObjectType,
    at:(u16,u16),visible:&[EnemyEntity])->Fire {
    let mut sum=Fire::default();
    for e in visible {
        let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
        if ty.category==ObjectCategory::Building
            && !obs.visible_enemy_building_operational(rules,e.entity_id){continue;}
        let distance=cell_distance(e.cell,at);
        let margin=if ty.category==ObjectCategory::Building{1}else{4};
        if distance>18&&distance>obs.observed_weapon_ranges(rules,e.entity_id).0.saturating_add(margin)
            &&obs.observed_occupied_reach(rules,e.entity_id).is_none_or(|r|distance>r.saturating_add(1)){continue;}
        let mut one=Fire::default();
        let slots=if ty.gunner{1}else{ty.weapon_record_count().max(2)};
        let air=victim.category==ObjectCategory::Aircraft||victim.balloon_hover;
        for slot in 0..slots {
            let Some(w)=obs.observed_actor_weapon(rules,e.entity_id,slot)else{continue;};
            if distance>(w.range_leptons.max(0).saturating_add(255)/256).saturating_add(margin){continue;}
            match obs.cached_weapon_match(rules,w,victim,air) {
                WeaponMatch::Direct(f) if in_reach(f,distance,margin)=>{
                    one.volley=one.volley.max(f.volley_milli);
                    one.per90=one.per90.max(f.output90_milli);
                },
                WeaponMatch::Unmodeled(_)=>one.unknown=true,
                _=>{},
            }
        }
        if (ty.open_topped||ty.spawns.is_some()||ty.c4||ty.explodes)&&distance<=8
            ||obs.observed_occupied_reach(rules,e.entity_id).is_some_and(|r|distance<=r.saturating_add(1)) {
            one.unknown=true;
        }
        sum=sum.plus(one);
    }
    sum
}

/// Garrison ports rotate: do not pretend that each installed infantry fires
/// simultaneously. Credit the mean port rate, multiplied by native authored
/// occupied damage/ROF factors, with a conservative one-port volley.
fn port_fire(rules:&RuleSet,obs:&Observation<'_>,person:&ObjectType,elite:bool,
    building:&ObjectType,victim:&ObjectType,air:bool,distance:i32)->Fire {
    let name=if elite{person.elite_occupy_weapon.as_deref().or_else(||person.elite_weapon_at(0))
        .or_else(||person.weapon_at(0))}else{person.occupy_weapon.as_deref().or_else(||person.weapon_at(0))};
    let Some(w)=name.and_then(|n|rules.weapon(n))else{return Fire::default();};
    let WeaponMatch::Direct(f)=obs.cached_weapon_match(rules,w,victim,air)else{return Fire::default();};
    let reach=crate::sim::combat::combat_weapon::occupied_reach_cells(building,rules);
    if distance>reach || !in_reach(f,distance,reach.max(0)){return Fire::default();}
    let damage=if rules.phobos(){building.occupy_damage_multiplier().unwrap_or(rules.garrison_rules.occupy_damage_multiplier)}
        else{rules.garrison_rules.occupy_damage_multiplier};
    let rof=if rules.phobos(){building.occupy_rof_multiplier().unwrap_or(rules.garrison_rules.occupy_rof_multiplier)}
        else{rules.garrison_rules.occupy_rof_multiplier};
    if !damage.is_finite()||!rof.is_finite()||damage<=0.0||rof<=0.0{return Fire::default();}
    Fire{volley:(f.volley_milli as f64*f64::from(damage)) as u64,
        per90:(f.output90_milli as f64*f64::from(damage)/f64::from(rof)) as u64,unknown:false}
}

pub(super) fn billet(rules:&RuleSet,obs:&Observation<'_>,id:u64,at:(u16,u16),
    person:&ObjectType,elite:bool,approach:u64,visible:&[EnemyEntity])->Verdict {
    let Some(building)=obs.entity_type(rules,id)else{return Verdict::Unknown;};
    if !obs.is_cell_visible(at.0,at.1) {return Verdict::Unknown;}
    let incoming=exposure(rules,obs,building,at,visible);
    let members=obs.own_occupants(id);
    // Cannot infer the weapon of a foreign/unknown occupant.
    if members.len()!=obs.passengers(id){return Verdict::Unknown;}
    let mut best=Verdict::NoEffect;
    for e in visible.iter().filter(|e|cell_distance(e.cell,at)<=18) {
        if obs.visible_enemy_invulnerable(e.entity_id){continue;}
        let Some(victim)=obs.object_type(rules,e.type_id)else{continue;};
        let air=airborne(obs,victim,e.entity_id);
        let d=cell_distance(e.cell,at);
        let first=port_fire(rules,obs,person,elite,building,victim,air,d);
        if first.per90==0{continue;}
        let mut fire=first;
        for &member in &members {
            if let Some(ty)=obs.entity_type(rules,member) {
                fire=fire.plus(port_fire(rules,obs,ty,obs.own_elite(member),building,victim,air,d));
            }
        }
        let ports=members.len() as u64+1;
        fire.per90/=ports;fire.volley/=ports;
        let v=deployment(hp(obs,id),hp(obs,e.entity_id),fire,incoming,approach,450);
        if v==Verdict::Useful{return v;}
        best=v;
    }
    best
}

/// Rank planned members on their own compatible disembarked contribution
/// per seat. This is only a packing preference; the complete manifest is
/// subsequently tested for aggregate useful damage and individual exposure.
pub(super) fn passenger_value(rules:&RuleSet,obs:&Observation<'_>,actor:u64,
    target:EnemyEntity,drop:(u16,u16))->u64 {
    if !obs.visible_enemy_contains(target.entity_id){return 0;}
    let Some(victim)=obs.object_type(rules,target.type_id)else{return 0;};
    let Some(ty)=obs.entity_type(rules,actor).filter(|_|obs.owns_object(actor))else{return 0;};
    let f=passenger_fire(rules,obs,actor,victim,airborne(obs,victim,target.entity_id),
        cell_distance(drop,target.cell));
    let size=ty.size.ceil().max(1.0) as u64;
    f.per90/size.max(1)
}

/// The caller supplies actual boarded cargo at departure/arrival, or a
/// reserved proposed cohort before assignment. Support counts only when it
/// is already firing at the same current visible target, not nearby bodies.
pub(super) fn manifest(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    actors:&[u64],target:u64,drop:(u16,u16),visible:&[EnemyEntity])->Verdict {
    if actors.is_empty()||!obs.visible_enemy_contains(target)||obs.visible_enemy_invulnerable(target)
        {return Verdict::Unknown;}
    let Some(e)=visible.iter().find(|e|e.entity_id==target)else{return Verdict::Unknown;};
    let Some(victim)=obs.object_type(rules,e.type_id)else{return Verdict::Unknown;};
    let distance=cell_distance(drop,e.cell);
    let air=airborne(obs,victim,target);
    let mut cargo=Fire::default();
    let mut individual=Vec::new();
    for &actor in actors {
        let Some(ty)=obs.entity_type(rules,actor).filter(|_|obs.owns_object(actor))else{return Verdict::Unknown;};
        let f=passenger_fire(rules,obs,actor,victim,air,distance);
        if f.per90==0{return Verdict::NoEffect;}
        cargo=cargo.plus(f);
        individual.push((hp(obs,actor),exposure(rules,obs,ty,drop,visible)));
    }
    // Do not move a pointless passenger merely because allies already win.
    if cargo.per90.saturating_mul(5)<hp(obs,target)/8{return Verdict::NoEffect;}
    let support=brain.census.units.iter().filter(|u|!actors.contains(&u.entity_id)
        &&brain.census.main_available(u)&&cell_distance(u.cell,drop)<=10
        &&obs.attack_target(u.entity_id)==Some(target))
        .fold(Fire::default(),|f,u|f.plus(ready_fire(rules,obs,u.entity_id,target)));
    let outgoing=cargo.plus(support);
    for (health,incoming) in individual {
        let v=deployment(health,hp(obs,target),outgoing,incoming,
            (distance.saturating_sub(2).max(0) as u64).saturating_mul(12),450);
        if v!=Verdict::Useful{return v;}
    }
    Verdict::Useful
}
