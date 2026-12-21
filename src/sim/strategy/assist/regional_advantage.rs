//! AP043 native L0 adapter. Current observed contacts and authored pairwise
//! weapons only. Conditional firing posts are not native paths/admission.
use crate::{rules::{object_type::ObjectCategory,ruleset::RuleSet},
    sim::control::observation::{EnemyEntity,Engage,Observation}};
use vera20k_skylyn_core::{combat_value::Fire,knowledge::region::{self,Actor,Entry,Policy,Quote}};
use super::{AssistBrain,advance::cell_distance,census::Unit,orders,safety,tactics};
use std::{collections::BTreeMap,sync::{Arc,Mutex,OnceLock,atomic::{AtomicU64,Ordering}}};
type Cell=(u16,u16);
const PRESSURE_MEMO_LIMIT:usize=2048;
pub(super) const LIMIT:usize=24;
pub(super) const POLICY:Policy=Policy{horizon:270,useful_permille:250,loss_permille:450,uptime_permille:650};

fn fire(estimate:crate::rules::combat_capability::FireEstimate)->Fire{
    Fire{volley:estimate.volley_milli,per90:estimate.output90_milli,unknown:estimate.uncertain}
}

/// Precompute current rule geometry once per exchange. Regional bounds
/// scale with the observed front, not the number of opponents on the map.
struct Threat{
    contact:EnemyEntity,margin:i32,broad:i32,control:Option<i32>,occupied:Option<i32>,special:bool,
}
pub(super) struct Field{
    threats:Vec<Threat>,contacts:Vec<EnemyEntity>,incomplete:bool,
    // Only the explicitly bound immutable decision frame may memoize.
    // Ordinary standalone callers still get a fresh field and no memo.
    memo:Option<PressureMemo>,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct ViewKey { obs:usize,rules:usize,tick:u64,seat:u32,slice:usize,len:usize }
impl ViewKey{
    fn of(rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity])->Self{
        Self{obs:obs as *const _ as usize,rules:rules as *const _ as usize,
            tick:obs.tick(),seat:obs.house().index(),slice:visible.as_ptr() as usize,len:visible.len()}
    }
    fn same_observation(self,rules:&RuleSet,obs:&Observation<'_>)->bool{
        self.obs==obs as *const _ as usize&&self.rules==rules as *const _ as usize
            &&self.tick==obs.tick()&&self.seat==obs.house().index()
    }
}
struct PressureMemo{
    key:ViewKey, rows:Mutex<BTreeMap<(u64,Cell),Option<Fire>>>,
    hits:AtomicU64,misses:AtomicU64,
}
impl PressureMemo{
    fn new(key:ViewKey)->Self{Self{key,rows:Mutex::new(BTreeMap::new()),hits:AtomicU64::new(0),misses:AtomicU64::new(0)}}
    fn get_or_read(&self,key:(u64,Cell),read:impl FnOnce()->Option<Fire>)->Option<Fire>{
        if let Some(value)=self.rows.lock().unwrap_or_else(|e|e.into_inner()).get(&key).copied(){
            self.hits.fetch_add(1,Ordering::Relaxed);return value;
        }
        self.misses.fetch_add(1,Ordering::Relaxed);
        let value=read();
        let mut rows=self.rows.lock().unwrap_or_else(|e|e.into_inner());
        if rows.len()<PRESSURE_MEMO_LIMIT{rows.insert(key,value);}
        value
    }
}

