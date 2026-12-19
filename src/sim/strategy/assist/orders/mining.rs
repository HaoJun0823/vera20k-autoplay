//! Ordinary ore transport: choose work, observe its progress, and recover.
//! Native Harvest, docking and the economy remain authoritative. Tactical
//! movement is borrowed from shared execution; this module alone selects
//! ordinary ore destinations. No campaign/skirmish policy switch.

use super::*;

type Cell = (u16,u16);

#[derive(Debug, Default)]
pub(in crate::sim::strategy::assist) struct Director {
    native_watch: BTreeMap<u64,vera20k_skylyn_core::tempo::MinerWatch>,
    pending:BTreeMap<u64,(u64,Goal)>,
    fields: BTreeMap<u64,Cell>,
    standby: BTreeMap<u64,Cell>,
    // Local economy hazard observations survive loss of sight; these
    // coordinates never authorize attacks on an unseen actor.
    raid_districts:BTreeMap<Cell,u64>,
    raid_clear_samples:BTreeMap<Cell,(u64,u64)>,
    raid_review_cursor:usize,
}

const RAID_MEMORY_FRAMES:u64=3600;
const RAID_DISTRICT_CAP:usize=256;
const RAID_RADIUS:i32=8;
const RAID_REVIEW_TERM:u64=30;
const RAID_REVIEW_QUOTA:usize=8;
const RAID_CLEAR_SPAN:u64=120;
// At 256 districts, eight per 30 ticks gives a full sweep in 960 ticks.
const RAID_CLEAR_MAX_GAP:u64=1200;

/// Two separated positive observations, not passage of the old expiry.
/// An unknown/hostile sample resets this witness; no continuity is inferred
/// between two discrete observations.
fn clear_witness(old:Option<(u64,u64)>,now:u64,clear:bool)->(Option<(u64,u64)>,bool){
    if !clear{return (None,false);}
    let first=old.filter(|(_,last)|now.saturating_sub(*last)<=RAID_CLEAR_MAX_GAP)
        .map_or(now,|(first,_)|first);
    (Some((first,now)),now.saturating_sub(first)>=RAID_CLEAR_SPAN)
}

impl Director {
    /// Read-only current route demand for L0; no second owner of expeditions.
    pub(in crate::sim::strategy::assist) fn route_demands(&self)
        ->impl Iterator<Item=(u64,Cell)>+'_ {
        self.fields.iter().map(|(&actor,&field)|(actor,field))
    }

    pub(in crate::sim::strategy::assist) fn settle(&mut self,now:u64,rows:&[(u64,Goal)],attempted:bool){
        for &(actor,goal) in rows{
            if self.pending.get(&actor)!=Some(&(now,goal)){continue;}
            self.pending.remove(&actor);
            if attempted{if let Some(w)=self.native_watch.get_mut(&actor){w.attempted(now);}}
        }
    }
    pub(in crate::sim::strategy::assist) fn release_actor(&mut self,id:u64){
        self.native_watch.remove(&id);self.pending.remove(&id);
        self.fields.remove(&id);self.standby.remove(&id);
    }

    pub(in crate::sim::strategy::assist) fn note_raid(&mut self,now:u64,at:Cell) {
        // The original finite lease is a safety bound, not a clearance
        // witness. A fresh attack can renew it; missing sight cannot.
        self.expire_raids(now,true);
        // 4-cell bins prevent a moving miner from creating a row each step.
        let district=(at.0/4*4+2,at.1/4*4+2);
        let end=now.saturating_add(RAID_MEMORY_FRAMES);
        let first=self.raid_districts.insert(district,end).is_none();
        self.raid_clear_samples.remove(&district);
        if first {
            log::info!("auto play: field_mine_district tick={now} district={district:?} until={end}");
        }
        if self.raid_districts.len()>RAID_DISTRICT_CAP {
            if let Some(old)=self.raid_districts.iter().min_by_key(|(cell,end)|(**end,**cell))
                .map(|(&cell,_)|cell) {
                    self.raid_districts.remove(&old);
                    self.raid_clear_samples.remove(&old);
                    if super::super::p3_economy_enabled(){
                        log::info!("auto play: p3_mine_memory_evicted tick={now} district={old:?}");
                    }
                }
        }
    }

    fn expire_raids(&mut self,now:u64,report:bool) {
        let before=self.raid_districts.len();
        self.raid_districts.retain(|_,end|now<*end);
        if self.raid_districts.len()!=before {
            self.raid_clear_samples.retain(|cell,_|self.raid_districts.contains_key(cell));
            if report && super::super::p3_economy_enabled(){
                log::info!("auto play: p3_mine_district_expired tick={now} count={}",
                    before-self.raid_districts.len());
            }
        }
    }

    pub(in crate::sim::strategy::assist) fn raid_at(&self,at:Cell)->bool {
        let r=(RAID_RADIUS+2) as u16;
        self.raid_districts.range((at.0.saturating_sub(r),0)..=(at.0.saturating_add(r),u16::MAX))
            .any(|(&cell,_)|cell_distance(cell,at)<=RAID_RADIUS+2)
    }

    pub(in crate::sim::strategy::assist) fn raid_leg(&self,from:Cell,to:Cell)->bool {
        self.raid_districts.keys().all(|&at|
            if cell_distance(at,from)<=RAID_RADIUS+2 {
                cell_distance(at,to)>RAID_RADIUS+2
            }else{
                !super::super::tactics::path_enters_control_box(from,to,at,RAID_RADIUS+2)
            })
    }


}

