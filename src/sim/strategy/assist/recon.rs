//! Shared observation objectives and travel ownership.
//! Current sightings authorize combat elsewhere; this module only issues
//! coordinate movement to verify memory or cover unseen map sectors.

use std::collections::{BTreeMap, BTreeSet};

use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::control::observation::Observation;

use super::advance::cell_distance;
use super::census::{Slot, Unit};
use super::squads::Role;
use super::tracked::{Tracker, TrackedKind};
use super::AssistBrain;
use crate::sim::control::{Goal, brain::Outbox, observation::EnemyEntity};

const SAMPLE_FRAMES: u64 = 90;
const ASSIGN_FRAMES: u64 = 120;
const PROGRESS_FRAMES: u64 = 900;
const REVISIT_AGE: u64 = 180;
const REVISIT_COOLDOWN: u64 = 450;
const COVERAGE_AGE: u64 = 1_800;
// A mobile report is not a permanent building. Keep enough time for a
// complete search cycle, then rely on continuing map coverage.
const MOBILE_REPORT_AGE:u64=COVERAGE_AGE.saturating_mul(3);
const ASSIGN_WORK: usize = 4;
const FAILED_CELL_COOLDOWN: u64 = 900;
const DUPLICATE_RADIUS: i32 = 18;
const WATCH_FRAMES: u64 = 360;
const WATCH_COOLDOWN: u64 = 600;
// Work is budgeted per planning pass, not by a total number of objectives
// or concurrent journeys. Known sites survive darkness until contradicted.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Interest {
    Power,
    Yard,
    Factory,
    Logistics,
    Technology,
    Other,
    Mobile,
}

