//! AP099: site-scoped defense evidence, no queue authority.
use crate::{rules::{object_type::{ObjectType,ObjectCategory},ruleset::RuleSet},
    sim::control::observation::{EnemyEntity,Observation}};
use vera20k_skylyn_core::decision::{Area,Need,Goal,Capability as C};
use super::{AssistBrain,advance::cell_distance};

const SITE_BIT:u64=1<<63;
pub(super) fn goal(id:u64,air:bool)->Option<Goal>{
    (id<SITE_BIT).then_some(Goal::Infrastructure{capability:if air{C::AntiAir}else{C::Screen},step:id|SITE_BIT})
}
pub(super) fn goal_target(goal:Goal)->Option<(u64,bool)>{
    match goal{
        Goal::Infrastructure{capability:C::Screen,step} if step&SITE_BIT!=0=>Some((step^SITE_BIT,false)),
        Goal::Infrastructure{capability:C::AntiAir,step} if step&SITE_BIT!=0=>Some((step^SITE_BIT,true)),_=>None
    }
}
pub(super) fn target(need:Need)->Option<(u64,bool)>{
    goal_target(need.goal).filter(|&(id,_)|need.key.area==Area::Target(id))
}
pub(super) fn subject(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,id:u64)->Option<(u16,u16)>{
    let c=obs.current_contact(rules,id)?;
    let ty=obs.object_type(rules,c.type_id)?;
    (c.own&&c.health>0&&ty.category==ObjectCategory::Building&&!ty.wall&&!ty.is_base_defense
        &&!obs.building_under_construction(id)
        &&(ty.build_const_eligible()||ty.resource_destination||ty.produce_cash_amount>0
            ||brain.captured_assets.contains_key(&id)&&super::orders::strategic_public_asset(ty))).then_some(c.cell)
}
fn weapon_range(rules:&RuleSet,w:&crate::rules::weapon_type::WeaponType,air:bool)->i32{
    let armours=if air{&["light","medium","heavy"][..]}else{&["none","flak","plate","light","medium","heavy"][..]};
    if super::composition::weapon_output(rules,w,air,armours)<=0{return 0;}
    w.range_leptons.max(0)/256
}
pub(super) fn range(rules:&RuleSet,ty:&ObjectType,air:bool)->i32{
    if !ty.is_base_defense||ty.wall||ty.bunker||ty.can_be_occupied||ty.spawns.is_some(){return 0;}
    (0..ty.weapon_record_count()).filter_map(|i|rules.weapon(ty.weapon_at(i)?))
        .map(|w|weapon_range(rules,w,air)).max().unwrap_or(0).min(8)
}
pub(super) fn covers(rules:&RuleSet,obs:&Observation<'_>,actor:u64,anchor:(u16,u16),air:bool)->bool{
    let Some(c)=obs.current_contact(rules,actor)else{return false;};
    let Some(ty)=obs.object_type(rules,c.type_id)else{return false;};
    if !c.own||c.health<=0||ty.category!=ObjectCategory::Building||range(rules,ty,air)==0
        ||obs.building_under_construction(actor)||ty.power<0&&obs.power_blackout_active(){return false;}
    let reach=(0..ty.weapon_record_count()).filter_map(|i|obs.observed_actor_weapon(rules,actor,i))
        .map(|w|weapon_range(rules,w,air)).max().unwrap_or(0).min(8);
    reach>0&&cell_distance(c.cell,anchor)<=reach
}
pub(super) fn has_cover(rules:&RuleSet,obs:&Observation<'_>,anchor:(u16,u16),air:bool)->bool{
    obs.own_entities().any(|e|e.health>0&&cell_distance(e.cell,anchor)<=8&&covers(rules,obs,e.entity_id,anchor,air))
}
pub(super) fn sites(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity])
    ->Vec<(u64,(u16,u16),bool,bool)>{
    // Actual, completed property only. Capped site/contact work, no fog claims.
    if visible.is_empty()||visible.len()>512{return Vec::new();}
    let mut rows=Vec::new();
    for e in obs.own_entities().filter(|e|subject(brain,rules,obs,e.entity_id).is_some()).take(24){
        let Some(at)=subject(brain,rules,obs,e.entity_id)else{continue;};
        let ground=visible.iter().any(|v|obs.visible_enemy_contains(v.entity_id)&&obs.is_hostile(v.entity_id)
            &&cell_distance(at,v.cell)<=20&&super::convergence::mobile_threat(rules,obs,v)
            &&obs.can_hurt(rules,v.entity_id,e.entity_id)
            &&obs.object_type(rules,v.type_id).is_some_and(|t|t.category!=ObjectCategory::Aircraft&&!t.jumpjet&&!t.balloon_hover));
        let air=visible.iter().any(|v|obs.visible_enemy_contains(v.entity_id)&&obs.is_hostile(v.entity_id)
            &&cell_distance(at,v.cell)<=24&&obs.can_hurt(rules,v.entity_id,e.entity_id)&&obs.object_type(rules,v.type_id).is_some_and(|t|
            t.category==ObjectCategory::Aircraft||t.jumpjet||t.balloon_hover));
        let priority=obs.object_type(rules,e.type_id).map_or(0,|t|if t.resource_destination||t.produce_cash_amount>0{2}else{1});
        if ground&&!has_cover(rules,obs,at,false){rows.push((!ground,std::cmp::Reverse(priority),false,e.entity_id,at));}
        if air&&!has_cover(rules,obs,at,true){rows.push((!air,std::cmp::Reverse(priority),true,e.entity_id,at));}
    }
    rows.sort_unstable();
    rows.truncate(4);
    rows.into_iter().map(|(quiet,_,air,id,at)|(id,at,air,!quiet)).collect()
}

#[cfg(all(test, tests_sim_p_s))]
mod tests{
    use super::*;
    #[test]fn exact_site_and_role_do_not_alias_provider_steps(){
        let ground=goal(42,false).unwrap();let air=goal(42,true).unwrap();
        assert_ne!(ground,air);
        assert_eq!(goal_target(air),Some((42,true)));
        assert_eq!(goal_target(Goal::Infrastructure{capability:C::Screen,step:42}),None);
        assert!(goal(SITE_BIT,false).is_none());
    }
}
