//! AP096 L4 collision avoidance. A safe short leg borrows the existing
//! tactical order door; it does not create a new duty or a fire target.
use std::collections::{BTreeMap,BTreeSet};
use crate::{rules::{object_type::ObjectCategory,ruleset::RuleSet},
    sim::control::{Goal,brain::Outbox,observation::{Observation,EnemyEntity,Engage}}};
use vera20k_skylyn_core::knowledge::crush::{self,Corridor};
use super::{AssistBrain,census::Unit,orders,safety,tracked::TrackedKind};
type Cell=(u16,u16);
const MAX_ACTORS:usize=96;
const MAX_NEAR:usize=32;
const MAX_ORDERS:usize=24;
const DIRECTIONS:[(i32,i32);8]=[(0,-1),(-1,0),(1,0),(0,1),(-1,-1),(1,-1),(-1,1),(1,1)];

#[derive(Debug,Default)]
pub(super) struct State{
    tick:u64,
    // Current-frame native escape or a newly admitted provisional Move.
    // A provisional order is never an observed movement receipt.
    holding:BTreeMap<u64,Cell>,
}
impl State{
    pub(super) fn holding(&self,now:u64,id:u64)->bool{
        self.tick==now&&self.holding.contains_key(&id)
    }
}
fn offset(at:Cell,dx:i32,dy:i32)->Option<Cell>{
    Some((u16::try_from(i32::from(at.0)+dx).ok()?,u16::try_from(i32::from(at.1)+dy).ok()?))
}
fn distance(a:Cell,b:Cell)->i32{super::advance::cell_distance(a,b)}
fn eligible(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit)->bool{
    let id=u.entity_id;
    u.slot==super::census::Slot::Infantry&&u.controllable()&&!u.in_service()&&obs.owns_object(id)&&!obs.owned_by_hand(id)
        &&!obs.is_deployed(id)&&!u.traits.engineer&&!u.traits.suicide
        &&!u.traits.irreplaceable&&!u.traits.carries
        &&!brain.census.factory_handoffs.contains_key(&id)&&!brain.tasking.rotating(id)
        &&!brain.joint_ops.reserves(id)&&brain.tracked.tasks.get(id).is_none()
        &&!orders::committed_garrison_entry(&brain.tracked,rules,obs,id)
        &&!super::advance::charge_member(brain,obs.tick(),id)
        &&brain.tasking.goal(id).is_none_or(|g|!matches!(g,
            vera20k_skylyn_core::decision::Goal::Garrison(_)))
        &&obs.entity_type(rules,id).is_some_and(|ty|ty.category==ObjectCategory::Infantry
            &&!ty.agent&&!ty.jumpjet&&!ty.balloon_hover&&ty.speed>0)
}

