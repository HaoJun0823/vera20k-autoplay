//! AP026 native adapter for bounded soft-intent continuity. It does not
//! issue orders or own a resource; it filters a narrow ordinary reversal
//! before the existing safety and native admission boundaries.
use std::collections::{BTreeMap,BTreeSet};
use crate::rules::ruleset::RuleSet;
use crate::sim::control::{Goal,brain::Outbox,observation::Observation};
use crate::sim::mission::MissionType;
use vera20k_skylyn_core::commitment::IntentHistory;
use super::{AssistBrain,tracked::TrackedKind};

#[derive(Debug,Default)]
pub(super) struct Continuity {
    history:BTreeMap<u64,IntentHistory<Goal>>,
}
impl Continuity {
    pub(super) fn release(&mut self,id:u64) {self.history.remove(&id);}
    pub(super) fn clear(&mut self){self.history.clear();}
    pub(super) fn retain(&mut self,keep:impl Fn(u64)->bool){
        self.history.retain(|id,_|keep(*id));
    }
    pub(super) fn admitted(&mut self,actor:u64,goal:Goal,kind:Option<TrackedKind>,tick:u64,cell:(u16,u16)){
        if !soft(goal,kind){self.release(actor);return;}
        self.history.entry(actor).and_modify(|h|h.admitted(goal,tick,cell))
            .or_insert_with(||IntentHistory::new(goal,tick,cell));
    }
}
fn soft(goal:Goal,kind:Option<TrackedKind>)->bool{
    matches!((goal,kind),(Goal::Move{..},Some(TrackedKind::Move))
        |(Goal::AttackMove{..},Some(TrackedKind::AttackMove)))
}
pub(super) fn review(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox){
    let now=obs.tick();
    let mut suppress=BTreeSet::new();
    for order in &out.orders {
        let actor=order.actor;
        if !soft(order.goal,brain.tracked.recorded_kind_for(now,actor,order.goal))
            || !super::advance::ordinary::member(brain,actor)
            || brain.tracked.tasks.get(actor).is_some()
            || brain.tracked.paused_override(actor).is_some()
            || brain.tracked.held(now,actor)
            || out.attachments.iter().any(|a|a.actor==actor){continue;}
        let Some(unit)=brain.census.unit(actor)else{continue;};
        if !unit.controllable()||unit.in_service()||unit.health_permille<700
            || obs.attack_target(actor).is_some(){continue;}
        let Some(history)=brain.continuity.history.get(&actor)else{continue;};
        let Some(cell)=obs.destination(actor)else{continue;};
        let native=match unit.mission.known(){
            Some(MissionType::Move)=>Goal::Move{cell},
            Some(MissionType::AttackMove)=>Goal::AttackMove{cell},
            _=>continue,
        };
        if !history.blocks_reversal(order.goal,native,now,unit.cell){continue;}
        // No suppression if danger is now visible, if B is no longer a
        // reachable/safe leg, or if the actor is no longer a normal owner.
        let visible=obs.visible_enemies_in_box(unit.cell,24);
        if visible.iter().any(|e|obs.can_hurt(rules,e.entity_id,actor))
            || !super::orders::reachable(rules,obs,actor,cell)
            || !super::safety::safe_attack_leg(rules,obs,unit,cell,&visible){continue;}
        suppress.insert(actor);
        log::info!("auto play: ap026_soft_reversal_held tick={now} actor={actor} native={native:?} wanted={:?}",order.goal);
    }
    if !suppress.is_empty(){out.review_retain_orders(|o|!suppress.contains(&o.actor));}
}