/// Reuse the existing ore-survey owner. Only currently visible coverage
/// can clear a remembered district EARLY. Expiry of its ordinary lease
/// merely restores eligibility for the existing current-risk/route checks.
/// It is never a proof of safety. Scan a rotating bounded quota.
pub(in crate::sim::strategy::assist) fn review_raid_districts(
    brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>){
    if !super::super::p3_economy_enabled()||obs.tick()%RAID_REVIEW_TERM!=0{return;}
    let now=obs.tick();
    brain.mining.expire_raids(now,true);
    let mut state=std::mem::take(&mut brain.mining);
    let mut districts:Vec<_>=state.raid_districts.keys().copied().collect();
    let n=districts.len();
    if n>0{
        districts.rotate_left(state.raid_review_cursor%n);
        state.raid_review_cursor=(state.raid_review_cursor+RAID_REVIEW_QUOTA)%n;
        // Do not query the whole visible enemy weapon roster when every
        // sampled district is still too recent or cannot be fully seen.
        // One immutable observation, one lazily built set for this review.
        let mut threats:Option<Vec<(Cell,i32)>>=None;
        for district in districts.into_iter().take(RAID_REVIEW_QUOTA){
            let radius=RAID_RADIUS+2;
            let recently_raided=state.raid_districts.get(&district).is_some_and(|end|
                now.saturating_sub(end.saturating_sub(RAID_MEMORY_FRAMES))<RAID_CLEAR_SPAN);
            let mut seen=0usize;
            let covered=!recently_raided && (-radius..=radius).all(|dy|
                (-radius..=radius).all(|dx|{
                    let (Ok(x),Ok(y))=(u16::try_from(i32::from(district.0)+dx),
                        u16::try_from(i32::from(district.1)+dy))else{return true;};
                    if !obs.is_cell_in_playfield(x,y){return true;}
                    seen+=1;
                    obs.is_cell_visible(x,y)
                }));
            let clear=covered&&seen>0&&!threats.get_or_insert_with(||
                obs.visible_enemy_entities().map(|e|{
                    let (reach,control)=obs.observed_weapon_ranges(rules,e.entity_id);
                    (e.cell,reach.max(control.unwrap_or(0)).max(8))
                }).collect()).iter().any(|(at,reach)|
                    cell_distance(*at,district)<=radius.saturating_add(*reach));
            let (sample,reopen)=clear_witness(state.raid_clear_samples.get(&district).copied(),
                now,clear);
            if reopen{
                state.raid_districts.remove(&district);
                state.raid_clear_samples.remove(&district);
                log::info!("auto play: p3_mine_district_reopened tick={now} district={district:?} cells={seen}");
            }else if let Some(sample)=sample{
                state.raid_clear_samples.insert(district,sample);
            }else{
                state.raid_clear_samples.remove(&district);
            }
        }
        if now%600==0{
            log::info!("auto play: p3_mine_quarantine tick={now} districts={} clear_candidates={}",
                state.raid_districts.len(),state.raid_clear_samples.len());
        }
    }
    brain.mining=state;
}

