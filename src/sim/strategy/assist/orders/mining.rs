//! Ordinary ore transport: choose work, observe its progress, and recover.
//! Native Harvest, docking and the economy remain authoritative. Tactical
//! movement is borrowed from shared execution; this module alone selects
//! ordinary ore destinations. No campaign/skirmish policy switch.

use super::*;

type Cell = (u16,u16);
use vera20k_skylyn_core::assignment::Receipt;
use vera20k_skylyn_core::knowledge::mining::{self as model,Activity,Diagnosis,Fleet,Sample,Watch};

#[derive(Debug, Default)]
pub(in crate::sim::strategy::assist) struct Director {
    native_watch: BTreeMap<u64,Watch>,
    pending:BTreeMap<u64,(u64,Goal,Option<Cell>,Option<u64>)>,
    fleet:Fleet,
    last_sample:Option<u64>,
    earned_sample:Option<(u64,i32)>,
    dock_samples:BTreeMap<u64,u64>,
    bay_seen:BTreeMap<u64,u64>,
    bay_income:BTreeSet<u64>,
    bay_customers:BTreeMap<u64,u32>,
    bay_queue_since:BTreeMap<u64,u64>,
    spare_route_at:Option<u64>,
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
    pub(in crate::sim::strategy::assist) fn startup_bay_unserved(&self,bay:u64,now:u64)->bool{
        !self.bay_income.contains(&bay)&&self.bay_seen.get(&bay)
            .is_some_and(|at|now.saturating_sub(*at)>=450)
    }
    /// Read-only current route demand for L0; no second owner of expeditions.
    pub(in crate::sim::strategy::assist) fn route_demands(&self)
        ->impl Iterator<Item=(u64,Cell)>+'_ {
        self.fields.iter().map(|(&actor,&field)|(actor,field))
    }

    pub(in crate::sim::strategy::assist) fn settle(&mut self,now:u64,rows:&[(u64,Goal)],receipt:Receipt){
        for &(actor,goal) in rows{
            let Some(&(tick,request,failed,scan))=self.pending.get(&actor)else{continue;};
            if tick!=now||request!=goal{continue;}
            self.pending.remove(&actor);
            if let Some(w)=self.native_watch.get_mut(&actor){
                if matches!(receipt,Receipt::Queued|Receipt::Standing){w.attempted_at_bay(now,failed,scan);}
                else{w.refused(now);}
            }
            log::info!("auto play: ap045_miner_receipt {}",serde_json::json!({
                "tick":now,"actor":actor,"goal":format!("{goal:?}"),"receipt":format!("{receipt:?}")
            }));
        }
    }
    /// Exact scoped service request only. No other caller gains an Enter
    /// allowance from the general mining duty.
    pub(in crate::sim::strategy::assist) fn pending_service(&self,now:u64,actor:u64,target:u64)->bool{
        self.pending.get(&actor).is_some_and(|(at,goal,_,_)|
            *at==now&&*goal==(Goal::Enter{target}))
    }
    pub(in crate::sim::strategy::assist) fn release_actor(&mut self,id:u64){
        self.native_watch.remove(&id);self.pending.remove(&id);
        self.fields.remove(&id);self.standby.remove(&id);
    }

    pub(in crate::sim::strategy::assist) fn fleet(&self)->Fleet{self.fleet}
    pub(in crate::sim::strategy::assist) fn startup_progress(&self,now:u64)->bool{
        self.native_watch.values().any(|w|w.startup_progress(now))
    }
    pub(in crate::sim::strategy::assist) fn worker_growth(&self)->bool{
        self.fleet.workers==0||self.fleet.more_workers()
            &&self.last_sample.zip(self.spare_route_at).is_some_and(|(now,at)|
                now.saturating_sub(at)<=150)
    }
    pub(in crate::sim::strategy::assist) fn bay_pressure(&self,now:u64)->bool{
        self.fleet.more_bays(self.bay_queue_since.values().any(|&since|
            now.saturating_sub(since)>=180))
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
            || ore_truck(rules,obs,unit)&&(obs.own_miner_service(rules,id).1
                ||obs.own_miner_phase(id)==Some(3)
                ||unit.mission.known()==Some(MissionType::Unload))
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

/// Observe before L1. This is also run in production-only assistance:
/// a human-driven truck is still a source of income, never a command target.
/// Native docking (including tether/radio contact) has absolute priority.
pub(in crate::sim::strategy::assist) fn observe_mining(brain:&mut AssistBrain,
    rules:&RuleSet,obs:&Observation<'_>){
    let now=obs.tick();
    if now%15!=0{return;}
    if brain.mining.last_sample.is_some_and(|at|now<=at||now-at>15){
        brain.mining.bay_queue_since.clear();
        brain.mining.spare_route_at=None;
    }
    let paid=brain.mining.earned_sample.is_some_and(|(at,old)|now.saturating_sub(at)==15
        &&obs.earned().wrapping_sub(old)>0);
    brain.mining.earned_sample=Some((now,obs.earned()));
    if brain.mining.last_sample.is_none_or(|at|now.saturating_sub(at)!=15){
        brain.mining.dock_samples.clear();
        brain.mining.bay_seen.clear();
    }
    brain.mining.last_sample=Some(now);
    brain.mining.bay_seen.retain(|bay,_|obs.own_mining_bay(rules,*bay).is_some());
    brain.mining.bay_income.retain(|bay|obs.own_mining_bay(rules,*bay).is_some());
    for e in brain.census.units.iter().filter(|e|e.traits.refinery){
        if obs.own_mining_bay(rules,e.entity_id).is_some(){
            brain.mining.bay_seen.entry(e.entity_id).or_insert(now);
        }
    }
    let previous_docks=std::mem::take(&mut brain.mining.dock_samples);
    let mut rows=Vec::new();
    let mut customers:BTreeMap<u64,u32>=BTreeMap::new();
    for u in &brain.census.units{
        let id=u.entity_id;
        if !ore_truck(rules,obs,u)||obs.observed_object_cell(id).is_none(){continue;}
        let cargo=obs.miner_cargo_bales(id);
        let phase=obs.own_miner_phase(id);
        let mission=u.mission.known();
        let (bay,tethered)=obs.own_miner_service(rules,id);
        let docking=phase==Some(3)||bay.is_some()&&
            (tethered||matches!(mission,Some(MissionType::Enter|MissionType::Unload)));
        let suspended=!docking&&(tethered||u.in_service()||obs.is_deployed(id)
            ||matches!(mission,Some(MissionType::Unload))
            ||brain.census.factory_handoffs.contains_key(&id)
            ||brain.miner_avoid_until.get(&id).is_some_and(|&until|now<until)
            ||brain.avoid_retreat_until.get(&id).is_some_and(|&until|now<until));
        let returning=phase==Some(2);
        if let Some(b)=bay.filter(|_|docking||returning&&cargo.is_some_and(|n|n>0)){
            *customers.entry(b).or_default()+=1;
        }
        rows.push((*u,cargo,phase,bay,docking,suspended));
    }
    let live:BTreeSet<_>=rows.iter().map(|(u,..)|u.entity_id).collect();
    brain.mining.native_watch.retain(|id,_|live.contains(id));
    brain.mining.pending.retain(|id,(at,_,_,_)|live.contains(id)&&*at>=now);
    brain.mining.fields.retain(|id,_|live.contains(id));
    brain.mining.standby.retain(|id,_|live.contains(id));

    let mut fleet=Fleet::default();
    let mut queues=BTreeSet::new();
    for (u,cargo,phase,bay,docking,suspended) in rows{
        let id=u.entity_id;
        let destination=obs.destination(id);
        let bay_cell=bay.and_then(|b|obs.own_mining_bay(rules,b));
        // A real native staging destination near an occupied compatible
        // bay can witness a local queue even without an object NavCom.
        // It is not recorded as an assigned bay or a docking contact.
        let staging=if bay.is_none()&&phase==Some(2)&&!suspended{
            destination.and_then(|post|customers.keys().filter_map(|&b|{
                let at=obs.own_mining_bay(rules,b)?;
                let compatible=obs.object_type(rules,u.type_id).zip(obs.entity_type(rules,b))
                    .is_some_and(|(truck,berth)|truck.dock.iter().any(|id|
                        id.eq_ignore_ascii_case(&berth.id)));
                (compatible&&cell_distance(at,post)<=6&&cell_distance(at,u.cell)<=6)
                    .then_some((cell_distance(at,post),b))
            }).min().map(|(_,b)|b))
        }else{None};
        let queue_bay=bay.filter(|b|customers.get(b).copied().unwrap_or(0)>=2
            &&bay_cell.is_some_and(|at|cell_distance(at,u.cell)<=6)).or(staging);
        let queued=phase==Some(2)&&cargo.is_some_and(|n|n>0)&&queue_bay.is_some();
        let activity=if docking{Activity::Dock}
            else if suspended{Activity::Suspended}
            else if queued{Activity::Queue}
            else{match phase{
                Some(0)=>Activity::Outbound,Some(1)=>Activity::Collect,
                Some(2)=>Activity::Return,Some(4)=>Activity::Idle,
                _ if u.mission.known()==Some(MissionType::Harvest)=>Activity::Unknown,
                _ if destination.is_some_and(|at|at!=u.cell)
                    ||obs.own_destination_object(id).is_some()=>Activity::Transit,
                _=>Activity::Idle,
            }};
        let target=if phase==Some(2)||docking{destination.or(bay_cell)}
            else if matches!(activity,Activity::Outbound|Activity::Collect){destination.or(Some(u.cell))}
            else{destination.or_else(||obs.own_destination_object(id).and_then(|at|
                obs.observed_object_cell(at)))};
        if queued&&!suspended{if let Some(b)=queue_bay{queues.insert(b);}}
        if matches!(activity,Activity::Outbound|Activity::Collect){
            if let Some(field)=target.filter(|at|brain.ore_known.contains_key(at)){
                brain.mining.fields.insert(id,field);
            }else{brain.mining.fields.remove(&id);}
            brain.mining.standby.remove(&id);
        }else{brain.mining.fields.remove(&id);}
        let sample=Sample{tick:now,cell:u.cell,cargo,activity,target};
        let w=brain.mining.native_watch.entry(id).or_insert_with(||Watch::new(sample));
        let prior=w.diagnosis(w.sample().tick);
        let unload_before=w.totals().1;
        w.observe(sample);
        if docking{
            if let Some(b)=bay{brain.mining.dock_samples.insert(id,b);}
        }
        // A contiguous dock-linked unload and positive gross house income
        // is a witness, not attribution of the house's exact credit change.
        if paid&&w.totals().1>unload_before{
            let previous=previous_docks.get(&id).copied();
            let current=bay.filter(|_|docking);
            let receipt=match (previous,current){
                (Some(a),Some(b)) if a!=b=>None,
                (a,b)=>b.or(a),
            };
            if let Some(b)=receipt.filter(|&b|obs.own_mining_bay(rules,b).is_some()){
                brain.mining.bay_income.insert(b);
                brain.procurement.capital.mining_witness(obs,id,b);
            }
        }
        let diagnosis=w.diagnosis(now);
        if prior!=diagnosis||now%600==0{
            let (collected,unload_candidate,unexplained)=w.totals();
            log::info!("auto play: ap045_miner_state {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"phase":phase,"cargo":cargo,
                "state":format!("{diagnosis:?}"),"bay":bay,"queue_bay":queue_bay,"target":target,
                "collected":collected,"unload_candidate":unload_candidate,"unexplained":unexplained,
                "cell":u.cell,"delivered_recent":w.delivered_recently(now)
            }));
        }
        fleet.add(w,now);
    }
    brain.mining.bay_queue_since.retain(|id,_|queues.contains(id));
    for bay in queues{brain.mining.bay_queue_since.entry(bay).or_insert(now);}
    brain.mining.bay_customers=customers;
    brain.mining.fleet=fleet;
    // A delivered load proves that a route existed. It does not prove
    // room for one more worker. Require a recent separate serviceable seam.
    if !fleet.more_workers()||fleet.workers==0{
        brain.mining.spare_route_at=None;
    }else if now%150==0{
        // Failed searches are also sampled, not run every mining sample.
        let found=spare_route(brain,rules,obs);
        brain.mining.spare_route_at=found.then_some(now);
    }
    if now%600==0&&fleet.workers>0{
        log::info!("auto play: ap045_mining_fleet {}",serde_json::json!({
            "tick":now,"house":obs.house().index(),"workers":fleet.workers,
            "observed":fleet.observed,"unknown":fleet.unknown,"delivery_recent":fleet.delivery_recent,
            "blocked":fleet.blocked,"queued":fleet.queued,"docking":fleet.docking,
            "healthy_receipts":fleet.healthy_receipts,
            "more_workers":brain.mining.worker_growth(),"spare_route":brain.mining.spare_route_at,
            "bay_pressure":brain.mining.bay_pressure(now)
        }));
    }
}

