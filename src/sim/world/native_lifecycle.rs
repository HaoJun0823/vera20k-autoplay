// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12I observation of the real lifecycle and production owners at committed
//! boundaries. No constructors, game-rule decisions, relocation, or second
//! factory queue are implemented here. Keep Foot and Structure identities in
//! one census, including held, dead-awaiting-finalization and limbo objects.
use std::{collections::{BTreeMap,BTreeSet},hash::{Hash,Hasher}};
use crate::{map::entities::EntityCategory,sim::{intern::InternedId,
    production::{FactoryHolder,ProductionCategory,PRODUCTION_STEPS}}};
use super::{Simulation,StableIdLane,native_numeric::NativeNumericReceipt};

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct NativeLifecycleEntity {
    pub id:u64,
    pub numeric_id:i32,
    pub category:EntityCategory,
    pub type_id:InternedId,
    pub owner:InternedId,
    pub alive:bool,
    pub live:bool,
    pub limbo:bool,
    pub pending_delete:bool,
    pub logic:bool,
    pub display_entries:usize,
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct NativeFactoryLifecycle {
    pub holder:FactoryHolder,
    pub construction_order:u64,
    pub owner:InternedId,
    pub category:ProductionCategory,
    pub product:Option<(InternedId,u64)>,
    pub progress:u16,
    pub complete:bool,
    pub suspended:bool,
    pub on_hold:bool,
    pub queue_len:usize,
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct NativeLifecycleSnapshot {
    pub tick:u64,
    pub lane:StableIdLane,
    pub next_ordinal:u64,
    pub numeric:NativeNumericReceipt,
    pub state_hash:u64,
    pub shared_dummy:[u64;8],
    /// Exact native positive-ID census from the existing numeric audit.
    /// Nonpositive sentinels are not newly allocated IDs.
    pub numeric_objects:BTreeMap<i32,&'static str>,
    pub registry:BTreeMap<u64,&'static str>,
    pub entities:BTreeMap<u64,NativeLifecycleEntity>,
    pub factories:Vec<NativeFactoryLifecycle>,
}

/// Bounded handoff equality gate. Compares real shared owner digests and
/// exact persistent House, production, session and RNG inputs. Excluded
/// owner groups have independent row/Cell/cursor conservation proofs.
/// This is not a general shared-state merge or proof for unclassified owners.
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct NativeHandoffSharedState {
    pub owners:BTreeMap<&'static str,u64>,
    pub houses:Vec<u8>,
    pub session:Vec<u8>,
    pub production:Vec<u8>,
    pub rng:super::SimulationRngState,
    pub dummy:[u64;8],
}

impl Simulation {
    pub fn federation_handoff_shared_state(&self)->Result<NativeHandoffSharedState,String>{
        self.federation_residency_registry_gate()?;
        if !self.substrate.pending_delete.is_empty()||!self.substrate.ares_temporal_factory_refresh().is_empty()
            || self.path_batch.is_some()||self.scan_batch.is_some()
            ||!self.lifecycle_outputs.is_empty()||!self.trigger_effects.is_empty()
            ||!self.sound_events.is_empty()||!self.fire_events.is_empty()
            ||!self.combat_light_requests.is_empty()||!self.screen_shake_updates.is_empty() {
            return Err("lifecycle handoff has outstanding local work with no transfer contract".into());
        }
        let mut owners:BTreeMap<_,_>=self.state_hash_owners().into_iter()
            .filter(|(name,_)|!matches!(*name,"entities"|"raw_occupation"|"cell_memberships"|"object_order"|
                "native_unique_ids"|"object_lifecycle"|"planning")).collect();
        // The complete idle token registry is an actor-resident ordered
        // membership, certified by the cohort and conserved through handoff.
        // All non-token planner state must be idle; compare its actual cursor.
        owners.insert("planning_shared_without_resident_tokens", self.planning.federation_idle_shared_digest()?);
        // object_lifecycle mixes the lane-specific stable cursor with global
        // state; keep the other retained parts instead of ignoring this owner.
        // Custom sound/auto-death/pending and temporal refresh are gated empty.
        let mut h=crate::util::state_hasher::FrameHasher::new();
        self.substrate.next_air_tracker_order.hash(&mut h);
        self.load_objects.hash_state(&mut h);
        owners.insert("object_lifecycle_without_lane_cursor",h.finish());
        let serialize=|error:crate::util::save_codec::Error|format!("native handoff serialization: {error:?}");
        Ok(NativeHandoffSharedState{owners,
            houses:crate::util::save_codec::serialize(&self.houses).map_err(serialize)?,
            session:crate::util::save_codec::serialize(&self.session).map_err(serialize)?,
            production:crate::util::save_codec::serialize(&self.production).map_err(serialize)?,
            rng:self.rng_state(),dummy:self.effective_shared_cell_dummy().state_words()})
    }

    pub fn federation_capture_native_lifecycle(&self)->Result<NativeLifecycleSnapshot,String>{
        self.federation_capture_native_lifecycle_inner(None)
    }

    /// One native hash traversal supplies the lifecycle total and the
    /// global-owner attribution for a regional effect publication.
    pub fn federation_capture_native_lifecycle_with_effect_digests(&self)
        ->Result<(NativeLifecycleSnapshot,BTreeMap<&'static str,u64>),String>
    {
        let mut owners=BTreeMap::new();
        let snapshot=self.federation_capture_native_lifecycle_inner(Some(&mut owners))?;
        Ok((snapshot,owners))
    }

    fn federation_capture_native_lifecycle_inner(&self, effect_digests:Option<&mut BTreeMap<&'static str,u64>>)
        ->Result<NativeLifecycleSnapshot,String>
    {
        if self.has_suspended_frame() || self.object_placement_scope_active(){
            return Err("native lifecycle census requires committed boundary".into());
        }
        let stable=self.substrate.next_stable_object_id;
        let lane=stable.federation_lane().ok_or("missing lifecycle creation lane")?;
        let next_ordinal=stable.federation_next_ordinal().ok_or("missing lifecycle creation ordinal")?;
        let numeric=self.federation_numeric_receipt()?;
        let registry=self.federation_identity_inventory()?;
        let mut numeric_objects=BTreeMap::new();
        for (kind,id) in self.federation_numeric_inventory(){
            if let Some(id)=id.filter(|&id|id>0){
                if numeric_objects.insert(id,kind).is_some(){
                    return Err(format!("duplicate native lifecycle numeric ID {id}"));
                }
            } else if kind=="actor" {return Err("actor lacks valid native numeric ID".into());}
        }
        self.substrate.occupancy.validate_memberships(&self.substrate.entities)?;
        let mut display=BTreeMap::<u64,usize>::new();
        for (_,id) in self.substrate.display.members_in_order(){*display.entry(id).or_default()+=1;}
        let mut entities=BTreeMap::new();
        for (id,entity) in self.substrate.entities.iter_sorted(){
            let row=NativeLifecycleEntity{id,numeric_id:entity.native_unique_id(),category:entity.category(),
                type_id:entity.type_ref(),owner:entity.owner(),alive:self.substrate.entities.is_alive(id),
                live:self.substrate.entities.is_live_on_map(id),limbo:self.substrate.entities.in_limbo(id),
                pending_delete:self.substrate.pending_delete.contains_object(&id),logic:self.in_logic_vector(id),
                display_entries:display.get(&id).copied().unwrap_or(0)};
            if registry.get(&id)!=Some(&"EntityStore") || numeric_objects.get(&row.numeric_id)!=Some(&"actor")
                || entities.insert(id,row).is_some(){return Err("lifecycle actor inventory is inconsistent".into());}
        }
        let mut factories=Vec::new();
        let mut holders=BTreeSet::new();
        let mut products=BTreeSet::new();
        for (holder,factory) in self.production().factories().holders_insertion_ordered(){
            if !holders.insert(holder) || self.houses().get(&factory.owner()).is_none(){
                return Err("duplicate or unowned native factory".into());
            }
            match holder {
                FactoryHolder::House(owner,category) if owner==factory.owner() && category==factory.category()=>{},
                FactoryHolder::Building(id)|FactoryHolder::PlayerBuilding(id,_)=>{
                    let building=entities.get(&id).ok_or("factory holder building absent")?;
                    if building.category!=EntityCategory::Structure || building.owner!=factory.owner(){
                        return Err("factory holder does not match real building owner".into());
                    }
                    if let FactoryHolder::PlayerBuilding(_,category)=holder {
                        if category!=factory.category(){return Err("player building factory category differs".into());}
                    }
                }
                _=>return Err("factory holder/owner/category differs".into()),
            }
            let product=if let Some(object)=factory.object(){
                let id=object.entity_id.ok_or("factory product has no native entity identity")?;
                let entity=entities.get(&id).ok_or("factory holds missing native entity")?;
                if !products.insert(id)||entity.owner!=factory.owner()||entity.type_id!=object.type_id
                    || !entity.limbo||entity.live||entity.pending_delete {
                    return Err("factory product identity/membership differs".into());
                }
                Some((object.type_id,id))
            } else {None};
            factories.push(NativeFactoryLifecycle{holder,construction_order:factory.insertion_seq(),
                owner:factory.owner(),category:factory.category(),product,progress:factory.progress(),
                complete:product.is_some() && factory.progress()==PRODUCTION_STEPS,
                suspended:factory.suspended(),on_hold:factory.on_hold(),queue_len:factory.queue().len()});
        }
        let state_hash=if let Some(owners)=effect_digests{
            let (hash,digests)=self.federation_state_hash_with_effect_digests();
            *owners=digests;
            hash
        }else{self.state_hash()};
        Ok(NativeLifecycleSnapshot{tick:self.session().tick(),lane,next_ordinal,numeric,
            state_hash,shared_dummy:self.effective_shared_cell_dummy().state_words(),
            numeric_objects,registry,entities,factories})
    }
}
