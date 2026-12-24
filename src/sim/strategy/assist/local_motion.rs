//! The local movement controller owns the command outlet for projectile
//! dodge, reload/escape and ordinary avoidance Move skills.
//! The two passes preserve the established sequence (all projectile
//! escapes, then reload steps) and the native wave accounting. This is not
//! another arbitration layer: it submits through the existing Tracker/Host.
use crate::rules::ruleset::RuleSet;
use crate::sim::control::{Goal, brain::Outbox, observation::{Observation, OwnPlainMove}};
use super::{AssistBrain, tracked::{TrackedKind, Tracker}};

/// Read back the real native execution of a short movement skill in the
/// existing per-actor observation loop. A completed step is not a completed
/// strategic objective. Service, specialists and scope changes are left to
/// their existing owners.
pub(super) fn observe_step(tracker: &mut Tracker, trace: Option<u64>,
    rules: &RuleSet, obs: &Observation<'_>, unit: &super::census::Unit) {
    let now = obs.tick();
    let id = unit.entity_id;
    if !unit.traits.combat || !unit.controllable() || unit.in_service()
        || tracker.short_move(now,id).is_none() || tracker.held(now,id)
        || tracker.tasks.get(id).is_some() || obs.is_deployed(id)
        || obs.own_warp_in_progress(id)
        || !super::census::ground_combatant(rules,obs,unit) { return; }
    let native = obs.own_plain_move(id);
    if tracker.reconcile_short_move(now,id,unit.cell,native) && trace == Some(id) {
        log::info!("auto play: actor06_step_observed tick={now} actor={id} native={native:?} cell={:?}",
            unit.cell);
    }
}

/// A matching in-flight short step can be retained, not re-proposed. This
/// is observation only: it must never create a fresh Outbox/Tracker receipt.
pub(super) fn continuing_step(tracker:&Tracker, obs:&Observation<'_>, actor:u64)
    -> Option<(u16,u16)> {
    let cell = tracker.short_move(obs.tick(),actor)?.cell?;
    (obs.own_plain_move(actor) == OwnPlainMove::MovingTo(cell)).then_some(cell)
}

pub(super) fn submit_move(tracker: &mut Tracker, trace: Option<u64>, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox, actor: u64, kind: TrackedKind,
    cell: (u16, u16)) -> bool {
    // Suppress only an exact observed local move with no conflicting
    // same-frame proposal. A changed hazard may still choose a new step.
    if super::actor_continuity_enabled()
        && matches!(kind, TrackedKind::Dodge | TrackedKind::Kite)
        && !out.ordered_this_frame(actor)
        // Do not suppress an emergency priority promotion from Kite to Dodge.
        && tracker.short_move(obs.tick(),actor).is_some_and(|step|step.kind == kind)
        && continuing_step(tracker,obs,actor) == Some(cell) {
        return false;
    }
    super::orders::issue_tracked(tracker, trace, out, rules, obs, actor,
        kind, None, Some(cell), Goal::Move { cell })
}

pub(super) fn projectiles(brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox) {
    let Some(survey) = super::dodge::survey(rules, obs) else { return; };
    let mut pending_steps = Vec::new();
    for unit in &brain.census.units {
        if out.ordered_this_frame(unit.entity_id) { continue; }
        let Some(step) = super::dodge::choose_step(brain, rules, obs, unit,
            &survey, &pending_steps) else { continue; };
        if submit_move(&mut brain.tracked, brain.trace, rules, obs, out,
            unit.entity_id, TrackedKind::Dodge, step.cell) && step.neighbour {
            if let Some(travel) = step.sidestep_travel {
                pending_steps.push((unit.entity_id, step.cell, travel));
            }
            if super::trace_enabled("AUTOPLAY_V56_TRACE") {
                log::info!("auto play: v56_collateral_dodge tick={} actor={} wave={} cell={:?}",
                    obs.tick(), unit.entity_id, step.wave, step.cell);
            }
        }
    }
    for (actor, cell, travel) in pending_steps {
        super::advance::record_sidestep(brain, obs.tick(), actor, cell, travel);
    }
}

pub(super) fn run(brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox) {
    projectiles(brain, rules, obs, out);
    let survey = super::kite::survey(rules, obs);
    for unit in &brain.census.units {
        // A refused projectile candidate does not own this actor. Only
        // an accepted earlier order prevents the reload skill from asking.
        if out.ordered_this_frame(unit.entity_id) { continue; }
        let Some(cell) = super::kite::choose_step(brain, rules, obs, unit,
            &survey.index, &survey.enemy_cell, &survey.parasites) else { continue; };
        submit_move(&mut brain.tracked, brain.trace, rules, obs, out,
            unit.entity_id, TrackedKind::Kite, cell);
    }
}