/// One read-only L0 projection per stable borrowed observation, shared by
/// L1 review, L2 qualification and L3/safety review. A slice identity mismatch
/// (including a subset) falls back to an ordinary uncached read. Keys only
/// compare identity: pointer values are never used for ordering or policy.
#[derive(Default)]
pub(super) struct FrameCache{
    key:Option<ViewKey>,field:OnceLock<Arc<Field>>,
    builds:AtomicU64,reuses:AtomicU64,standalone:AtomicU64,
    pressure_hits:u64,pressure_misses:u64,
}
impl FrameCache{
    pub(super) fn begin(&mut self,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity]){
        self.end();self.key=Some(ViewKey::of(rules,obs,visible));
    }
    pub(super) fn get(&self,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity])->Arc<Field>{
        let key=ViewKey::of(rules,obs,visible);
        if self.key!=Some(key){
            self.standalone.fetch_add(1,Ordering::Relaxed);return Arc::new(Field::read(rules,obs,visible));
        }
        if let Some(field)=self.field.get(){
            self.reuses.fetch_add(1,Ordering::Relaxed);return Arc::clone(field);
        }
        Arc::clone(self.field.get_or_init(||{
            self.builds.fetch_add(1,Ordering::Relaxed);
            let mut field=Field::read(rules,obs,visible);
            // A tiny/empty threat set is cheaper to scan than to memoize.
            if field.threats.len()>=2{field.memo=Some(PressureMemo::new(key));}
            Arc::new(field)
        }))
    }
    pub(super) fn end(&mut self){
        if let Some(field)=self.field.take(){
            if let Some(m)=&field.memo{
                self.pressure_hits=self.pressure_hits.saturating_add(m.hits.load(Ordering::Relaxed));
                self.pressure_misses=self.pressure_misses.saturating_add(m.misses.load(Ordering::Relaxed));
            }
        }
        self.key=None;
    }
    pub(super) fn report(&mut self,obs:&Observation<'_>){
        if obs.tick()%600!=0{return;}
        let builds=self.builds.swap(0,Ordering::Relaxed);
        let reuses=self.reuses.swap(0,Ordering::Relaxed);
        let standalone=self.standalone.swap(0,Ordering::Relaxed);
        let hits=std::mem::take(&mut self.pressure_hits);
        let misses=std::mem::take(&mut self.pressure_misses);
        log::info!("auto play: ap106_field_cache {}",serde_json::json!({
            "tick":obs.tick(),"house":obs.house().index(),"field_builds":builds,
            "field_reuses":reuses,"standalone_reads":standalone,
            "pressure_hits":hits,"pressure_misses":misses,
            "pressure_memo_limit":PRESSURE_MEMO_LIMIT
        }));
    }
}
impl Field{
    pub(super) fn read(rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity])->Self{
        let incomplete=visible.len()>4096;
        let mut out=Self{threats:Vec::new(),contacts:if incomplete{Vec::new()}else{visible.to_vec()},incomplete,memo:None};
        let mut seen=std::collections::BTreeSet::new();
        for &e in visible.iter().take(4096){
            if !seen.insert(e.entity_id)||!obs.visible_enemy_contains(e.entity_id)||!obs.is_hostile(e.entity_id){continue;}
            let Some(ty)=obs.object_type(rules,e.type_id)else{out.incomplete=true;continue;};
            let occupied=obs.observed_occupied_reach(rules,e.entity_id);
            if ty.category==ObjectCategory::Building&&!obs.visible_enemy_building_operational(rules,e.entity_id)
                &&occupied.is_none(){continue;}
            let (reach,control)=obs.observed_weapon_ranges(rules,e.entity_id);
            let special=ty.open_topped||ty.bunker||ty.can_occupy_fire||ty.spawns.is_some()
                ||ty.c4||ty.explodes||ty.naval;
            let broad=reach.max(control.unwrap_or(0)).max(occupied.unwrap_or(0)).max(if special{12}else{0});
            if broad==0{continue;}
            let margin=if ty.category==ObjectCategory::Building{1}else{3};
            out.threats.push(Threat{contact:e,margin,broad,control,occupied,special});
        }
        out
    }
    pub(super) fn pressure(&self,rules:&RuleSet,obs:&Observation<'_>,actor:u64,at:Cell)->Option<Fire>{
        if let Some(m)=self.memo.as_ref().filter(|m|m.key.same_observation(rules,obs)){
            return m.get_or_read((actor,at),||self.pressure_uncached(rules,obs,actor,at));
        }
        self.pressure_uncached(rules,obs,actor,at)
    }
    fn pressure_uncached(&self,rules:&RuleSet,obs:&Observation<'_>,actor:u64,at:Cell)->Option<Fire>{
        if !obs.is_cell_visible(at.0,at.1)||!obs.owns_object(actor){return None;}
        let mut total=Fire{unknown:self.incomplete,..Fire::default()};
        let mut local=0;
        for t in &self.threats{
            let e=t.contact;let d=cell_distance(at,e.cell);
            if d>t.broad.saturating_add(t.margin){continue;}
            local+=1;
            if local>128{total.unknown=true;break;}
            if t.occupied.is_some_and(|r|d<=r.saturating_add(1)){total.unknown=true;}
            let model=obs.fire_estimate(rules,e.entity_id,actor);
            let mut one=Fire::default();
            if model.output90_milli>0&&d<=model.range_cells.saturating_add(t.margin){
                one=fire(model);
            }else if model.output90_milli>0&&d<=model.direct_reach_cells.saturating_add(t.margin){
                one.unknown=true;
            }
            if model.uncertain&&(d<=model.special_reach_cells.saturating_add(t.margin)
                ||t.special&&d<=t.broad.saturating_add(t.margin)){one.unknown=true;}
            if t.control.is_some_and(|r|d<=r.saturating_add(t.margin))&&!tactics::psychic_immune(rules,obs,actor){
                one.unknown=true;
            }
            total=total.plus(one);
        }
        Some(total)
    }
    pub(super) fn prospective_pressure(&self,rules:&RuleSet,obs:&Observation<'_>,
        ty:&crate::rules::object_type::ObjectType,at:Cell)->Option<Fire>{
        if self.incomplete{return None;}
        if !obs.is_cell_visible(at.0,at.1){return None;}
        let contacts:Vec<_>=self.threats.iter().filter(|t|
            cell_distance(t.contact.cell,at)<=t.broad.saturating_add(t.margin))
            .map(|t|t.contact).take(129).collect();
        if contacts.len()>128{return None;}
        let mut p=super::combat_value::exposure(rules,obs,ty,at,&contacts);
        // Unmodeled occupied weapons, specialist/psychic effects are not zero.
        if self.threats.iter().any(|t|{
            let d=cell_distance(t.contact.cell,at);
            t.occupied.is_some_and(|r|d<=r.saturating_add(1))
                ||t.control.is_some_and(|r|d<=r.saturating_add(t.margin))
        }){p.unknown=true;}
        (!p.unknown).then_some(p)
    }
}