/// Park without giving the native Harvest scanner permission to seek an
/// alternate seam. Distinct posts stay off ore and refinery entrances.
fn miner_standby_post(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    id:u64,from:(u16,u16),zone:MovementZone,guns:&[super::super::safety::Envelope])
    ->Option<(u16,u16)> {
    let valid=|p:(u16,u16)|obs.is_cell_in_playfield(p.0,p.1)
        && obs.is_ground_walkable(p.0,p.1)
        && !(obs.is_cell_visible(p.0,p.1) && super::super::ore::at(rules,obs,p))
        && !brain.ore_known.contains_key(&p)
        && (if super::super::tempo_enabled()&&obs.entity_type(rules,id).is_some_and(|t|t.enslaves.is_none()){
            obs.can_reach(zone,from,p)&&super::super::safety::safe_leg(guns,from,p,true)
        }else{mining_leg_safe(brain,obs,zone,from,p,guns)});
    if let Some(p)=brain.mining.standby.get(&id).copied().filter(|p|valid(*p)) {return Some(p);}
    let mut best=None;
    for at in brain.census.refinery_cells.iter().copied().chain(brain.census.base_cell) {
        for r in [6i32,9,12] {
            for (dx,dy) in [(r,0),(-r,0),(0,r),(0,-r),(r,r),(-r,r),(r,-r),(-r,-r)] {
                let (Ok(x),Ok(y))=(u16::try_from(i32::from(at.0)+dx),
                    u16::try_from(i32::from(at.1)+dy)) else {continue;};
                let p=(x,y);
                if !valid(p) {continue;}
                let occupied=brain.census.units.iter().filter(|u|u.entity_id!=id
                    && cell_distance(u.cell,p)<=2).count();
                let claimed=brain.mining.standby.iter().filter(|(other,cell)|
                    **other!=id && cell_distance(**cell,p)<=3).count();
                let score=(occupied+claimed*3,cell_distance(from,p),p);
                if best.is_none_or(|old|score<old) {best=Some(score);}
            }
        }
    }
    best.map(|(_,_,p)|p)
}

pub(in crate::sim::strategy::assist) fn stand_miner_down(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,
    out:&mut Outbox,id:u64,cell:(u16,u16),zone:MovementZone,
    guns:&[super::super::safety::Envelope]) {
    let now=obs.tick();
    brain.mining.fields.remove(&id);
    let post=miner_standby_post(brain,rules,obs,id,cell,zone,guns);
    let goal=if let Some(post)=post {
        let first=brain.mining.standby.insert(id,post).is_none();
        if first {log::info!("auto play: v63_miner_standby tick={now} actor={id} post={post:?}");}
        if cell_distance(cell,post)>2 && obs.destination(id)==Some(post) {return;}
        if cell_distance(cell,post)>2 {Goal::Move{cell:post}} else {Goal::Stop}
    } else {
        if brain.mining.standby.insert(id,cell).is_none() {
            log::info!("auto play: v63_miner_standby tick={now} actor={id} no_safe_post=true");
        }
        Goal::Stop
    };
    if matches!(goal,Goal::Stop) && obs.destination(id).is_none()
        && obs.attack_target(id).is_none()
        && brain.census.units.iter().any(|u|u.entity_id==id
            && matches!(u.mission.known(),Some(MissionType::Guard|MissionType::Sleep)))
    {return;}
    let _=issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
        TrackedKind::Move,None,match goal {Goal::Move{cell}=>Some(cell),_=>None},goal);
}

/// Identify the native ordinary ore-truck capability, not the match mode.
pub(in crate::sim::strategy::assist) fn ore_truck(rules:&RuleSet,obs:&Observation<'_>,
    unit:&super::super::census::Unit)->bool {
    unit.traits.harvester
        && obs.object_type(rules,unit.type_id).is_some_and(|ty|
            ty.category==ObjectCategory::Vehicle && ty.enslaves.is_none())
}

