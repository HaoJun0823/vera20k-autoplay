//! AP103 L1 evidence memory. No native enemy income, wallet, queue, orders,
//! or fog-state reads. The numbers below are conditional on observed assets
//! remaining operational, not lower bounds on an opponent's actual resources.
use std::collections::{BTreeMap,BTreeSet};
use crate::rules::{object_type::{FactoryType,ObjectCategory,ObjectType},prerequisite::Prerequisite,ruleset::RuleSet};
use crate::sim::control::observation::{EnemyEntity,Observation};

const SAMPLE_TICKS:u64=15;
const MAX_CONTACTS:usize=512;
const MAX_AIR_PLANS:usize=32;
const MAX_RULE_OBJECTS:usize=1024;
const STRUCTURE_TTL:u64=1800;
const MOBILE_TTL:u64=450;
const AIR_TTL:u64=900;
const HORIZON:u64=2700;
const MIN_CYCLE:u64=600;
const MAX_CYCLE:u64=1800;

type Cell=(u16,u16);

#[derive(Clone,Copy,Debug,Default)]
struct Profile{
    building:bool, refinery:bool, miner:bool, cargo:u64,
    // yard, infantry, vehicle, aircraft, naval. Counts of physical structures,
    // not independent queues or actual output.
    factory:Option<usize>, building_index:Option<i32>, periodic:u64, interval:u64,
    air:u32, ground:bool, cost:u64,
}
#[derive(Clone,Copy,Debug)]
struct Track{
    house:u32, kind:u32, cell:Cell, seen:u64, profile:Profile,
    approaching:u8, motion:i8, eta:Option<u64>, ground_ready_until:Option<u64>,
    displacement:(i32,i32), sample_dt:u64,
}
impl Track{
    fn ttl(self)->u64{
        if self.profile.building{STRUCTURE_TTL}else if self.profile.air>0{AIR_TTL}else{MOBILE_TTL}
    }
    fn fresh(self,now:u64)->bool{now.saturating_sub(self.seen)<=self.ttl()}
}
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub(super) struct Signal{
    pub air:u32, pub ground:u32, pub air_prior:bool, pub ground_prior:bool,
    pub air_target:Option<u64>,
}
impl Signal{
    // The speculative structure-only priors are not allowed to consume
    // recovery capital. Direct observed air capability is stronger evidence.
    pub(super) fn quotas(self,stable:bool)->(u32,u32){
        (self.air.max(u32::from(stable&&self.air_prior)).min(4),
         if stable{self.ground.max(u32::from(self.ground_prior)).min(2)}else{0})
    }
}
#[derive(Debug,Default)]
struct Economy{
    current:u32, remembered:u32, factories:[u32;5], fresh_factories:[u32;5],
    refineries:u32, miners:u32, miners_with_capacity:u32, oil:u32,
    recent_factories:[u32;5], recent_buildings:BTreeSet<i32>,
    fresh_refineries:u32, fresh_miners:u32, fresh_oil:u32,
    combat_cost_min:Option<u64>, combat_cost_max:Option<u64>,
    cargo:u64, periodic:u64, periodic_sources:u32,
}
impl Economy{
    fn mining(&self,ore:Option<(u64,u64)>)->Option<(u64,u64)>{
        let (low,high)=ore?;
        if self.refineries==0||self.miners==0||self.miners!=self.miners_with_capacity{return None;}
        Some((self.cargo.saturating_mul(low).saturating_mul(HORIZON)/MAX_CYCLE,
              self.cargo.saturating_mul(high).saturating_mul(HORIZON)/MIN_CYCLE))
    }
    fn modeled_receipts(&self,ore:Option<(u64,u64)>)->Option<(u64,u64)>{
        let mining=self.mining(ore);
        if mining.is_none()&&self.periodic_sources==0{return None;}
        let (lo,hi)=mining.unwrap_or((0,0));
        Some((lo.saturating_add(self.periodic),hi.saturating_add(self.periodic)))
    }
    fn funding_equivalents(&self,ore:Option<(u64,u64)>)->Option<(u64,u64)>{
        let (lo,hi)=self.modeled_receipts(ore)?;
        Some((lo/self.combat_cost_max?,hi/self.combat_cost_min?))
    }
    fn supported(&self,ore:Option<(u64,u64)>)->bool{
        self.periodic>0||self.mining(ore).is_some_and(|(low,_)|low>0)
    }
}
fn ground_attack(rules:&RuleSet,ty:&ObjectType)->bool{
    !ty.resource_gatherer&&(0..if ty.gunner{1}else{ty.weapon_record_count()})
        .filter_map(|slot|rules.weapon(ty.weapon_at(slot)?))
        .any(|w|super::composition::weapon_output(rules,w,false,&["none","light","heavy","wood","steel","concrete"])>0)
}
fn airborne(ty:&ObjectType)->bool{
    ty.category!=ObjectCategory::Building&&(ty.category==ObjectCategory::Aircraft||ty.balloon_hover||ty.jumpjet)
}
fn heavy(ty:&ObjectType)->bool{ty.strength>=1000||ty.cost>=1500}

