// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.
// Strict pre-step native handoff adapter. Deliberately limited to the stock
// ground tank profiles; no serialization of region-local pointers or IDs.
use super::{Candidate, accepts};
use vera20k_core::rules::object_type::ObjectCategory;
use vera20k_core::sim::{runtime::SimRuntime,intern::InternedId};
use vera20k_core::sim::world::{FrameEffects,UninitContext,ConcealOutcome,PlacementEvidence};
use vera20k_core::sim::combat::veterancy::Veterancy;
use vera20k_core::sim::{ammo::TechnoAmmo,timer::CdTimer};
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
/// The supported payload implicitly carries exactly pristine unlimited ammo
/// and the construction-default reload clock; native checkpoints verify both.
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
/// The stock profile can reconstruct this exact state through the native
/// constructor. Do not discard finite ammo, signed modifications or links.
fn ammo_rejection(ammo:Option<&TechnoAmmo>,rule_ammo:i32,initial_ammo:i32,reload:CdTimer)->Option<&'static str>{
    if rule_ammo!=-1||initial_ammo!=-1{return Some("ineligible_ammo_rules");}
    if !ammo.is_some_and(TechnoAmmo::is_pristine_unlimited){return Some("ineligible_ammo_state");}
    if reload!=CdTimer::default(){return Some("ineligible_ammo_reload");}
    None
}
fn same(runtime:&SimRuntime,owner:InternedId,id:u64,p:Payload)->bool{
    let Some(actor)=runtime.simulation.entities().get(id) else{return false;};
    let Some(object)=runtime.resources.rules.object(p.tank.name()) else{return false;};
    if ammo_rejection(actor.ammo(),object.ammo,object.initial_ammo,actor.ammo_reload_timer()).is_some(){return false;}
    payload(runtime,owner,id).is_some_and(|a|a.tank==p.tank && a.strength==p.strength && a.health==p.health && a.facing==p.facing && a.veterancy==p.veterancy
        && a.object_group==p.object_group && a.control_group==p.control_group)
}
fn isolated(runtime:&SimRuntime,id:u64,gate:Candidate)->bool {
    let s=&runtime.simulation;
    s.entities().in_limbo(id) && !s.entities().is_live_on_map(id) && !s.in_logic_vector(id)
        && !s.occupancy().contains_entity(gate.local.x,gate.local.y,id) && !s.object_is_pending_delete(id)
}
/// One canonical transfer contract. Normal travel stops at the first
/// rejection; fixture diagnostics collect every independently testable cause.
fn inspect_payload(runtime:&SimRuntime,owner:InternedId,id:u64,mut diagnostics:Option<&mut Vec<&'static str>>)->Result<Payload,&'static str>{
    let p=payload(runtime,owner,id).ok_or("ineligible_payload")?;
    let sim=&runtime.simulation;
    let (actor,core)=sim.entities().get_with_core(id).ok_or("ineligible_entity")?;
    let object=runtime.resources.rules.object(p.tank.name()).ok_or("ineligible_type")?;
    let mut first=None;
    macro_rules! reject {
        ($condition:expr,$reason:expr) => {
            if $condition {
                let reason=$reason;
                if let Some(reasons)=diagnostics.as_deref_mut(){
                    reasons.push(reason);
                    if first.is_none(){first=Some(reason);}
                }else{return Err(reason);}
            }
        };
    }
    reject!(p.health>object.strength,"ineligible_health");
    if let Some(reason)=ammo_rejection(actor.ammo(),object.ammo,object.initial_ammo,actor.ammo_reload_timer()){
        reject!(true,reason);
    }
    reject!(sim.team_script_vm().team_for_member(id).is_some()||sim.trigger_runtime().object_tag(id).is_some(),"ineligible_team_or_trigger");
    reject!(actor.seldom.mind_control.is_stored()||actor.capture_manager().is_some()
        ||actor.unit_follower().is_some()||actor.is_unit_follower()
        ||actor.passenger_role().is_transport()||actor.passenger_role().transporter().is_some(),"ineligible_relationship");
    reject!(actor.cloak().is_some()||actor.disguise_state().is_some()||actor.shield().is_some()
        ||actor.ares_chronoshifting()||sim.entities().is_under_emp(id)||actor.invulnerability().is_some()
        ||actor.berserk().is_active()||!actor.parasite().is_unlinked()
        ||core.status().is_offline()||core.status().is_warped_out()||core.status().on_bridge(),"ineligible_status");
    reject!(!actor.seldom.ares.attach_effects_idle(object)||actor.phobos_attach_effects_is_stored()
        ||actor.is_tethered()||actor.held_anims().next().is_some(),"ineligible_attachment");
    reject!(core.attack_target().target().is_some(),"ineligible_target");
    reject!(core.rearm_timer().remaining(sim.session().binary_frame() as i32)>0,"ineligible_rearm");
    if let Some(reason)=first{Err(reason)}else{Ok(p)}
}
fn checked_payload(runtime:&SimRuntime,owner:InternedId,id:u64)->Result<Payload,&'static str>{
    inspect_payload(runtime,owner,id,None)
}
/// Only the opt-in fixture path allocates the diagnostic string. Its stable
/// semicolon-delimited encoding contains no CSV delimiter or local pointers.
pub(crate) fn eligibility_diagnostics(runtime:&SimRuntime,owner:InternedId,id:u64)->(Option<&'static str>,String){
    let mut reasons=Vec::new();
    let first=inspect_payload(runtime,owner,id,Some(&mut reasons)).err();
    if let Some(reason)=first{
        if reasons.is_empty(){reasons.push(reason);}
    }
    let mut detail=format!("reject={}",reasons.join("|"));
    if let Some(actor)=runtime.simulation.entities().get(id){
        if let Some(object)=runtime.resources.rules.object(runtime.simulation.resolve(actor.type_ref())){
            detail.push_str(&format!(";rule_ammo={};initial_ammo={}",object.ammo,object.initial_ammo));
        }
        if let Some(ammo)=actor.ammo(){
            detail.push_str(&format!(";current={};max={};pristine={};dock={}",ammo.current(),ammo.max(),ammo.is_pristine_unlimited(),ammo.dock().is_some()));
        }else{detail.push_str(";ammo=missing");}
        let reload=actor.ammo_reload_timer();
        detail.push_str(&format!(";reload_start={};reload_duration={}",reload.start_frame(),reload.duration()));
    }
    (first,detail)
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
pub(crate) fn freeze(runtime:&mut SimRuntime,owner:InternedId,id:u64,gate:Candidate)->Result<Result<Payload,&'static str>,String>{
    if !arrived(runtime,owner,id,gate.local){return Ok(Err("freeze_not_arrived"));}
    let p=match checked_payload(runtime,owner,id){Ok(p)=>p,Err(reason)=>return Ok(Err(reason))};
    // The committed arrival normally checked this already. Revalidate
    // before the first mutation, including callers outside the playable lane.
    if runtime.simulation.federation_has_projectile_reference(id){return Ok(Err("freeze_projectile_reference"));}
    let result=runtime.simulation.techno_limbo_with_context(id,UninitContext::new(&runtime.resources.rules));
    if result!=ConcealOutcome::Concealed || !isolated(runtime,id,gate) || !same(runtime,owner,id,p){
        return Err("native source freeze invariant failed".into());
    }
    Ok(Ok(p))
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
    if runtime.resources.rules.object(p.tank.name()).is_none_or(|ty|ty.category!=ObjectCategory::Vehicle || p.strength!=ty.strength || p.health>ty.strength || ty.strength<=0 || ty.ammo != -1 || ty.initial_ammo != -1){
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
    fn only_exact_native_constructor_ammo_is_admissible(){
        let idle=CdTimer::default();
        let mut ammo=TechnoAmmo::new(-1);
        assert_eq!(ammo_rejection(Some(&ammo),-1,-1,idle),None);
        assert_eq!(ammo_rejection(Some(&ammo),-1,0,idle),Some("ineligible_ammo_rules"));
        assert_eq!(ammo_rejection(Some(&ammo),4,-1,idle),Some("ineligible_ammo_rules"));
        assert_eq!(ammo_rejection(None,-1,-1,idle),Some("ineligible_ammo_state"));
        assert_eq!(ammo_rejection(Some(&TechnoAmmo::new(5)),-1,-1,idle),Some("ineligible_ammo_state"));
        ammo.add(-1);
        assert_eq!(ammo_rejection(Some(&ammo),-1,-1,idle),Some("ineligible_ammo_state"));
        ammo.refill();
        ammo.begin_release();
        assert_eq!(ammo_rejection(Some(&ammo),-1,-1,idle),Some("ineligible_ammo_state"));
        ammo.consume_release(true);
        for clock in [CdTimer::from_raw(-1,1),CdTimer::from_raw(0,1),CdTimer::from_raw(0,0)]{
            assert_eq!(ammo_rejection(Some(&ammo),-1,-1,clock),Some("ineligible_ammo_reload"));
        }
        assert_eq!(ammo_rejection(Some(&ammo),-1,-1,idle),None);
    }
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