/// Interrupt only threatened miners, at most two per frame. The temporary
/// Avoid command uses the normal order gate; deliberately forget the old
/// Harvest primary so Mission Resume does not send it straight back to the
/// dangerous ore. Harvest is selected anew after the safety cooldown.
pub(in crate::sim::strategy::assist) fn harvester_safety(
    brain: &mut AssistBrain, rules: &RuleSet,
    obs: &Observation<'_>, out: &mut Outbox,
) {
    let now = obs.tick();
    brain.miner_avoid_until.retain(|_,until| *until > now);
    brain.mining.expire_raids(now,true);
    if brain.census.refinery_cells.is_empty() {
        return;
    }
    let visible: Vec<_> = brain.census.enemies.iter()
        .filter(|enemy| obs.is_cell_visible(enemy.cell.0, enemy.cell.1))
        .map(|enemy| (enemy.entity_id,enemy.cell))
        .collect();
    if visible.is_empty() { return; }
    let mut issued = 0;
    for unit in &brain.census.units {
        if issued >= MINER_ESCAPE_PER_FRAME { break; }
        let id = unit.entity_id;
        if !unit.traits.harvester || !unit.controllable() || unit.in_service()
            || obs.is_deployed(id) || brain.miner_avoid_until.contains_key(&id)
            || out.ordered_this_frame(id)
        {
            continue;
        }
        if !visible.iter().any(|(enemy_id,enemy_cell)| {
            miner_in_danger(rules, obs, *enemy_id, *enemy_cell, id, unit.cell)
                && (!super::super::tempo_enabled() || !ore_truck(rules,obs,unit)
                    || obs.attack_target(*enemy_id)==Some(id)
                    ||obs.engage(rules,*enemy_id,id)==crate::sim::control::observation::Engage::Ready)
        }) { continue; }
        if ore_truck(rules,obs,unit) && visible.iter().any(|(enemy,at)|
            miner_in_danger(rules,obs,*enemy,*at,id,unit.cell)
                && (obs.attack_target(*enemy)==Some(id)
                    ||obs.engage(rules,*enemy,id)==crate::sim::control::observation::Engage::Ready)) {
            brain.mining.note_raid(now,unit.cell);
        }
        let Some(ty) = obs.object_type(rules,unit.type_id) else { continue; };
        let enemy_cells: Vec<_> = visible.iter().map(|(_,cell)| *cell).collect();
        let seen:Vec<_>=obs.visible_enemy_entities().collect();
        let guns=super::super::safety::envelopes(rules,obs,id,&seen,true);
        let local=if super::super::tempo_enabled()&&ore_truck(rules,obs,unit){
            super::super::safety::local_reset_post(rules,obs,unit,&seen,
                brain.census.rally.or(brain.census.base_cell).unwrap_or(unit.cell))
        }else{None};
        let Some(post)=local.or_else(||miner_standby_post(brain,rules,obs,id,unit.cell,ty.movement_zone,&guns))
            .or_else(||safe_miner_post(obs,ty.movement_zone,unit.cell,
                &brain.census.refinery_cells,&enemy_cells).filter(|post|
                    mining_leg_safe(brain,obs,ty.movement_zone,unit.cell,*post,&guns)))
        else {continue;};
        if ore_truck(rules,obs,unit) && obs.destination(id)==Some(post) {
            continue;
        }
        if issue_tracked(
            &mut brain.tracked, brain.trace, out, rules, obs,
            id, TrackedKind::Avoid, None, Some(post), Goal::Move { cell: post },
        ) {
            brain.tracked.forget_primary(id);
            brain.miner_avoid_until.insert(id, now.saturating_add(MINER_ESCAPE_FRAMES));
            if ore_truck(rules,obs,unit) {
                // The evacuation replaces the expedition. The old district
                // must not be resumed as soon as the tactical intent expires.
                brain.mining.fields.remove(&id);
                brain.mining.standby.insert(id,post);
                log::info!("auto play: stable_u1_miner_escape tick={now} actor={id} post={post:?}");
            }
            issued += 1;
            log::debug!("auto play: harvester {id} flees visible threat toward {post:?}");
        }
    }
}