/// Bounded positive witness for incremental capacity. This deliberately
/// does not replace the density survey: an additional truck needs both
/// available stock AND some presently safe, uncrowded serviceable ore.
fn spare_route(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>)->bool{
    // can_reach defaults permissively when the host has no zone grid;
    // that is useful for native recovery, not positive investment evidence.
    if !obs.has_zone_grid()||!obs.has_ground_grid(){return false;}
    let Some(u)=brain.census.units.iter().filter(|u|ore_truck(rules,obs,u))
        .find(|u|brain.mining.native_watch.get(&u.entity_id).is_some_and(|w|
            w.delivered_recently(obs.tick())))else{return false;};
    let Some(ty)=obs.object_type(rules,u.type_id)else{return false;};
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    let guns=super::super::safety::envelopes(rules,obs,u.entity_id,&visible,true);
    let mut bays:Vec<_>=obs.own_entities().filter_map(|e|{
        let at=obs.own_mining_bay(rules,e.entity_id)?;
        let b=obs.object_type(rules,e.type_id)?;
        ty.dock.iter().any(|id|id.eq_ignore_ascii_case(&b.id))
            .then_some((cell_distance(u.cell,at),e.entity_id))
    }).collect();
    bays.sort_unstable();
    let posts:Vec<_>=bays.into_iter().take(8).flat_map(|(_,id)|
        obs.building_perimeter_rows(rules,id).as_slice().to_vec()).filter(|&p|
        super::super::safety::safe_leg(&guns,p,p,false)).collect();
    let mut fields:Vec<_>=brain.expansion_ore.range((u.cell.0.saturating_sub(40),0)..=(u.cell.0.saturating_add(40),u16::MAX)).filter_map(|(&at,&stage)|{
        let d=cell_distance(at,u.cell);
        (d<=40&&obs.is_cell_visible(at.0,at.1)
            &&!brain.mining.fields.values().any(|&f|cell_distance(f,at)<=3)
            &&!brain.mining.raid_at(at)).then_some((d-i32::from(stage.min(15)),at))
    }).collect();
    fields.sort_unstable();
    fields.into_iter().take(48).any(|(_,at)|
        super::super::ore::at(rules,obs,at)
        &&obs.is_ground_walkable(at.0,at.1)
        &&super::super::orders::reachable(rules,obs,u.entity_id,at)
        &&super::super::safety::safe_leg(&guns,u.cell,at,false)
        &&posts.iter().any(|&p|cell_distance(at,p)<=24
            &&(ty.teleporter||obs.can_reach(ty.movement_zone,at,p)
                &&super::super::safety::safe_leg(&guns,at,p,false))))
}

