// SPDX-License-Identifier: GPL-3.0-only
//! Local input proxy: ordinary Command values only. Never writes the world.
use crate::map::entities::EntityCategory;
use crate::sim::game_entity::GameEntityRuntime;
use crate::sim::{combat::TargetKind,command::Command,runtime::SimRuntime};
use super::context_order::{AttackAction,attack_action,resolved_unit_in_range};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AimPick {
    pub target: Option<u64>,
    /// World-cell point on actual rendered geometry (Z up).
    pub point: [f32;3],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AimDecision { Forbidden, OutOfRange, Attack(TargetKind) }
impl AimDecision {
    pub fn command(self,actor:u64)->Option<Command>{
        match self {
            Self::Attack(TargetKind::Entity(target_id))=>Some(Command::Attack{attacker_id:actor,target_id}),
            Self::Attack(TargetKind::Cell(target_rx,target_ry))=>Some(Command::ForceAttackCell{attacker_id:actor,target_rx,target_ry}),
            _=>None,
        }
    }
}

pub fn controllable(rt:&SimRuntime,id:u64)->bool{
    let sim=&rt.simulation;
    let Some(e)=sim.entities().get(id) else{return false};
    sim.entities().is_live_on_map(id) && sim.entities().is_active(id)
        && e.category()!=EntityCategory::Structure
        && sim.local_techno_controllable_with(&sim.control_projection(),id,&rt.resources.rules)
}
pub fn chosen_unit(rt:&SimRuntime)->Option<(u64,bool,f32)>{
    let sim=&rt.simulation;
    let mut selected=sim.entities().selected_ids();
    let id=selected.next()?;
    if selected.next().is_some()||!controllable(rt,id){return None;}
    let facing=sim.entities().body_facing_current(id,sim.session().binary_frame()).unwrap_or(0);
    let yaw=f32::from(facing)*std::f32::consts::TAU/65536.0-std::f32::consts::FRAC_PI_2;
    Some((id,sim.entities().get(id)?.category()!=EntityCategory::Infantry,yaw))
}
fn revealed(rt:&SimRuntime,x:u16,y:u16)->bool {
    let sim=&rt.simulation;
    let Some(viewer)=sim.session().current_house() else{return false};
    let Some(grid)=sim.resolved_terrain() else{return false};
    grid.cell(x,y).is_some_and(|c|!c.outside_playfield)
        && sim.fog().shows_objects_to(viewer,x,y,sim.effective_fog_of_war(Some(viewer)),Some(grid))
}
fn allowed_target(rt:&SimRuntime,id:u64)->bool{
    let sim=&rt.simulation;
    let Some((e,status))=sim.entities().get_with_status(id) else{return false};
    super::entity_pick::pick_admits_object(e,status,Some(sim.fog()),sim.session().current_house())
        && revealed(rt,e.position.rx(),e.position.ry())
        && sim.session().current_house().is_some_and(|viewer|!e.is_disguised_to(viewer,Some(sim.fog()),Some(sim.house_alliances()),sim.interner()))
}

fn range(rt:&SimRuntime,actor:u64,target:TargetKind)->bool {
    let sim=&rt.simulation;
    let rules=&rt.resources.rules;
    resolved_unit_in_range(sim,actor,&target,Some(rules),sim.resolved_terrain(),Some(rules.overlay_registry()),Some(&target))
}
fn action(rt:&SimRuntime,actor:u64,target:TargetKind,force:bool)->bool {
    let rules=&rt.resources.rules;
    attack_action(&rt.simulation,rules,actor,&target,force,Some(rules.overlay_registry()))==AttackAction::Attack
}

/// Enumerate every cell traversed by the finite planar ray, near to far.
/// A corner advance goes diagonally; cells touched only at a point are not
/// selected. The explicit limit fails closed on malformed/unbounded inputs.
pub fn ray_cells(from:[f32;2],to:[f32;2])->Vec<(u16,u16)>{
    if from.into_iter().chain(to).any(|v|!v.is_finite()||!(0.0..65536.0).contains(&v)){return Vec::new();}
    let mut p=from.map(|v|v.floor() as i32);
    let end=to.map(|v|v.floor() as i32);
    let d=[to[0]-from[0],to[1]-from[1]];
    let step=d.map(|x|if x>0. {1}else if x<0. {-1}else{0});
    let delta=d.map(|v|if v==0. {f32::INFINITY}else{1./v.abs()});
    let mut t:[f32;2]=std::array::from_fn(|i|match step[i]{
        1=>(p[i] as f32+1.-from[i])*delta[i],
        -1=>(from[i]-p[i] as f32)*delta[i],
        _=>f32::INFINITY,
    });
    let mut out=Vec::new();
    for _ in 0..512 {
        if !(0..=65535).contains(&p[0])||!(0..=65535).contains(&p[1]){return Vec::new();}
        out.push((p[0] as u16,p[1] as u16));
        if p==end{return out;}
        let next=t[0].min(t[1]);
        for axis in 0..2 {if t[axis]<=next {p[axis]+=step[axis];t[axis]+=delta[axis];}}
    }
    Vec::new()
}

pub fn farthest_legal(cells:&[(u16,u16)],mut valid:impl FnMut(u16,u16)->bool)->Option<(u16,u16)>{
    cells.iter().rev().copied().find(|&(x,y)|valid(x,y))
}

pub fn decide(rt:&SimRuntime,actor:u64,pick:Option<AimPick>,force:bool)->AimDecision{
    if !controllable(rt,actor){return AimDecision::Forbidden;}
    let Some(pick)=pick else{return AimDecision::Forbidden};
    if let Some(id)=pick.target.filter(|&id|id!=actor) {
        if !allowed_target(rt,id){return AimDecision::Forbidden;}
        let target=TargetKind::Entity(id);
        if action(rt,actor,target,force) {
            if range(rt,actor,target) {
                // Reuse normal click admission, including special-unit
                // refusals; P1 supports only the ordinary Attack payload.
                return if super::context_order::perspective_object_attack(&rt.simulation,&rt.resources.rules,actor,id,force) {
                    AimDecision::Attack(target)
                }else{AimDecision::Forbidden};
            }
            if !force{return AimDecision::OutOfRange;}
        } else if !force {return AimDecision::Forbidden;}
    } else if !force {return AimDecision::Forbidden;}
    let Some(e)=rt.simulation.entities().get(actor) else{return AimDecision::Forbidden};
    let pos=crate::sim::movement::ground_pose::position_world_xy(&e.position);
    let from=pos.map(|v|v as f32/256.);
    let to=[pick.point[0],pick.point[1]];
    let cells=ray_cells(from,to);
    farthest_legal(&cells,|x,y| {
        let target=TargetKind::Cell(x,y);
        revealed(rt,x,y)&&action(rt,actor,target,true)&&range(rt,actor,target)
    }).map_or(AimDecision::Forbidden,|(x,y)|AimDecision::Attack(TargetKind::Cell(x,y)))
}

/// Camera-relative planar input composed before submitting a short native
/// cell destination. Camera/keyboard state does not own locomotion.
pub fn move_goal(rt:&SimRuntime,id:u64,yaw:f32,forward:f32,right:f32)->Option<(u16,u16)>{
    if !controllable(rt,id)||!yaw.is_finite(){return None;}
    let len=forward.hypot(right);
    if len<=0. || !len.is_finite(){return None;}
    let sim=&rt.simulation;
    let p=crate::sim::movement::ground_pose::position_world_xy(&sim.entities().get(id)?.position);
    let (s,c)=yaw.sin_cos();
    let dest=[p[0] as f32/256.+(forward*c-right*s)*1.6/len,p[1] as f32/256.+(forward*s+right*c)*1.6/len];
    if dest.into_iter().any(|v|!(0.0..65536.0).contains(&v)){return None;}
    super::commands::ordinary_cell_move_goal(sim,&rt.resources.rules,sim.session().current_house()?,id,(dest[0].floor() as u16,dest[1].floor() as u16),false)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn force_border_uses_farthest_admitted_cell(){
        let cells=ray_cells([1.5,2.5],[10.5,2.5]);
        assert_eq!(farthest_legal(&cells,|x,y|x<=5&&y==2),Some((5,2)));
        assert_eq!(farthest_legal(&cells,|_,_|false),None);
    }
    #[test]fn ray_directions_and_exact_corners(){
        assert_eq!(ray_cells([2.5,2.5],[0.5,0.5]),vec![(2,2),(1,1),(0,0)]);
        assert_eq!(ray_cells([0.5,1.5],[0.5,3.5]),vec![(0,1),(0,2),(0,3)]);
        assert!(ray_cells([0.,0.],[f32::NAN,4.]).is_empty());
        assert!(ray_cells([0.,0.],[4000.,4000.]).is_empty());
    }
    #[test] fn nonexistent_actor_is_rejected_without_mutating_simulation() {
        let rt = SimRuntime::from_simulation(crate::sim::world::Simulation::new());
        let initial = rt.simulation.state_hash();
        assert!(!controllable(&rt, 42));
        assert!(chosen_unit(&rt).is_none());
        let pick = Some(AimPick { target: Some(99), point: [4., 5., 0.] });
        assert_eq!(decide(&rt, 42, pick, false), AimDecision::Forbidden);
        assert_eq!(decide(&rt, 42, pick, true), AimDecision::Forbidden);
        assert!(move_goal(&rt, 42, 0., 1., 0.).is_none());
        assert_eq!(rt.simulation.state_hash(), initial);
    }
    #[test]fn forbidden_and_range_denial_do_not_produce_commands(){
        for d in [AimDecision::Forbidden,AimDecision::OutOfRange]{assert!(d.command(11).is_none());}
        assert!(matches!(AimDecision::Attack(TargetKind::Entity(23)).command(11),Some(Command::Attack{attacker_id:11,target_id:23})));
        assert!(matches!(AimDecision::Attack(TargetKind::Cell(8,9)).command(11),Some(Command::ForceAttackCell{attacker_id:11,target_rx:8,target_ry:9})));
    }
}