/// Ore selection is local-service first, not global district
/// balancing. Stock is last-observed, and all candidates use actual ore cells
/// rather than the one representative of an entire 8x8 bucket.
/// Native-first worker recovery, based on actual movement/cargo evidence.
fn native_harvesters(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox){
    use vera20k_skylyn_core::tempo::MinerWatch;
    let now=obs.tick();
    let units:Vec<_>=brain.census.units.iter().copied()
        .filter(|u|ore_truck(rules,obs,u)&&u.controllable()).collect();
    let live:BTreeSet<_>=units.iter().map(|u|u.entity_id).collect();
    brain.mining.native_watch.retain(|id,_|live.contains(id));
    brain.mining.pending.retain(|id,(at,_)|live.contains(id)&&*at>=now);
    brain.mining.fields.retain(|id,_|live.contains(id));
    brain.mining.standby.retain(|id,_|live.contains(id));
    if brain.census.refinery_cells.is_empty(){return;}
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    for u in units {
        let id=u.entity_id;
        let Some(cargo)=obs.miner_cargo_bales(id)else{continue;};
        let native=u.mission.known()==Some(MissionType::Harvest);
        let phase=obs.own_miner_phase(id).unwrap_or(255);
        let watch=brain.mining.native_watch.entry(id)
            .or_insert_with(||MinerWatch::new(now,u.cell,cargo,phase));
        watch.observe(now,u.cell,cargo,phase);
        let due=watch.due(now,native);
        if now%600==0 {
            log::info!("auto play: ap028_miner_observation tick={now} actor={id} phase={phase} cargo={cargo} native={native} retry_due={due} cell={:?}",u.cell);
        }
        if native {
            let field=obs.destination(id).unwrap_or(u.cell);
            if phase<=1&&brain.ore_known.contains_key(&field){brain.mining.fields.insert(id,field);}
            else if phase>1{brain.mining.fields.remove(&id);}
            brain.mining.standby.remove(&id);
        }else{brain.mining.fields.remove(&id);}
        if !due || u.in_service() || obs.is_deployed(id) || out.ordered_this_frame(id)
            || brain.census.factory_handoffs.contains_key(&id)
            || brain.mining.pending.contains_key(&id)
            || matches!(u.mission.known(),Some(MissionType::Enter|MissionType::Unload))
            || brain.miner_avoid_until.get(&id).is_some_and(|&until|now<until)
            || brain.avoid_retreat_until.get(&id).is_some_and(|&until|now<until)
            || !super::super::mission::owner_ready(brain,obs,id,u.cell){continue;}
        let guns=super::super::safety::envelopes(rules,obs,id,&visible,true);
        // Do not send a recovering truck through live compatible fire.
        // Old raid memory is advisory here, not an arbitrary district ban.
        let safe=|at:Cell|obs.is_ground_walkable(at.0,at.1)
            &&super::super::orders::reachable(rules,obs,id,at)
            &&super::super::safety::safe_leg(&guns,u.cell,at,false);
        let Some(ty)=obs.object_type(rules,u.type_id)else{continue;};
        let bays:Vec<_>=obs.own_entities().filter(|e|obs.object_type(rules,e.type_id).is_some_and(|t|t.resource_destination)
            &&obs.observed_object_cell(e.entity_id).is_some()).take(16)
            .flat_map(|e|obs.building_perimeter_rows(rules,e.entity_id).as_slice().to_vec()).collect();
        let return_distance=|at:Cell|bays.iter().filter(|&&bay|
            (ty.teleporter||obs.can_reach(ty.movement_zone,at,bay))
                &&super::super::safety::safe_leg(&guns,bay,bay,false))
            .filter(|&&bay|ty.teleporter||super::super::safety::safe_leg(&guns,at,bay,false))
            .map(|&bay|if ty.teleporter{0}else{u32::try_from(cell_distance(at,bay)).unwrap_or(u32::MAX)})
            .min();
        let target=if cargo>0 && obs.miner_cargo_full(id)==Some(true){
            (safe(u.cell)&&return_distance(u.cell).is_some()).then_some(u.cell)
        }else{
            use vera20k_skylyn_core::knowledge::actions::{self,MiningField};
            let mut candidates:Vec<_>=brain.ore_known.range((u.cell.0.saturating_sub(40),0)..=(u.cell.0.saturating_add(40),u16::MAX))
                .filter_map(|(&at,&stage)|{
                    let distance=cell_distance(u.cell,at);
                    (distance<=40&&obs.is_cell_visible(at.0,at.1)).then_some((distance,at,stage))
                }).collect();
            // Bound costly route checks; reserve some of the shortlist for
            // richer seams rather than sorting solely on nearest distance.
            candidates.sort_by_key(|&(d,at,stage)|(d.saturating_sub(i32::from(stage.min(15))*2),at));
            let fields:Vec<_>=candidates.into_iter().take(128).filter_map(|(distance,at,stage)|{
                if !super::super::ore::at(rules,obs,at)||!safe(at){return None;}
                let returning=return_distance(at)?;
                let competitors=brain.mining.fields.iter().filter(|(actor,field)|
                    **actor!=id&&cell_distance(**field,at)<=3).count().min(8) as u32;
                Some(MiningField{cell:at,stage,outbound:distance as u32,returning:Some(returning),competitors})
            }).collect();
            let chosen=actions::choose_mining(&fields);
            if let Some(q)=fields.iter().find(|q|Some(q.cell)==chosen){
                log::info!("auto play: ap042_mining_choice tick={now} house={} actor={id} field={:?} stage={} outbound={} return={:?} crowd={} options={} score={:?}",
                    obs.house().index(),q.cell,q.stage,q.outbound,q.returning,q.competitors,fields.len(),actions::mining_score(q));
            }
            chosen
                // A fresh idle miner can defer to the native ore scanner
                // only from a verified local return region.
                .or_else(||(!native&&safe(u.cell)&&return_distance(u.cell).is_some()).then_some(u.cell))
        };
        let Some(at)=target else{continue;};
        brain.tracked.void(id,TrackedKind::Harvest);
        if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
            TrackedKind::Harvest,None,Some(at),Goal::Harvest{cell:at}){
            brain.mining.pending.insert(id,(now,Goal::Harvest{cell:at}));
            log::info!("auto play: ap028_miner_resume tick={now} actor={id} phase={phase} cargo={cargo} native={native} cell={at:?}");
        }
    }
}

