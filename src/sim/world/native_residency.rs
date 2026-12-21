// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12E native residency storage, feature-gated and not a gameplay lifecycle.
//! A zero-turn lease moves actual native values, including rare state and
//! manager pools, to a quarantine owner. The live Simulation cannot be
//! accessed until the lease restores them. No constructor, expiry, Limbo,
//! serialization, clock reset or ID allocation is involved. This is NOT an
//! inter-Simulation attach: native ID/interner/coordinate namespaces and
//! world-level memberships must be resolved before that can be enabled.

use std::collections::BTreeMap;
use crate::sim::bomb::Bomb;
use crate::sim::entity_store::{HotRow, NativeRowLease};
use crate::sim::game_entity::GameEntity;
use crate::sim::miner::Miner;
use crate::sim::slave_manager::SlaveManager;
use crate::sim::spawn_manager::SpawnManagerState;
use super::Simulation;

/// Actual native external manager values, intentionally not Clone or Serialize.
/// The NativeRowLease separately owns the complete cold record and HotRow.
struct Payload {
    miner: Option<Miner>,
    bomb: Option<Bomb>,
    spawn: Option<SpawnManagerState>,
    slave: Option<SlaveManager>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeReference {
    pub role: &'static str,
    pub slot: usize,
    pub target: u64,
    /// Native type name for the resolved object kind, None if not resolved.
    pub target_kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResidencyRow {
    pub id: u64,
    pub house: String,
    pub type_name: String,
    pub category: String,
    pub miner: bool,
    pub bomb: bool,
    pub spawn: bool,
    pub slave: bool,
    pub capture: bool,
    pub cloak: bool,
    pub reaches_all_expiries: bool,
    pub references: Vec<NativeReference>,
}

#[derive(Debug)]
pub struct ResidencyReport {
    pub tick: u64,
    pub rows: Vec<ResidencyRow>,
    pub staged: usize,
    pub rolled_back: usize,
    pub hash_before: u64,
    pub hash_after: u64,
    pub owners_equal: bool,
    pub rng_equal: bool,
    pub lifecycle_count: usize,
}

/// Takes four external stores with the actor. In particular BombList's
/// carrier index is intentionally left reserved: the Simulation is exclusively
/// borrowed, so no bomb observer can see the temporary absence. Drop restores
/// every moved value even when staging/validation returns early.
struct Lease<'a> {
    id: u64,
    row: NativeRowLease<'a>,
    miners: &'a mut BTreeMap<u64, Miner>,
    bombs: &'a mut BTreeMap<u64, Bomb>,
    spawns: &'a mut BTreeMap<u64, SpawnManagerState>,
    slaves: &'a mut BTreeMap<u64, SlaveManager>,
    source: Option<Payload>,
    quarantine: Option<Payload>,
}
impl<'a> Lease<'a> {
    fn new(id: u64, row: NativeRowLease<'a>,
        miners: &'a mut BTreeMap<u64, Miner>, bombs: &'a mut BTreeMap<u64, Bomb>,
        spawns: &'a mut BTreeMap<u64, SpawnManagerState>,
        slaves: &'a mut BTreeMap<u64, SlaveManager>) -> Self
    {
        let payload = Payload { miner: miners.remove(&id), bomb: bombs.remove(&id),
            spawn: spawns.remove(&id), slave: slaves.remove(&id) };
        Self { id, row, miners, bombs, spawns, slaves, source: Some(payload), quarantine: None }
    }
    fn stage(&mut self, relocate_foot: bool) -> Result<(&GameEntity, HotRow, &Payload), &'static str> {
        if self.quarantine.is_some() { return Err("quarantine already holds actor"); }
        self.quarantine = Some(self.source.take().ok_or("source payload unavailable")?);
        let (actor, hot) = if relocate_foot { self.row.stage_relocated_foot()? } else { self.row.stage()? };
        Ok((actor, hot, self.quarantine.as_ref().ok_or("quarantine missing staged payload")?))
    }
    fn rollback(&mut self) -> Result<(), &'static str> {
        if self.source.is_some() { return Err("source already holds actor"); }
        self.source = Some(self.quarantine.take().ok_or("quarantine payload absent")?);
        self.row.rollback()
    }
}
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        // Both holders are private and move-only. No public path can discard
        // either value or borrow a mutable native payload.
        let payload = self.source.take().or_else(|| self.quarantine.take())
            .expect("residency lease must own exactly one payload");
        if let Some(v) = payload.miner { self.miners.insert(self.id, v); }
        if let Some(v) = payload.bomb { self.bombs.insert(self.id, v); }
        if let Some(v) = payload.spawn { self.spawns.insert(self.id, v); }
        if let Some(v) = payload.slave { self.slaves.insert(self.id, v); }
    }
}