pub(super) fn usable(brain:&AssistBrain,obs:&Observation<'_>,u:&Unit)->bool{
    u.controllable()&&!obs.owned_by_hand(u.entity_id)&&u.health_permille>=550&&!u.in_service()
        &&!brain.tasking.rotating(u.entity_id)
        &&!brain.census.factory_handoffs.contains_key(&u.entity_id)&&!obs.out_of_ammo(u.entity_id)
}

/// Alternate cells around the first firing position, bounded to the actual
/// selected weapon's Euclidean firing annulus. Geometry is not admission.
/// Keep the original straight witness when it works; never invent a route
/// across an unseen/blocked cell or treat a hypothetical post as ready fire.
fn alternate_posts(from:Cell,target:Cell,range:i32,minimum:i32)->Vec<Cell>{
    if range<=0||minimum>range{return Vec::new();}
    let center=safety::approach_post(from,target,range.saturating_add(255)/256);
    let squared=|a:Cell,b:Cell|{
        let dx=(i64::from(a.0)-i64::from(b.0))*256;
        let dy=(i64::from(a.1)-i64::from(b.1))*256;
        dx*dx+dy*dy
    };
    let outer=i64::from(range).pow(2);
    let inner=i64::from(minimum.max(0)).pow(2);
    let mut cells:Vec<_>=[(1i32,0i32),(-1,0),(0,1),(0,-1),(2,2),(-2,2),(2,-2),(-2,-2)]
        .into_iter().filter_map(|(dx,dy)|Some((
            u16::try_from(i32::from(center.0)+dx).ok()?,
            u16::try_from(i32::from(center.1)+dy).ok()?)))
        .filter(|&at|at!=from&&at!=target&&squared(at,target)<=outer&&squared(at,target)>=inner).collect();
    cells.sort_by_key(|&at|(cell_distance(from,at),squared(at,target),at));
    cells.dedup();cells
}
fn alternate_entry(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,target:EnemyEntity,
    gun:crate::rules::combat_capability::DirectFire,field:&Field)->Option<Entry>{
    if field.incomplete||obs.is_deployed(u.entity_id)||!obs.has_zone_grid(){return None;}
    let cells=alternate_posts(u.cell,target.cell,gun.range_leptons,gun.minimum_range_leptons);
    if cells.is_empty(){return None;}
    // Compute actor-specific hazard envelopes only on a failed straight
    // quote. Each alternative must pass the existing safe-leg rules.
    let guns=safety::envelopes(rules,obs,u.entity_id,&field.contacts,true);
    cells.into_iter().filter(|&at|obs.is_cell_visible(at.0,at.1)&&obs.is_ground_walkable(at.0,at.1)
        &&orders::reachable(rules,obs,u.entity_id,at)&&safety::safe_leg(&guns,u.cell,at,false))
        .find_map(|post|{
            let pressure=field.pressure(rules,obs,u.entity_id,post).filter(|p|!p.unknown)?;
            let distance=cell_distance(u.cell,post).max(0) as u32;
            Some(Entry{pressure,approach:u64::from(distance).saturating_mul(8).clamp(15,60),distance})
        })
}

