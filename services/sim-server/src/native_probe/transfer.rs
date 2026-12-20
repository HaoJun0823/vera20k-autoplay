// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.
// Strict pre-step native handoff adapter. Deliberately limited to the stock
// medium tank profile; no serialization of region-local pointers or IDs.
use super::{Candidate, accepts, PROBE_TYPE};
use vera20k_core::sim::{runtime::SimRuntime,intern::InternedId};
use vera20k_core::sim::world::{FrameEffects,UninitContext,ConcealOutcome,PlacementEvidence};
use vera20k_core::sim::combat::veterancy::Veterancy;
use crate::topology::LocalCell;

#[derive(Clone,Copy,Debug)]
pub(crate) struct Payload { pub health:i32,pub facing:u8,pub veterancy:Veterancy }

pub(crate) fn arrived(runtime:&SimRuntime,owner:InternedId,id:u64,cell:LocalCell)->bool {
    let sim=&runtime.simulation;
    sim.entities().get(id).is_some_and(|a|a.owner()==owner &&
        (a.position.rx(),a.position.ry())==(cell.x,cell.y))
        && sim.entities().is_live_on_map(id) && sim.entities().is_locomotor_resting(id)
        && sim.occupancy().contains_entity(cell.x,cell.y,id) && !sim.object_is_pending_delete(id)
}

fn payload(runtime:&SimRuntime,owner:InternedId,id:u64)->Option<Payload>{
    let sim=&runtime.simulation;
    let (actor,core)=sim.entities().get_with_core(id)?;
    if actor.owner()!=owner || sim.resolve(actor.type_ref())!=PROBE_TYPE
        || core.health().current()<=0 || sim.object_is_pending_delete(id) {return None;}
    Some(Payload{health:core.health().current(),facing:sim.entities().body_facing_byte(id,sim.session().binary_frame())?,
        veterancy:actor.veterancy})
}
fn same(runtime:&SimRuntime,owner:InternedId,id:u64,p:Payload)->bool{
    payload(runtime,owner,id).is_some_and(|a|a.health==p.health && a.facing==p.facing && a.veterancy==p.veterancy)
}
fn isolated(runtime:&SimRuntime,id:u64,gate:Candidate)->bool {
    let s=&runtime.simulation;
    s.entities().in_limbo(id) && !s.entities().is_live_on_map(id) && !s.in_logic_vector(id)
        && !s.occupancy().contains_entity(gate.local.x,gate.local.y,id) && !s.object_is_pending_delete(id)
}
/// Refusal is safe only before mutation. Unexpected native side effects are
/// fatal to the coordinated session rather than guessed rollback.
pub(crate) fn freeze(runtime:&mut SimRuntime,owner:InternedId,id:u64,gate:Candidate)->Result<Option<Payload>,String>{
    if !arrived(runtime,owner,id,gate.local){return Ok(None);}
    let Some(p)=payload(runtime,owner,id) else{return Ok(None);};
    let sim=&runtime.simulation;
    let (actor,core)=sim.entities().get_with_core(id).ok_or("missing source")?;
    let object=runtime.resources.rules.object(PROBE_TYPE).ok_or("missing native type")?;
    // Explicit limited profile. Do not recreate a transport, active reload,
    // combat target, cloak, EMP, attached effect or arbitrary native graph.
    if p.health>object.strength || actor.ammo().is_some()
        || actor.passenger_role().is_transport() || actor.passenger_role().transporter().is_some()
        || actor.cloak().is_some() || actor.disguise_state().is_some() || actor.shield().is_some()
        || actor.ares_chronoshifting() || sim.entities().is_under_emp(id)
        || actor.invulnerability().is_some() || actor.berserk().is_active()
        || !actor.parasite().is_unlinked() || core.status().is_offline()
        || core.status().is_warped_out() || core.status().on_bridge()
        || !actor.seldom.ares.attach_effects_idle(object) || actor.phobos_attach_effects_is_stored() || actor.is_tethered() || actor.held_anims().next().is_some()
        || core.attack_target().target().is_some() || core.rearm_timer().remaining(sim.session().binary_frame() as i32)>0
    {return Ok(None);}
    let result=runtime.simulation.techno_limbo_with_context(id,UninitContext::new(&runtime.resources.rules));
    if result!=ConcealOutcome::Concealed || !isolated(runtime,id,gate) || !same(runtime,owner,id,p){
        return Err("native source freeze invariant failed".into());
    }
    Ok(Some(p))
}
fn reveal(runtime:&mut SimRuntime,owner:InternedId,id:u64,gate:Candidate,p:Payload)->Result<(),String>{
    if !isolated(runtime,id,gate)||!same(runtime,owner,id,p)||!accepts(runtime,gate.local){
        return Err("unsafe native reveal".into());
    }
    let actual=runtime.simulation.reveal_constructed_object_at_height(id,gate.local.x,gate.local.y,p.facing,0,
        PlacementEvidence::EvaluateMark,&runtime.resources.rules,&mut FrameEffects::default());
    let s=&runtime.simulation;
    if actual!=Some(id)||!s.entities().is_live_on_map(id)||!s.in_logic_vector(id)
        || !s.occupancy().contains_entity(gate.local.x,gate.local.y,id)||!same(runtime,owner,id,p){
        return Err("native reveal invariant failed".into());
    }
    Ok(())
}
pub(crate) fn admit(runtime:&mut SimRuntime,owner:InternedId,gate:Candidate,p:Payload)->Result<Option<u64>,String>{
    if !accepts(runtime,gate.local){return Ok(None);}
    if runtime.resources.rules.object(PROBE_TYPE).is_none_or(|ty|p.health>ty.strength || ty.strength<=0){
        return Err("destination vehicle rules incompatible".into());
    }
    let id=runtime.simulation.construct_object_limbo_at_height(PROBE_TYPE,owner,gate.local.x,gate.local.y,p.facing,0,
        &runtime.resources.rules,&mut FrameEffects::default()).ok_or("native stage failed")?;
    if !isolated(runtime,id,gate)||!runtime.simulation.federation_restore_limbo_vehicle(id,p.health,p.veterancy){
        return Err("native destination restore failed".into());
    }
    reveal(runtime,owner,id,gate,p)?;
    Ok(Some(id))
}
pub(crate) fn restore(runtime:&mut SimRuntime,owner:InternedId,id:u64,gate:Candidate,p:Payload)->Result<(),String>{
    reveal(runtime,owner,id,gate,p)
}
pub(crate) fn retire(runtime:&mut SimRuntime,owner:InternedId,id:u64,gate:Candidate,p:Payload)->Result<(),String>{
    if !isolated(runtime,id,gate)||!same(runtime,owner,id,p){return Err("unsafe source retirement".into());}
    runtime.simulation.uninit_with_context(id,UninitContext::new(&runtime.resources.rules));
    if !runtime.simulation.object_is_pending_delete(id) || runtime.simulation.entities().is_live_on_map(id){
        return Err("source retirement failed".into());
    }
    Ok(())
}
