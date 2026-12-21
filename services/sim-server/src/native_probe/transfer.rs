// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.
// Strict pre-step native handoff adapter. Deliberately limited to the stock
// ground tank profiles; no serialization of region-local pointers or IDs.
use super::{Candidate, accepts};
use vera20k_core::rules::object_type::ObjectCategory;
use vera20k_core::sim::{runtime::SimRuntime,intern::InternedId};
use vera20k_core::sim::world::{FrameEffects,UninitContext,ConcealOutcome,PlacementEvidence};
use vera20k_core::sim::combat::veterancy::Veterancy;
use crate::topology::LocalCell;

/// Explicit stock profiles; other native graphs require their own adapter.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum Tank { Medium,Heavy,Light,Destroyer,Apocalypse }
impl Tank {
    pub(crate) fn parse(name:&str)->Option<Self>{
        Some(match name {"MTNK"=>Self::Medium,"HTNK"=>Self::Heavy,"LTNK"=>Self::Light,
            "TNKD"=>Self::Destroyer,"APOC"=>Self::Apocalypse,_=>return None})
    }
    fn name(self)->&'static str{match self{
        Self::Medium=>"MTNK",Self::Heavy=>"HTNK",Self::Light=>"LTNK",
        Self::Destroyer=>"TNKD",Self::Apocalypse=>"APOC"}}
}
#[derive(Clone,Copy,Debug)]
pub(crate) struct Payload { pub tank:Tank,pub health:i32,pub strength:i32,pub facing:u8,
    pub veterancy:Veterancy,pub object_group:i32,pub control_group:i32 }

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
    let tank=Tank::parse(sim.resolve(actor.type_ref()))?;
    let object=runtime.resources.rules.object(tank.name())?;
    if actor.owner()!=owner || object.category!=ObjectCategory::Vehicle
        || core.health().current()<=0 || sim.object_is_pending_delete(id) {return None;}
    Some(Payload{tank,strength:object.strength,health:core.health().current(),facing:sim.entities().body_facing_byte(id,sim.session().binary_frame())?,
        veterancy:actor.veterancy,object_group:actor.object_group(),control_group:actor.control_group()})
}
fn same(runtime:&SimRuntime,owner:InternedId,id:u64,p:Payload)->bool{
    payload(runtime,owner,id).is_some_and(|a|a.tank==p.tank && a.strength==p.strength && a.health==p.health && a.facing==p.facing && a.veterancy==p.veterancy
        && a.object_group==p.object_group && a.control_group==p.control_group)
}
fn isolated(runtime:&SimRuntime,id:u64,gate:Candidate)->bool {
    let s=&runtime.simulation;
    s.entities().in_limbo(id) && !s.entities().is_live_on_map(id) && !s.in_logic_vector(id)
        && !s.occupancy().contains_entity(gate.local.x,gate.local.y,id) && !s.object_is_pending_delete(id)
}
/// One canonical transfer contract, also used for fixture diagnostics.
/// Distinguishing first rejection does not relax any eligibility condition.
fn checked_payload(runtime:&SimRuntime,owner:InternedId,id:u64)->Result<Payload,&'static str>{
    let p=payload(runtime,owner,id).ok_or("ineligible_payload")?;
    let sim=&runtime.simulation;
    let (actor,core)=sim.entities().get_with_core(id).ok_or("ineligible_entity")?;
    let object=runtime.resources.rules.object(p.tank.name()).ok_or("ineligible_type")?;
    if p.health>object.strength||actor.ammo().is_some(){return Err("ineligible_health_or_ammo");}
    if sim.team_script_vm().team_for_member(id).is_some()||sim.trigger_runtime().object_tag(id).is_some(){return Err("ineligible_team_or_trigger");}
    if actor.seldom.mind_control.is_stored()||actor.capture_manager().is_some()
        ||actor.unit_follower().is_some()||actor.is_unit_follower()
        ||actor.passenger_role().is_transport()||actor.passenger_role().transporter().is_some(){return Err("ineligible_relationship");}
    if actor.cloak().is_some()||actor.disguise_state().is_some()||actor.shield().is_some()
        ||actor.ares_chronoshifting()||sim.entities().is_under_emp(id)||actor.invulnerability().is_some()
        ||actor.berserk().is_active()||!actor.parasite().is_unlinked()
        ||core.status().is_offline()||core.status().is_warped_out()||core.status().on_bridge(){return Err("ineligible_status");}
    if !actor.seldom.ares.attach_effects_idle(object)||actor.phobos_attach_effects_is_stored()
        ||actor.is_tethered()||actor.held_anims().next().is_some(){return Err("ineligible_attachment");}
    if core.attack_target().target().is_some(){return Err("ineligible_target");}
    if core.rearm_timer().remaining(sim.session().binary_frame() as i32)>0{return Err("ineligible_rearm");}
    Ok(p)
}
fn eligible_payload(runtime:&SimRuntime,owner:InternedId,id:u64)->Option<Payload>{
    checked_payload(runtime,owner,id).ok()
}
pub(crate) fn eligibility_rejection(runtime:&SimRuntime,owner:InternedId,id:u64)->Option<&'static str>{
    checked_payload(runtime,owner,id).err()
}
pub(crate) fn eligible(runtime:&SimRuntime,owner:InternedId,id:u64)->bool{
    eligible_payload(runtime,owner,id).is_some()
}
/// Refusal is safe only before mutation. Unexpected native side effects are
/// fatal to the coordinated session rather than guessed rollback.
pub(crate) fn freeze(runtime:&mut SimRuntime,owner:InternedId,id:u64,gate:Candidate)->Result<Option<Payload>,String>{
    if !arrived(runtime,owner,id,gate.local){return Ok(None);}
    let Some(p)=eligible_payload(runtime,owner,id) else{return Ok(None);};
    // The committed arrival normally checked this already. Revalidate
    // before the first mutation, including callers outside the playable lane.
    if runtime.simulation.federation_has_projectile_reference(id){return Ok(None);}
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
    if runtime.resources.rules.object(p.tank.name()).is_none_or(|ty|ty.category!=ObjectCategory::Vehicle || p.strength!=ty.strength || p.health>ty.strength || ty.strength<=0){
        return Err("destination vehicle rules incompatible".into());
    }
    let id=runtime.simulation.construct_object_limbo_at_height(p.tank.name(),owner,gate.local.x,gate.local.y,p.facing,0,
        &runtime.resources.rules,&mut FrameEffects::default()).ok_or("native stage failed")?;
    if !isolated(runtime,id,gate)||!runtime.simulation.federation_restore_limbo_vehicle(id,p.health,p.veterancy,p.object_group,p.control_group){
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

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn stock_profile_mapping_is_exact_and_excludes_special_units(){
        for name in ["MTNK","HTNK","LTNK","TNKD","APOC"]{
            assert_eq!(Tank::parse(name).unwrap().name(),name);
        }
        for name in ["E1","FV","HTK","HARV","MCV","SREF","MGTK","DISK","TEST"]{
            assert!(Tank::parse(name).is_none());
        }
    }
}