pub(super) fn actor_rows(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,target:EnemyEntity,
    units:&[Unit],field:&Field,allowed:impl Fn(&Unit)->bool)->Vec<Actor>{
    let mut roster:Vec<_>=units.iter().filter(|u|usable(brain,obs,u)).collect();
    roster.sort_by_key(|u|(cell_distance(u.cell,target.cell),u.entity_id));
    let mut rows=Vec::new();
    for u in roster.into_iter().take(LIMIT){
        let id=u.entity_id;
        let current=field.pressure(rules,obs,id,u.cell);
        let health=obs.health(id).unwrap_or(0).max(0) as u64*1000;
        let cost=obs.object_type(rules,u.type_id).map_or(0,|t|obs.cost_of(rules,t).max(0) as u64);
        let ready=obs.engage(rules,id,target.entity_id)==Engage::Ready;
        let can=obs.can_contribute_attack(rules,id,target.entity_id);
        let model=if can{obs.fire_estimate(rules,id,target.entity_id)}else{Default::default()};
        let selected=if can{obs.selected_direct_fire(rules,id,target.entity_id)}else{None};
        let outgoing=if let Some(f)=selected{Fire{volley:f.volley_milli,per90:f.output90_milli,unknown:false}}
            else if model.uncertain{Fire{unknown:true,..Fire::default()}}else{fire(model)};
        let reach=selected.map_or_else(||tactics::actual_threat_reach(rules,obs,id,target.entity_id),|f|f.range_cells()).max(1);
        let post=if ready{u.cell}else{safety::approach_post(u.cell,target.cell,reach)};
        let distance=cell_distance(u.cell,post).max(0) as u32;
        let entry=if can&&allowed(u){
            let straight=if ready||obs.is_ground_walkable(post.0,post.1)&&orders::reachable(rules,obs,id,post){
                (if ready{current}else{field.pressure(rules,obs,id,post)}).map(|pressure|
                    Entry{pressure,approach:if ready{0}else{u64::from(distance).saturating_mul(8).clamp(15,60)},distance})
            }else{None};
            if !ready&&straight.is_none_or(|e|e.pressure.unknown)&&current.is_some_and(|p|!p.unknown){
                selected.and_then(|gun|alternate_entry(rules,obs,u,target,gun,field)).or(straight)
            }else{straight}
        }else{None};
        rows.push(Actor{id,health,replacement:cost,ready,outgoing,entry,current});
    }
    rows
}

pub(super) fn quote(brain:&AssistBrain,rules:&RuleSet,obs:&Observation<'_>,target:EnemyEntity,
    units:&[Unit],field:&Field,allowed:impl Fn(&Unit)->bool)->Quote{
    let rows=actor_rows(brain,rules,obs,target,units,field,allowed);
    let hp=obs.health(target.entity_id).unwrap_or(0).max(0) as u64*1000;
    let recovery=brain.tasking.observed_recovery(target.entity_id,obs.tick());
    region::assess(&rows,hp,recovery,POLICY)
}

