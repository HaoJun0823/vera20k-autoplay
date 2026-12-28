//! In-process owner relocation and checked native HP receiver corridor.
//! Global slots, IDs and native side registries remain authoritative.
//! No object construction, destruction, pointer expiry, occupancy unlink,
//! serializing/copying rows, or resetting native timers occurs on transfer.

use super::{EntitySlot,EntityStore,RegionKey};
use crate::sim::combat::Health;
use std::sync::atomic::{AtomicU64,Ordering};
static NEXT_EPOCH:AtomicU64=AtomicU64::new(1);

/// Short-lived physical ownership capability for a single store. It is not
/// a serialized, network, or cross-Simulation handle. The epoch is global
/// and conservative: any regional layout/lifecycle change retires all
/// previously issued addresses. Global native logical slots remain valid
/// across relocation; ordinary native references do not carry this epoch.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct RegionalAddress {
    actor:u64,
    slot:EntitySlot,
    region:RegionKey,
    epoch:u64,
}
impl RegionalAddress {
    pub fn actor(self)->u64 {self.actor}
    pub fn region(self)->RegionKey {self.region}
    pub fn epoch(self)->u64 {self.epoch}
}

#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct RegionalTransferEvidence {
    pub batches:u64,
    pub moved:u64,
}
#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct RegionalReceiverEvidence {
    pub object_commits:u64,
    pub cross_owner_commits:u64,
    pub cross_owner_hp_changes:u64,
    pub cross_owner_hp_losses:u64,
    pub unknown_source_commits:u64,
    pub cross_owner_projectile_hp_losses:u64,
    pub last_cross_owner_projectile_hp_loss:Option<u64>,
}

impl EntityStore {
    pub(super) fn retire_regional_addresses(&mut self) {
        if self.regional_storage_enabled() {
            self.cols.regional_epoch=NEXT_EPOCH.fetch_update(Ordering::Relaxed,Ordering::Relaxed,
                |n|n.checked_add(1)).expect("regional ownership epoch exhausted");
        }
    }

    pub fn regional_address(&self,actor:u64)->Option<RegionalAddress> {
        let slot=self.slot_of(actor)?;
        Some(RegionalAddress{actor,slot,region:self.regional_owner_at(slot)?,
            epoch:self.cols.regional_epoch})
    }

    pub fn regional_address_current(&self,address:RegionalAddress)->bool {
        self.regional_storage_enabled()
            && address.epoch==self.cols.regional_epoch
            && self.slot_of(address.actor)==Some(address.slot)
            && self.regional_owner_at(address.slot)==Some(address.region)
    }

    pub fn regional_transfer_evidence(&self)->RegionalTransferEvidence {
        self.cols.regional_transfer
    }
    pub fn regional_receiver_evidence(&self)->RegionalReceiverEvidence {
        self.cols.regional_receiver
    }

    /// Call only at a completed native frame boundary, after native spatial
    /// moves, ordered callbacks, pending deletes and animations. A paused
    /// native pass may not relocate. Out-of-playfield/limbo/inactive/dying
    /// rows are retained at their existing owner; once active again their
    /// current native admitted cell selects the owner. All actual native
    /// state follows the logical ID, including cold continuation and hot
    /// columns. Global side registries retain exactly their native keys.
    pub fn relocate_completed_frame(&mut self,width:u16,height:u16)->usize {
        let Some(config)=self.cols.regional_storage else {return 0;};
        assert!(self.spatial_rows_extractable(),"regional transfer inside native pass");
        let mut moves=Vec::new();
        for (slot,row) in self.cols.entities.iter().enumerate() {
            let Some(actor)=row.as_ref() else {continue;};
            let hot=self.cols.hot.row(slot);
            let status=hot.status();
            if !hot.is_alive() || !status.is_active() || status.in_limbo() || status.is_warped_out() || !status.in_playfield() {
                continue;
            }
            let (x,y)=(actor.position.rx(),actor.position.ry());
            if x>=width || y>=height {continue;}
            let from=self.cols.entities.region(slot).expect("physical actor owner");
            let to=config.region(x,y);
            if from!=to {
                assert!(self.cols.hot.matches_region(slot,from),"split physical row");
                moves.push((slot,from,to));
            }
        }
        if moves.is_empty() {return 0;}
        // Preflight above covers all normal refusal conditions. No native
        // world code or user callback is invoked in the publication loop.
        // Fail-stop on internal consistency failure, not resumable rollback.
        self.retire_regional_addresses();
        for &(slot,from,to) in &moves {
            self.cols.entities.relocate(slot,from,to);
            self.cols.hot.relocate_regional(slot,from,to);
        }
        self.cols.regional_transfer.batches+=1;
        self.cols.regional_transfer.moved+=moves.len() as u64;
        let stats=self.cols.regional_transfer;
        if stats.batches==1 || stats.batches%120==0 {
            log::info!("spatial_regional_transfer epoch={} batches={} moved={} frame_boundary=true actual_rows=true",
                self.cols.regional_epoch,stats.batches,stats.moved);
        }
        moves.len()
    }