impl Simulation {
    /// The native pointer-expiry visitor is the source of the first reference
    /// inventory, not an arbitrary scan of u64 fields. It is a superset for
    /// expiry, not a complete role-aware relocation graph. Add known external
    /// manager refs explicitly and retain unknown targets in the evidence.
    fn residency_row_evidence(&self, id: u64) -> Result<ResidencyRow, String> {
        let (actor, hot) = self.substrate.entities.get_with_hot(id)
            .ok_or_else(|| format!("native row {id} missing"))?;
        let miner = self.substrate.miners.get(id);
        let bomb = self.bombs.record(id);
        let spawn = self.substrate.spawn_managers.get(id);
        let slave = self.substrate.slave_managers.get(id);
        let stores = self.substrate.object_stores(&self.terrain_objects, &self.projectiles,
            &self.waves, self.map.smudge_grid.as_ref());
        let mut refs = Vec::new();
        let mut add = |role: &'static str, slot: usize, target: u64| {
            refs.push(NativeReference { role, slot, target,
                target_kind: stores.kind_of(target).map(|kind| format!("{kind:?}")) });
        };
        let mut slot = 0;
        let reaches_all = Self::entity_expiry_holds(actor, hot.attack_target(), id,
            &self.substrate.spawn_managers, |target| {
                add("native_expiry", slot, target);
                slot += 1;
            });
        if let Some(target) = miner.and_then(Miner::reserved_refinery) {
            add("miner_refinery", 0, target);
        }
        if let Some(target) = bomb.and_then(Bomb::planter) {
            add("bomb_planter", 0, target);
        }
        if let Some(manager) = slave {
            for (slot, node) in manager.nodes().iter().enumerate() {
                if let Some(target) = node.slave() { add("slave_node", slot, target); }
            }
        }
        Ok(ResidencyRow { id, house: self.resolve(actor.owner()).to_owned(),
            type_name: self.resolve(actor.type_ref()).to_owned(),
            category: format!("{:?}", actor.category()),
            miner: miner.is_some(), bomb: bomb.is_some(), spawn: spawn.is_some(),
            slave: slave.is_some(), capture: actor.capture_manager().is_some(),
            cloak: actor.cloak().is_some(), reaches_all_expiries: reaches_all, references: refs })
    }

    /// Batch actual native storage detach/quarantine/restore at a committed
    /// boundary. This audit never exposes a runnable destination or mutates
    /// world membership. It is generic over every existing entity category,
    /// including limbo and loaded manager-bearing actors.
    pub fn federation_residency_roundtrip(&mut self, ids: &[u64]) -> Result<ResidencyReport, String> {
        self.residency_roundtrip(ids, false)
    }

    /// Actual move-only isolated native store relocation at a committed *live*
    /// frontier, then restoration of the oracle. No receiver turn or global
    /// membership publication. Not restricted to bootstrap or any type name.
    pub fn federation_foot_relocation_roundtrip(&mut self, ids: &[u64]) -> Result<ResidencyReport, String> {
        self.residency_roundtrip(ids, true)
    }

    fn residency_roundtrip(&mut self, ids: &[u64], relocate_foot: bool) -> Result<ResidencyReport, String> {
        if self.frame_continuation.is_some() || self.object_placement_scope_active() {
            return Err("residency audit requires a zero-turn boundary".into());
        }
        if ids.is_empty() || ids.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err("residency audit requires nonempty unique ascending native IDs".into());
        }
        // Preflight every requested row before touching anything.
        if relocate_foot && ids.iter().any(|&id| self.substrate.entities.get(id)
            .is_none_or(|actor| !actor.category().is_foot()))
        { return Err("native relocation requires Foot rows".into()); }
        let rows: Vec<_> = ids.iter().map(|&id| self.residency_row_evidence(id))
            .collect::<Result<_, _>>()?;
        let tick = self.session().tick();
        let rng = self.rng_state();
        let owners = self.state_hash_owners();
        let hash_before = self.state_hash();
        let lifecycle_count = self.lifecycle_outputs.len();
        let slots = self.substrate.entities.slot_ids().to_vec();
        let slot_version = self.substrate.entities.slot_layout_version();
        let mut staged = 0;
        let mut rolled_back = 0;
        for evidence in &rows {
            let id = evidence.id;
            let (actor, hot) = self.substrate.entities.get_with_hot(id).ok_or("native hot row missing")?;
            let cold_before = relocate_foot.then(|| format!("{actor:?}"));
            let membership_before = if relocate_foot { Some(self.source_membership(id,evidence)?) } else { None };
            let row = self.substrate.entities.residency_row(id)
                .ok_or_else(|| format!("native source row {id} disappeared"))?;
            {
                let mut lease = Lease::new(id, row,
                    self.substrate.miners.residency_records(), self.bombs.residency_records(),
                    self.substrate.spawn_managers.residency_records(),
                    self.substrate.slave_managers.residency_records());
                let (actor, staged_hot, held) = lease.stage(relocate_foot)?;
                if actor.stable_id() != id || staged_hot != hot
                    || cold_before.as_ref().is_some_and(|value|value!=&format!("{actor:?}"))
                    || held.miner.is_some() != evidence.miner
                    || held.bomb.is_some() != evidence.bomb
                    || held.spawn.is_some() != evidence.spawn
                    || held.slave.is_some() != evidence.slave
                    || actor.capture_manager().is_some() != evidence.capture
                    || actor.cloak().is_some() != evidence.cloak
                {
                    return Err(format!("native staged payload mismatch: {id}"));
                }
                staged += 1;
                // Explicit precommit negative receipt path, then exact restore
                // by the lease. No native source retirement/death is called.
                lease.rollback()?;
                rolled_back += 1;
            }
            let membership_after = if relocate_foot { Some(self.source_membership(id,evidence)?) } else { None };
            if self.substrate.entities.get_with_hot(id).is_none_or(|(_, restored)| restored != hot)
                || self.residency_row_evidence(id)? != *evidence
                || membership_before!=membership_after
                || cold_before.as_ref().is_some_and(|value|self.substrate.entities.get(id)
                    .is_none_or(|actor|value!=&format!("{actor:?}")))
            {
                return Err(format!("native same-owner restore mismatch: {id}"));
            }
        }
        let hash_after = self.state_hash();
        let owners_equal = self.state_hash_owners() == owners;
        let rng_equal = self.rng_state() == rng;
        if hash_before != hash_after || !owners_equal || !rng_equal
            || self.session().tick() != tick || self.lifecycle_outputs.len() != lifecycle_count
            || self.substrate.entities.slot_ids() != slots.as_slice()
            || self.substrate.entities.slot_layout_version() != slot_version
        {
            return Err("zero-turn residency audit changed native authority".into());
        }
        Ok(ResidencyReport { tick, rows, staged, rolled_back, hash_before, hash_after,
            owners_equal, rng_equal, lifecycle_count })
    }
}