impl Interest {
    fn priority(self) -> i32 {
        match self {
            Self::Power => 5,
            Self::Yard => 5,
            Self::Factory => 4,
            Self::Logistics => 3,
            Self::Technology => 3,
            Self::Other => 1,
            Self::Mobile => 2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Site {
    cell: (u16, u16),
    interest: Interest,
    hostile: bool,
    last_seen: u64,
    last_probed: u64,
}

fn interest(ty: &ObjectType) -> Option<Interest> {
    if ty.category != ObjectCategory::Building { return None; }
    if ty.build_const_eligible() { Some(Interest::Yard) }
    else if ty.weapons_factory || ty.factory_type().is_some() { Some(Interest::Factory) }
    else if ty.power > 0 { Some(Interest::Power) }
    else if ty.resource_destination { Some(Interest::Logistics) }
    else if ty.capturable { Some(Interest::Technology) }
    else { Some(Interest::Other) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    Frontier,
    Revisit(u64),
    MapAsset((u16,u16)),
    AuthoredSite(u64,(u16,u16)),
    /// Reach a safe staging cell near a witnessed infantry contact.
    Pressure(u64),
    GuardSite(u64),
    CounterWatch(u64),
    /// Observe an already witnessed neutral asset from a safe approach.
    WatchSite(u64),
}

#[derive(Clone, Copy, Debug)]
struct Assignment {
    destination: (u16, u16),
    purpose: Purpose,
    best_distance: i32,
    last_progress: u64,
    began: u64,
    borrowed: bool,
    arrived_at: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Candidate {
    destination: (u16, u16),
    purpose: Purpose,
    utility: i32,
}

/// Compare a candidate against other scouts' current work. Deliberately use
/// a hard spacing gate, not just a small penalty: one map corner cannot
/// consume every scout while the other half stays under shroud.
fn separated(cell: (u16,u16), occupied: &BTreeSet<(u16,u16)>) -> bool {
    occupied.iter().all(|other| cell_distance(cell, *other) >= DUPLICATE_RADIUS)
}

fn better(candidate: Candidate, current: Option<Candidate>) -> Option<Candidate> {
    match current {
        Some(old) if (old.utility, std::cmp::Reverse(old.destination))
            >= (candidate.utility, std::cmp::Reverse(candidate.destination)) => Some(old),
        _ => Some(candidate),
    }
}

/// This legacy helper scores caller-provided current threat cells. The
/// separate AP093 belief query handles short-lived lost-contact hypotheses;
/// neither helper reads a hidden actor.
fn dangerous(cell: (u16,u16), threats: &[((u16,u16), i32)]) -> bool {
    threats.iter().any(|(at, radius)| cell_distance(cell, *at) <= *radius)
}

fn eligible(obs: &Observation<'_>, zone: MovementZone, from: (u16,u16),
    cell: (u16,u16), threats: &[((u16,u16), i32)],
    blocked: &BTreeMap<(u16,u16),u64>, occupied: &BTreeSet<(u16,u16)>,
    now: u64,
) -> bool {
    // Ships and flyers do not use the ground-only `is_walkable` projection;
    // their own native movement-zone connectivity remains authoritative.
    let ground_bound = !matches!(zone,
        MovementZone::Fly | MovementZone::Water | MovementZone::WaterBeach
        | MovementZone::Amphibious | MovementZone::AmphibiousCrusher
        | MovementZone::AmphibiousDestroyer);
    obs.is_cell_in_playfield(cell.0, cell.1)
        && (!ground_bound || !obs.has_ground_grid()
            || obs.is_ground_walkable(cell.0, cell.1))
        && obs.can_reach(zone, from, cell)
        && !dangerous(cell, threats)
        && blocked.get(&cell).is_none_or(|until| now >= *until)
        && separated(cell, occupied)
}

/// Same observed short interception tool for Survey and exact Intercept.
pub(super) fn interception_valid(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    e:EnemyEntity,at:(u16,u16),visible:&[EnemyEntity])->bool{
    let id=u.entity_id;
    u.traits.scout&&visible.len()<=512&&obs.is_hostile(e.entity_id)
        &&obs.visible_enemy_contains(e.entity_id)&&!obs.visible_enemy_invulnerable(e.entity_id)
        &&obs.object_type(rules,e.type_id).is_some_and(|ty|ty.category==ObjectCategory::Infantry)
        &&obs.can_hurt(rules,id,e.entity_id)&&obs.can_engage(rules,id,e.entity_id)
        &&super::tactics::danger_reach_against(rules,obs,e.entity_id,id)==0
        &&vera20k_skylyn_core::knowledge::scouting::interception_step(u.cell,at,e.cell)
        &&obs.has_zone_grid()&&obs.is_cell_visible(at.0,at.1)&&obs.is_ground_walkable(at.0,at.1)
        &&super::orders::reachable(rules,obs,id,at)
        &&super::safety::safe_attack_leg(rules,obs,u,at,visible)
}

pub(super) fn interception_post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
    e:EnemyEntity,visible:&[EnemyEntity],accept:impl Fn((u16,u16))->bool)->Option<(u16,u16)>{
    if cell_distance(u.cell,e.cell)>10{return None;}
    [1i32,2].into_iter().flat_map(|r|[(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)])
        .filter_map(|(dx,dy)|Some((u16::try_from(i32::from(e.cell.0)+dx).ok()?,
            u16::try_from(i32::from(e.cell.1)+dy).ok()?)))
        .filter(|&at|accept(at)&&interception_valid(rules,obs,u,e,at,visible))
        .min_by_key(|&at|(cell_distance(at,e.cell),cell_distance(u.cell,at),at))
}

/// Shared, observation-only objective board. Static sites are last-known
/// coordinates, not live hidden entities. There is one travel lease per
/// actor, for both dedicated scouts and spare conventional combatants.
#[derive(Debug, Default)]
pub(super) struct Director {
    sites: BTreeMap<u64, Site>,
    missions: BTreeMap<u64, Assignment>,
    // A short infantry-contact lease belongs to reconnaissance, not the
    // conventional army or a second independent attack planner.
    raids:BTreeMap<u64,(u64,u64)>,
    raid_retry:BTreeMap<u64,u64>,
    stage_next:BTreeMap<u64,u64>,
    watch_retry:BTreeMap<u64,u64>,
    blocked: BTreeMap<(u16,u16),u64>,
    observed_at: Option<u64>,
    next_assign: u64,
    priority_asset: Option<(u16,u16)>,
    sector_seen: BTreeMap<(u16,u16),u64>,
    sector_cells:Vec<(u16,u16)>,
    sector_sample: Option<u64>,
    // Only failed old native scout walks may need an explicit cancellation.
    // This never reserves the unit or overrides another owner's new goal.
    retired: BTreeMap<u64,(u16,u16)>,
    cursor: usize,
}

fn sector_representative(x:u16,y:u16,width:u16,height:u16,
    playable:impl Fn(u16,u16)->bool)->Option<(u16,u16)>{
    (y..y.saturating_add(4).min(height)).flat_map(|yy|
        (x..x.saturating_add(4).min(width)).map(move |xx|(xx,yy)))
        .filter(|(xx,yy)|playable(*xx,*yy))
        .min_by_key(|p|(cell_distance(*p,(x.saturating_add(1),y.saturating_add(1))),*p))
}

fn keep_site(owned:bool,visible:bool,present:bool)->bool {
    !owned && (!visible || present)
}

fn covers_target(purpose:Purpose,wanted:u64)->bool{
    matches!(purpose,Purpose::Revisit(id)|Purpose::AuthoredSite(id,_) if id==wanted)
}
fn watch_key(purpose:Purpose)->Option<u64>{
    match purpose{
        Purpose::Pressure(id)|Purpose::GuardSite(id)|Purpose::CounterWatch(id)|Purpose::WatchSite(id)=>Some(id),
        _=>None,
    }
}
/// Arrival starts a finite watch window, not another survey conclusion.
/// Losing position resets the window; the existing travel-stall bound
/// still applies when away from the assigned post.
fn watch_elapsed(a:&mut Assignment,now:u64,arrived:bool)->bool{
    if watch_key(a.purpose).is_none(){return false;}
    if !arrived{a.arrived_at=None;return false;}
    let since=*a.arrived_at.get_or_insert(now);
    now.saturating_sub(since)>=if matches!(a.purpose,Purpose::CounterWatch(_)){900}else{WATCH_FRAMES}
}
fn observation_complete(obs:&Observation<'_>,sites:&BTreeMap<u64,Site>,a:Assignment)->bool {
    match a.purpose {
        Purpose::Pressure(id)=>obs.observed_object_cell(id).is_none(),
        Purpose::GuardSite(id)|Purpose::CounterWatch(id)=>!obs.owns_object(id),
        Purpose::WatchSite(id)=>obs.owns_object(id)||sites.get(&id).is_none_or(|site|site.hostile),
        Purpose::Frontier=>obs.is_cell_visible(a.destination.0,a.destination.1),
        Purpose::MapAsset(cell)=>obs.is_cell_visible(cell.0,cell.1)
            ||sites.values().any(|s|!s.hostile&&cell_distance(s.cell,cell)<=2
                &&obs.is_cell_visible(s.cell.0,s.cell.1)),
        Purpose::Revisit(id)=>sites.get(&id).is_none_or(|site|
            obs.is_cell_visible(site.cell.0,site.cell.1)),
        Purpose::AuthoredSite(_,cell)=>obs.is_cell_visible(cell.0,cell.1),
    }
}

/// A small share of uncommitted strength can observe independently.
/// Actual available personnel, not map size or a hard team count, bounds it.
fn spare_search_slots(idle:usize,active:usize,fighting:bool)->usize {
    let share=if fighting {10}else{6};
    idle.saturating_add(active).div_ceil(share).saturating_sub(active)
}

fn progress(a:&mut Assignment,now:u64,cell:(u16,u16)) {
    let d=cell_distance(cell,a.destination);
    if d<a.best_distance {
        a.best_distance=d;
        a.last_progress=now;
    }
}

impl Director {
    pub(super) fn prioritize_asset(&mut self,cell:Option<(u16,u16)>) {
        self.priority_asset=cell;
    }
    pub(super) fn destination(&self,id:u64)->Option<(u16,u16)> {
        self.missions.get(&id).map(|m|m.destination)
    }
    pub(super) fn counterwatch_post(&self,id:u64)->Option<(u16,u16)>{
        self.missions.get(&id).filter(|m|matches!(m.purpose,Purpose::CounterWatch(_)))
            .map(|m|m.destination)
    }
    pub(super) fn raid_target(&self,id:u64,now:u64)->Option<u64>{
        self.raids.get(&id).filter(|(_,until)|now<*until).map(|(target,_)|*target)
    }
    pub(super) fn sweeping(&self,id:u64)->bool {
        self.missions.contains_key(&id)||self.raids.contains_key(&id)
    }
    pub(super) fn actors(&self)->impl Iterator<Item=u64>+'_ {
        self.missions.keys().chain(self.raids.keys()).copied()
    }

    /// Coordinates and timestamp only. Never ask about the hidden entity's
    /// present state. Ordinary operations may briefly keep a cohort here
    /// while a real observation task is dispatched.
    pub(super) fn hidden_hostile_site(&self,obs:&Observation<'_>,id:u64)
        ->Option<((u16,u16),u64)> {
        let s=self.sites.get(&id)?;
        (s.hostile && !obs.is_cell_visible(s.cell.0,s.cell.1))
            .then_some((s.cell,s.last_seen))
    }

    pub(super) fn enemy_search_site(&self,obs:&Observation<'_>,anchor:(u16,u16))
        ->Option<(u16,u16)> {
        self.sites.values().filter(|s|s.hostile
            && !obs.is_cell_visible(s.cell.0,s.cell.1))
            .min_by_key(|s|(cell_distance(anchor,s.cell)-s.interest.priority()*2,
                s.last_probed,s.cell)).map(|s|s.cell)
    }

    fn release(&mut self,id:u64,tracked:&mut Tracker,failed:bool,now:u64) {
        if let Some((target,_))=self.raids.remove(&id){
            tracked.retire_primary(id,Goal::Attack{target});
        }
        let Some(a)=self.missions.remove(&id) else{return;};
        if matches!(a.purpose,Purpose::CounterWatch(_)){
            tracked.retire_primary(id,Goal::GuardAt{cell:a.destination});
        }
        if tracked.primary_goal(id)==Some(Goal::Move{cell:a.destination}) {
            tracked.forget_primary(id);
            tracked.void(id,TrackedKind::Move);
        }
        if let Some(key)=watch_key(a.purpose){
            self.watch_retry.insert(key,now.saturating_add(
                if matches!(a.purpose,Purpose::CounterWatch(_)){90}else{WATCH_COOLDOWN}));
        }
        if failed {
            self.blocked.insert(a.destination,now.saturating_add(FAILED_CELL_COOLDOWN));
            self.retired.insert(id,a.destination);
        }
        if let Purpose::Revisit(site)=a.purpose {
            if let Some(s)=self.sites.get_mut(&site) {s.last_probed=now;}
        }
    }

    /// Readiness is the common reservation boundary. Specialist ownership
    /// wins over a reconnaissance loan; revocation never clears that
    /// specialist's new goal or the player's control.
    pub(super) fn reconcile_owners(&mut self,now:u64,unavailable:&BTreeSet<u64>,
        detached:&BTreeSet<u64>,tracked:&mut Tracker) {
        let conflicts:Vec<_>=self.actors().filter(|id|
            unavailable.contains(id)||detached.contains(id)).collect();
        for id in conflicts {
            self.release(id,tracked,false,now);
            self.retired.remove(&id);
        }
    }

    /// Provisional recon/harassment records never survive a rejected
    /// same-frame native step. An existing mission is not a failed new job.
    pub(super) fn reject_new_step(&mut self,now:u64,actor:u64,goal:Goal){
        if self.missions.get(&actor).is_some_and(|m|m.began==now&&goal==(Goal::Move{cell:m.destination})){
            self.missions.remove(&actor);
        }
        if self.raids.get(&actor).is_some_and(|&(target,until)|
            until==now.saturating_add(240)&&goal==(Goal::Attack{target})){
            self.raids.remove(&actor);
        }
    }
    pub(super) fn reconcile_proposals(&mut self,now:u64,out:&Outbox){
        let mut lost:Vec<_>=self.missions.iter().filter_map(|(&id,m)|
            (m.began==now&&!out.orders.iter().any(|o|o.actor==id&&o.goal==(Goal::Move{cell:m.destination})))
                .then_some((id,Goal::Move{cell:m.destination}))).collect();
        lost.extend(self.raids.iter().filter_map(|(&id,&(target,until))|
            (until==now.saturating_add(240)&&!out.orders.iter().any(|o|o.actor==id&&o.goal==(Goal::Attack{target})))
                .then_some((id,Goal::Attack{target}))));
        for (id,goal) in lost{self.reject_new_step(now,id,goal);}
    }
    pub(super) fn retire_duty(&mut self,id:u64,tracked:&mut Tracker,now:u64){
        self.release(id,tracked,false,now);
        self.retired.remove(&id);
        self.stage_next.remove(&id);
    }
    fn sample_sectors(&mut self,obs:&Observation<'_>) {
        let now=obs.tick();
        if self.sector_sample.is_some_and(|at|now.saturating_sub(at)<120){return;}
        self.sector_sample=Some(now);
        if self.sector_cells.is_empty(){
            let (width,height)=obs.map_extent();
            for y in (0..height).step_by(4){
                for x in (0..width).step_by(4){
                    let cell=sector_representative(x,y,width,height,
                        |xx,yy|obs.is_cell_in_playfield(xx,yy));
                    if let Some(cell)=cell{self.sector_cells.push(cell);}
                }
            }
        }
        for &(x,y) in &self.sector_cells{
            if obs.is_cell_visible(x,y){self.sector_seen.insert((x,y),now);}
        }
    }

    /// The hostile feed is shared with Perception, once per think. Retain
    /// stationary strategic information even after the short tactical
    /// Perception TTL, but only as an observation demand.
    pub(super) fn observe(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
        visible:&[EnemyEntity]) {
        let now=obs.tick();
        if !obs.forces_enabled() {
            let ids:Vec<_>=brain.recon.actors().collect();
            for id in ids {brain.recon.release(id,&mut brain.tracked,false,now);}
            brain.recon.retired.clear();
            return;
        }
        let survey=brain.recon.observed_at.is_none_or(|at|now.saturating_sub(at)>=SAMPLE_FRAMES);
        let mut hostile_now=BTreeSet::new();
        for e in visible {
            let Some(ty)=obs.object_type(rules,e.type_id) else{continue;};
            let value=match interest(ty){
                Some(value)=>value,
                None if matches!(ty.category,ObjectCategory::Infantry|ObjectCategory::Vehicle)
                    &&!ty.spawned&&super::orders::is_combat_unit(rules,ty)=>Interest::Mobile,
                None=>continue,
            };
            if survey {hostile_now.insert(e.entity_id);}
            if let Some(s)=brain.recon.sites.get_mut(&e.entity_id) {
                s.cell=e.cell;s.interest=value;s.hostile=true;s.last_seen=now;
            }else{
                brain.recon.sites.insert(e.entity_id,Site{cell:e.cell,interest:value,
                    hostile:true,last_seen:now,last_probed:0});
            }
        }
        if survey {
            brain.recon.observed_at=Some(now);
            let mut neutral_now=BTreeSet::new();
            for e in obs.capturable_buildings(rules).filter(|e|
                obs.is_cell_visible(e.cell.0,e.cell.1) && !obs.is_hostile(e.entity_id))
            {
                let Some(ty)=obs.object_type(rules,e.type_id) else{continue;};
                let Some(value)=interest(ty) else{continue;};
                neutral_now.insert(e.entity_id);
                let probe=brain.recon.sites.get(&e.entity_id).map_or(0,|s|s.last_probed);
                brain.recon.sites.insert(e.entity_id,Site{cell:e.cell,interest:value,
                    hostile:false,last_seen:now,last_probed:probe});
            }
            // Darkness is not destruction. Only current vision/ownership
            // can disprove a stored static site. All observed capturable
            // buildings are retained without a type/count/range cutoff.
            let mut revisiting:BTreeSet<_>=brain.recon.missions.values().filter_map(|m|
                match m.purpose{Purpose::Revisit(id)=>Some(id),_=>None}).collect();
            revisiting.extend(brain.recon.sites.iter().filter(|(id,s)|s.interest==Interest::Mobile
                &&now.saturating_sub(s.last_seen)>=MOBILE_REPORT_AGE
                &&super::advance::ordinary::needs_observation(brain,obs,**id)).map(|(id,_)|*id));
            brain.recon.sites.retain(|id,s|keep_site(obs.owns_object(*id),
                obs.is_cell_visible(s.cell.0,s.cell.1),
                hostile_now.contains(id)||neutral_now.contains(id))
                &&(s.interest!=Interest::Mobile||now.saturating_sub(s.last_seen)<MOBILE_REPORT_AGE
                    ||revisiting.contains(id)));
            brain.recon.blocked.retain(|_,end|now<*end);
            brain.recon.watch_retry.retain(|_,end|now<*end);
            brain.recon.sample_sectors(obs);
        }
        // Mission ownership is independent of a periodically rebuilt Scout
        // role. Release on actual observation/contact/loss, not on a global
        // visible-enemy count or one elapsed journey duration.
        let active:Vec<_>=brain.recon.missions.iter().filter(|(id,m)|
            now%15==**id%15 || observation_complete(obs,&brain.recon.sites,**m))
            .map(|(&id,&m)|(id,m)).collect();
        if active.is_empty(){return;}
        let due:BTreeSet<_>=active.iter().map(|(id,_)|*id).collect();
        let units:BTreeMap<_,_>=brain.census.units.iter().filter(|u|due.contains(&u.entity_id))
            .map(|u|(u.entity_id,*u)).collect();
        let retained_guards:BTreeSet<_>=if active.iter().any(|(_,m)|matches!(m.purpose,Purpose::CounterWatch(_))){
            let total=brain.census.units.iter().filter(|v|v.controllable()&&!v.in_service()
                &&v.health_permille>=550&&brain.tasking.survey(v.entity_id)
                &&super::counterintel::detector(rules,obs,v)).count();
            brain.recon.missions.iter().filter(|(_,m)|matches!(m.purpose,Purpose::CounterWatch(_)))
                .take(vera20k_skylyn_core::knowledge::security::detector_quota(total))
                .map(|(&id,_)|id).collect()
        }else{BTreeSet::new()};
        for (id,mut m) in active {
            let unit=units.get(&id).copied();
            let valid=unit.is_some_and(|u|u.controllable() && !u.in_service()
                && u.health_permille>=550 && !obs.is_deployed(id))
                &&(!matches!(m.purpose,Purpose::CounterWatch(_))||retained_guards.contains(&id))
                &&match brain.tasking.recon_target(id){
                    Some(target)=>target.is_none_or(|wanted|covers_target(m.purpose,wanted)),
                    None=>m.borrowed&&!brain.tasking.owns(id),
                };
            let seen=observation_complete(obs,&brain.recon.sites,m);
            if valid&&!seen&&unit.is_some_and(|u|super::counterintel::protected(brain,rules,obs,&u,visible)){
                // Native guard can acquire a disguised infiltrator without
                // publishing the target. Preserve the current survey method.
                brain.recon.missions.insert(id,m);
                continue;
            }
            let superseded=matches!(m.purpose,Purpose::Pressure(target)
                if brain.recon.raids.iter().any(|(&other,&(t,end))|other!=id&&t==target&&now<end)
                    ||visible.iter().any(|e|e.entity_id==target&&cell_distance(e.cell,m.destination)>12));
            let contact=unit.is_some_and(|u|visible.iter().any(|e|
                cell_distance(u.cell,e.cell)<=12
                    && ((obs.can_hurt(rules,e.entity_id,id)
                        &&(m.borrowed||obs.engage(rules,e.entity_id,id)==crate::sim::control::observation::Engage::Ready))
                        || m.borrowed && obs.can_hurt(rules,id,e.entity_id))));
            if let Some(u)=unit {progress(&mut m,now,u.cell);}
            let arrived=unit.is_some_and(|u|cell_distance(u.cell,m.destination)<=1);
            let watching=watch_key(m.purpose).is_some()&&!m.borrowed;
            let first_arrival=watching&&valid&&arrived&&m.arrived_at.is_none();
            let expired=watch_elapsed(&mut m,now,arrived);
            if watching&&valid&&now%15==id%15{
                if let Purpose::Pressure(target)=m.purpose{
                    if let Some(u)=unit{
                        log::info!("auto play: ap083_scout_stage {}",serde_json::json!({
                            "tick":now,"house":obs.house().index(),"actor":id,"target":target,
                            "post":m.destination,"from":u.cell,"native_match":obs.destination(id)==Some(m.destination),
                            "arrived":arrived,"started":m.began}));
                    }
                }
            }
            if first_arrival {
                log::info!("auto play: ap079_watch {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"event":"arrived",
                    "purpose":format!("{:?}",m.purpose),"post":m.destination,"started":m.began}));
            }
            let stalled=!(watching&&arrived)&&now.saturating_sub(m.last_progress)>=PROGRESS_FRAMES;
            // Evaluate expensive route risk on staggered reviews and also
            // immediately before dispatch. A local encounter returns a
            // borrowed combatant to its real combat owner.
            let predicted_unsafe=valid && unit.is_some_and(|u|
                super::belief::fragile(rules,obs,&u)
                && !brain.belief.permits(u.cell,m.destination));
            let unsafe_leg=valid && now%30==id%30 && unit.is_some_and(|u|
                !super::orders::reachable(rules,obs,id,m.destination)
                || !super::safety::safe_attack_leg(rules,obs,&u,m.destination,visible));
            // A completed observation is immediately published. The
            // engineer owns its independent approach; a dog is not its latch.
            // A watch may retain safe contact for the native dog raid
            // reviewer; a dangerous current position never earns a hold.
            let exposed=watching&&unit.is_some_and(|u|
                !super::safety::safe_attack_leg(rules,obs,&u,u.cell,visible));
            let interrupted=exposed||contact&&!watching;
            if seen || superseded || !valid || interrupted || stalled || arrived&&!watching || expired || unsafe_leg || predicted_unsafe {
                let failed=valid && !seen && (stalled || unsafe_leg || interrupted || arrived&&!watching);
                // A successful scout leg may be superseded immediately by
                // the next survey instead of waiting for legacy orphan recall.
                if watching{
                    log::info!("auto play: ap079_watch {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":id,"event":"released",
                        "purpose":format!("{:?}",m.purpose),"post":m.destination,"started":m.began,
                        "residence":m.arrived_at.map(|at|now.saturating_sub(at)),
                        "expired":expired,"failed":failed,"valid":valid,"seen":seen,"exposed":exposed}));
                }
                // A hypothesis is temporary, not a failed native path or proof
                // that the survey target vanished. Replan without a long cell ban.
                if predicted_unsafe && !failed && !seen {
                    log::info!("auto play: ap093_scout_replan {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":id,"from":unit.map(|u|u.cell),
                        "post":m.destination,"reason":"lost_contact_prediction"}));
                }
                let temporary_prediction=predicted_unsafe && !failed && !seen;
                let old_probe=if temporary_prediction {
                    match m.purpose {Purpose::Revisit(site)=>brain.recon.sites.get(&site)
                        .map(|s|(site,s.last_probed)), _=>None}
                }else{None};
                let old_watch=if temporary_prediction {watch_key(m.purpose)
                    .map(|key|(key,brain.recon.watch_retry.get(&key).copied()))}else{None};
                brain.recon.release(id,&mut brain.tracked,failed,now);
                if let Some((site,at))=old_probe{
                    if let Some(s)=brain.recon.sites.get_mut(&site){s.last_probed=at;}
                }
                if let Some((key,at))=old_watch{
                    if let Some(at)=at{brain.recon.watch_retry.insert(key,at);}
                    else{brain.recon.watch_retry.remove(&key);}
                }
                // Local pressure/watch loss is not evidence that the exact
                // strategic survey failed. A safe specialist can replan.
                if failed&&(!watching||stalled){super::tasking::survey_method_failed(brain,now,id);}
                if !valid&&matches!(m.purpose,Purpose::CounterWatch(_))&&brain.tasking.survey(id){
                    brain.recon.next_assign=brain.recon.next_assign.min(now);
                }
                if valid{
                    brain.recon.retired.insert(id,m.destination);
                    // Arrival without seeing the footprint is a failed
                    // method, not a completed survey duty. Replan both cases.
                    brain.recon.next_assign=brain.recon.next_assign.min(now);
                }
                if seen || contact {
                    super::advance::ordinary::observation_changed(brain);
                }
                if seen && matches!(m.purpose,Purpose::Frontier) {
                    brain.recon.sector_seen.insert(m.destination,now);
                }
                log::info!("auto play: stable_u5_observe_end tick={now} actor={id} purpose={:?} cell={:?} seen={seen} contact={contact} stalled={stalled} valid={valid} elapsed={}",
                    m.purpose,m.destination,now.saturating_sub(m.began));
            } else {
                brain.recon.missions.insert(id,m);
            }
        }
    }

    fn purpose_cell(&self,a:Assignment)->(u16,u16) {
        match a.purpose {
            Purpose::Revisit(id)=>self.sites.get(&id).map_or(a.destination,|s|s.cell),
            Purpose::MapAsset(cell)|Purpose::AuthoredSite(_,cell)=>cell,
            Purpose::Frontier|Purpose::Pressure(_)|Purpose::GuardSite(_)|Purpose::CounterWatch(_)|Purpose::WatchSite(_)=>a.destination,
        }
    }

    fn counterwatch(&self,brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
        visible:&[EnemyEntity])->Option<Candidate>{
        use vera20k_skylyn_core::knowledge::security::{detector_quota,infiltration_value};
        if !super::counterintel::detector(rules,obs,u)||!brain.tasking.survey(u.entity_id){return None;}
        let total=brain.census.units.iter().filter(|v|v.controllable()&&!v.in_service()
            &&v.health_permille>=700&&brain.tasking.survey(v.entity_id)
            &&super::counterintel::detector(rules,obs,v)).count();
        let active=self.missions.values().filter(|m|matches!(m.purpose,Purpose::CounterWatch(_))).count();
        if active>=detector_quota(total){return None;}
        let now=obs.tick();
        let gun=super::safety::envelopes(rules,obs,u.entity_id,visible,true);
        let zone=obs.object_type(rules,u.type_id)?.movement_zone;
        let mut assets:Vec<_>=obs.own_entities().filter_map(|a|{
            let ty=obs.object_type(rules,a.type_id)?;
            if ty.category!=ObjectCategory::Building{return None;}
            let at=obs.observed_object_cell(a.entity_id)?;
            let value=infiltration_value(ty.resource_destination||ty.factory_type().is_some()
                ||ty.tech_level>=7||ty.power>0,ty.spyable)?;
            if cell_distance(u.cell,at)>20
                ||self.watch_retry.get(&a.entity_id).is_some_and(|&end|now<end)
                ||self.missions.values().any(|m|matches!(m.purpose,Purpose::CounterWatch(id)
                    if id==a.entity_id)||matches!(m.purpose,Purpose::CounterWatch(_))
                    &&cell_distance(m.destination,at)<=7){return None;}
            Some((std::cmp::Reverse(value),cell_distance(u.cell,at),a.entity_id,at))
        }).collect();
        assets.sort_unstable();
        let mut best=None;
        for (value,_,asset,base) in assets.into_iter().take(6){
            for r in [3i32,5]{
                for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)]{
                    let (Ok(x),Ok(y))=(u16::try_from(i32::from(base.0)+dx),u16::try_from(i32::from(base.1)+dy))else{continue;};
                    let at=(x,y);
                    if cell_distance(u.cell,at)<=1||!obs.is_cell_visible(x,y)
                        ||!obs.is_cell_in_playfield(x,y)||!obs.is_ground_walkable(x,y)
                        ||!obs.can_reach(zone,u.cell,at)
                        ||self.blocked.get(&at).is_some_and(|&end|now<end)
                        ||!super::safety::safe_leg(&gun,u.cell,at,false)
                        ||!brain.belief.permits(u.cell,at){continue;}
                    best=better(Candidate{destination:at,purpose:Purpose::CounterWatch(asset),
                        utility:1000*i32::from(value.0)-cell_distance(u.cell,at)*8-r*10},best);
                }
            }
        }
        best
    }

    fn choose(&self,brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,u:&Unit,
        visible:&[EnemyEntity],preferred:Option<u64>,occupied:&BTreeSet<(u16,u16)>,
        prediction_blocked:&std::cell::Cell<bool>)
        ->Option<Candidate> {
        let ty=obs.object_type(rules,u.type_id)?;
        let zone=ty.movement_zone;
        let now=obs.tick();
        let guns=super::safety::envelopes(rules,obs,u.entity_id,visible,true);
        let fragile=super::belief::fragile(rules,obs,u);
        let safe=|cell|{
            if !eligible(obs,zone,u.cell,cell,&[],&self.blocked,occupied,now)
                || !super::safety::safe_leg(&guns,u.cell,cell,false){return false;}
            if fragile && !brain.belief.permits(u.cell,cell){
                prediction_blocked.set(true);
                return false;
            }
            true
        };
        let mut sites:Vec<_>=self.sites.iter().filter(|(id,s)|
            preferred.is_none_or(|want|want==**id)
                && !obs.is_cell_visible(s.cell.0,s.cell.1)
                && separated(s.cell,occupied)
                && (preferred.is_some() || now.saturating_sub(s.last_seen)>=REVISIT_AGE)
                && (s.last_probed==0 || now.saturating_sub(s.last_probed)>=REVISIT_COOLDOWN)
                && !self.missions.values().any(|m|m.purpose==Purpose::Revisit(**id)))
            .map(|(&id,&s)|{
                let urgent=self.priority_asset==Some(s.cell)
                    || super::advance::ordinary::needs_observation(brain,obs,id);
                let age=now.saturating_sub(s.last_seen.max(s.last_probed))/120;
                let score=800+s.interest.priority()*60
                    + i32::try_from(age.min(75)).unwrap_or(100_000)*12
                    + if urgent{1600}else{0};
                (std::cmp::Reverse(score-cell_distance(u.cell,s.cell)*2),id,s)
            }).collect();
        sites.sort_by_key(|(score,id,_)|(*score,*id));
        let mut best=None;
        let head=sites.len().min(12);
        let tail=&sites[head..];
        let offset=((now/ASSIGN_FRAMES) as usize).wrapping_mul(8)%tail.len().max(1);
        for (score,id,s) in sites[..head].iter().chain(tail.iter().cycle()
            .skip(offset).take(tail.len().min(8))).copied() {
            // Try multiple observation distances. A fixed twelve-cell post
            // is outside the vision of many stock infantry and dogs.
            for r in [3i32,5,8,12,16] {
                for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)] {
                    let (Ok(x),Ok(y))=(u16::try_from(i32::from(s.cell.0)+dx),
                        u16::try_from(i32::from(s.cell.1)+dy)) else{continue;};
                    let cell=(x,y);
                    if cell_distance(u.cell,cell)<=1 {continue;}
                    let candidate=Candidate{destination:cell,purpose:Purpose::Revisit(id),
                        utility:score.0-r*20-cell_distance(u.cell,cell)};
                    if better(candidate,best)==best {continue;}
                    if safe(cell) {best=Some(candidate);}
                }
            }
        }
        // Offensive service is part of the same mobile duty. A visible
        // engineer or isolated infantry group is a reason to advance even
        // when all intervening ground has already been revealed.
        if preferred.is_none()&&u.traits.scout{
            for e in visible.iter().filter(|e|obs.object_type(rules,e.type_id)
                .is_some_and(|t|t.category==ObjectCategory::Infantry)
                &&obs.can_hurt(rules,u.entity_id,e.entity_id)
                &&cell_distance(u.cell,e.cell)<=30&&separated(e.cell,occupied)
                &&self.watch_retry.get(&e.entity_id).is_none_or(|until|now>=*until)
                &&!self.missions.values().any(|m|m.purpose==Purpose::Pressure(e.entity_id))).take(16){
                let engineer=obs.object_type(rules,e.type_id).is_some_and(|t|t.engineer);
                for r in [3i32,5,8]{
                    for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r)]{
                        let (Ok(x),Ok(y))=(u16::try_from(i32::from(e.cell.0)+dx),
                            u16::try_from(i32::from(e.cell.1)+dy))else{continue;};
                        let at=(x,y);
                        if cell_distance(u.cell,at)>2&&safe(at){
                            best=better(Candidate{destination:at,purpose:Purpose::Pressure(e.entity_id),
                                utility:(if engineer{3900}else{2800})-r*25-cell_distance(u.cell,at)*4},best);
                        }
                    }
                }
            }
        }
        // An authored exact survey can exist before any live Site record.
        // Its completion is cell observation, never a hidden target lookup.
        if let Some(wanted)=preferred{
            if let Some(site)=brain.asset_intel.prior(obs,wanted){
                if let Some(post)=super::regional_knowledge::observation_post(rules,obs,ty,u.cell,site.cell,visible,safe){
                    best=better(Candidate{destination:post,purpose:Purpose::AuthoredSite(wanted,site.cell),
                        utility:4200-cell_distance(u.cell,post)*2},best);
                }
            }
            return best;
        }
        let (width,height)=obs.map_extent();
        // A specialist's failed route is an observation request, not a
        // new target ID. A combat scout can verify the danger from outside.
        if let Some(cell)=brain.safety.route_observation(obs).filter(|p|separated(*p,occupied)){
            for r in [3i32,5,8,12]{
                for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)]{
                    let (Ok(x),Ok(y))=(u16::try_from(i32::from(cell.0)+dx),
                        u16::try_from(i32::from(cell.1)+dy))else{continue;};
                    let post=(x,y);
                    if cell_distance(u.cell,post)>1&&safe(post){
                        best=better(Candidate{destination:post,purpose:Purpose::MapAsset(cell),
                            utility:2800-r*20-cell_distance(u.cell,post)*2},best);
                    }
                }
            }
        }
        if let Some((site,post))=super::asset_ops::initial_public_post(rules,obs,u.cell,
            zone,i32::from(width.max(height)),|_,post|safe(post)) {
            best=better(Candidate{destination:post,purpose:Purpose::MapAsset(site.cell),
                utility:2400-cell_distance(u.cell,post)*2},best);
        }
        // Old explored-but-dark ground is real survey work too. No cutoff
        // based on the number of currently visible enemies.
        let mut rank=None;
        for &(x,y) in &self.sector_cells{
                let cell=(x,y);
                if obs.is_cell_visible(x,y) || cell_distance(u.cell,cell)<3
                    || !obs.is_cell_in_playfield(x,y) {continue;}
                let last=self.sector_seen.get(&cell).copied();
                if last.is_some_and(|at|now.saturating_sub(at)<COVERAGE_AGE){continue;}
                let score=(!obs.is_cell_revealed(x,y),last.is_none(),
                    std::cmp::Reverse(last.unwrap_or(0)/COVERAGE_AGE),
                    std::cmp::Reverse(cell_distance(u.cell,cell)),std::cmp::Reverse(cell));
                if rank.is_some_and(|old|old>=score) || !safe(cell){continue;}
                rank=Some(score);
                let age=now.saturating_sub(last.unwrap_or(0))/120;
                let utility=(if !obs.is_cell_revealed(x,y){1800}else{500})
                    + i32::try_from(age.min(75)).unwrap_or(100_000)*12
                    - cell_distance(u.cell,cell)*2;
                best=better(Candidate{destination:cell,purpose:Purpose::Frontier,utility},best);
        }
        // A visible neutral asset is a plausible interception objective,
        // not a prediction of a hidden engineer or a fabricated target.
        // Unrevealed sites still use the higher-priority survey workload.
        if preferred.is_none()&&u.traits.scout{
            let mut watch:Vec<_>=self.sites.iter().filter(|(id,s)|!s.hostile
                &&obs.is_cell_visible(s.cell.0,s.cell.1)
                &&self.watch_retry.get(*id).is_none_or(|until|now>=*until)
                &&!self.missions.values().any(|m|watch_key(m.purpose)==Some(**id))
                &&cell_distance(u.cell,s.cell)<=28)
                .map(|(&id,s)|(cell_distance(u.cell,s.cell),id,s.cell)).collect();
            watch.sort_unstable();
            for (_,id,at) in watch.into_iter().take(6){
                // A known competing infantry approach makes this side of
                // the prize more useful to observe. No assumed hidden path.
                let approach=visible.iter().filter(|e|obs.is_hostile(e.entity_id)
                    &&cell_distance(at,e.cell)<=22&&obs.object_type(rules,e.type_id)
                        .is_some_and(|ty|ty.category==ObjectCategory::Infantry))
                    .min_by_key(|e|(!obs.object_type(rules,e.type_id).is_some_and(|ty|ty.engineer),
                        cell_distance(at,e.cell),e.entity_id)).map(|e|e.cell);
                for (dx,dy) in [(4,0),(-4,0),(0,4),(0,-4),(4,4),(-4,4),(4,-4),(-4,-4)]{
                    let (Ok(x),Ok(y))=(u16::try_from(i32::from(at.0)+dx),u16::try_from(i32::from(at.1)+dy))else{continue;};
                    let post=(x,y);
                    if cell_distance(u.cell,post)>1&&safe(post){
                        let direction=approach.map_or(0,|contact|
                            i32::from(vera20k_skylyn_core::knowledge::scouting::watch_approach(at,post,contact)));
                        best=better(Candidate{destination:post,purpose:Purpose::WatchSite(id),
                            utility:1450+direction*120-cell_distance(u.cell,post)*4},best);
                    }
                }
            }
        }
        if best.is_none()&&preferred.is_none()&&u.traits.scout{
            let mut own:Vec<_>=obs.own_entities().filter_map(|e|{
                let ty=obs.object_type(rules,e.type_id)?;
                if !ty.resource_destination&&ty.produce_cash_amount<=0&&ty.factory_type().is_none(){return None;}
                if self.watch_retry.get(&e.entity_id).is_some_and(|until|now<*until)
                    ||self.missions.values().any(|m|watch_key(m.purpose)==Some(e.entity_id)){return None;}
                Some((e.entity_id,obs.observed_object_cell(e.entity_id)?))
            }).collect();
            own.sort_by_key(|&(id,at)|(cell_distance(u.cell,at),id));
            if own.first().is_some_and(|&(_,at)|cell_distance(u.cell,at)>10){
                for (id,at) in own.into_iter().take(6){
                    for (dx,dy) in [(5,0),(-5,0),(0,5),(0,-5)]{
                        let (Ok(x),Ok(y))=(u16::try_from(i32::from(at.0)+dx),u16::try_from(i32::from(at.1)+dy))
                            else{continue;};
                        let post=(x,y);
                        if cell_distance(u.cell,post)>3&&safe(post){
                            best=better(Candidate{destination:post,purpose:Purpose::GuardSite(id),
                                utility:100-cell_distance(u.cell,post)},best);
                        }
                    }
                }
            }
        }
        best
    }

    /// Sole recon movement issuer. Run after conventional allocation, so
    /// actual combat is not starved to satisfy a scout quota. Readiness
    /// projects every active reservation into the shared census.
    /// Use a dog for its native anti-infantry capability after gaining
    /// information. Do not trade an isolated scout into a defended cluster.
    /// Shared safety still has final refusal; no hidden target lookup.
    pub(super) fn raid(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox){
        if !super::tempo_enabled()||obs.tick()%15!=0{return;}
        use crate::sim::control::observation::Engage;
        let now=obs.tick();
        brain.recon.raid_retry.retain(|_,end|now<*end);
        brain.recon.stage_next.retain(|&id,end|now<*end&&obs.owns_object(id));
        let dogs:Vec<_>=brain.census.units.iter().copied().filter(|u|
            u.traits.scout&&brain.tasking.survey(u.entity_id)&&u.controllable()&&!u.in_service()
            &&!obs.is_deployed(u.entity_id)).collect();
        let live:BTreeSet<_>=dogs.iter().map(|u|u.entity_id).collect();
        let revoked:Vec<_>=brain.recon.raids.keys().filter(|id|!live.contains(id)).copied().collect();
        for id in revoked{brain.recon.release(id,&mut brain.tracked,false,now);}
        let all_visible:Vec<_>=obs.visible_enemy_entities().collect();
        let exact_targets:BTreeSet<_>=brain.census.units.iter().filter_map(|u|{
            let (_,spec,phase)=brain.tasking.duty_snapshot(u.entity_id)?;
            if phase==vera20k_skylyn_core::assignment::Phase::AwaitReview{return None;}
            match spec.goal{
                vera20k_skylyn_core::decision::Goal::Intercept(target)=>Some(target),
                _=>None
            }
        }).collect();
        for u in dogs {
            let id=u.entity_id;
            let previous=brain.recon.raids.get(&id).copied();
            if out.ordered_this_frame(id)
                ||brain.safety.specialist_returning(id)
                ||(brain.tracked.tasks.get(id).is_some()&&!brain.recon.sweeping(id))
                ||(!brain.census.available(&u)&&!brain.recon.sweeping(id)){continue;}
            let visible=obs.visible_enemies_in_box(u.cell,12);
            if super::counterintel::protected(brain,rules,obs,&u,&all_visible){continue;}
            // Current native fire and its recovery rules retain priority. When
            // only the short-term fog model makes this position dangerous,
            // prefer a known outward cell over waiting for the enemy to return.
            if super::belief::fragile(rules,obs,&u)
                && !brain.belief.permits(u.cell,u.cell)
                && super::safety::safe_attack_leg(rules,obs,&u,u.cell,&all_visible) {
                let guns=super::safety::envelopes(rules,obs,id,&all_visible,true);
                let acceptable=|at|brain.belief.permits(u.cell,at)
                    &&obs.is_cell_visible(at.0,at.1)
                    &&super::safety::safe_leg(&guns,u.cell,at,false)
                    &&super::orders::reachable(rules,obs,id,at);
                if obs.destination(id).is_some_and(&acceptable){continue;}
                let rear=brain.census.rally.or(brain.census.base_cell).unwrap_or(u.cell);
                let mut posts:Vec<_>=[4i32,8].into_iter().flat_map(|r|
                    [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)])
                    .filter_map(|(dx,dy)|Some((u16::try_from(i32::from(u.cell.0)+dx).ok()?,
                        u16::try_from(i32::from(u.cell.1)+dy).ok()?)))
                    .filter(|&at|obs.is_cell_in_playfield(at.0,at.1)
                        &&obs.is_ground_walkable(at.0,at.1)).collect();
                posts.sort_unstable_by_key(|&at|(cell_distance(at,rear),at));
                if let Some(at)=posts.into_iter().find(|&at|acceptable(at)){
                    if super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                        TrackedKind::Avoid,None,Some(at),Goal::Move{cell:at}){
                        brain.recon.release(id,&mut brain.tracked,false,now);
                        brain.recon.retired.remove(&id);
                        brain.recon.raid_retry.insert(id,now.saturating_add(30));
                        brain.census.unavailable.insert(id);
                        brain.census.exclusive.insert(id);
                        log::info!("auto play: ap093_scout_withdraw {}",serde_json::json!({
                            "tick":now,"house":obs.house().index(),"actor":id,"from":u.cell,"post":at}));
                        continue;
                    }
                }
            }
            if brain.recon.counterwatch_post(id).is_some()
                &&super::safety::safe_attack_leg(rules,obs,&u,u.cell,&all_visible)
                &&brain.belief.permits(u.cell,u.cell){continue;}
            let eligible=|e:&EnemyEntity|{
                if all_visible.len()>512||!obs.is_hostile(e.entity_id)||!obs.object_type(rules,e.type_id).is_some_and(|t|t.category==ObjectCategory::Infantry)
                    ||!obs.can_engage(rules,id,e.entity_id)||!obs.can_hurt(rules,id,e.entity_id)
                    ||obs.visible_enemy_invulnerable(e.entity_id){return false;}
                // Native target pursuit can run past the last safe position.
                // Bite only on current readiness, never a remote Attack.
                if obs.engage(rules,id,e.entity_id)!=Engage::Ready{return false;}
                let others:Vec<_>=all_visible.iter().copied().filter(|other|other.entity_id!=e.entity_id).collect();
                let guns=super::safety::envelopes(rules,obs,id,&others,true);
                super::safety::safe_leg(&guns,u.cell,u.cell,false)
            };
            if let Some((target,end))=previous {
                if now<end&&!exact_targets.contains(&target)&&u.health_permille>=500
                    &&visible.iter().any(|e|e.entity_id==target&&eligible(e)){
                    if obs.attack_target(id)==Some(target){
                        if now%60==0{log::info!("auto play: ap079_intercept {}",serde_json::json!({
                            "tick":now,"house":obs.house().index(),"actor":id,"target":target,
                            "native_match":true}));}
                        continue;
                    }
                    if super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                        TrackedKind::Attack,Some(target),None,Goal::Attack{target}){continue;}
                }
                brain.recon.release(id,&mut brain.tracked,false,now);
                brain.recon.next_assign=brain.recon.next_assign.min(now);
                brain.recon.raid_retry.insert(id,now.saturating_add(90));
                if obs.attack_target(id)==Some(target){
                    let goal=super::safety::local_reset_post(rules,obs,&u,&visible,
                        brain.census.rally.or(brain.census.base_cell).unwrap_or(u.cell))
                        .filter(|&cell|cell_distance(cell,u.cell)>1).map_or(Goal::Stop,|cell|Goal::Move{cell});
                    let kind=if matches!(goal,Goal::Move{..}){TrackedKind::Avoid}else{TrackedKind::Guard};
                    let _=super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                        kind,None,match goal{Goal::Move{cell}=>Some(cell),_=>None},goal);
                    // Retain only the obsolete native pursuit witness, not
                    // attack authorization. Another pass can retry its exit
                    // if native admission or a safety reviewer deferred it.
                    brain.recon.raids.insert(id,(target,now));
                }
                log::info!("auto play: ap028_dog_release tick={now} actor={id} target={target}");
                continue;
            }
            let can_start=u.health_permille>=700&&!brain.recon.raid_retry.contains_key(&id);
            let attacking=|target|exact_targets.contains(&target)
                ||brain.recon.raids.iter().any(|(&other,&(t,end))|other!=id&&t==target&&now<end);
            let claimed=|target|attacking(target)
                ||brain.recon.missions.iter().any(|(&other,m)|other!=id&&m.purpose==Purpose::Pressure(target));
            // A native-ready scout may answer before another distant watch,
            // but not duplicate another actual attack or exact L1 intercept.
            let target=visible.iter().filter(|e|can_start&&eligible(e)&&!attacking(e.entity_id)).min_by_key(|e|(
                !obs.entity_type(rules,e.entity_id).is_some_and(|t|t.agent&&t.infiltrate||t.engineer),
                obs.engage(rules,id,e.entity_id)!=Engage::Ready,
                cell_distance(u.cell,e.cell),e.entity_id));
            let Some(e)=target else{
                if !super::safety::safe_attack_leg(rules,obs,&u,u.cell,&all_visible){
                    // A crush-capable vehicle is dangerous even if its
                    // weapon cannot hit infantry. Withdraw rather than
                    // waiting for a generic attack contact.
                    if obs.destination(id).is_some_and(|at|super::safety::withdrawal_leg_safe(rules,obs,&u,at,&all_visible)){
                        continue;
                    }
                    let post=super::safety::local_reset_post(rules,obs,&u,&all_visible,
                        brain.census.rally.or(brain.census.base_cell).unwrap_or(u.cell))
                        .filter(|&at|super::safety::withdrawal_leg_safe(rules,obs,&u,at,&all_visible));
                    if let Some(at)=post{
                        brain.recon.release(id,&mut brain.tracked,false,now);
                        if super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                            TrackedKind::Avoid,None,Some(at),Goal::Move{cell:at}){
                            brain.recon.raid_retry.insert(id,now.saturating_add(90));
                            log::info!("auto play: ap083_scout_withdraw {}",serde_json::json!({
                                "tick":now,"house":obs.house().index(),"actor":id,"post":at,"from":u.cell}));
                        }
                    }
                    continue;
                }
                if !can_start||brain.recon.stage_next.contains_key(&id)||all_visible.len()>512
                    ||brain.tasking.recon_target(id).is_none_or(|wanted|wanted.is_some()){continue;}
                let mut candidates:Vec<_>=visible.iter().filter(|e|!claimed(e.entity_id)
                    &&obs.is_hostile(e.entity_id)
                    &&obs.object_type(rules,e.type_id).is_some_and(|t|t.category==ObjectCategory::Infantry)
                    &&obs.can_hurt(rules,id,e.entity_id)&&!obs.visible_enemy_invulnerable(e.entity_id)
                    &&super::tactics::danger_reach_against(rules,obs,e.entity_id,id)==0
                    &&cell_distance(u.cell,e.cell)<=10).collect();
                candidates.sort_by_key(|e|(!obs.entity_type(rules,e.entity_id).is_some_and(|t|t.engineer),
                    cell_distance(u.cell,e.cell),e.entity_id));
                let current=brain.recon.missions.get(&id).copied();
                let selected=candidates.into_iter().take(4).find_map(|e|{
                    if current.is_some_and(|m|m.purpose==Purpose::Pressure(e.entity_id)
                        &&cell_distance(u.cell,m.destination)>1
                        &&obs.destination(id)==Some(m.destination)
                        &&cell_distance(m.destination,e.cell)<=2){return None;}
                    interception_post(rules,obs,&u,*e,&all_visible,|at|
                        brain.recon.blocked.get(&at).is_none_or(|&end|now>=end)
                        &&(!super::belief::fragile(rules,obs,&u)||brain.belief.permits(u.cell,at))
                        &&!brain.recon.missions.iter().any(|(&other,m)|other!=id&&cell_distance(m.destination,at)<=2))
                        .map(|at|(e.entity_id,at))
                });
                if let Some((target,at))=selected{
                    // Use the existing recon lease and sole movement owner.
                    // Preserve the previous method if native submission fails.
                    let distance=cell_distance(u.cell,at);
                    if super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                        TrackedKind::Move,None,Some(at),Goal::Move{cell:at}){
                        brain.recon.missions.insert(id,Assignment{destination:at,purpose:Purpose::Pressure(target),
                            best_distance:distance,last_progress:now,began:now,borrowed:false,arrived_at:None});
                        brain.recon.retired.remove(&id);
                        brain.recon.stage_next.insert(id,now.saturating_add(60));
                        brain.census.unavailable.insert(id);brain.census.exclusive.insert(id);
                        log::info!("auto play: ap083_scout_stage {}",serde_json::json!({
                            "tick":now,"house":obs.house().index(),"actor":id,"target":target,
                            "post":at,"from":u.cell,"native_match":false,"started":now}));
                    }
                }
                continue;
            };
            let target=e.entity_id;
            let watched=brain.recon.missions.get(&id).is_some_and(|m|m.arrived_at.is_some());
            brain.recon.release(id,&mut brain.tracked,false,now);
            if super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                TrackedKind::Attack,Some(target),Some(e.cell),Goal::Attack{target}){
                brain.recon.raids.insert(id,(target,now.saturating_add(240)));
                brain.census.unavailable.insert(id);
                brain.census.exclusive.insert(id);
                log::info!("auto play: ap028_dog_contact tick={now} actor={id} target={target}");
                log::info!("auto play: ap079_intercept {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"target":target,
                    "from_watch":watched,"native_match":false}));
            }
        }
    }

    pub(super) fn dispatch(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
        out:&mut Outbox) {
        let now=obs.tick();
        if now%30!=0{return;}
        let visible:Vec<_>=obs.visible_enemy_entities().collect();
        let visible_ids:BTreeSet<_>=visible.iter().map(|e|e.entity_id).collect();
        let fighting=|id|obs.attack_target(id).is_some_and(|target|
            visible_ids.contains(&target)&&obs.engage(rules,id,target)==crate::sim::control::observation::Engage::Ready
            &&obs.can_contribute_attack(rules,id,target));
        let active:Vec<_>=brain.recon.missions.iter().map(|(&id,&m)|(id,m)).collect();
        let units:BTreeMap<_,_>=brain.census.units.iter().filter(|u|
            brain.recon.missions.contains_key(&u.entity_id)).map(|u|(u.entity_id,*u)).collect();
        for (id,m) in active {
            let Some(u)=units.get(&id).copied() else{continue;};
            if (u.traits.scout||brain.tasking.owns(id))
                &&brain.tasking.recon_target(id).is_none_or(|target|
                    target.is_some_and(|wanted|!covers_target(m.purpose,wanted))){continue;}
            if super::counterintel::protected(brain,rules,obs,&u,&visible){continue;}
            if matches!(m.purpose,Purpose::CounterWatch(_))&&cell_distance(u.cell,m.destination)<=1{
                if !out.ordered_this_frame(id)&&!fighting(id)
                    &&u.mission.known()!=Some(crate::sim::mission::MissionType::AreaGuard)
                    &&super::mission::owner_ready(brain,obs,id,u.cell)
                    &&super::safety::safe_attack_leg(rules,obs,&u,u.cell,&visible)
                    &&brain.belief.permits(u.cell,u.cell){
                    if super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                        id,TrackedKind::Guard,None,Some(m.destination),Goal::GuardAt{cell:m.destination}){
                        log::info!("auto play: ap094_guard_post {}",serde_json::json!({
                            "tick":now,"house":obs.house().index(),"actor":id,"post":m.destination,"event":"guard_proposed"}));
                    }
                }else if u.mission.known()==Some(crate::sim::mission::MissionType::AreaGuard)&&now%120==0{
                    log::info!("auto play: ap094_guard_post {}",serde_json::json!({
                        "tick":now,"house":obs.house().index(),"actor":id,"post":m.destination,"event":"area_guard_observed"}));
                }
                continue;
            }
            if watch_key(m.purpose).is_some()&&!m.borrowed&&cell_distance(u.cell,m.destination)<=1{
                if !out.ordered_this_frame(id)&&!fighting(id)&&obs.destination(id)==Some(m.destination)
                    &&super::mission::owner_ready(brain,obs,id,u.cell)
                    &&super::safety::safe_attack_leg(rules,obs,&u,u.cell,&visible)
                    &&(!super::belief::fragile(rules,obs,&u)||brain.belief.permits(u.cell,u.cell)){
                    let _=super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                        id,TrackedKind::Guard,None,None,Goal::Stop);
                }
                continue;
            }
            if out.ordered_this_frame(id) || obs.destination(id)==Some(m.destination)
                || cell_distance(u.cell,m.destination)<=1
                || fighting(id)
                || !super::mission::owner_ready(brain,obs,id,u.cell)
                || !super::orders::reachable(rules,obs,id,m.destination)
                || !super::safety::safe_attack_leg(rules,obs,&u,m.destination,&visible)
                || (super::belief::fragile(rules,obs,&u)&&!brain.belief.permits(u.cell,m.destination))
            {continue;}
            let _=super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                id,TrackedKind::Move,None,Some(m.destination),Goal::Move{cell:m.destination});
        }

        let assigning=now>=brain.recon.next_assign;
        if assigning {
            brain.recon.next_assign=now.saturating_add(ASSIGN_FRAMES);
            let mut occupied:BTreeSet<_>=brain.recon.missions.values().map(|m|
                brain.recon.purpose_cell(*m)).collect();
            occupied.extend(brain.recon.missions.values().map(|m|m.destination));
            let live_front=super::advance::ordinary::has_live_front(brain,obs);
            let mut candidates:Vec<_>=brain.census.units.iter().copied().filter(|u|{
                let id=u.entity_id;
                let scout=u.traits.scout;
                let wanted=brain.tasking.recon_target(id).flatten()
                    .or_else(||super::advance::ordinary::reobserve_target(brain,obs,id));
                (!scout||brain.tasking.recon_target(id).is_some())
                    &&(!brain.tasking.owns(id)||brain.tasking.recon_target(id).is_some())
                    &&brain.census.available(u) && u.health_permille>=700 && !u.traits.irreplaceable
                    && !u.traits.harvester && !u.traits.yard_maker && !u.traits.carries
                    && !obs.own_elite(id) && !brain.recon.sweeping(id)
                    && !super::siege_counter::fixed_wing_actor(rules,obs,id)
                    && (scout || matches!(u.slot,Slot::Infantry|Slot::Vehicle|Slot::Ship))
                    && (scout || !brain.director.under_attack_now()
                        && (wanted.is_some() || super::advance::ordinary::search_ready(brain,id))
                        && (!live_front||!brain.squads.squad(Role::Defend).is_some_and(|s|s.members.contains(&id))))
                    && brain.tracked.tasks.get(id).is_none()
                    && !brain.tracked.held(now,id)
                    && !brain.census.factory_handoffs.contains_key(&id)
                    && !brain.joint_ops.reserves(id) && !super::advance::siege_member(brain,now,id)
                    && !obs.is_deployed(id) && !out.ordered_this_frame(id)
                    && !fighting(id)
                    && !super::counterintel::protected(brain,rules,obs,u,&visible)
                    && (obs.own_destination_object(id).is_none() || wanted.is_some())
                    && (obs.destination(id).is_none()
                        || wanted.is_some()
                        // An authorized scout with no competing specialist
                        // owner may replace its own earlier cell walk/return.
                        // Held tactical/service actions are still excluded.
                        || scout&&brain.tasking.recon_target(id).is_some()
                        || brain.recon.retired.get(&id).is_some_and(|p|obs.destination(id)==Some(*p)))
                    && !visible.iter().any(|e|cell_distance(u.cell,e.cell)<=if scout{4}else{12}
                        && (obs.can_hurt(rules,e.entity_id,id)
                            || !scout && obs.can_hurt(rules,id,e.entity_id)))
            }).collect();
            let active_borrowed=brain.recon.missions.values().filter(|m|m.borrowed).count();
            let idle=candidates.iter().filter(|u|!u.traits.scout).count();
            let mut spare=spare_search_slots(idle,active_borrowed,
                super::advance::ordinary::has_live_front(brain,obs));
            candidates.sort_by_key(|u|(!u.traits.scout,
                super::advance::ordinary::reobserve_target(brain,obs,u.entity_id).is_none(),
                std::cmp::Reverse(brain.census.facts(u.type_id).map_or(0,|t|t.speed)),u.entity_id));
            // Rotate the untried suffix as well as the nearest high-priority
            // candidates. A few fast units on an island cannot monopolize
            // the planner when another movement zone has a viable route.
            let head=candidates.len().min(4);
            let tail_len=candidates.len().saturating_sub(head);
            if tail_len>0 {
                let shift=brain.recon.cursor%tail_len;
                candidates[head..].rotate_left(shift);
                brain.recon.cursor=brain.recon.cursor.wrapping_add(4);
            }
            let mut work=0;
            for u in candidates.into_iter().take(12) {
                if work>=ASSIGN_WORK {break;}
                let id=u.entity_id;
                let preferred=brain.tasking.recon_target(id).flatten()
                    .or_else(||super::advance::ordinary::reobserve_target(brain,obs,id));
                if !u.traits.scout && preferred.is_none() && spare==0 {continue;}
                if !super::mission::owner_ready(brain,obs,id,u.cell){continue;}
                let prediction_blocked=std::cell::Cell::new(false);
                let Some(c)=(if preferred.is_none(){brain.recon.counterwatch(brain,rules,obs,&u,&visible)}else{None})
                    .or_else(||brain.recon.choose(brain,rules,obs,&u,&visible,preferred,&occupied,&prediction_blocked))
                    else{
                        if u.traits.scout&&preferred.is_some()
                            && !prediction_blocked.get(){
                            super::tasking::survey_method_failed(brain,now,id);
                        }
                        if u.traits.scout&&now%120==0{
                            log::info!("auto play: ap053_survey_wait {}",serde_json::json!({
                                "tick":now,"house":obs.house().index(),"actor":id,"reason":if prediction_blocked.get(){"fog_prediction"}else{"no_safe_waypoint"}}));
                        }
                        continue;
                    };
                // The chosen coarse waypoint is not a native route receipt.
                if !super::orders::reachable(rules,obs,id,c.destination)
                    ||!super::safety::safe_attack_leg(rules,obs,&u,c.destination,&visible)
                    ||(super::belief::fragile(rules,obs,&u)&&!brain.belief.permits(u.cell,c.destination)){continue;}
                if super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                    id,TrackedKind::Move,None,Some(c.destination),Goal::Move{cell:c.destination}) {
                    let m=Assignment{destination:c.destination,purpose:c.purpose,
                        best_distance:cell_distance(u.cell,c.destination),last_progress:now,
                        began:now,borrowed:!u.traits.scout,arrived_at:None};
                    occupied.insert(brain.recon.purpose_cell(m));
                    occupied.insert(c.destination);
                    brain.recon.missions.insert(id,m);
                    if let Purpose::CounterWatch(asset)=m.purpose{
                        log::info!("auto play: ap094_guard_post {}",serde_json::json!({
                            "tick":now,"house":obs.house().index(),"actor":id,"asset":asset,"post":m.destination,"event":"move_proposed"}));
                    }
                    brain.recon.retired.remove(&id);
                    brain.census.unavailable.insert(id);
                    brain.census.exclusive.insert(id);
                    if m.borrowed {spare=spare.saturating_sub(1);}
                    work+=1;
                    log::info!("auto play: stable_u5_observe_begin tick={now} actor={id} purpose={:?} cell={:?} borrowed={}",
                        m.purpose,m.destination,m.borrowed);
                }
            }
        }
        let retired=std::mem::take(&mut brain.recon.retired);
        for (id,cell) in retired {
            // Cancel only the failed search's actual surviving native walk.
            // A new combat/repair/transport objective owns its own exit.
            // A live survey owner can replace this obsolete cell walk.
            // Keep it until a search pass can first try a replacement.
            // The final L4 safety gate still cancels a dangerous walk.
            if !assigning&&brain.tasking.recon_target(id).is_some()&&obs.destination(id)==Some(cell)
                &&!brain.recon.sweeping(id){
                brain.recon.retired.insert(id,cell);
                continue;
            }
            if brain.census.units.iter().any(|u|u.entity_id==id && brain.census.available(u))
                && !out.ordered_this_frame(id) && !brain.recon.sweeping(id)
                && brain.tracked.primary_goal(id).is_none()
                && obs.destination(id)==Some(cell) && !fighting(id)
                && brain.tracked.tasks.get(id).is_none() {
                if !super::orders::issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,
                    id,TrackedKind::Move,None,None,Goal::Stop) {
                    brain.recon.retired.insert(id,cell);
                }
            }
        }
        if now%600==0 {
            let hidden=brain.recon.sites.values().filter(|s|
                !obs.is_cell_visible(s.cell.0,s.cell.1)).count();
            log::info!("auto play: stable_u5_objectives tick={now} sites={} hidden={hidden} observed_sectors={} journeys={}",
                brain.recon.sites.len(),brain.recon.sector_seen.len(),brain.recon.missions.len());
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn u21_sector_keeps_playable_boundary_cells(){
        assert_eq!(sector_representative(4,4,8,8,|x,y|x==7&&y==7),Some((7,7)));
        assert_eq!(sector_representative(4,4,8,8,|_,_|false),None);
        assert_eq!(sector_representative(4,4,6,6,|_,_|true),Some((5,5)));
    }

    #[test]
    fn scouts_must_cover_different_sectors() {
        let mut occupied = BTreeSet::new();
        occupied.insert((40,40));
        assert!(!separated((51,42),&occupied));
        assert!(separated((60,42),&occupied));
    }

    #[test]
    fn rank_prioritizes_information_but_breaks_ties_deterministically() {
        let weak = Candidate { destination:(20,20),purpose:Purpose::Frontier,utility:30 };
        let rich = Candidate { destination:(30,30),purpose:Purpose::Frontier,utility:300 };
        assert_eq!(better(rich,Some(weak)),Some(rich));
        let tie = Candidate { destination:(12,20),purpose:Purpose::Frontier,utility:300 };
        assert_eq!(better(tie,Some(rich)),Some(tie));
    }

    #[test]
    fn observed_threat_radius_excludes_recon_waypoints() {
        let threats = [((20,20),9),((80,80),5)];
        assert!(dangerous((28,20),&threats));
        assert!(!dangerous((30,20),&threats));
    }

    #[test]
    fn a_dark_site_survives_but_observed_absence_and_ownership_resolve_it() {
        assert!(keep_site(false,false,false));
        assert!(keep_site(false,true,true));
        assert!(!keep_site(false,true,false));
        assert!(!keep_site(true,false,false));
    }

    #[test]
    fn search_capacity_scales_and_never_borrows_the_whole_army() {
        assert_eq!(spare_search_slots(1,0,false),1);
        assert_eq!(spare_search_slots(30,0,false),5);
        assert_eq!(spare_search_slots(30,0,true),3);
        assert_eq!(spare_search_slots(0,5,false),0);
        assert_eq!(spare_search_slots(20,4,false),0);
    }

    #[test]
    fn walking_away_and_back_is_not_observation_progress() {
        let mut a=Assignment{destination:(20,20),purpose:Purpose::Frontier,
            best_distance:10,last_progress:10,began:10,borrowed:true,arrived_at:None};
        progress(&mut a,20,(9,20));
        progress(&mut a,30,(10,20));
        assert_eq!(a.last_progress,10);
        progress(&mut a,40,(12,20));
        assert_eq!(a.last_progress,40);
    }

    #[test]
    fn hostile_intel_is_never_an_entity_click() {
        let _source = std::mem::discriminant(&Purpose::Revisit(42));
        // The output of the director is deliberately a coordinate. It has no
        // API that returns a target entity id to the combat order layer.
        let assignment = Assignment {
            destination:(55,60),purpose:Purpose::Revisit(42),
            best_distance:50,last_progress:0,began:0,borrowed:true,arrived_at:None,
        };
        assert_eq!(assignment.destination,(55,60));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod ap062_tests{
    use super::*;
    #[test]fn authored_survey_owns_only_its_exact_site(){
        let p=Purpose::AuthoredSite(11,(4,5));
        assert!(covers_target(p,11));
        assert!(!covers_target(p,12));
        assert!(!covers_target(Purpose::MapAsset((4,5)),11));
        assert!(covers_target(Purpose::Revisit(11),11));
    }
}


#[cfg(all(test, tests_sim_p_s))]
mod ap079_tests{
    use super::*;
    #[test]
    fn watch_starts_at_arrival_and_expires(){
        let mut a=Assignment{destination:(10,10),purpose:Purpose::WatchSite(8),
            best_distance:5,last_progress:0,began:0,borrowed:false,arrived_at:None};
        assert!(!watch_elapsed(&mut a,900,false));
        assert!(!watch_elapsed(&mut a,901,true));
        assert!(!watch_elapsed(&mut a,901+WATCH_FRAMES-1,true));
        assert!(watch_elapsed(&mut a,901+WATCH_FRAMES,true));
        assert!(!watch_elapsed(&mut a,1400,false));
        assert!(!watch_elapsed(&mut a,1401,true));
        assert!(!covers_target(a.purpose,8));
        a.purpose=Purpose::Frontier;
        assert!(!watch_elapsed(&mut a,2000,true));
    }
}