    /// Native movement publication capability. Only the named live
    /// physical actor can be borrowed; stale or foreign owner requests
    /// are refused before the native wake/dirty journal is touched.
    /// The callback receives the original movement-only native borrow.
    pub fn with_regional_movement<R>(
        &mut self,address:RegionalAddress,owner:RegionKey,preserve_steady:bool,
        apply:impl FnOnce(&mut crate::sim::game_entity_state::GameEntity,super::MovementHotMut<'_>)->R,
    )->Option<R> {
        if address.region!=owner || !self.regional_address_current(address) {return None;}
        self.edit_movement(address.slot,address.actor,preserve_steady,apply)
    }

    /// Publish a complete movement-only workset. Address and uniqueness
    /// preflight is before every journal write. Original per-actor wake
    /// and non-expiry notifications retain issue order; workers borrow
    /// matching real cold/core buckets and no other world state.
    pub fn publish_regional_movement_batch(
        &mut self,items:&[(RegionalAddress,bool,usize)],
        apply:impl Fn(&mut crate::sim::game_entity_state::GameEntity,super::MovementHotMut<'_>,usize)+Sync,
    )->Option<crate::sim::cell_map::RegionalBatchReport> {
        self.publish_regional_movement_batch_with_foot_suspend(items,&[],apply)
    }

    /// Same native movement grant with an optional Foot occupation
    /// suspension per payload. The suspension touches a separate hot
    /// column; keep its original wake and blocker note in issue order.
    pub fn publish_regional_movement_batch_with_foot_suspend(
        &mut self,items:&[(RegionalAddress,bool,usize)],suspends:&[bool],
        apply:impl Fn(&mut crate::sim::game_entity_state::GameEntity,super::MovementHotMut<'_>,usize)+Sync,
    )->Option<crate::sim::cell_map::RegionalBatchReport> {
        self.publish_regional_movement_batch_with_suspend_order(items,suspends,&[],apply)
    }

    /// UnmarkLocal performs native Foot suspension BEFORE staging its
    /// local pose; ordered Track performs suspension AFTER the movement
    /// hand-out. Preserve both journal/wake sequences in mixed worksets.
    pub fn publish_regional_movement_batch_with_suspend_order(
        &mut self,items:&[(RegionalAddress,bool,usize)],suspends:&[bool],before:&[bool],
        apply:impl Fn(&mut crate::sim::game_entity_state::GameEntity,super::MovementHotMut<'_>,usize)+Sync,
    )->Option<crate::sim::cell_map::RegionalBatchReport> {
        use crate::sim::cell_map::RegionalBatchReport;
        let config=self.cols.regional_storage?;
        let mut edits=std::collections::BTreeMap::new();
        for &(address,_,payload) in items {
            if !self.regional_address_current(address)
                || self.cols.entities[address.slot.index()].is_none()
                || !self.cols.hot.matches_region(address.slot.index(),address.region)
                || edits.insert(address.slot.index(),payload).is_some() {
                return None;
            }
        }
        if items.is_empty(){return Some(RegionalBatchReport::default());}
        for &(address,preserve,payload) in items {
            let idx=address.slot.index();
            let suspend=suspends.get(payload)==Some(&true);
            let first=before.get(payload)==Some(&true);
            if suspend && first {
                self.suspend_foot_occupation_at_slot(address.slot,address.actor);
            }
            self.note_hand_out_without_expiry(address.actor,idx);
            if preserve {self.cols.rest.wake_preserving_steady(idx);}
            else {self.cols.rest.wake(idx);}
            if suspend && !first {
                self.suspend_foot_occupation_at_slot(address.slot,address.actor);
            }
        }
        let cols=&mut self.cols;
        let actors=cols.entities.buckets_mut().expect("regional cold rows");
        let cores=cols.hot.ground_cores_mut().buckets_mut().expect("regional hot rows");
        assert_eq!(actors.len(),cores.len());
        let mut work=Vec::new();
        for ((&key,a),(&core_key,c)) in actors.iter_mut().zip(cores.iter_mut()) {
            assert_eq!(key,core_key);
            assert_eq!(a.slots,c.slots);
            let mut local=Vec::new();
            for (index,slot) in a.slots.iter().enumerate() {
                if let Some(payload)=edits.remove(slot) {local.push((index,payload));}
            }
            if !local.is_empty(){work.push((key,&mut a.values,&mut c.values,local));}
        }
        assert!(edits.is_empty());
        let run=|(key,actors,cores,local):&mut (RegionKey,
            &mut Vec<Option<crate::sim::game_entity_state::GameEntity>>,
            &mut Vec<super::HotCore>,Vec<(usize,usize)>)| {
            let start=std::time::Instant::now();
            let thread=std::thread::current().id();
            for &(index,payload) in local.iter() {
                let actor=actors[index].as_mut().expect("admitted movement actor");
                #[cfg(debug_assertions)]
                let unread=actor.names_unread();
                apply(actor,super::MovementHotMut::from_core(&mut cores[index]),payload);
                #[cfg(debug_assertions)]
                debug_assert_eq!(actor.names_unread(),unread,"scoped movement changed expiry names");
            }
            (*key,thread,start,std::time::Instant::now())
        };
        let done:Vec<_>=if config.parallel {crate::sim::parallel::map_mut(&mut work,run)}
            else {work.iter_mut().map(run).collect()};
        let threads=done.iter().map(|d|d.1).collect::<std::collections::HashSet<_>>().len();
        let overlap=done.iter().enumerate().any(|(i,a)|done[i+1..].iter().any(|b|
            a.0!=b.0 && a.1!=b.1 && a.2<b.3 && b.2<a.3));
        Some(RegionalBatchReport{writes:items.len(),regions:done.len(),threads,overlap})
    }

    pub fn regional_closed_walk_evidence(&self)->super::RegionalClosedWalkEvidence {
        self.cols.regional_closed_walk
    }

    pub fn record_closed_walk_publication(&mut self,crossings:usize,cross_region:usize,
        actor:crate::sim::cell_map::RegionalBatchReport,cell:crate::sim::cell_map::RegionalBatchReport) {
        assert_eq!(cell.writes,crossings*2);
        let s=&mut self.cols.regional_closed_walk;
        s.batches+=1;
        s.actor_writes+=actor.writes as u64;
        s.cell_writes+=cell.writes as u64;
        s.crossings+=crossings as u64;
        s.cross_region_walks+=cross_region as u64;
        s.max_actor_regions=s.max_actor_regions.max(actor.regions);
        s.max_cell_regions=s.max_cell_regions.max(cell.regions);
        s.max_actor_threads=s.max_actor_threads.max(actor.threads);
        s.max_cell_threads=s.max_cell_threads.max(cell.threads);
        s.actor_overlap_phases+=actor.overlap as u64;
        s.cell_overlap_phases+=cell.overlap as u64;
        if s.batches==1 || s.batches%120==0 {
            log::info!("spatial_closed_walk_publication batches={} actor_writes={} cell_writes={} crossings={} cross_region_walks={} actor_regions={} cell_regions={} actor_threads={} cell_threads={} actor_overlap={} cell_overlap={} actual_rows=true phase_closed=true independent_frame_eligible=false",
                s.batches,s.actor_writes,s.cell_writes,s.crossings,s.cross_region_walks,
                actor.regions,cell.regions,actor.threads,cell.threads,actor.overlap,cell.overlap);
        }
    }

    pub fn regional_closed_track_evidence(&self)->super::RegionalClosedTrackEvidence {
        self.cols.regional_closed_track
    }

    pub fn record_closed_track_publication(&mut self,tracks:usize,starts:usize,marks:usize,
        clears:usize,crossings:usize,seam:usize,actor:crate::sim::cell_map::RegionalBatchReport,
        raw:crate::sim::cell_map::RegionalBatchReport,cell:crate::sim::cell_map::RegionalBatchReport) {
        assert!(raw.writes<=marks+clears);
        assert_eq!(cell.writes,crossings*2);
        let s=&mut self.cols.regional_closed_track;
        s.batches+=1;s.tracks+=tracks as u64;s.starts+=starts as u64;
        s.raw_marks+=marks as u64;s.raw_clears+=clears as u64;
        s.crossings+=crossings as u64;s.seam_crossings+=seam as u64;
        s.actor_writes+=actor.writes as u64;s.raw_writes+=raw.writes as u64;s.cell_writes+=cell.writes as u64;
        s.max_actor_regions=s.max_actor_regions.max(actor.regions);
        s.max_raw_regions=s.max_raw_regions.max(raw.regions);
        s.max_cell_regions=s.max_cell_regions.max(cell.regions);
        s.max_actor_threads=s.max_actor_threads.max(actor.threads);
        s.max_raw_threads=s.max_raw_threads.max(raw.threads);
        s.max_cell_threads=s.max_cell_threads.max(cell.threads);
        s.actor_overlap_phases+=actor.overlap as u64;s.raw_overlap_phases+=raw.overlap as u64;
        s.cell_overlap_phases+=cell.overlap as u64;
        if s.batches==1 || s.batches%120==0 {
            log::info!("spatial_closed_track_publication evidence={s:?} actual_rows=true phase_closed=true independent_frame_eligible=false");
        }
    }

    pub fn regional_unified_movement_evidence(&self)->super::RegionalUnifiedMovementEvidence {
        self.cols.regional_unified_movement
    }

    pub fn record_unified_movement_publication(&mut self,walks:usize,tracks:usize,unmarks:usize,
        marks:usize,clears:usize,crossings:usize,seam:usize,actor:crate::sim::cell_map::RegionalBatchReport,
        raw:crate::sim::cell_map::RegionalBatchReport,cell:crate::sim::cell_map::RegionalBatchReport) {
        assert!(raw.writes<=marks+clears);
        assert_eq!(cell.writes,crossings*2);
        let s=&mut self.cols.regional_unified_movement;
        s.batches+=1;
        s.mixed_batches+=u64::from(walks>0 && tracks+unmarks>0);
        s.walks+=walks as u64;s.tracks+=tracks as u64;s.unmarks+=unmarks as u64;
        s.raw_marks+=marks as u64;s.raw_clears+=clears as u64;
        s.crossings+=crossings as u64;s.seam_crossings+=seam as u64;
        s.actor_writes+=actor.writes as u64;s.raw_writes+=raw.writes as u64;s.cell_writes+=cell.writes as u64;
        s.max_actor_regions=s.max_actor_regions.max(actor.regions);
        s.max_raw_regions=s.max_raw_regions.max(raw.regions);
        s.max_cell_regions=s.max_cell_regions.max(cell.regions);
        s.max_actor_threads=s.max_actor_threads.max(actor.threads);
        s.max_raw_threads=s.max_raw_threads.max(raw.threads);
        s.max_cell_threads=s.max_cell_threads.max(cell.threads);
        s.actor_overlap_phases+=actor.overlap as u64;
        s.raw_overlap_phases+=raw.overlap as u64;
        s.cell_overlap_phases+=cell.overlap as u64;
        if s.batches==1 || s.batches%120==0 {
            log::info!("spatial_unified_movement_publication evidence={s:?} actual_rows=true phase_closed=true independent_frame_eligible=false");
        }
    }

    pub fn regional_movement_parallel(&self)->Option<bool> {
        self.cols.regional_storage.map(|config|config.parallel)
    }

    /// Checked synchronous native health receiver. The closure is the
    /// existing ObjectClass HP kernel, not a new damage rule. No global
    /// world is handed to it. Native wake/pass invalidation uses the same
    /// health_mut path as before. Return before touching ANY actor if the
    /// capability is stale. Do not queue/delay callbacks or replay hits.
    /// This is one owner-qualified receiver corridor, not isolation of
    /// the full native recursive receiver stack.
    pub fn with_regional_health<R>(
        &mut self,address:RegionalAddress,source:u64,projectile:Option<u64>,
        apply:impl FnOnce(&mut Health)->R,
    )->Option<R> {
        if !self.regional_address_current(address) {return None;}
        let source_region=self.regional_owner(source);
        let cross=source_region.is_some_and(|region|region!=address.region);
        let health=self.health_mut(address.actor)?;
        let before=health.current();
        let result=apply(health);
        let after=health.current();
        let stats=&mut self.cols.regional_receiver;
        stats.object_commits+=1;
        stats.unknown_source_commits+=source_region.is_none() as u64;
        if cross {
            stats.cross_owner_commits+=1;
            stats.cross_owner_hp_changes+=(before!=after) as u64;
            stats.cross_owner_hp_losses+=(after<before) as u64;
            if let Some(id)=projectile.filter(|_|after<before) {
                stats.cross_owner_projectile_hp_losses+=1;
                stats.last_cross_owner_projectile_hp_loss=Some(id);
            }
            if stats.cross_owner_commits==1 || stats.cross_owner_commits%120==0
                || (after<before && stats.cross_owner_hp_losses==1)
                || (projectile.is_some() && after<before && stats.cross_owner_projectile_hp_losses==1) {
                log::info!("spatial_regional_receiver source={} target={} projectile={} owner={:?} epoch={} hp_before={} hp_after={} cross_owner_commits={} hp_losses={} projectile_hp_losses={} native_object_health=true",
                    source,address.actor,projectile.unwrap_or(0),address.region,address.epoch,before,after,
                    stats.cross_owner_commits,stats.cross_owner_hp_losses,stats.cross_owner_projectile_hp_losses);
            }
        }
        Some(result)
    }
}