/// Observed source memberships, not a complete placement graph. Occupancy
/// here is the anchor cell only; multi-cell buildings, air, hidden occupancy,
/// passenger and House registrations still require a native attach contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceMembership {
    pub id: u64,
    pub numeric_id: i32,
    pub live: bool,
    pub limbo: bool,
    pub logic: bool,
    pub display_entries: usize,
    pub anchor_occupied: bool,
    pub pending_delete: bool,
    pub miner: bool,
    pub bomb: bool,
    pub spawn: bool,
    pub slave: bool,
    pub native_references: usize,
}

#[derive(Debug)]
pub struct ReceiverRoundtrip {
    pub rows: Vec<SourceMembership>,
    pub source_hash_before: u64,
    pub source_hash_after: u64,
    pub receiver_hash_before: u64,
    pub receiver_hash_after: u64,
    pub accepted: usize,
    pub rejected: usize,
}

/// Move the manager records into the receiver's actual manager maps, not
/// independent clones or wire DTOs. Carrier indexes and world memberships
/// deliberately remain unpublished, so no receiver frame may run.
struct ReceiverManagers<'a> {
    id: u64,
    source: &'a mut Option<Payload>,
    miners: &'a mut BTreeMap<u64, Miner>,
    bombs: &'a mut BTreeMap<u64, Bomb>,
    spawns: &'a mut BTreeMap<u64, SpawnManagerState>,
    slaves: &'a mut BTreeMap<u64, SlaveManager>,
}
impl Drop for ReceiverManagers<'_> {
    fn drop(&mut self) {
        *self.source = Some(Payload {miner:self.miners.remove(&self.id),
            bomb:self.bombs.remove(&self.id),spawn:self.spawns.remove(&self.id),
            slave:self.slaves.remove(&self.id)});
    }
}