/// A short, visible approach step around a known blocked or unquoted route.
/// No full native Attack and no blind direct Move through fog.
pub(super) fn staging_post(rules:&RuleSet,obs:&Observation<'_>,u:&Unit,target:EnemyEntity,
    visible:&[EnemyEntity],excluded:Option<Cell>)->Option<Cell>{
    let from=u.cell;let base=cell_distance(from,target.cell);
    if base<=2||obs.is_deployed(u.entity_id)||!obs.has_zone_grid(){return None;}
    let ty=obs.object_type(rules,u.type_id)?;
    let target_ty=obs.object_type(rules,target.type_id)?;
    let connected=if target_ty.category==ObjectCategory::Building{
        orders::building_perimeter_reachable(rules,obs,ty.movement_zone,from,target.entity_id)
    }else{obs.can_reach(ty.movement_zone,from,target.cell)};
    if !connected{return None;}
    let offsets=[(0,0),(2,0),(-2,0),(0,2),(0,-2),(3,3),(-3,3),(-3,-3),(3,-3)];
    [4i32,7,10].into_iter().flat_map(|d|{
        let center=safety::approach_post(from,target.cell,base.saturating_sub(d).max(1));
        offsets.into_iter().filter_map(move |(dx,dy)|Some((
            u16::try_from(i32::from(center.0)+dx).ok()?,u16::try_from(i32::from(center.1)+dy).ok()?)))
    }).filter(|&at|Some(at)!=excluded&&at!=from&&cell_distance(at,target.cell)<base
        &&obs.is_cell_visible(at.0,at.1)&&obs.is_ground_walkable(at.0,at.1)
        &&orders::reachable(rules,obs,u.entity_id,at)&&safety::safe_attack_leg(rules,obs,u,at,visible))
        .min_by_key(|&at|(cell_distance(at,target.cell),cell_distance(from,at),at))
}

/// For deployable/occupying infantry, a verified ordinary mobile primary
/// is useful independently of any unknown deployed or garrison effect.
/// Never infer the secondary weapon, a future deployment, or passengers.
pub(super) fn mobile_primary(rules:&RuleSet,obs:&Observation<'_>,ty:&crate::rules::object_type::ObjectType,
    target:EnemyEntity)->Option<Fire>{
    use crate::rules::combat_capability::WeaponMatch;
    if ty.category!=ObjectCategory::Infantry||!(ty.deploy_fire||ty.can_occupy_fire)
        ||ty.gunner||ty.open_topped||ty.bunker||ty.spawns.is_some()||ty.c4||ty.explodes||ty.naval{return None;}
    let victim=obs.object_type(rules,target.type_id)?;
    if victim.underwater{return None;}
    let air=victim.category==ObjectCategory::Aircraft||victim.balloon_hover
        ||victim.jumpjet&&!obs.is_deployed(target.entity_id);
    let w=rules.weapon(ty.weapon_at(0)?)?;
    match obs.cached_weapon_match(rules,w,victim,air){
        WeaponMatch::Direct(f) if f.output90_milli>0=>Some(Fire{volley:f.volley_milli,per90:f.output90_milli,unknown:false}),
        _=>None,
    }
}

/// A hypothetical compatible product in up to two best known firing-post
/// scenarios. The producer and post are current visible native observations.
/// Projected actors are not physical stock, and their IDs never escape L0.
pub(super) fn prospective_rows(rules:&RuleSet,obs:&Observation<'_>,ty:&crate::rules::object_type::ObjectType,
    from:Cell,target:EnemyEntity,fire:Fire,field:&Field)->Vec<Actor>{
    use crate::rules::combat_capability::WeaponMatch;
    if field.incomplete||fire.unknown||fire.per90==0||ty.gunner||ty.open_topped
        ||ty.spawns.is_some()||ty.naval||ty.c4||ty.explodes{return Vec::new();}
    let Some(victim)=obs.object_type(rules,target.type_id)else{return Vec::new();};
    let air=victim.category==ObjectCategory::Aircraft||victim.balloon_hover
        ||victim.jumpjet&&!obs.is_deployed(target.entity_id);
    let slots=if ty.deploy_fire||ty.can_occupy_fire{1}else{ty.weapon_record_count()};
    let Some((reach,minimum))=(0..slots).filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .filter_map(|w|match obs.cached_weapon_match(rules,w,victim,air){
            WeaponMatch::Direct(f) if f.output90_milli==fire.per90&&f.volley_milli==fire.volley=>
                Some((f.range_cells().max(1),f.minimum_range_leptons.max(0).saturating_add(255)/256)),
            _=>None}).min_by_key(|&(reach,minimum)|(reach,std::cmp::Reverse(minimum)))else{return Vec::new();};
    let center=safety::approach_post(from,target.cell,reach);
    let pressure=|at:Cell|field.prospective_pressure(rules,obs,ty,at);
    let Some(current)=pressure(from)else{return Vec::new();};
    let offsets=[(0,0),(1,0),(-1,0),(0,1),(0,-1),(2,2),(-2,2),(2,-2),(-2,-2)];
    let mut rows:Vec<_>=offsets.into_iter().filter_map(|(dx,dy)|{
        let post=(u16::try_from(i32::from(center.0)+dx).ok()?,u16::try_from(i32::from(center.1)+dy).ok()?);
        if !obs.is_ground_walkable(post.0,post.1)||cell_distance(post,target.cell)>reach
            ||cell_distance(post,target.cell)<minimum||!obs.has_zone_grid()||!obs.can_reach(ty.movement_zone,from,post){return None;}
        let p=pressure(post)?;
        let distance=cell_distance(from,post).max(0) as u32;
        Some(Actor{id:0,health:ty.strength.max(0) as u64*1000,
            replacement:obs.cost_of(rules,ty).max(0) as u64,ready:false,outgoing:fire,
            entry:Some(Entry{pressure:p,approach:u64::from(distance).saturating_mul(8).clamp(15,60),distance}),
            current:Some(current)})
    }).collect();
    rows.sort_by_key(|a|a.entry.map(|e|(e.pressure.per90,e.pressure.volley,e.distance)));
    rows.truncate(2);rows
}

