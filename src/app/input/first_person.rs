// SPDX-License-Identifier: GPL-3.0-only
//! Local input proxy: ordinary Command values only. Never writes the world.
use crate::app::match_runtime::sim_host::SimHost;
use crate::map::entities::EntityCategory;
use crate::sim::game_entity::GameEntityRuntime;
use crate::sim::{combat::TargetKind,command::Command,runtime::SimRuntime};
use super::context_order::{AttackAction,attack_action,resolved_unit_in_range};

/// Only offline human-playable modes; callers also enforce the live
/// menu, replay, scenario and campaign-script input locks.
pub fn local_mode(mode:crate::app::match_runtime::session::SessionMode)->bool{
    use crate::app::match_runtime::session::SessionMode;
    matches!(mode,SessionMode::Campaign|SessionMode::Skirmish)
}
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

/// A preview is evidence from the live simulation for one specific published
/// world and aim, not authority to issue an order. A presentation copy has no
/// entities; its EntityStore deliberately panics on object access.
#[derive(Clone, Copy, Debug, PartialEq)]
struct AimPreviewKey {
    scenario_generation: u64,
    world_generation: u64,
    actor: u64,
    pick: AimPick,
    force: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct AimPreview {
    kept: Option<(AimPreviewKey, AimDecision)>,
}

impl AimPreview {
    pub(super) fn answer(
        &mut self,
        host: &SimHost,
        actor: Option<u64>,
        pick: Option<AimPick>,
        force: bool,
    ) -> AimDecision {
        let (Some(actor), Some(pick)) = (actor, pick) else {
            self.kept = None;
            return AimDecision::Forbidden;
        };
        let key = AimPreviewKey {
            scenario_generation: host.scenario_generation(),
            world_generation: host.world_generation(),
            actor,
            // Entity attacks match identity; ordinary ground attacks match
            // the exact cell, and forced range-clamping matches the full ray.
            pick: if force { pick } else if pick.target.is_some() {
                AimPick { point: [0.0; 3], ..pick }
            } else {
                AimPick { point: [pick.point[0].floor(), pick.point[1].floor(), 0.0], ..pick }
            },
            force,
        };
        if let Some(rt) = host.home_runtime() {
            let decision = decide(rt, actor, Some(pick), force);
            self.kept = Some((key, decision));
            return decision;
        }
        // The worker owns the live world. Use only a previously answered
        // matching question for the same published generation. No waiting,
        // reclaim, or reads of the detached EntityStore in the render pass.
        if host.is_lent()
            && let Some((cached, decision)) = self.kept
            && cached == key
        {
            return decision;
        }
        AimDecision::Forbidden
    }
}

/// Fresh admission for an actual trigger. Never authorize a command using
/// a cached visual answer (even when the ray and generation match).
pub fn decide_live(
    host: &SimHost,
    actor: u64,
    pick: Option<AimPick>,
    force: bool,
) -> AimDecision {
    host.home_runtime()
        .map_or(AimDecision::Forbidden, |rt| decide(rt, actor, pick, force))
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

fn decide(rt:&SimRuntime,actor:u64,pick:Option<AimPick>,force:bool)->AimDecision{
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
    } else if !force {
        // The perspective ray may hit bare map geometry even when tactical
        // art has a different silhouette. Treat that explicit click as a
        // native cell attack, without granting any out-of-range order.
        let [x,y,_]=pick.point;
        if !(0.0..65536.0).contains(&x)||!(0.0..65536.0).contains(&y){return AimDecision::Forbidden;}
        let (x,y)=(x.floor() as u16,y.floor() as u16);
        let target=TargetKind::Cell(x,y);
        if !revealed(rt,x,y)||!action(rt,actor,target,true){return AimDecision::Forbidden;}
        return if range(rt,actor,target){AimDecision::Attack(target)}else{AimDecision::OutOfRange};
    }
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

/// Unit direction in world XY; diagonals are normalized.
pub fn movement_direction(yaw:f32,forward:f32,right:f32)->Option<[f32;2]>{
    let len=forward.hypot(right);
    if !yaw.is_finite()||len<=0.||!len.is_finite(){return None;}
    let (s,c)=yaw.sin_cos();
    Some([(forward*c-right*s)/len,(forward*s+right*c)/len])
}

/// Extend the route before the vehicle brakes at the previous cell. Avoid
/// reissuing the same mission every tick while heading and endpoint agree.
pub fn refresh_move(pos:[f32;2],goal:Option<(u16,u16)>,previous_dir:Option<[f32;2]>,dir:[f32;2],lead:f32)->bool{
    let Some((x,y))=goal else{return true;};
    if previous_dir.is_none_or(|old|old[0]*dir[0]+old[1]*dir[1]<0.94){return true;}
    (x as f32+0.5-pos[0]).hypot(y as f32+0.5-pos[1])<=lead
}
pub fn actor_xy(rt:&SimRuntime,id:u64)->Option<[f32;2]>{
    if !controllable(rt,id){return None;}
    Some(crate::sim::movement::ground_pose::position_world_xy(&rt.simulation.entities().get(id)?.position).map(|v|v as f32/256.))
}

/// Native Move destinations with longer lookahead, not direct locomotion.
pub fn move_goal(rt:&SimRuntime,id:u64,yaw:f32,forward:f32,right:f32)->Option<(u16,u16)>{
    let dir=movement_direction(yaw,forward,right)?;
    let p=actor_xy(rt,id)?;
    let sim=&rt.simulation;
    let category=sim.entities().get(id)?.category();
    let distances=if category==EntityCategory::Infantry{[4.,2.5,1.5]}else{[6.,4.,2.]};
    let viewer=sim.session().current_house()?;
    for distance in distances{
        let dest=[p[0]+dir[0]*distance,p[1]+dir[1]*distance];
        if dest.into_iter().any(|v|!(0.0..65536.0).contains(&v)){continue;}
        let cell=(dest[0].floor() as u16,dest[1].floor() as u16);
        if let Some(goal)=super::commands::ordinary_cell_move_goal(sim,&rt.resources.rules,viewer,id,cell,false){
            return Some(goal);
        }
    }
    None
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests{
    use super::*;
    #[test]fn perspective_mode_admits_only_offline_campaign_and_skirmish(){
        use crate::app::match_runtime::session::SessionMode;
        assert!(local_mode(SessionMode::Campaign));
        assert!(local_mode(SessionMode::Skirmish));
        for mode in [SessionMode::Lan,SessionMode::Wol,SessionMode::Other]{assert!(!local_mode(mode));}
    }
    #[test]fn route_refreshes_before_braking_but_not_every_tick(){
        let forward=movement_direction(0.,1.,0.).unwrap();
        let right=movement_direction(0.,0.,1.).unwrap();
        assert!(!refresh_move([0.5,0.5],Some((6,0)),Some(forward),forward,2.5));
        assert!(refresh_move([4.5,0.5],Some((6,0)),Some(forward),forward,2.5));
        assert!(refresh_move([0.5,0.5],Some((6,0)),Some(forward),right,2.5));
        assert!(refresh_move([0.5,0.5],None,None,forward,2.5));
        let diag=movement_direction(0.,1.,1.).unwrap();
        assert!((diag[0].hypot(diag[1])-1.).abs()<1e-5);
    }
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
    // Reproduce the exact host state of the reported debug-build panic:
    // runtime() is Some, but its entity store is intentionally detached.
    // The camera entry used by the renderer must never ask that store.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn first_person_preview_and_live_admission_are_safe_beside_lent_tick() {
        use crate::app::input::state::FirstPersonCamera;
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(SimRuntime::from_simulation(
            crate::sim::world::Simulation::new(),
        )));
        let mut camera = FirstPersonCamera::default();
        camera.attach(42, false);
        camera.pick = Some(AimPick { target: Some(99), point: [4., 5., 0.] });
        assert_eq!(camera.preview_aim(&host), AimDecision::Forbidden);
        assert!(host.lend(Box::new(|_| Box::new(()))));
        assert!(host.is_lent());
        assert!(host.home_runtime().is_none());
        assert!(host.runtime().is_some());