impl Lease<'_> {
    fn inspect_receiver(&mut self, receiver: &mut Simulation, evidence: &ResidencyRow,
        numeric_id: i32, hot: HotRow, reject: bool) -> Result<(), &'static str>
    {
        let id = self.id;
        let miners = receiver.substrate.miners.residency_records();
        let bombs = receiver.bombs.residency_records();
        let spawns = receiver.substrate.spawn_managers.residency_records();
        let slaves = receiver.substrate.slave_managers.residency_records();
        if miners.contains_key(&id) || bombs.contains_key(&id) || spawns.contains_key(&id)
            || slaves.contains_key(&id) || self.quarantine.is_some()
        { return Err("receiver manager conflict"); }
        let payload = self.source.take().ok_or("source manager payload absent")?;
        let guard = ReceiverManagers { id, source: &mut self.source, miners, bombs, spawns, slaves };
        if let Some(v) = payload.miner { guard.miners.insert(id, v); }
        if let Some(v) = payload.bomb { guard.bombs.insert(id, v); }
        if let Some(v) = payload.spawn { guard.spawns.insert(id, v); }
        if let Some(v) = payload.slave { guard.slaves.insert(id, v); }
        self.row.inspect_in_receiver(&mut receiver.substrate.entities, |actor, receiver_hot| {
            if actor.stable_id() != id || actor.native_unique_id() != numeric_id || receiver_hot != hot
                || guard.miners.contains_key(&id) != evidence.miner
                || guard.bombs.contains_key(&id) != evidence.bomb
                || guard.spawns.contains_key(&id) != evidence.spawn
                || guard.slaves.contains_key(&id) != evidence.slave
                || actor.capture_manager().is_some() != evidence.capture
                || actor.cloak().is_some() != evidence.cloak
            { return Err("receiver payload validation mismatch"); }
            if reject { return Err("injected receiver rejection"); }
            Ok(())
        })
        // ReturnRow first restores cold actor and original receiver store;
        // ReceiverManagers then returns the four moved manager records.
    }
}

impl Simulation {
    fn source_membership(&self, id:u64, evidence:&ResidencyRow) -> Result<SourceMembership,String> {
        let actor=self.substrate.entities.get(id).ok_or("missing source membership actor")?;
        Ok(SourceMembership {
            id, numeric_id:actor.native_unique_id(),
            live:self.substrate.entities.is_live_on_map(id), limbo:self.substrate.entities.in_limbo(id),
            logic:self.in_logic_vector(id),
            display_entries:self.substrate.display.members_in_order().filter(|(_,object)| *object==id).count(),
            anchor_occupied:self.substrate.occupancy.contains_entity(actor.position.rx(),actor.position.ry(),id),
            pending_delete:self.substrate.pending_delete.contains_object(&id),
            miner:evidence.miner,bomb:evidence.bomb,spawn:evidence.spawn,slave:evidence.slave,
            native_references:evidence.references.len(),
        })
    }