pub(super) fn run(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox){
    let now=obs.tick();
    brain.crush_response.tick=now;brain.crush_response.holding.clear();
    // Rotation avoids permanently starving high IDs; nearby contacts are
    // read via Observation's existing spatial index, not hidden navigation.
    let mut roster:Vec<_>=brain.census.units.iter().filter(|u|eligible(brain,rules,obs,u)).copied().collect();
    if roster.is_empty(){return;}
    let n=roster.len();roster.rotate_left((now as usize)%n);
    let mut orders_sent=0usize;
    let mut posts=BTreeSet::new();
    for u in roster.into_iter().take(MAX_ACTORS){
        let id=u.entity_id;
        let nearby=obs.visible_enemies_in_box(u.cell,8);
        if nearby.len()>MAX_NEAR{continue;}
        let hazards:Vec<_>=nearby.iter().filter_map(|e|{
            if !obs.is_hostile(e.entity_id)||!obs.visible_enemy_contains(e.entity_id){return None;}
            let ty=obs.object_type(rules,e.type_id)?;
            if !matches!(ty.category,ObjectCategory::Vehicle)||ty.speed<=0||ty.naval||ty.jumpjet
                ||ty.balloon_hover||!obs.crushes(rules,e.entity_id,id){return None;}
            let speed=crate::util::fixed_math::ra2_speed_to_leptons_per_frame(ty.speed).max(0) as u64;
            let to=brain.belief.visible_projection(e.entity_id,e.cell,now,speed);
            Some((e.entity_id,Corridor{from:e.cell,to}))
        }).collect();
        if hazards.is_empty(){continue;}
        let corridors:Vec<_>=hazards.iter().map(|(_,h)|*h).collect();
        let imminent=corridors.iter().any(|h|h.imminent(u.cell));
        // Reload manoeuvre is only for actual direct fire at a crusher. Do
        // not cancel a multi-shot burst, loaded aim, or demand a remote shot.
        let gun=(!imminent).then(||obs.attack_target(id)).flatten().and_then(|target|{
            let (_,h)=hazards.iter().find(|(actor,_)|*actor==target)?;
            if distance(u.cell,h.from)>5||!obs.can_hurt(rules,id,target)
                ||obs.engage(rules,id,target)!=Engage::Ready{return None;}
            let gun=obs.selected_direct_fire(rules,id,target)?;
            Some((target,h.from,gun.range_leptons,gun.minimum_range_leptons))
        });
        let Some(ty)=obs.entity_type(rules,id)else{continue;};
        let speed=crate::util::fixed_math::ra2_speed_to_leptons_per_frame(ty.speed).max(0) as u64;
        let remaining=obs.own_rearm_remaining(id).unwrap_or(0);
        let reload=!imminent&&gun.is_some()&&super::advance::weapon_burst(rules,ty,false)<=1
            &&crush::reload_window(remaining,speed,false);
        if !imminent&&!reload{continue;}
        // Preserve stronger existing emergency (shell/superweapon etc.).
        // A normal task's earlier order is intentionally not first refusal.
        if out.ordered_this_frame(id)&&out.orders.iter().any(|o|o.actor==id
            &&brain.tracked.recorded_kind_for(now,id,o.goal)==Some(TrackedKind::Dodge)){continue;}
        let visible:Vec<EnemyEntity>=obs.visible_enemies_in_box(u.cell,26);
        if visible.len()>512{continue;}
        let guns=safety::envelopes(rules,obs,id,&visible,true);
        let legal=|via:Cell,at:Cell|{
            let cell_ok=|p:Cell|obs.is_cell_in_playfield(p.0,p.1)&&obs.is_cell_visible(p.0,p.1)
                &&obs.is_ground_walkable(p.0,p.1)&&orders::reachable(rules,obs,id,p);
            cell_ok(via)&&cell_ok(at)
                &&crush::improves(u.cell,via,at,&corridors)
                &&(safety::safe_leg(&guns,u.cell,at,true)
                    // An emergency lateral evasion can stay within a gun arc,
                    // but must never enter a new one or approach its center.
                    ||imminent&&guns.iter().all(|g|distance(u.cell,g.at)<=g.reach
                        &&distance(at,g.at)>=distance(u.cell,g.at)
                        ||!super::tactics::path_enters_control_box(u.cell,at,g.at,g.reach)))
                &&brain.safety.known_control_leg(rules,obs,id,u.cell,at,false)
        };
        // Only preserve a real native short step and re-check its remaining
        // geometry, never prolong a timer-only proposal.
        if imminent&&u.mission.known()==Some(crate::sim::mission::MissionType::Move)
            &&matches!(brain.tracked.live_kind(now,id),Some(TrackedKind::Dodge|TrackedKind::Kite)){
            if let Some(at)=obs.destination(id).filter(|&at|at!=u.cell&&distance(u.cell,at)<=2){
                let dx=(i32::from(at.0)-i32::from(u.cell.0)).signum();
                let dy=(i32::from(at.1)-i32::from(u.cell.1)).signum();
                if offset(u.cell,dx,dy).is_some_and(|via|legal(via,at)){
                    brain.crush_response.holding.insert(id,at);posts.insert(at);
                    if now%30==0{log::info!("auto play: ap096_crush {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":id,"event":"native_escape_observed",
                        "cell":u.cell,"post":at,"hazards":hazards.len()
                    }));}
                    continue;
                }
            }
        }
        if orders_sent>=MAX_ORDERS{continue;}
        let mut best=None;
        for (dx,dy) in DIRECTIONS{
            let Some(via)=offset(u.cell,dx,dy)else{continue;};
            for length in 1..=(if imminent{2}else{1}){
                let Some(at)=offset(u.cell,dx*length,dy*length)else{continue;};
                if posts.contains(&at)||!legal(via,at){continue;}
                if reload{
                    let Some((_,target,outer,inner))=gun else{continue;};
                    if !crush::reload_window(remaining,speed,dx!=0&&dy!=0)
                        ||!crush::firing_band(at,target,outer,inner){continue;}
                }
                let rank=(crush::rank(at,&corridors),std::cmp::Reverse(length),std::cmp::Reverse(at));
                if best.is_none_or(|(old,_)|rank>old){best=Some((rank,at));}
            }
        }
        let Some((_,at))=best else{
            if imminent&&now%30==0{log::info!("auto play: ap096_crush {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"event":"no_legal_escape",
                "cell":u.cell,"hazards":hazards.len()
            }));}
            continue;
        };
        let kind=if imminent{TrackedKind::Dodge}else{TrackedKind::Kite};
        if orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,kind,None,Some(at),Goal::Move{cell:at}){
            orders_sent+=1;posts.insert(at);
            brain.crush_response.holding.insert(id,at);
            log::info!("auto play: ap096_crush {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,
                "event":if imminent{"escape_proposed"}else{"reload_step_proposed"},
                "cell":u.cell,"post":at,"hazards":hazards.len(),"remaining":remaining
            }));
        }
    }
}
/// Protect a known escape from a later ordinary native fire/guard request.
/// Never suppress another emergency, a specialist entry, or human control.
pub(super) fn review(brain:&AssistBrain,obs:&Observation<'_>,out:&mut Outbox){
    let now=obs.tick();
    out.review_retain_orders(|o|{
        if !brain.crush_response.holding(now,o.actor)||obs.owned_by_hand(o.actor){return true;}
        if matches!(brain.tracked.recorded_kind_for(now,o.actor,o.goal),
            Some(TrackedKind::Dodge|TrackedKind::Kite|TrackedKind::Avoid)){return true;}
        // An unclassified Move may be a later emergency reviewer replacement.
        // It must take precedence over this soft continuity guard.
        let kind=brain.tracked.recorded_kind_for(now,o.actor,o.goal);
        if matches!(o.goal,Goal::Attack{..}|Goal::AttackMove{..}|Goal::Guard|Goal::GuardAt{..})
            ||matches!(o.goal,Goal::Move{..})&&kind==Some(TrackedKind::Move){
            log::info!("auto play: ap096_crush {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":o.actor,"event":"soft_order_veto"
            }));
            return false;
        }
        true
    });
}


/// Ordinary infantry may shoot a crusher from native range but should not
/// be offered a fresh remote Attack that lets native chase close the gap.
pub(super) fn chase_veto(rules:&RuleSet,obs:&Observation<'_>,actor:u64,target:u64)->bool{
    obs.owns_object(actor)&&obs.visible_enemy_contains(target)&&obs.is_hostile(target)
        &&obs.entity_type(rules,actor).is_some_and(|t|t.category==ObjectCategory::Infantry
            &&!t.agent&&!t.jumpjet&&!t.balloon_hover)
        &&obs.crushes(rules,target,actor)&&obs.engage(rules,actor,target)!=Engage::Ready
}
