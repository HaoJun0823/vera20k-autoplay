// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.
// Strict pre-step native handoff adapter. Deliberately limited to the stock
// ground tank profiles; no serialization of region-local pointers or IDs.
use super::{Candidate, accepts};
use vera20k_core::rules::object_type::ObjectCategory;
use vera20k_core::sim::{runtime::SimRuntime,intern::InternedId};
use vera20k_core::sim::world::{FrameEffects,UninitContext,ConcealOutcome,PlacementEvidence};
use vera20k_core::sim::combat::veterancy::Veterancy;
use vera20k_core::sim::{ammo::TechnoAmmo,cloak_disguise::DisguiseRuntime,timer::CdTimer};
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
/// The supported payload carries pristine unlimited ammo implicitly, plus
/// the exact raw clock and pointer-free disguise state explicitly. A native
/// constructor initializes clocks at its own frame, not the source's frame.
#[derive(Clone,Copy,Debug)]
pub(crate) struct Payload { pub tank:Tank,pub health:i32,pub strength:i32,pub facing:u8,
    pub veterancy:Veterancy,pub object_group:i32,pub control_group:i32,
    pub ammo_reload:CdTimer,pub disguise:Option<DisguiseRuntime> }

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
        veterancy:actor.veterancy,object_group:actor.object_group(),control_group:actor.control_group(),
        ammo_reload:actor.ammo_reload_timer(),disguise:actor.disguise_state().copied()})
}
/// The stock profile can reconstruct this exact state through the native
/// constructor. Do not discard finite ammo, signed modifications or links.
fn ammo_rejection(ammo:Option<&TechnoAmmo>,rule_ammo:i32,initial_ammo:i32,reload:CdTimer,now:i32)->Option<&'static str>{
    if rule_ammo!=-1||initial_ammo!=-1{return Some("ineligible_ammo_rules");}
    if !ammo.is_some_and(TechnoAmmo::is_pristine_unlimited){return Some("ineligible_ammo_state");}
    if reload.duration()!=0||reload.remaining(now)!=0{return Some("ineligible_ammo_reload");}
    None
}
fn disguise_rejection(disguise:Option<&DisguiseRuntime>,now:i32)->Option<&'static str>{
    if !disguise.is_some_and(|d|d.is_pristine_undisguised()
        &&d.reveal_timer().remaining(now)==0&&d.blink_timer().remaining(now)==0){
        return Some("ineligible_disguise_state");
    }
    None
}
fn same(runtime:&SimRuntime,owner:InternedId,id:u64,p:Payload)->bool{
    let Some(actor)=runtime.simulation.entities().get(id) else{return false;};
    let Some(object)=runtime.resources.rules.object(p.tank.name()) else{return false;};
    if ammo_rejection(actor.ammo(),object.ammo,object.initial_ammo,actor.ammo_reload_timer(),runtime.simulation.session().binary_frame() as i32).is_some(){return false;}
    if disguise_rejection(actor.disguise_state(),runtime.simulation.session().binary_frame() as i32).is_some(){return false;}
    payload(runtime,owner,id).is_some_and(|a|a.tank==p.tank && a.strength==p.strength && a.health==p.health && a.facing==p.facing && a.veterancy==p.veterancy
        && a.object_group==p.object_group && a.control_group==p.control_group
        && a.ammo_reload==p.ammo_reload && a.disguise==p.disguise)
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
    let now=sim.session().binary_frame() as i32;
    reject!(p.health>object.strength,"ineligible_health");
    if let Some(reason)=ammo_rejection(actor.ammo(),object.ammo,object.initial_ammo,actor.ammo_reload_timer(),now){
        reject!(true,reason);
    }
    reject!(sim.team_script_vm().team_for_member(id).is_some()||sim.trigger_runtime().object_tag(id).is_some(),"ineligible_team_or_trigger");
    reject!(actor.seldom.mind_control.is_stored()||actor.capture_manager().is_some()
        ||actor.unit_follower().is_some()||actor.is_unit_follower()
        ||actor.passenger_role().is_transport()||actor.passenger_role().transporter().is_some(),"ineligible_relationship");
    reject!(object.can_disguise||object.perma_disguise||object.disguise_when_still,"ineligible_disguise_rules");
    if let Some(reason)=disguise_rejection(actor.disguise_state(),now){reject!(true,reason);}
    reject!(actor.cloak().is_some(),"ineligible_cloak");
    reject!(actor.shield().is_some(),"ineligible_shield");
    reject!(actor.ares_chronoshifting(),"ineligible_chronoshift");
    reject!(sim.entities().is_under_emp(id),"ineligible_emp");
    reject!(actor.invulnerability().is_some(),"ineligible_invulnerability");
    reject!(actor.berserk().is_active(),"ineligible_berserk");
    reject!(!actor.parasite().is_unlinked(),"ineligible_parasite");
    reject!(core.status().is_offline(),"ineligible_offline");
    reject!(core.status().is_warped_out(),"ineligible_warped_out");
    reject!(core.status().on_bridge(),"ineligible_bridge");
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
        if let Some(d)=actor.disguise_state(){
            detail.push_str(&format!(";disguise_pristine={};disguised={};disguise_creation={};disguise_type_present={};disguise_house_present={};reveal_start={};reveal_duration={};blink_start={};blink_duration={}",
                d.is_pristine_undisguised(),d.is_disguised(),d.creation_frame(),d.type_id().is_some(),d.house().is_some(),
                d.reveal_timer().start_frame(),d.reveal_timer().duration(),d.blink_timer().start_frame(),d.blink_timer().duration()));
        }else{detail.push_str(";disguise=missing");}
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
        return Err(invariant_error(runtime,owner,id,p,"native source freeze invariant failed"));
    }
    Ok(Ok(p))
}
fn reveal(runtime:&mut SimRuntime,owner:InternedId,id:u64,gate:Candidate,p:Payload)->Result<(),String>{
    if !isolated(runtime,id,gate)||!same(runtime,owner,id,p)||!accepts(runtime,gate.local){
        return Err(invariant_error(runtime,owner,id,p,"unsafe native reveal"));
    }
    let actual=runtime.simulation.reveal_constructed_object_at_height(id,gate.local.x,gate.local.y,p.facing,0,
        PlacementEvidence::EvaluateMark,&runtime.resources.rules,&mut FrameEffects::default());
    let s=&runtime.simulation;
    if actual!=Some(id)||!s.entities().is_live_on_map(id)||!s.in_logic_vector(id)
        || !s.occupancy().contains_entity(gate.local.x,gate.local.y,id)||!same(runtime,owner,id,p){
        return Err(invariant_error(runtime,owner,id,p,"native reveal invariant failed"));
    }
    Ok(())
}
fn invariant_error(runtime:&SimRuntime,owner:InternedId,id:u64,p:Payload,stage:&str)->String{
    let (_,detail)=eligibility_diagnostics(runtime,owner,id);
    format!("{stage}: expected {p:?}; actual {:?}; {detail}",payload(runtime,owner,id))
}
/// Native construction + exact state reconstruction. Kept separate from
/// occupancy admission so the asset-free constructor regression can execute
/// this same code path without claiming a real crossing.
fn stage(runtime:&mut SimRuntime,owner:InternedId,gate:Candidate,p:Payload)->Result<u64,String>{
    let now=runtime.simulation.session().binary_frame() as i32;
    let disguise=p.disguise.ok_or("payload lacks pristine disguise state")?;
    if p.ammo_reload.duration()!=0||p.ammo_reload.remaining(now)!=0||disguise_rejection(Some(&disguise),now).is_some(){
        return Err("destination received incompatible raw idle state".into());
    }
    if runtime.resources.rules.object(p.tank.name()).is_none_or(|ty|ty.category!=ObjectCategory::Vehicle || p.strength!=ty.strength || p.health>ty.strength || ty.strength<=0 || ty.ammo != -1 || ty.initial_ammo != -1 || ty.can_disguise || ty.perma_disguise || ty.disguise_when_still){
        return Err("destination vehicle rules incompatible".into());
    }
    let id=runtime.simulation.construct_object_limbo_at_height(p.tank.name(),owner,gate.local.x,gate.local.y,p.facing,0,
        &runtime.resources.rules,&mut FrameEffects::default()).ok_or("native stage failed")?;
    if !isolated(runtime,id,gate)||!runtime.simulation.federation_restore_limbo_vehicle(id,p.health,p.veterancy,p.object_group,p.control_group,p.ammo_reload,disguise)
        ||!same(runtime,owner,id,p){
        return Err(invariant_error(runtime,owner,id,p,"native destination restore failed"));
    }
    Ok(id)
}
pub(crate) fn admit(runtime:&mut SimRuntime,owner:InternedId,gate:Candidate,p:Payload)->Result<Option<u64>,String>{
    if !accepts(runtime,gate.local){return Ok(None);}
    let id=stage(runtime,owner,gate,p)?;
    reveal(runtime,owner,id,gate,p)?;
    Ok(Some(id))
}
pub(crate) fn restore(runtime:&mut SimRuntime,owner:InternedId,id:u64,gate:Candidate,p:Payload)->Result<(),String>{
    reveal(runtime,owner,id,gate,p)
}
pub(crate) fn retire(runtime:&mut SimRuntime,owner:InternedId,id:u64,gate:Candidate,p:Payload)->Result<(),String>{
    if !isolated(runtime,id,gate)||!same(runtime,owner,id,p){return Err(invariant_error(runtime,owner,id,p,"unsafe source retirement"));}
    runtime.simulation.uninit_with_context(id,UninitContext::new(&runtime.resources.rules));
    if !runtime.simulation.object_is_pending_delete(id) || runtime.simulation.entities().is_live_on_map(id){
        return Err("source retirement failed".into());
    }
    Ok(())
}