    /// Two actual Simulations at the same zero-turn boundary. The receiver
    /// must still be empty, have the same exact dictionary and a different
    /// authority lane. This is an acceptance/rejection storage transaction
    /// probe, NOT published residency, an executed worker turn or a migration.
    pub fn federation_receiver_roundtrip(&mut self, receiver:&mut Simulation, ids:&[u64])
        -> Result<ReceiverRoundtrip,String>
    {
        use super::native_namespace::NativeDictionary;
        let a=self.federation_numeric_receipt()?;
        let b=receiver.federation_numeric_receipt()?;
        let source_lane=self.substrate.next_stable_object_id.federation_lane().ok_or("missing source lane")?;
        let receiver_lane=receiver.substrate.next_stable_object_id.federation_lane().ok_or("missing receiver lane")?;
        if a.grant.session!=b.grant.session || a.grant.lane==b.grant.lane
            || source_lane.count()!=receiver_lane.count()
            || receiver.substrate.next_stable_object_id.federation_next_ordinal()!=Some(1)
            || !receiver.substrate.miners.residency_records().is_empty()
            || !receiver.bombs.residency_records().is_empty()
            || !receiver.substrate.spawn_managers.residency_records().is_empty()
            || !receiver.substrate.slave_managers.residency_records().is_empty()
            || self.session().tick()!=0 || receiver.session().tick()!=0
            || !receiver.houses.is_empty() || !receiver.federation_identity_inventory()?.is_empty()
            || ids.is_empty() || ids.windows(2).any(|p|p[0]>=p[1])
        {return Err("cross-owner roundtrip requires one source and pristine distinct receiver".into());}
        let dictionary=NativeDictionary::from_interner(&self.interner)?;
        dictionary.validate_exact(&receiver.interner)?;
        let evidence=ids.iter().map(|&id|self.residency_row_evidence(id)).collect::<Result<Vec<_>,_>>()?;
        let rows=evidence.iter().map(|e|self.source_membership(e.id,e)).collect::<Result<Vec<_>,_>>()?;
        let source_hash_before=self.state_hash();
        let receiver_hash_before=receiver.state_hash();
        let source_owners=self.state_hash_owners();
        let receiver_owners=receiver.state_hash_owners();
        let source_rng=self.rng_state();
        let receiver_rng=receiver.rng_state();
        let source_lifecycle=self.lifecycle_outputs.len();
        let receiver_lifecycle=receiver.lifecycle_outputs.len();
        let source_slots=self.substrate.entities.slot_ids().to_vec();
        let receiver_slots=receiver.substrate.entities.slot_ids().to_vec();
        let source_version=self.substrate.entities.slot_layout_version();
        let receiver_version=receiver.substrate.entities.slot_layout_version();
        let mut accepted=0;
        let mut rejected=0;
        for (e,m) in evidence.iter().zip(&rows) {
            let id=e.id;
            let hot=self.substrate.entities.get_with_hot(id).ok_or("missing source hot")?.1;
            for reject in [false,true] {
                let result={
                    let row=self.substrate.entities.residency_row(id).ok_or("missing source row")?;
                    let mut lease=Lease::new(id,row,self.substrate.miners.residency_records(),
                        self.bombs.residency_records(),self.substrate.spawn_managers.residency_records(),
                        self.substrate.slave_managers.residency_records());
                    lease.inspect_receiver(receiver,e,m.numeric_id,hot,reject)
                };
                match (reject,result) {
                    (false,Ok(()))=>accepted+=1,
                    (true,Err("injected receiver rejection"))=>rejected+=1,
                    (_,Err(error))=>return Err(format!("receiver row {id}: {error}")),
                    (true,Ok(()))=>return Err("injected rejection was ignored".into()),
                }
                if self.substrate.entities.get_with_hot(id).is_none_or(|(_,h)|h!=hot)
                    || self.residency_row_evidence(id)?!=*e || self.source_membership(id,e)?!=*m
                    || !receiver.substrate.entities.is_empty()
                {return Err(format!("receiver rollback changed native row {id}"));}
            }
        }
        let source_hash_after=self.state_hash();
        let receiver_hash_after=receiver.state_hash();
        if source_hash_before!=source_hash_after || receiver_hash_before!=receiver_hash_after
            || source_owners!=self.state_hash_owners() || receiver_owners!=receiver.state_hash_owners()
            || source_rng!=self.rng_state() || receiver_rng!=receiver.rng_state()
            || source_lifecycle!=self.lifecycle_outputs.len() || receiver_lifecycle!=receiver.lifecycle_outputs.len()
            || self.substrate.entities.slot_ids()!=source_slots.as_slice()
            || receiver.substrate.entities.slot_ids()!=receiver_slots.as_slice()
            || self.substrate.entities.slot_layout_version()!=source_version
            || receiver.substrate.entities.slot_layout_version()!=receiver_version
            || self.federation_numeric_receipt()?!=a || receiver.federation_numeric_receipt()?!=b
            || !receiver.federation_identity_inventory()?.is_empty()
        {return Err("receiver roundtrip changed native authority".into());}
        Ok(ReceiverRoundtrip { rows,source_hash_before,source_hash_after,
            receiver_hash_before,receiver_hash_after,accepted,rejected })
    }
}