// Stock rules only: a positive match to *public* ordinary prerequisites
// means a possible product, not permission, actual buildability or knowledge
// of the rival's country, power, tech modifiers, queue or future decision.
// Skip the more complex Ares requirement system rather than guessing.
#[derive(Debug)]
struct AirPlan{type_name:String,producer:usize,cost:u64,clauses:Vec<Vec<i32>>}
fn possible_air_plans(rules:&RuleSet)->Vec<AirPlan>{
    if rules.ares_form(){return Vec::new();}
    rules.all_objects().take(MAX_RULE_OBJECTS).filter(|t|airborne(t)&&heavy(t)&&t.tech_level>=0&&t.cost>0
        &&!t.spawned&&!t.prerequisite.is_empty()&&ground_attack(rules,t))
        .filter_map(|t|{
            let producer=match t.category{ObjectCategory::Infantry=>1,ObjectCategory::Vehicle=>2,
                ObjectCategory::Aircraft=>3,_=>return None};
            let clauses=t.prerequisite.iter().map(|p|{
                let mut members=match *p{
                    Prerequisite::Building(i) if i>=0=>vec![i],
                    Prerequisite::Group(g)=>rules.prerequisite_list(g).iter().filter_map(|p|match *p{
                        Prerequisite::Building(i) if i>=0=>Some(i),_=>None}).collect(),
                    _=>Vec::new(),
                };
                members.sort_unstable();members.dedup();
                (!members.is_empty()).then_some(members)
            }).collect::<Option<Vec<_>>>()?;
            Some(AirPlan{type_name:t.id.clone(),producer,cost:t.cost as u64,clauses})
        }).take(MAX_AIR_PLANS).collect()
}
impl AirPlan{
    fn supported(&self,r:&Economy,ore:Option<(u64,u64)>)->bool{
        r.recent_factories[self.producer]>0
            &&self.clauses.iter().all(|c|c.iter().any(|i|r.recent_buildings.contains(i)))
            &&r.modeled_receipts(ore).is_some_and(|(_,hi)|hi>=self.cost)
    }
}
fn motion(old:Track,now:u64,cell:Cell,anchor:Option<Cell>)->(u8,i8,Option<u64>){
    let Some(at)=anchor else{return (0,0,None);};
    let dt=now.saturating_sub(old.seen);
    if dt==0||dt>90{return (0,0,None);}
    let before=super::advance::cell_distance(old.cell,at);
    let after=super::advance::cell_distance(cell,at);
    let progress=before-after;
    if progress==0{return (0,0,None);}
    if progress<0{return (0,-1,None);}
    // A conditional linear ETA if the observed direction continues; no
    // extrapolated cell is ever treated as a native target or destination.
    let eta=(after.max(0) as u64).saturating_mul(dt)/(progress as u64);
    (old.approaching.saturating_add(1),1,Some(eta))
}