        // Matching and changed picks, including forced ground fire.
        assert_eq!(camera.preview_aim(&host), AimDecision::Forbidden);
        camera.pick = Some(AimPick { target: None, point: [9., 7., 0.] });
        camera.force = true;
        assert_eq!(camera.preview_aim(&host), AimDecision::Forbidden);
        assert_eq!(
            decide_live(&host, 42, camera.pick, true),
            AimDecision::Forbidden
        );
        assert!(host.is_lent(), "preview must not reclaim the worker");
        assert!(host.take_job_result().is_some());
    }

    // Inject a visual-only positive answer to exercise cache matching without
    // relying on weapon/rule fixtures. It must never authorize a live order.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn kept_first_person_aim_is_scoped_to_actor_ray_modifier_and_world() {
        let mut host = SimHost::without_drivers_for_test();
        host.install(Some(SimRuntime::from_simulation(
            crate::sim::world::Simulation::new(),
        )));
        let pick = AimPick { target: Some(99), point: [4., 5., 0.] };
        let attack = AimDecision::Attack(TargetKind::Cell(4, 5));
        let mut preview = AimPreview {
            kept: Some((AimPreviewKey {
                scenario_generation: host.scenario_generation(),
                world_generation: host.world_generation(),
                actor: 42,
                pick,
                force: true,
            }, attack)),
        };
        assert!(host.lend(Box::new(|_| Box::new(()))));
        assert_eq!(preview.answer(&host, Some(42), Some(pick), true), attack);
        assert_eq!(decide_live(&host, 42, Some(pick), true), AimDecision::Forbidden);
        assert_eq!(preview.answer(&host, Some(43), Some(pick), true), AimDecision::Forbidden);
        assert_eq!(preview.answer(&host, Some(42), Some(pick), false), AimDecision::Forbidden);
        assert_eq!(preview.answer(&host, Some(42), Some(AimPick {
            point: [5., 5., 0.], ..pick
        }), true), AimDecision::Forbidden);
        assert_eq!(preview.answer(&host, Some(42), Some(AimPick {
            target: Some(100), ..pick
        }), true), AimDecision::Forbidden);
        assert!(host.take_job_result().is_some());

        // A new published generation cannot reuse the prior green answer.
        assert!(host.lend(Box::new(|_| Box::new(()))));
        assert_eq!(preview.answer(&host, Some(42), Some(pick), true), AimDecision::Forbidden);
        assert!(host.take_job_result().is_some());
    }

    #[cfg(not(target_arch="wasm32"))]
    #[test]
    fn ordinary_ground_preview_does_not_alias_distinct_cells(){
        let mut host=SimHost::without_drivers_for_test();
        host.install(Some(SimRuntime::from_simulation(crate::sim::world::Simulation::new())));
        let pick=AimPick{target:None,point:[4.,5.,0.]};
        let attack=AimDecision::Attack(TargetKind::Cell(4,5));
        let mut preview=AimPreview{kept:Some((AimPreviewKey{
            scenario_generation:host.scenario_generation(),
            world_generation:host.world_generation(),actor:42,pick,force:false
        },attack))};
        assert!(host.lend(Box::new(|_|Box::new(()))));
        assert_eq!(preview.answer(&host,Some(42),Some(AimPick{point:[4.8,5.2,0.1],..pick}),false),attack);
        assert_eq!(preview.answer(&host,Some(42),Some(AimPick{point:[5.1,5.2,0.],..pick}),false),AimDecision::Forbidden);
        assert!(host.take_job_result().is_some());
    }

    #[test]
    fn plain_ground_attack_is_native_and_range_limited(){
        use crate::rules::{ini_parser::IniFile,ruleset::RuleSet};
        use crate::sim::vision_fixtures::FogStateFixtures;
        let rules=RuleSet::from_ini(&IniFile::from_str(r#"
[VehicleTypes]
0=TANK
[TANK]
Strength=300
Primary=GUN
Speed=6
SpeedType=Track
MovementZone=Normal
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
[GUN]
Damage=60
Range=5
Projectile=SHOT
Warhead=AP
[SHOT]
AG=yes
Inviso=yes
SubjectToElevation=no
[Warheads]
0=AP
[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
"#)).unwrap();
        let mut sim=crate::sim::arena_fixture::rival_arena(&rules,42);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        sim.session_mut_for_test().set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
        let owner=sim.interner().get("Americans").unwrap();
        sim.session_mut_for_test().set_current_house_for_test(Some(owner));
        // rival_arena sizes the map/terrain but leaves the fog grid 0x0; a
        // whole-map reveal is a no-op there. Size it to the arena first.
        sim.fog_mut_for_test().set_width_for_test(32);
        sim.fog_mut_for_test().set_height_for_test(32);
        sim.fog_mut_for_test().reveal_all_for_owner(owner);
        let actor=sim.spawn_object("TANK","Americans",10,10,0,&rules).unwrap();
        let mut rt=SimRuntime::from_simulation(sim);
        rt.resources_mut().rules=rules;
        let pick=|x|Some(AimPick{target:None,point:[x,10.5,0.]});
        assert!(controllable(&rt,actor));
        let before=rt.simulation.state_hash();
        let near=decide(&rt,actor,pick(12.5),false);
        assert_eq!(near,AimDecision::Attack(TargetKind::Cell(12,10)));
        assert!(matches!(near.command(actor),Some(Command::ForceAttackCell{target_rx:12,target_ry:10,..})));
        assert_eq!(decide(&rt,actor,pick(22.5),false),AimDecision::OutOfRange);
        let forced=decide(&rt,actor,pick(22.5),true);
        let AimDecision::Attack(target @ TargetKind::Cell(x,10))=forced else{panic!("expected a legal clamped ground attack: {forced:?}")};
        assert!(x<22&&range(&rt,actor,target));
        assert_eq!(rt.simulation.state_hash(),before);
    }

    #[test]fn forbidden_and_range_denial_do_not_produce_commands(){
        for d in [AimDecision::Forbidden,AimDecision::OutOfRange]{assert!(d.command(11).is_none());}
        assert!(matches!(AimDecision::Attack(TargetKind::Entity(23)).command(11),Some(Command::Attack{attacker_id:11,target_id:23})));
        assert!(matches!(AimDecision::Attack(TargetKind::Cell(8,9)).command(11),Some(Command::ForceAttackCell{attacker_id:11,target_rx:8,target_ry:9})));
    }
}