#[cfg(all(test, tests_sim_p_s))]
mod ap105_tests{
    use super::*;
    #[test]
    fn alternate_firing_posts_do_not_cross_minimum_range_or_maximum_range(){
        let target=(10,10);let from=(2,10);
        let posts=alternate_posts(from,target,5*256,2*256);
        assert!(!posts.is_empty());
        for (x,y) in posts{
            let dx=i32::from(x)-10;let dy=i32::from(y)-10;
            let d=dx*dx+dy*dy;
            assert!((4..=25).contains(&d));
            assert_ne!((x,y),target);assert_ne!((x,y),from);
        }
        assert!(alternate_posts(from,target,0,0).is_empty());
        assert!(alternate_posts(from,target,256,512).is_empty());
    }
    #[test]
    fn alternate_firing_posts_at_map_edge_remain_valid_and_stably_ranked(){
        let a=alternate_posts((0,8),(0,0),4*256,0);
        assert!(!a.is_empty());
        assert_eq!(a,alternate_posts((0,8),(0,0),4*256,0));
        assert!(a.iter().all(|&(x,y)|x<=4&&y<=4));
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod ap106_tests{
    use super::*;
    #[test]
    fn memo_keeps_unknown_and_known_separate_per_actor_and_cell(){
        let key=ViewKey{obs:1,rules:1,tick:7,seat:2,slice:1,len:3};
        let m=PressureMemo::new(key);
        let fire=Fire{per90:800,..Fire::default()};
        assert_eq!(m.get_or_read((3,(4,5)),||Some(fire)).map(|f|f.per90),Some(800));
        assert_eq!(m.get_or_read((3,(4,5)),||panic!("duplicate pressure read")).map(|f|f.per90),Some(800));
        assert!(m.get_or_read((4,(4,5)),||None).is_none());
        assert!(m.get_or_read((4,(4,5)),||panic!("unknown must also be memoized")).is_none());
        assert!(m.get_or_read((3,(4,6)),||Some(Fire{unknown:true,..Fire::default()})).unwrap().unknown);
        assert_eq!(m.hits.load(Ordering::Relaxed),2);
        assert_eq!(m.misses.load(Ordering::Relaxed),3);
        for id in 100..100+PRESSURE_MEMO_LIMIT as u64+10{m.get_or_read((id,(0,0)),||None);}
        assert_eq!(m.rows.lock().unwrap().len(),PRESSURE_MEMO_LIMIT);
    }
    #[test]
    fn projection_identity_checks_tick_seat_and_exact_slice(){
        let a=ViewKey{obs:1,rules:1,tick:7,seat:2,slice:10,len:3};
        assert_ne!(a,ViewKey{tick:8,..a});assert_ne!(a,ViewKey{seat:3,..a});
        assert_ne!(a,ViewKey{slice:11,..a});assert_ne!(a,ViewKey{len:2,..a});
        assert_ne!(a,ViewKey{obs:2,..a});assert_ne!(a,ViewKey{rules:2,..a});
    }
}