#[derive(Debug,Default)]
pub(super) struct State{
    tracks:BTreeMap<u64,Track>, last:Option<u64>, signal:Signal,
    seat:Option<u32>, anchor:Option<Cell>, air_plans:Option<Vec<AirPlan>>,
}
impl State{
    pub(super) fn sample(&mut self,rules:&RuleSet,obs:&Observation<'_>,visible:&[EnemyEntity],
        anchor:Option<Cell>,enabled:bool)->(Signal,bool){
        let now=obs.tick();let seat=obs.house().index();
        if !enabled{
            let changed=self.signal!=Signal::default();
            *self=Self::default();return (self.signal,changed);
        }
        if self.seat!=Some(seat)||self.last.is_some_and(|t|now<t){
            *self=Self::default();self.seat=Some(seat);
        }
        if self.last.is_some_and(|t|now.saturating_sub(t)<SAMPLE_TICKS){return (self.signal,false);}
        self.last=Some(now);
        if self.anchor!=anchor{for t in self.tracks.values_mut(){t.ground_ready_until=None;t.approaching=0;}}
        let complete=visible.len()<=MAX_CONTACTS;
        let seen:BTreeSet<_>=visible.iter().take(MAX_CONTACTS).map(|e|e.entity_id).collect();
        self.tracks.retain(|&id,t|t.fresh(now)&&!obs.owns_object(id)
            &&(!complete||seen.contains(&id)||!t.profile.building||!obs.is_cell_visible(t.cell.0,t.cell.1)));
        // Sort once: worst-case eviction work is bounded by O(N log N),
        // rather than scanning the whole memory for every new contact.
        let mut eviction=if self.tracks.len().saturating_add(visible.len().min(MAX_CONTACTS))>MAX_CONTACTS{
            self.tracks.iter().map(|(&id,t)|(t.seen,t.profile.air>0,id)).collect::<Vec<_>>()
        }else{Vec::new()};
        eviction.sort_unstable();
        let mut eviction=eviction.into_iter().map(|(_,_,id)|id);
        for e in visible.iter().take(MAX_CONTACTS){
            let Some(house)=obs.visible_enemy_house(e.entity_id).map(|h|h.index()) else {
                self.tracks.remove(&e.entity_id);continue;
            };
            let Some(ty)=obs.object_type(rules,e.type_id)else{continue;};
            let building=ty.category==ObjectCategory::Building;
            let airborne=airborne(ty);
            let kind=e.type_id.index();
            let old=self.tracks.get(&e.entity_id).copied().filter(|t|t.kind==kind&&t.house==house);
            // Stable rule profile is reused; no weapon analysis per contact
            // per sample. No inference from enemy's unobserved tech tree.
            let profile=old.map(|t|t.profile).unwrap_or_else(||{
                let ground=!building&&ground_attack(rules,ty);
                let air=if airborne&&ground{if heavy(ty){3}else{1}}else{0};
                let factory=if building{match ty.factory_type(){
                    Some(FactoryType::BuildingType)=>Some(0),Some(FactoryType::InfantryType)=>Some(1),
                    Some(FactoryType::UnitType) if ty.naval=>Some(4),Some(FactoryType::UnitType)=>Some(2),
                    Some(FactoryType::AircraftType)=>Some(3),_=>None,
                }}else{None};
                // Same variant-specific periodic interval as native capture
                // knowledge; zero/degenerate intervals remain unknown.
                let delay=ty.produce_cash_delay;
                let interval=if rules.ares_form(){
                    if delay>0&&delay<i32::MAX{delay as u64}else{0}
                }else if delay>1{(delay-1) as u64}else{0};
                Profile{building,refinery:building&&ty.refinery,miner:!building&&ty.resource_gatherer,
                    cargo:ty.storage.max(0) as u64,factory,
                    building_index:if building{rules.building_type_index(&ty.id)}else{None},
                    periodic:if building{ty.produce_cash_amount.max(0) as u64}else{0},
                    interval,air,ground:ground&&!airborne&&!ty.naval,cost:ty.cost.max(0) as u64}
            });
            // Unarmed civilians and unrelated objects are not tracked.
            if !(profile.building||profile.miner||profile.air>0||profile.ground){
                self.tracks.remove(&e.entity_id);continue;
            }
            let (approaching,direction,eta)=if self.anchor==anchor&&!profile.building{
                old.map_or((0,0,None),|t|motion(t,now,e.cell,anchor))
            }else{(0,0,None)};
            if !self.tracks.contains_key(&e.entity_id)&&self.tracks.len()>=MAX_CONTACTS{
                // Evict oldest evidence, preferring non-air contacts on ties;
                // never grow memory or evict a current sample repeatedly.
                let victim=eviction.find(|id|!seen.contains(id)
                    &&self.tracks.get(id).is_some_and(|t|t.seen<now));
                if let Some(id)=victim{self.tracks.remove(&id);}else{continue;}
            }
            let ground_ready_until=if profile.ground&&approaching>=2&&eta.is_some_and(|n|n<=600)
                &&anchor.is_some_and(|at|super::advance::cell_distance(at,e.cell)<=40){
                Some(now.saturating_add(90))
            }else if direction>=0&&self.anchor==anchor{
                old.and_then(|t|t.ground_ready_until).filter(|&until|now<until)
            }else{None};
            let (displacement,sample_dt)=old.filter(|t|now>t.seen&&now-t.seen<=90)
                .map_or(((0,0),0),|t|((i32::from(e.cell.0)-i32::from(t.cell.0),
                    i32::from(e.cell.1)-i32::from(t.cell.1)),now-t.seen));
            self.tracks.insert(e.entity_id,Track{house,kind,cell:e.cell,seen:now,profile,approaching,motion:direction,eta,ground_ready_until,
                displacement,sample_dt});
        }
        self.anchor=anchor;
        let mut economies:BTreeMap<u32,Economy>=BTreeMap::new();
        let mut next=Signal::default();
        let mut target_rank=None;
        let mut movements=Vec::new();
        for (&id,t) in &self.tracks{
            let p=t.profile;let current=t.seen==now;
            let r=economies.entry(t.house).or_default();
            if current{r.current+=1;}else{r.remembered+=1;}
            let recent=now.saturating_sub(t.seen)<=450;
            if let Some(f)=p.factory{r.factories[f]+=1;if current{r.fresh_factories[f]+=1;}
                if recent{r.recent_factories[f]+=1;}}
            if recent{if let Some(i)=p.building_index{r.recent_buildings.insert(i);}}
            if p.refinery{r.refineries+=1;if current{r.fresh_refineries+=1;}}
            if p.miner{r.miners+=1;if current{r.fresh_miners+=1;}
                if p.cargo>0{r.miners_with_capacity+=1;r.cargo=r.cargo.saturating_add(p.cargo);}}
            if (p.air>0||p.ground)&&p.cost>0{
                r.combat_cost_min=Some(r.combat_cost_min.map_or(p.cost,|v|v.min(p.cost)));
                r.combat_cost_max=Some(r.combat_cost_max.map_or(p.cost,|v|v.max(p.cost)));
            }
            if p.periodic>0{
                r.oil+=1;if current{r.fresh_oil+=1;}
                if p.interval>0{r.periodic_sources+=1;r.periodic=r.periodic.saturating_add(p.periodic.saturating_mul(HORIZON)/p.interval);}
            }
            if p.air>0{
                let weight=if now.saturating_sub(t.seen)<=300{p.air}else{1};
                next.air=next.air.saturating_add(weight).min(4);
                if current{
                    let rank=(std::cmp::Reverse(p.air),anchor.map_or(i32::MAX,|at|super::advance::cell_distance(at,t.cell)),id);
                    if target_rank.is_none_or(|old|rank<old){target_rank=Some(rank);next.air_target=Some(id);}
                }
            }
            // Brief pauses/occlusion retain only the bounded readiness
            // hypothesis; a witnessed retreat resets it immediately.
            if p.ground&&t.ground_ready_until.is_some_and(|until|now<until){
                next.ground=next.ground.saturating_add(1).min(2);
            }
            if current&&(p.air>0||p.ground||p.miner)&&t.displacement!=(0,0)&&movements.len()<32{
                movements.push((id,*t));
            }
        }
        // Public rules provide ore values, not enemy field choice or current
        // cargo. Model a full-load cycle range; no startup credit is booked.
        let mut ore=None;
        for value in rules.tiberium_types.types().iter().filter(|t|!t.is_inert()).map(|t|t.value).filter(|&v|v>0){
            let value=value as u64;
            ore=Some(ore.map_or((value,value),|(lo,hi):(u64,u64)|(lo.min(value),hi.max(value))));
        }
        let economic_factory=economies.values().any(|r|r.supported(ore)
            &&r.recent_factories[1..4].iter().any(|&n|n>0));
        if economic_factory&&self.air_plans.is_none(){self.air_plans=Some(possible_air_plans(rules));}
        let mut tactical_plans=BTreeMap::new();
        for (&house,r) in &economies{
            if r.supported(ore){
                // Recent (<=450 ticks), potentially operating producers
                // support only a single prior. Brief fog flicker must not
                // repeatedly create/revoke the same readiness decision.
                let possible=self.air_plans.as_deref().unwrap_or(&[]).iter()
                    .filter(|p|p.supported(r,ore)).map(|p|p.type_name.as_str()).collect::<Vec<_>>();
                next.air_prior|=r.recent_factories[3]>0||!possible.is_empty();
                next.ground_prior|=r.recent_factories[2]>=2||r.recent_factories[1]>=2;
                if !possible.is_empty(){tactical_plans.insert(house,possible);}
            }
        }
        // No home anchor => no projected home-defense objective.
        if anchor.is_none(){next=Signal::default();}
        // Target identity can change often; a geometric wake requires only
        // changed bounded demand, not each moving actor or updated revenue.
        let changed=(next.air,next.ground,next.air_prior,next.ground_prior)
            !=(self.signal.air,self.signal.ground,self.signal.air_prior,self.signal.ground_prior);
        self.signal=next;
        if changed||now%120<SAMPLE_TICKS{
            let houses=economies.iter().map(|(&house,r)|serde_json::json!({
                "house":house,"visible":r.current,"remembered":r.remembered,
                "physical_factories":r.factories,"visible_factories":r.fresh_factories,"recent_factories":r.recent_factories,
                "conditional_heavy_air_products":tactical_plans.get(&house),
                "refineries":r.refineries,"visible_refineries":r.fresh_refineries,
                "miners":r.miners,"visible_miners":r.fresh_miners,"miners_with_rule_capacity":r.miners_with_capacity,
                "periodic_sites":r.oil,"visible_periodic_sites":r.fresh_oil,"periodic_sites_with_interval":r.periodic_sources,
                "conditional_periodic_per_2700_ticks":(r.periodic_sources>0).then_some(r.periodic),
                "conditional_full_load_mining_per_2700_ticks":r.mining(ore),
                "modeled_source_receipts_per_2700_ticks":r.modeled_receipts(ore),
                "observed_combat_rule_cost_min":r.combat_cost_min,"observed_combat_rule_cost_max":r.combat_cost_max,
                "conditional_receipts_in_observed_product_equivalents":r.funding_equivalents(ore)
            })).collect::<Vec<_>>();
            log::info!("auto play: ap103_opponent_forecast {}",serde_json::json!({
                "tick":now,"house":seat,"complete_contact_sample":complete,"tracked":self.tracks.len(),
                "horizon_ticks":HORIZON,"assumed_full_load_cycle_ticks":[MIN_CYCLE,MAX_CYCLE],
                "factory_order":["yard","infantry","vehicle","aircraft","naval"],
                "stock_rule_air_plan_limits":[MAX_RULE_OBJECTS,MAX_AIR_PLANS],
                "opponents":houses,"observed_air_quota":next.air,"approach_ground_quota":next.ground,
                "air_factory_prior":next.air_prior,"ground_factory_prior":next.ground_prior,
                "visible_air_target":next.air_target,
                "visible_air_type":next.air_target.and_then(|id|visible.iter().find(|e|e.entity_id==id))
                    .and_then(|e|obs.object_type(rules,e.type_id)).map(|t|t.id.as_str()),
                "motion":movements.iter().map(|(id,t)|serde_json::json!({
                    "actor":id,"house":t.house,"cell":t.cell,"type_id":t.kind,
                    "role":if t.profile.miner{"miner"}else if t.profile.air>0{"air_to_ground"}else{"ground_combat"},
                    "sample_delta_cells":t.displacement,"sample_dt_ticks":t.sample_dt,
                    "direction_relative_to_home":if t.motion>0{"approaching"}else if t.motion<0{"receding"}else{"not_established"},
                    "conditional_eta_ticks":if t.profile.miner{None}else{t.eta},"approaching_samples":t.approaching,"air_weight":t.profile.air,
                    "ground_readiness_until":t.ground_ready_until
                })).collect::<Vec<_>>(),
                "enemy_wallet_known":false,"enemy_queue_known":false,"conditional_only":true
            }));
        }
        (next,changed)
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests{
    use super::*;
    #[test]
    fn retail_first_visible_kirov_has_air_readiness_without_an_attack(){
        let Some(rules)=crate::rules::retail_ini_fixture::retail_unlayered_rules()else{return;};
        let mut sim=crate::sim::arena_fixture::rival_arena_known(&rules,0xA103);
        sim.intern_rule_type_ids(&rules);sim.resolve_type_handles(&rules);
        let viewer=sim.interner.intern("Americans");
        let actor=sim.spawn_object("ZEP","Russians",26,26,0,&rules).expect("retail airship");
        let obs=Observation::new(&sim,viewer);
        let visible=obs.visible_enemy_entities().collect::<Vec<_>>();
        assert!(visible.iter().any(|e|e.entity_id==actor));
        let (f,changed)=State::default().sample(&rules,&obs,&visible,Some((3,3)),true);
        assert!(changed);assert_eq!(f.air,3);assert_eq!(f.air_target,Some(actor));
        let (f,_)=State::default().sample(&rules,&obs,&visible,Some((3,3)),false);
        assert_eq!(f,Signal::default());
        // An actually shrouded scene has no positive air forecast.
        drop(obs);
        sim.fog=crate::sim::vision::FogState::new(64,64);
        let obs=Observation::new(&sim,viewer);
        let visible=obs.visible_enemy_entities().collect::<Vec<_>>();
        assert!(!visible.iter().any(|e|e.entity_id==actor));
        let (f,_)=State::default().sample(&rules,&obs,&visible,Some((3,3)),true);
        assert_eq!(f.air,0);
    }
    #[test]
    fn money_is_full_load_scenario_only_and_requires_refinery(){
        let mut r=Economy{miners:1,miners_with_capacity:1,cargo:40,..Economy::default()};
        assert_eq!(r.mining(Some((25,50))),None);
        r.refineries=1;
        assert_eq!(r.mining(Some((25,50))),Some((1500,9000)));
        r.miners=2;assert_eq!(r.mining(Some((25,50))),None);
        r.periodic=100;r.periodic_sources=1;assert!(r.supported(None));
        assert_eq!(r.modeled_receipts(None),Some((100,100)));
        r.combat_cost_min=Some(25);r.combat_cost_max=Some(100);
        assert_eq!(r.funding_equivalents(None),Some((1,4)));
    }
    #[test]
    fn motion_requires_recent_two_legs_and_resets_on_retreat(){
        let t=Track{house:1,kind:1,cell:(30,0),seen:15,profile:Profile::default(),approaching:1,motion:1,eta:None,ground_ready_until:None,displacement:(0,0),sample_dt:0};
        let (n,dir,eta)=motion(t,30,(27,0),Some((0,0)));
        assert_eq!((n,dir,eta),(2,1,Some(135)));
        assert_eq!(motion(t,30,(31,0),Some((0,0))),(0,-1,None));
        assert_eq!(motion(t,120,(27,0),Some((0,0))),(0,0,None));
    }
    #[test]
    fn forecast_priors_do_not_compete_with_recovery(){
        let f=Signal{air_prior:true,ground_prior:true,..Signal::default()};
        assert_eq!(f.quotas(false),(0,0));assert_eq!(f.quotas(true),(1,1));
        let f=Signal{air:3,ground:2,..f};assert_eq!(f.quotas(false),(3,0));
    }
    #[test]
    fn predicted_heavy_air_requires_same_house_producer_and_all_clauses_and_receipts(){
        let p=AirPlan{type_name:"example".into(),producer:2,cost:2000,clauses:vec![vec![1],vec![2,3]]};
        let mut r=Economy{periodic:2500,periodic_sources:1,..Economy::default()};
        r.recent_factories[2]=1;
        r.recent_buildings.insert(1);
        assert!(!p.supported(&r,None));r.recent_buildings.insert(3);
        assert!(p.supported(&r,None));r.periodic=1000;assert!(!p.supported(&r,None));
        r.periodic=2500;r.recent_factories[2]=0;assert!(!p.supported(&r,None));
    }
    #[test]
    fn memory_expiry_distinguishes_mobile_air_and_structure(){
        let mut t=Track{house:1,kind:1,cell:(0,0),seen:10,profile:Profile::default(),approaching:0,motion:0,eta:None,ground_ready_until:None,displacement:(0,0),sample_dt:0};
        assert!(!t.fresh(461));t.profile.air=3;assert!(t.fresh(461));assert!(!t.fresh(911));
        t.profile.building=true;assert!(t.fresh(911));assert!(!t.fresh(1811));
    }
}