/// Asset-free, production-constructor regression using real native objects
/// and the exact adapter admission predicates/limbo restore implementation.
/// There is no map, native stepping, directory commit or crossing in this
/// check; it must never be used as a traffic or performance measurement.
pub(crate) fn constructor_smoke()->Result<(),String>{
    use vera20k_core::rules::{ini_parser::IniFile,ruleset::RuleSet};
    use vera20k_core::sim::{house_state::HouseState,runtime::SimResources,world::Simulation};
    use crate::topology::WorldCell;
    let rules=RuleSet::from_ini(&IniFile::from_str("[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=400\nSpeed=5\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nAmmo=-1\nInitialAmmo=-1\n"))
        .map_err(|e|format!("adapter smoke rules: {e:?}"))?;
    let resources=std::sync::Arc::new(SimResources::new(rules));
    let runtime=|seed| {
        let mut simulation=Simulation::with_seed(seed);
        simulation.intern_rule_type_ids(&resources.rules);
        let owner=simulation.intern("Americans");
        simulation.register_house(HouseState::new(owner,0,None,true,0,10));
        simulation.resolve_type_handles(&resources.rules);
        (SimRuntime{simulation,resources:resources.clone()},owner)
    };
    let (mut source,owner)=runtime(3);
    let (mut dest,proxy)=runtime(4);
    let gate=Candidate{region:0,tangent:0,depth:0,world:WorldCell{u:0,v:0},local:LocalCell{x:10,y:10}};
    let id=source.simulation.construct_object_limbo_at_height("MTNK",owner,10,10,0,0,&source.resources.rules,&mut FrameEffects::default())
        .ok_or("constructor smoke: native source construction failed")?;
    if !isolated(&source,id,gate){return Err("constructor smoke: source not isolated".into());}
    let p=checked_payload(&source,owner,id).map_err(|reason|{
        let (_,detail)=eligibility_diagnostics(&source,owner,id);
        format!("constructor smoke: native fresh source refused: {reason}; {detail}")
    })?;
    println!("native_adapter_fresh_source_passed {:?}",p);
    let native=stage(&mut dest,proxy,gate,p)?;
    if !same(&dest,proxy,native,p){return Err("constructor smoke: fresh copy mismatch".into());}
    // Deliberately older zero-duration anchors (signed wrapping native
    // frames) witness genuine restoration instead of accepting a new clock.
    let mut old=p;
    old.ammo_reload=CdTimer::from_raw(-2,0);
    old.disguise=Some(DisguiseRuntime::new(u32::MAX-1));
    let older=stage(&mut dest,proxy,gate,old)?;
    if !same(&dest,proxy,older,old)||same(&dest,proxy,older,p){
        return Err("constructor smoke: exact older anchors not restored".into());
    }
    let mut active=old.disguise.ok_or("unexpected absent disguise")?;
    active.raise(1);
    if dest.simulation.federation_restore_limbo_vehicle(older,old.health,old.veterancy,old.object_group,old.control_group,old.ammo_reload,active)
        ||dest.simulation.federation_restore_limbo_vehicle(older,old.health,old.veterancy,old.object_group,old.control_group,CdTimer::from_raw(-1,1),old.disguise.ok_or("unexpected absent disguise")?)
        ||!same(&dest,proxy,older,old){
        return Err("constructor smoke: invalid state was accepted or mutated destination".into());
    }
    println!("native_adapter_raw_restore_passed {:?}",old);
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn real_native_constructor_and_staged_restore(){
        constructor_smoke().unwrap();
    }
    #[test]
    fn native_constructor_ammo_and_disguise_are_admissible(){
        let idle=CdTimer::started(80,0);
        let mut ammo=TechnoAmmo::new(-1);
        assert_eq!(ammo_rejection(Some(&ammo),-1,-1,idle,81),None);
        assert_eq!(ammo_rejection(Some(&ammo),-1,0,idle,81),Some("ineligible_ammo_rules"));
        assert_eq!(ammo_rejection(Some(&ammo),4,-1,idle,81),Some("ineligible_ammo_rules"));
        assert_eq!(ammo_rejection(None,-1,-1,idle,81),Some("ineligible_ammo_state"));
        assert_eq!(ammo_rejection(Some(&TechnoAmmo::new(5)),-1,-1,idle,81),Some("ineligible_ammo_state"));
        ammo.add(-1);
        assert_eq!(ammo_rejection(Some(&ammo),-1,-1,idle,81),Some("ineligible_ammo_state"));
        ammo.refill();
        ammo.begin_release();
        assert_eq!(ammo_rejection(Some(&ammo),-1,-1,idle,81),Some("ineligible_ammo_state"));
        ammo.consume_release(true);
        for clock in [CdTimer::from_raw(-1,1),CdTimer::from_raw(0,1),CdTimer::from_raw(82,0)]{
            assert_eq!(ammo_rejection(Some(&ammo),-1,-1,clock,81),Some("ineligible_ammo_reload"));
        }
        assert_eq!(ammo_rejection(Some(&ammo),-1,-1,CdTimer::default(),81),None);
        let mut d=DisguiseRuntime::new(80);
        assert_eq!(disguise_rejection(Some(&d),81),None);
        assert_eq!(disguise_rejection(None,81),Some("ineligible_disguise_state"));
        d.raise(80);
        assert_eq!(disguise_rejection(Some(&d),81),Some("ineligible_disguise_state"));
        d.clear_unit();
        assert_eq!(disguise_rejection(Some(&d),81),Some("ineligible_disguise_state"));
        d=DisguiseRuntime::new(80);
        d.block_reacquisition(80,10);
        assert_eq!(disguise_rejection(Some(&d),81),Some("ineligible_disguise_state"));
        d=DisguiseRuntime::new(80);
        d.start_fire_blink(80,10);
        assert_eq!(disguise_rejection(Some(&d),81),Some("ineligible_disguise_state"));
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