/// Native-first worker recovery. A failed query is deferred, not a new
/// mission. One candidate may be selected only for a diagnosed problem.
fn native_harvesters(brain:&mut AssistBrain,rules:&RuleSet,obs:&Observation<'_>,out:&mut Outbox){
    let now=obs.tick();
    let units:Vec<_>=brain.census.units.iter().copied()
        .filter(|u|ore_truck(rules,obs,u)&&u.controllable()).collect();
    let visible:Vec<_>=obs.visible_enemy_entities().collect();
    for u in units{
        let id=u.entity_id;
        let Some(w)=brain.mining.native_watch.get(&id)else{continue;};
        let diagnosis=w.diagnosis(now);
        let sample=w.sample();
        let due=w.due(now);
        let Some(cargo)=sample.cargo else{continue;};
        let phase=obs.own_miner_phase(id).unwrap_or(255);
        let native=u.mission.known()==Some(MissionType::Harvest);
        let failed=diagnosis.field_stalled().then_some(sample.target).flatten();
        if !due || u.in_service() || obs.is_deployed(id) || out.ordered_this_frame(id)
            || brain.census.factory_handoffs.contains_key(&id)
            || brain.mining.pending.contains_key(&id)
            || matches!(u.mission.known(),Some(MissionType::Enter|MissionType::Unload))
            || obs.own_miner_service(rules,id).1
            || brain.miner_avoid_until.get(&id).is_some_and(|&until|now<until)
            || brain.avoid_retreat_until.get(&id).is_some_and(|&until|now<until)
            || !super::super::mission::owner_ready(brain,obs,id,u.cell){continue;}
        // No current service means no extra mining expedition. Keep the
        // diagnosis, allow L1 recovery to restore the missing foundation.
        if brain.census.refinery_cells.is_empty(){
            if let Some(w)=brain.mining.native_watch.get_mut(&id){w.no_route(now,failed);}
            continue;
        }
        let guns=super::super::safety::envelopes(rules,obs,id,&visible,true);
        // Do not send a recovering truck through live compatible fire.
        // Old raid memory is advisory here, not an arbitrary district ban.
        let safe=|at:Cell|obs.is_ground_walkable(at.0,at.1)
            &&super::super::orders::reachable(rules,obs,id,at)
            &&super::super::safety::safe_leg(&guns,u.cell,at,false);
        let Some(ty)=obs.object_type(rules,u.type_id)else{continue;};
        // Respect this chassis' actual Dock= list. A captured incompatible
        // refinery is not a usable berth. Ordinary field choices are only
        // projections. A loaded, stalled ground truck may explicitly click
        // a current compatible bay through the ordinary native Enter path.
        let mut bays:Vec<_>=obs.own_entities().filter_map(|e|{
            let at=obs.own_mining_bay(rules,e.entity_id)?;
            let bay=obs.object_type(rules,e.type_id)?;
            ty.dock.iter().any(|kind|kind.eq_ignore_ascii_case(&bay.id))
                .then_some((cell_distance(u.cell,at),e.entity_id))
        }).collect();
        bays.sort_unstable();
        let bays:Vec<_>=bays.into_iter().take(16).map(|(_,id)|{
            let posts:Vec<_>=obs.building_perimeter_rows(rules,id).as_slice().iter().copied()
                .filter(|&p|super::super::safety::safe_leg(&guns,p,p,false)).collect();
            (id,posts)
        }).collect();
        let actual_bay=obs.own_miner_service(rules,id).0;
        let projected_bay=|at:Cell|model::choose_bay(bays.iter().filter_map(|(bay,posts)|{
            let distance=posts.iter().filter(|&&post|
                ty.teleporter||obs.can_reach(ty.movement_zone,at,post))
                .filter(|&&post|ty.teleporter||super::super::safety::safe_leg(&guns,at,post,false))
                .map(|&post|if ty.teleporter{0}else{u32::try_from(cell_distance(at,post)).unwrap_or(u32::MAX)})
                .min()?;
            let customers=brain.mining.bay_customers.get(bay).copied().unwrap_or(0)
                .saturating_sub(u32::from(actual_bay==Some(*bay)));
            Some(model::Bay{id:*bay,distance,customers})
        }));
        let return_distance=|at:Cell|projected_bay(at).map(|bay|bay.cost());
        let full=obs.miner_cargo_full(id)==Some(true);
        let service=if cargo>0&&!ty.teleporter&&obs.has_zone_grid()
            &&matches!(diagnosis,Diagnosis::StalledReturn|Diagnosis::StalledTransit|Diagnosis::Idle)&&safe(u.cell){
            projected_bay(u.cell).and_then(|b|obs.own_mining_bay(rules,b.id).map(|at|(b.id,at)))
        }else{None};
        if let Some((bay,at))=service{
            let goal=Goal::Enter{target:bay};
            if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
                TrackedKind::Enter,Some(bay),Some(at),goal){
                brain.mining.pending.insert(id,(now,goal,None,None));
                log::info!("auto play: ap045_miner_recovery {}",serde_json::json!({
                    "tick":now,"house":obs.house().index(),"actor":id,"state":format!("{diagnosis:?}"),
                    "phase":phase,"cargo":cargo,"native":native,"cell":at,"projected_bay":bay,
                    "failed_field":null,"method":"Enter","native_scan":false
                }));
            }else if let Some(w)=brain.mining.native_watch.get_mut(&id){w.refused(now);}
            continue;
        }
        let intended_bay=brain.procurement.capital.worker_destination(id)
            .filter(|&bay|cargo==0&&obs.own_mining_bay(rules,bay).is_some()
                &&brain.mining.startup_bay_unserved(bay,now));
        let intended_at=intended_bay.and_then(|bay|obs.own_mining_bay(rules,bay));
        let mut native_scan=None;
        let scan_bay=projected_bay(u.cell).map(|b|b.id).filter(|&b|
            brain.mining.native_watch.get(&id).is_some_and(|w|w.scan_available_for(b)));
        let target=if cargo==0&&diagnosis==Diagnosis::Idle&&scan_bay.is_some()
            &&intended_bay.is_none_or(|bay|scan_bay==Some(bay))
            &&safe(u.cell)&&return_distance(u.cell).is_some()
            &&!brain.mining.raid_at(u.cell)
            &&brain.mining.native_watch.get(&id).is_some_and(|w|!w.failed_near(now,u.cell)){
            native_scan=scan_bay;
            Some(u.cell)
        }else if cargo>0 && full{
            (safe(u.cell)&&return_distance(u.cell).is_some()).then_some(u.cell)
        }else if matches!(diagnosis,Diagnosis::StalledReturn|Diagnosis::StalledTransit)&&cargo>0{
            // Native Harvest at a field cannot promise to unload a partial
            // hold. Do not send it back out just to claim a new attempt.
            None
        }else{
            use vera20k_skylyn_core::knowledge::actions::{self,MiningField};
            let mut candidates:Vec<_>=brain.ore_known.range((u.cell.0.saturating_sub(40),0)..=(u.cell.0.saturating_add(40),u16::MAX))
                .filter_map(|(&at,&stage)|{
                    let distance=cell_distance(u.cell,at);
                    (distance<=40&&obs.is_cell_visible(at.0,at.1)).then_some((distance,at,stage))
                }).collect();
            // Bound costly route checks; reserve some of the shortlist for
            // richer seams rather than sorting solely on nearest distance.
            candidates.sort_by_key(|&(d,at,stage)|(
                intended_at.is_some_and(|bay|cell_distance(bay,at)>15),
                d.saturating_sub(i32::from(stage.min(15))*2),at));
            let fields:Vec<_>=candidates.into_iter().take(128).filter_map(|(distance,at,stage)|{
                if !super::super::ore::at(rules,obs,at)||!safe(at)
                    ||failed.is_some_and(|bad|cell_distance(bad,at)<=2)
                    ||brain.mining.native_watch.get(&id).is_some_and(|w|w.failed_near(now,at)){
                    return None;
                }
                let returning=return_distance(at)?.saturating_add(
                    if brain.mining.raid_at(at)||!brain.mining.raid_leg(u.cell,at){20}else{0});
                let competitors=brain.mining.fields.iter().filter(|(actor,field)|
                    **actor!=id&&cell_distance(**field,at)<=3).count().min(8) as u32;
                Some(MiningField{cell:at,stage,outbound:distance as u32,returning:Some(returning),competitors})
            }).collect();
            let intended:Vec<_>=if let Some(bay)=intended_bay{
                fields.iter().filter(|q|intended_at.is_some_and(|at|cell_distance(at,q.cell)<=15)
                    &&projected_bay(q.cell).is_some_and(|b|b.id==bay)).copied().collect()
            }else{Vec::new()};
            let chosen=actions::choose_mining(&intended).or_else(||actions::choose_mining(&fields));
            if let Some(q)=fields.iter().find(|q|Some(q.cell)==chosen){
                log::info!("auto play: ap042_mining_choice tick={now} house={} actor={id} field={:?} stage={} outbound={} return={:?} crowd={} options={} score={:?}",
                    obs.house().index(),q.cell,q.stage,q.outbound,q.returning,q.competitors,fields.len(),actions::mining_score(q));
            }
            chosen
        };
        let Some(at)=target else{
            if let Some(w)=brain.mining.native_watch.get_mut(&id){w.no_route(now,failed);}
            log::info!("auto play: ap045_miner_deferred {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"state":format!("{diagnosis:?}"),
                "cargo":cargo,"compatible_bays":bays.len()
            }));
            continue;
        };
        let bay_hint=projected_bay(at).map(|b|b.id);
        // The normal 450-tick intent/cooldown already permits recovery.
        // Do not pre-emptively erase a valid intent before L2 admission.
        if issue_tracked(&mut brain.tracked,brain.trace,out,rules,obs,id,
            TrackedKind::Harvest,None,Some(at),Goal::Harvest{cell:at}){
            brain.mining.pending.insert(id,(now,Goal::Harvest{cell:at},failed,native_scan));
            log::info!("auto play: ap045_miner_recovery {}",serde_json::json!({
                "tick":now,"house":obs.house().index(),"actor":id,"state":format!("{diagnosis:?}"),
                "phase":phase,"cargo":cargo,"native":native,"cell":at,"projected_bay":bay_hint,
                "failed_field":failed,"method":"Harvest","native_scan":native_scan.is_some(),"native_scan_bay":native_scan
            }));
        }else if let Some(w)=brain.mining.native_watch.get_mut(&id){w.refused(now);}
    }
}

pub(in crate::sim::strategy::assist) fn harvesters(brain:&mut AssistBrain,rules:&RuleSet,
    obs:&Observation<'_>,out:&mut Outbox) {
    if obs.tick()%15==0 {native_harvesters(brain,rules,obs,out);}
}

#[cfg(all(test, tests_sim_p_s))]
mod field_feedback_tests {
    use super::*;

    #[test]
    fn ap045_service_is_exact_and_refusal_does_not_blacklist(){
        let mut d=Director::default();
        let s=Sample{tick:0,cell:(3,3),cargo:Some(5),activity:Activity::Idle,target:None};
        d.native_watch.insert(7,Watch::new(s));
        let goal=Goal::Enter{target:22};
        d.pending.insert(7,(150,goal,None,None));
        assert!(d.pending_service(150,7,22));
        assert!(!d.pending_service(149,7,22));
        assert!(!d.pending_service(150,7,23));
        d.settle(150,&[(7,Goal::Enter{target:23})],Receipt::Queued);
        assert!(d.pending_service(150,7,22));
        d.settle(150,&[(7,goal)],Receipt::Refused);
        assert!(!d.pending_service(150,7,22));
        assert!(!d.native_watch[&7].failed_near(150,(3,3)));
    }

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
