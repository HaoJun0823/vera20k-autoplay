//! Actor-local counterintelligence continuity, never hidden target admission.
use crate::rules::{object_type::ObjectCategory, ruleset::RuleSet};
use crate::sim::control::{Goal, brain::Outbox, observation::{EnemyEntity,Observation}};
use super::{AssistBrain,census::Unit,tracked::TrackedKind};

pub(super) fn detector(rules:&RuleSet,obs:&Observation<'_>,u:&Unit)->bool {
    u.traits.scout && obs.object_type(rules,u.type_id).is_some_and(|t|
        t.category==ObjectCategory::Infantry && t.detect_disguise)
}

pub(super) fn protected(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    visible:&[EnemyEntity])->bool {
    let id=u.entity_id;
    if !detector(rules,obs,u)||!u.controllable()||u.in_service()||u.health_permille<550
        ||!brain.tasking.survey(id)||brain.tasking.rotating(id)
        ||brain.safety.reserved(rules,obs,u)||brain.safety.specialist_returning(id)
        ||brain.tracked.tasks.get(id).is_some(){return false;}
    obs.own_detector_engagement(rules,id).is_some_and(|at|
        super::safety::safe_attack_leg(rules,obs,u,at,visible)
        &&brain.belief.permits(u.cell,at))
}

/// Only cancel soft replacement proposals. Retain every emergency retreat,
/// safety override, manual handoff and specialist command. No fresh Attack
/// is emitted, and the existing native acquisition remains engine-owned.
pub(super) fn review(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    visible:&[EnemyEntity],out:&mut Outbox){
    let now=obs.tick();
    out.review_retain_orders(|o|{
        let id=o.actor;
        if !matches!(o.goal,Goal::Move{..}|Goal::AttackMove{..}|Goal::Guard|Goal::GuardAt{..}
            |Goal::Stop|Goal::Attack{..}) {return true;}
        if !matches!(brain.tracked.recorded_kind_for(now,id,o.goal),
            Some(TrackedKind::Move|TrackedKind::AttackMove|TrackedKind::Guard|TrackedKind::Attack|TrackedKind::Engage))
            ||brain.safety.urgent_order(id,o.goal,now){return true;}
        let Some(u)=brain.census.unit(id)else{return true;};
        if !protected(brain,rules,obs,u,visible){return true;}
        // Do not suppress a safety stop for a visible hazard or an
        // incoming strike; the existing hazard owner has final authority.
        if !obs.observed_superweapon_strikes(rules).is_empty(){return true;}
        log::info!("auto play: ap094_detector_hold {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"actor":id,"suppressed":format!("{:?}",o.goal)}));
        false
    });
}
