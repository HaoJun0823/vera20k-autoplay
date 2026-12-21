//! Host-side L0 observation adapter. No hidden actor query is permitted.
use std::collections::{BTreeMap, BTreeSet};
use crate::rules::{object_type::ObjectCategory, ruleset::RuleSet};
use crate::sim::control::observation::{EnemyEntity, Observation};
use vera20k_skylyn_core::knowledge::belief::{self, Cell, Hypothesis, Sighting};

const LIMIT: usize = 128;

#[derive(Debug, Default)]
pub(super) struct State {
    observations: BTreeMap<u64, (Sighting, Option<Sighting>)>,
    lost: Vec<Hypothesis>,
    sampled_at: Option<u64>,
}

impl State {
    pub(super) fn observe(&mut self, rules: &RuleSet, obs: &Observation<'_>, sightings: &[EnemyEntity]) {
        let now = obs.tick();
        let current: BTreeSet<_> = sightings.iter().filter(|e|
            obs.is_cell_visible(e.cell.0,e.cell.1) && obs.is_hostile(e.entity_id))
            .map(|e| e.entity_id).collect();
        self.observations.retain(|_,(last,_)| now.saturating_sub(last.tick)<belief::MAX_AGE);
        if self.sampled_at.is_none_or(|at| now.saturating_sub(at)>=belief::SAMPLE_FRAMES) {
            self.sampled_at=Some(now);
            // Refresh existing tracks first. Admission of new tracks is bounded;
            // a packed army cannot create an unbounded hidden-contact cache.
            let mut rows: Vec<_> = sightings.iter().filter(|e| current.contains(&e.entity_id)).collect();
            rows.sort_unstable_by_key(|e| (!self.observations.contains_key(&e.entity_id),e.entity_id));
            let mut work=0;
            for e in rows {
                let Some(ty)=obs.object_type(rules,e.type_id) else {continue;};
                if !matches!(ty.category,ObjectCategory::Infantry|ObjectCategory::Vehicle)
                    || ty.speed<=0 || ty.spawned || ty.naval {
                    self.observations.remove(&e.entity_id);
                    continue;
                }
                if work>=LIMIT {break;}
                work+=1;
                // Ground-capable observed weapon records only. Crushing is
                // independent of armament (e.g. an unarmed resource vehicle).
                let reach=(0..if ty.gunner {1}else{ty.weapon_record_count()})
                    .filter_map(|slot|obs.observed_actor_weapon(rules,e.entity_id,slot))
                    .filter(|w|!w.never_use && rules.weapon_projectile(w).is_some_and(|p|p.ag))
                    .map(|w|w.range_leptons.max(0).saturating_add(255)/256)
                    .max().unwrap_or(0).max(if ty.crusher||ty.omni_crusher {2}else{0});
                if reach<=0 {
                    self.observations.remove(&e.entity_id);
                    continue;
                }
                if !self.observations.contains_key(&e.entity_id) && self.observations.len()>=LIMIT {
                    // Evict the oldest lost track, never an existing visible one.
                    let oldest=self.observations.iter().filter(|(id,_)|!current.contains(*id))
                        .min_by_key(|(id,(s,_))|(s.tick,**id)).map(|(id,_)|*id);
                    let Some(id)=oldest else {continue;};
                    self.observations.remove(&id);
                }
                let previous=self.observations.get(&e.entity_id).map(|(s,_)|*s);
                self.observations.insert(e.entity_id,(Sighting{cell:e.cell,tick:now,
                    speed_leptons:crate::util::fixed_math::ra2_speed_to_leptons_per_frame(ty.speed).max(0) as u64,
                    reach_cells:reach},previous));
            }
        }
        self.lost.clear();
        self.lost.extend(self.observations.iter().filter_map(|(id,(last,prev))|
            belief::infer(*last,*prev,now,current.contains(id))));
        if now%120==0 {
            log::info!("auto play: ap093_belief {}",
                serde_json::json!({"tick":now,"house":obs.house().index(),
                    "tracks":self.observations.len(),"lost":self.lost.len(),"cap":LIMIT}));
        }
    }

    /// Current sighting required at the call site. Prior samples are only
    /// short-horizon geometry and never resolve a hidden actor.
    pub(super) fn visible_projection(&self,id:u64,cell:Cell,now:u64,speed:u64)->Cell{
        self.observations.get(&id).map_or(cell,|(last,previous)|
            vera20k_skylyn_core::knowledge::crush::project(cell,now,*last,*previous,speed))
    }

    pub(super) fn permits(&self, from:Cell, to:Cell)->bool {
        self.lost.iter().all(|h|h.permits_leg(from,to))
    }
}

/// Limit this conservative ground hypothesis to fragile natural infantry scouts.
/// Ordinary combat units and existing live-contact attack authorization are unchanged.
pub(super) fn fragile(rules:&RuleSet, obs:&Observation<'_>, u:&super::census::Unit)->bool {
    u.traits.scout && obs.object_type(rules,u.type_id).is_some_and(|ty|
        ty.category==ObjectCategory::Infantry && ty.not_human && ty.natural)
}