pub(in crate::sim::strategy::assist) fn harvesters(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    if obs.tick()%15==0 {native_harvesters(brain,rules,obs,out);}
}

#[cfg(all(test,tests_sim_p_s))]
mod field_feedback_tests {
    use super::*;

    #[test]
    fn ap020_p3_mine_clear_requires_separated_positive_observations(){
        let (a,open)=clear_witness(None,100,true);
        assert!(!open);
        let (b,open)=clear_witness(a,219,true);
        assert!(!open);
        assert!(clear_witness(b,220,true).1);
        assert_eq!(clear_witness(b,220,false),(None,false));
        assert!(!clear_witness(b,1500,true).1);
        assert!(!clear_witness(None,10000,true).1);
    }

    #[test]
    fn ap020_p3_recovery_raid_expiry_does_not_depend_on_visibility(){
        let mut d=Director::default();
        d.note_raid(100,(40,40));
        d.raid_clear_samples.insert((42,42),(220,250));
        d.expire_raids(3699,false);
        assert!(d.raid_at((40,40)));
        d.expire_raids(3700,false);
        assert!(!d.raid_at((40,40)));
        assert!(d.raid_clear_samples.is_empty());
    }

    #[test]
    fn ap020_p3_recovery_fresh_raid_renews_only_its_district(){
        let mut d=Director::default();
        d.note_raid(100,(40,40));
        d.note_raid(100,(80,80));
        d.raid_clear_samples.insert((42,42),(220,250));
        d.note_raid(200,(40,40));
        assert!(!d.raid_clear_samples.contains_key(&(42,42)));
        d.expire_raids(3700,false);
        assert!(d.raid_at((40,40)));
        assert!(!d.raid_at((80,80)));
        d.expire_raids(3800,false);
        assert!(d.raid_districts.is_empty());
    }

    #[test]
    fn ap020_field_mine_district_survives_contact_loss_and_bounds_storage() {
        let mut mining=Director::default();
        mining.note_raid(100,(40,40));
        assert!(mining.raid_at((48,40)));
        assert!(!mining.raid_at((70,40)));
        assert!(!mining.raid_leg((20,42),(65,42)));
        assert!(mining.raid_leg((42,42),(25,42)));
        assert!(!mining.raid_leg((48,42),(40,42)));
        mining.raid_districts.retain(|_,end|3699<*end);
        assert!(mining.raid_at((40,40)));
        mining.raid_districts.retain(|_,end|3700<*end);
        assert!(!mining.raid_at((40,40)));
        for i in 0..1000u16 {mining.note_raid(4000,(i*4,12));}
        assert_eq!(mining.raid_districts.len(),RAID_DISTRICT_CAP);
    }
}
