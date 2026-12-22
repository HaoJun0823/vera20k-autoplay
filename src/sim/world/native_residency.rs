// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12E native residency storage, feature-gated and not a gameplay lifecycle.
//! A zero-turn lease moves actual native values, including rare state and
//! manager pools, to a quarantine owner. The live Simulation cannot be
//! accessed until the lease restores them. No constructor, expiry, Limbo,
//! serialization, clock reset or ID allocation is involved. This is NOT an
//! inter-Simulation attach: native ID/interner/coordinate namespaces and
//! world-level memberships must be resolved before that can be enabled.

use std::collections::{BTreeMap, BTreeSet};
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

// 12H: reference-closed batch residency. This is a *zero-turn* fixture seam,
// not a replacement for the runtime's global registries/AI/lifecycle owners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRelationshipRow {
    pub id: u64,
    pub references: Vec<NativeReference>,
    pub blockers: Vec<&'static str>,
}

/// Undirected connected components of actual directed reference edges.
/// Inbound-only references and cycles are deliberately part of the closure.
/// Unknown IDs and non-entity targets are retained as explicit blockers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRelationshipGraph {
    components: Vec<Vec<u64>>,
    blockers: Vec<String>,
}

impl NativeRelationshipGraph {
    pub fn build(rows: &[NativeRelationshipRow]) -> Result<Self,String> {
        let mut neighbours = BTreeMap::<u64,BTreeSet<u64>>::new();
        let mut blockers = Vec::new();
        for row in rows {
            if row.id == 0 || neighbours.insert(row.id,BTreeSet::new()).is_some() {
                return Err("duplicate or reserved native relationship identity".into());
            }
            blockers.extend(row.blockers.iter().map(|reason| format!("{}: {reason}",row.id)));
        }
        for row in rows {
            for edge in &row.references {
                // A local lookup may return None for an entity in another
                // worker. Only the complete census can resolve that edge.
                if edge.target_kind.as_deref().is_some_and(|kind|kind!="Entity")
                    || !neighbours.contains_key(&edge.target) {
                    blockers.push(format!("{} {}[{}] names unresolved/non-entity {}",
                        row.id,edge.role,edge.slot,edge.target));
                    continue;
                }
                neighbours.get_mut(&row.id).expect("row exists").insert(edge.target);
                neighbours.get_mut(&edge.target).expect("target exists").insert(row.id);
            }
        }
        let mut remaining: BTreeSet<_> = neighbours.keys().copied().collect();
        let mut components = Vec::new();
        while let Some(id) = remaining.pop_first() {
            let mut stack = vec![id];
            let mut component = Vec::new();
            while let Some(next) = stack.pop() {
                component.push(next);
                for &other in &neighbours[&next] {
                    if remaining.remove(&other) { stack.push(other); }
                }
            }
            component.sort_unstable();
            components.push(component);
        }
        blockers.sort();
        blockers.dedup();
        Ok(Self { components, blockers })
    }

    pub fn components(&self) -> &[Vec<u64>] { &self.components }
    pub fn blockers(&self) -> &[String] { &self.blockers }

    pub fn validate_assignments(&self, assignments: &BTreeMap<u64,u16>) -> Result<(),String> {
        if !self.blockers.is_empty() {
            return Err(format!("native reference closure blocked: {}",self.blockers.join("; ")));
        }
        if assignments.len() != self.components.iter().map(Vec::len).sum::<usize>() {
            return Err("native residency assignment does not cover the census".into());
        }
        for component in &self.components {
            let target = assignments.get(&component[0]).ok_or("missing reference component assignment")?;
            if component.iter().any(|id| assignments.get(id) != Some(target)) {
                return Err(format!("native reference component would split: {component:?}"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRelocationReport {
    pub tick: u64,
    pub moved: Vec<(u64,u16,u16)>,
    pub cells: Vec<((u16,u16),u16,u16)>,
    /// Original constructor registration order, checked as local subsequences.
    pub planning_tokens: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeRelocationError {
    Rejected(String),
    Terminal(String),
}

impl std::fmt::Display for NativeRelocationError {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        match self {
            Self::Rejected(reason)=>write!(f,"relocation rejected: {reason}"),
            Self::Terminal(reason)=>write!(f,"relocation is terminal: {reason}"),
        }
    }
}

impl Simulation {
    /// Extends the pointer-expiry inventory with reverse/retained links used
    /// by the existing object snapshot validator. This is a relocation
    /// inventory, not a claim that the expiry index itself is incomplete.
    pub fn federation_relationship_rows(&self) -> Result<Vec<NativeRelationshipRow>,String> {
        if self.has_suspended_frame() || self.object_placement_scope_active() {
            return Err("relationship census requires a committed boundary".into());
        }
        let mut result = Vec::new();
        for (id, actor) in self.substrate.entities.iter_sorted() {
            let evidence = self.residency_row_evidence(id)?;
            let mut refs = evidence.references;
            let stores = self.substrate.object_stores(&self.terrain_objects,&self.projectiles,
                &self.waves,self.map.smudge_grid.as_ref());
            let mut add = |role: &'static str, slot: usize, target: u64| {
                refs.push(NativeReference {role,slot,target,
                    target_kind: stores.kind_of(target).map(|kind|format!("{kind:?}"))});
            };
            for (role,target) in [
                ("tether_partner",actor.seldom.tether.partner()),
                ("controller",actor.seldom.mind_control.controller()),
                ("associated_owner",actor.seldom.slave.owner()),
                ("attached_host",actor.parasite().class().and_then(|p|p.victim())),
                ("attached_actor",actor.parasite().eater()),
                ("bunker_occupant",actor.bunker.occupant()),
                ("drain_target",actor.drain.target()),
                ("drained_by",actor.drain.draining_me()),
                ("drain_animation",actor.drain.anim()),
            ] {
                if let Some(target) = target { add(role,0,target); }
            }
            if let crate::sim::docking::bunker_link::BunkerLink::Installed(target) = actor.bunker.link() {
                add("bunker_link",0,target);
            }
            for (slot,target) in actor.navigation.nav_com_aux().iter().filter_map(|t|t.object_id()).enumerate() { add("aux_navigation",slot,target); }
            for (slot,target) in actor.temporal().references().enumerate() { add("temporal_link",slot,target); }
            for (slot,target) in actor.seldom.airstrike.referenced_ids().enumerate() { add("airstrike_link",slot,target); }
            let mut blockers = Vec::new();
            if evidence.reaches_all_expiries {
                blockers.push("global expiry listener has no exclusive residency contract");
            }
            if self.team_script_vm.team_of(id).is_some() || self.team_script_vm.team_to_rejoin(id).is_some() {
                blockers.push("global team registry has no migration contract");
            }
            result.push(NativeRelationshipRow {id,references:refs,blockers});
        }
        Ok(result)
    }

    /// Observe the idle token registry and reject a token without its native
    /// actor. This is an actor-owned membership, not a shared replica.
    pub fn federation_idle_planning_tokens(&self) -> Result<Vec<u64>, String> {
        let tokens = self.planning.federation_idle_tokens()?;
        if tokens.iter().any(|&id| self.substrate.entities.get(id).is_none()) {
            return Err("planning token lacks resident actor".into());
        }
        Ok(tokens)
    }

    /// Check that every current lane holds exactly its subsequence of the
    /// previously observed order. Without a prior order a bootstrap may
    /// have tokens on only one lane: interleaving cannot be guessed.
    pub fn federation_certify_idle_planning_order(
        workers: &[&Simulation], prior: Option<&[u64]>,
    ) -> Result<Vec<u64>, String> {
        let local = workers.iter().map(|sim| sim.federation_idle_planning_tokens())
            .collect::<Result<Vec<_>, _>>()?;
        let order = match prior {
            Some(prior) => prior.to_vec(),
            None => {
                if local.iter().filter(|tokens| !tokens.is_empty()).count() > 1 {
                    return Err("split planning token order requires prior certificate".into());
                }
                local.iter().flatten().copied().collect()
            }
        };
        let mut residents = BTreeMap::new();
        for (lane, tokens) in local.iter().enumerate() {
            for &id in tokens {
                if residents.insert(id, lane).is_some() {
                    return Err("duplicate native planning token across lanes".into());
                }
            }
        }
        let mut expected = vec![Vec::new(); workers.len()];
        let mut unique = BTreeSet::new();
        for &id in &order {
            let lane = *residents.get(&id).ok_or("missing certified planning token")?;
            if !unique.insert(id) {
                return Err("duplicate certified planning token".into());
            }
            expected[lane].push(id);
        }
        if expected != local {
            return Err("native planning token membership/order differs from certificate".into());
        }
        Ok(order)
    }

    /// Common fail-closed registry gate for relocation, native admission and
    /// receipts. A non-empty unsupported global owner is significant even if
    /// no Foot row points to it (for example a team with no current member).
    /// This is an explicit bounded fixture policy, not an exhaustive census
    /// of global simulation state and not permission to clone such owners.
    pub fn federation_residency_registry_gate(&self) -> Result<(),String> {
        if self.has_suspended_frame() || self.object_placement_scope_active() {
            return Err("registry gate requires a committed native boundary".into());
        }
        if self.federation_identity_inventory()?.values().any(|&kind|kind!="EntityStore") {
            return Err("unsupported non-EntityStore identity registry".into());
        }
        if !self.pending_command_snapshot().is_empty() {
            return Err("worker retains unprocessed command queue without residency contract".into());
        }
        // A native Factory is itself an owning registry even when it holds
        // no current product. Only 12I's exclusive lifecycle authority may
        // run that state; 12H must not migrate/advance independent copies.
        if self.production().factories().holders_insertion_ordered().next().is_some() {
            return Err("global Factory registry requires exclusive lifecycle authority".into());
        }
        if self.team_script_vm.teams_in_order().next().is_some() {
            return Err("global TeamRoster has no exclusive residency contract".into());
        }
        if self.custom_sound_objects().next().is_some() || !self.auto_death_objects.is_empty()
            || self.active_wave_links.iter().next().is_some() {
            return Err("unsupported global sound/auto-death/wave registry".into());
        }
        if self.substrate.hidden_occupation.entry_count()!=0 || self.substrate.air_slots.entry_count()!=0
            || self.substrate.base_reservations.entries().next().is_some() {
            return Err("unsupported non-ground Cell registry".into());
        }
        self.federation_idle_planning_tokens()?;
        self.substrate.occupancy.validate_memberships(&self.substrate.entities)?;
        if self.substrate.miners.records().keys().chain(self.substrate.spawn_managers.records().keys())
            .chain(self.substrate.slave_managers.records().keys()).chain(self.bombs.records().keys())
            .any(|&id|self.substrate.entities.get(id).is_none()) {
            return Err("native manager has no resident entity owner".into());
        }
        Ok(())
    }

    fn federation_manager_signature(&self,id:u64)->String {
        format!("{:?}|{:?}|{:?}|{:?}",self.substrate.miners.get(id),
            self.bombs.record(id),self.substrate.spawn_managers.get(id),self.substrate.slave_managers.get(id))
    }

    /// Move entire reference-closed groups between barrier-held Simulations.
    /// The fixture supports only Foot rows and the existing ground Cell plane.
    /// ALL lanes, actor assignments, cell routes, manager slots and order
    /// registrations are preflighted before changing either actual store.
    /// The source and receiver keep their own allocator, session and RNG.
    pub fn federation_relocate_related_foot(
        workers: &mut [&mut Simulation], assignments: &BTreeMap<u64,u16>,
        cell_leaders: Option<&BTreeMap<(u16,u16),u16>>,
    ) -> Result<NativeRelocationReport,NativeRelocationError> {
        Self::federation_relocate_related_foot_with_planning_order(workers, assignments, cell_leaders, None)
    }

    pub fn federation_relocate_related_foot_with_planning_order(
        workers: &mut [&mut Simulation], assignments: &BTreeMap<u64,u16>,
        cell_leaders: Option<&BTreeMap<(u16,u16),u16>>,
        prior_planning_order: Option<&[u64]>,
    ) -> Result<NativeRelocationReport, NativeRelocationError> {
        let mut committing=false;
        Self::federation_relocate_related_foot_inner(workers,assignments,cell_leaders,prior_planning_order,&mut committing)
            .map_err(|reason|if committing {NativeRelocationError::Terminal(reason)}
                else {NativeRelocationError::Rejected(reason)})
    }

    fn federation_relocate_related_foot_inner(
        workers: &mut [&mut Simulation], assignments: &BTreeMap<u64,u16>,
        cell_leaders: Option<&BTreeMap<(u16,u16),u16>>, prior_planning_order: Option<&[u64]>, committing:&mut bool,
    ) -> Result<NativeRelocationReport,String> {
        let first = workers.first().ok_or("no relocation workers")?;
        let tick = first.session().tick();
        let session = first.federation_numeric_receipt()?.grant.session;
        let dictionary = super::native_namespace::NativeDictionary::from_interner(first.interner())?;
        let mut references = Vec::new();
        let mut origins = BTreeMap::new();
        let mut numeric = BTreeSet::new();
        let mut states = BTreeMap::new();
        let mut cold = BTreeMap::new();
        let mut maps = Vec::new();
        let mut logic = Vec::new();
        let mut display = Vec::new();
        let mut moved = Vec::new();
        let mut cells = Vec::new();
        let mut cell_destinations = BTreeSet::new();
        let mut occupied_cells = BTreeSet::new();
        let mut expected_cells = BTreeMap::new();
        let mut manager_values = BTreeMap::new();
        let mut batches = BTreeMap::<(u16,u16),Vec<u64>>::new();
        let mut expected_rows = BTreeMap::new();
        let mut lane_evidence=Vec::new();
        for (index,sim) in workers.iter().enumerate() {
            let lane = u16::try_from(index).map_err(|_|"too many residency workers")?;
            let receipt = sim.federation_numeric_receipt()?;
            if receipt.grant.lane != lane || receipt.grant.session != session
                || sim.session().tick() != tick || sim.has_suspended_frame()
                || sim.object_placement_scope_active() || sim.idle_sleep.is_on()
                || sim.substrate.next_stable_object_id.federation_lane().is_none_or(|l| usize::from(l.count()) != workers.len())
            {
                return Err("relocation requires all distinct awake lanes at one frontier".into());
            }
            dictionary.validate_exact(sim.interner())?;
            lane_evidence.push((receipt,sim.rng_state(),sim.lifecycle_outputs.len()));
            sim.federation_residency_registry_gate()?;
            let map = sim.federation_capture_native_map()?;
            if !map.globals.fringe.is_empty() || !map.globals.tubes.is_empty() {
                return Err("relocation fixture cannot transfer fringe/tube state".into());
            }
            if let Some(prior) = maps.first() {
                let prior: &super::native_map::NativeMapFrame = prior;
                if map.addressing != prior.addressing || map.globals != prior.globals
                    || map.cells.len() != prior.cells.len()
                { return Err("relocation maps have different geometry".into()); }
                for (a,b) in map.cells.iter().zip(&prior.cells) {
                    let mut normalized = a.clone();
                    normalized.occupants = b.occupants.clone();
                    normalized.raw_ground = b.raw_ground;
                    normalized.raw_deck = b.raw_deck;
                    if normalized != *b { return Err("relocation maps have different static state".into()); }
                }
            }
            maps.push(map);
            logic.push(sim.substrate.logic.clone());
            display.push(sim.substrate.display.clone());
            let frame = sim.federation_capture_native_foot()?;
            if frame.actors.len() != frame.states.len() {
                return Err("relocation fixture requires Foot-only census".into());
            }
            let rows = sim.federation_relationship_rows()?;
            for row in &rows {
                if expected_rows.insert(row.id,row.clone()).is_some() {
                    return Err("duplicate native relationship row".into());
                }
            }
            references.extend(rows);
            let mut local = BTreeMap::new();
            for state in frame.states {
                let id = state.id;
                let target = *assignments.get(&id).ok_or("missing native actor assignment")?;
                let destination = workers.get(usize::from(target)).ok_or("unknown relocation destination")?;
                if origins.insert(id,lane).is_some() || state.numeric_id<=0
                    || !numeric.insert(state.numeric_id) || state.pending_delete
                    || state.on_bridge || state.tube.is_some()
                    || state.layer != crate::sim::movement::locomotor::MovementLayer::Ground
                    || (state.live && (state.limbo || !state.logic || state.display_entries!=1))
                    || (!state.live && (!state.limbo || state.logic || state.display_entries!=0))
                    || sim.substrate.logic.iter().filter(|&other|other==id).count()!=(if state.logic {1} else {0})
                    || !destination.houses.contains_key(&state.house)
                { return Err(format!("unsupported native actor/membership {id}")); }
                local.insert(id,target);
                if target != lane {
                    if destination.substrate.entities.get(id).is_some()
                        || destination.in_logic_vector(id) || destination.substrate.display.layer_of(id).is_some()
                        || destination.substrate.miners.get(id).is_some()
                        || destination.substrate.spawn_managers.get(id).is_some()
                        || destination.substrate.slave_managers.get(id).is_some()
                    {return Err(format!("native destination already owns actor {id}"));}
                    sim.bombs.federation_validate_carrier_move(&destination.bombs,id)?;
                    batches.entry((lane,target)).or_default().push(id);
                    moved.push((id,lane,target));
                }
                manager_values.insert(id,sim.federation_manager_signature(id));
                let actor = sim.substrate.entities.get(id).ok_or("missing actual cold row")?;
                cold.insert(id,format!("{actor:?}"));
                states.insert(id,state);
            }
            let routes=sim.substrate.occupancy.federation_group_cell_routes(
                &sim.substrate.raw_cell_occupation,lane,&local)?;
            for cell in &maps[usize::from(lane)].cells {
                if cell.occupants.is_empty() && cell.raw_ground==(0,None) && cell.raw_deck==(0,None) {continue;}
                let coord=cell.coord();
                let target=routes.get(&coord).copied().unwrap_or(lane);
                if !occupied_cells.insert(coord)
                    || cell_leaders.is_some_and(|leaders|leaders.get(&coord)!=Some(&target))
                {return Err(format!("native Cell {coord:?} has duplicate or wrong target residency"));}
                expected_cells.insert(coord,(target,cell.clone()));
            }
            for (coord,target) in routes {
                let destination = &workers[usize::from(target)];
                if !cell_destinations.insert((target,coord))
                    || !destination.substrate.occupancy.federation_cell_destination_empty(
                        &destination.substrate.raw_cell_occupation,&sim.substrate.raw_cell_occupation,coord)
                    || !maps[usize::from(lane)].cells.iter().any(|cell|cell.coord()==coord)
                {return Err(format!("native Cell route conflict at {coord:?}"));}
                cells.push((coord,lane,target));
            }
        }
        let graph = NativeRelationshipGraph::build(&references)?;
        graph.validate_assignments(assignments)?;
        let planning_tokens = Self::federation_certify_idle_planning_order(
            &workers.iter().map(|sim| &**sim).collect::<Vec<_>>(), prior_planning_order)?;
        let mut next_tokens = vec![Vec::new(); workers.len()];
        for &id in &planning_tokens {
            let target = usize::from(*assignments.get(&id).ok_or("unassigned planning token")?);
            next_tokens.get_mut(target).ok_or("invalid planning token destination")?.push(id);
        }
        if moved.is_empty() {
            if !cells.is_empty() || references.iter().flat_map(|row|&row.references)
                .any(|edge|edge.target_kind.as_deref()!=Some("Entity")) {
                return Err("no-op relocation has unresolved local reference or Cell route".into());
            }
            return Ok(NativeRelocationReport {tick,moved,cells,planning_tokens});
        }
        // Prepare order structures independently of live storage. A failed
        // registration here cannot leave a partially transferred actor.
        for (index,sim) in workers.iter().enumerate() {
            for id in sim.substrate.logic.iter() {
                let target = usize::from(*assignments.get(&id).ok_or("unassigned Logic member")?);
                if index==target {continue;}
                if !logic[index].remove_first(id) || !logic[target].try_register(id,super::ObjectKind::Entity,None)
                    .map_err(|err|format!("native Logic batch preflight: {err:?}"))?
                {return Err("native Logic batch membership conflict".into());}
            }
            let mut members: Vec<_> = sim.substrate.display.members_in_order().collect();
            members.sort_by_key(|&(_,id)|sim.substrate.display.submission_order(id));
            for (layer,id) in members {
                let target = usize::from(*assignments.get(&id).ok_or("unassigned Display member")?);
                if index==target {continue;}
                if !display[index].remove(id) || !display[target].submit(id,Some(layer)) {
                    return Err("native Display batch membership conflict".into());
                }
            }
        }
        // No fallible admission remains beyond this point. All actors and
        // manager payloads move by value. A broken invariant is terminal, not
        // a gameplay retry after any worker has already changed.
        fn pair<'a>(workers: &'a mut [&mut Simulation], a:u16,b:u16)
            -> (&'a mut Simulation,&'a mut Simulation)
        {
            let (a,b) = (usize::from(a),usize::from(b));
            if a<b {
                let (left,right)=workers.split_at_mut(b);
                (&mut *left[a],&mut *right[0])
            } else {
                let (left,right)=workers.split_at_mut(a);
                (&mut *right[0],&mut *left[b])
            }
        }
        *committing=true;
        for ((source,target),ids) in &mut batches {
            ids.sort_unstable();
            let (a,b) = pair(workers,*source,*target);
            a.substrate.entities.relocate_foot_storage(&mut b.substrate.entities,ids)
                .expect("whole-batch storage preflight");
            for &id in ids.iter() {
                if let Some(value)=a.substrate.miners.residency_records().remove(&id) {
                    assert!(b.substrate.miners.residency_records().insert(id,value).is_none());
                }
                if let Some(value)=a.substrate.spawn_managers.residency_records().remove(&id) {
                    assert!(b.substrate.spawn_managers.residency_records().insert(id,value).is_none());
                }
                if let Some(value)=a.substrate.slave_managers.residency_records().remove(&id) {
                    assert!(b.substrate.slave_managers.residency_records().insert(id,value).is_none());
                }
                a.bombs.federation_commit_carrier_move(&mut b.bombs,id);
            }
        }
        for &(coord,source,target) in &cells {
            let (a,b) = pair(workers,source,target);
            a.substrate.occupancy.federation_commit_group_cell(&mut a.substrate.raw_cell_occupation,
                &mut b.substrate.occupancy,&mut b.substrate.raw_cell_occupation,coord);
        }
        for (index,((sim,next_logic),next_display)) in workers.iter_mut().zip(logic).zip(display).enumerate() {
            sim.substrate.logic=next_logic;
            sim.substrate.display=next_display;
            sim.planning.federation_install_idle_tokens(&next_tokens[index]);
            if sim.federation_idle_planning_tokens()? != next_tokens[index] {
                return Err("terminal relocation planning token conservation failure".into());
            }
            sim.substrate.occupancy.restore_memberships(&sim.substrate.entities)
                .expect("preflighted unique native Cell pointers");
            // Derived slots and expiry listener indexes are local to the
            // physical store, not part of the transferred gameplay payload.
            sim.path_batch=None;
            sim.expiry_listeners=Default::default();
            if sim.session().tick()!=tick || (sim.federation_numeric_receipt()?,sim.rng_state(),
                sim.lifecycle_outputs.len())!=lane_evidence[index] {
                return Err("terminal relocation changed clock, allocator, RNG or lifecycle output".into());
            }
            sim.federation_residency_registry_gate()?;
            let frame=sim.federation_capture_native_foot()?;
            for state in frame.states {
                let id=state.id;
                if assignments.get(&id)!=Some(&(index as u16)) || states.remove(&id)!=Some(state)
                    || cold.remove(&id)!=sim.substrate.entities.get(id).map(|a|format!("{a:?}"))
                    || manager_values.remove(&id)!=Some(sim.federation_manager_signature(id))
                {return Err(format!("terminal relocation conservation failure for {id}"));}
            }
            for cell in sim.federation_capture_native_map()?.cells {
                if cell.occupants.is_empty() && cell.raw_ground==(0,None) && cell.raw_deck==(0,None) {continue;}
                if expected_cells.remove(&cell.coord())!=Some((index as u16,cell)) {
                    return Err("terminal relocation Cell conservation failure".into());
                }
            }
            // Target kinds of a formerly foreign reference can change from
            // unresolved to locally resolved. Compare semantic slots/IDs.
            for row in sim.federation_relationship_rows()? {
                let before=expected_rows.remove(&row.id).ok_or("unexpected transferred reference row")?;
                if row.blockers!=before.blockers
                    || row.references.iter().any(|edge|edge.target_kind.as_deref()!=Some("Entity"))
                    || !row.references.iter().map(|r|(r.role,r.slot,r.target))
                    .eq(before.references.iter().map(|r|(r.role,r.slot,r.target)))
                {return Err("terminal relocation reference conservation failure".into());}
            }
        }
        if !states.is_empty() || !cold.is_empty() || !expected_rows.is_empty()
            || !expected_cells.is_empty() || !manager_values.is_empty() {
            return Err("terminal relocation lost actor rows".into());
        }
        moved.sort_unstable();
        cells.sort_unstable();
        Ok(NativeRelocationReport {tick,moved,cells,planning_tokens})
    }
}

// Narrow 12G.2 execution fixture. It is deliberately not a server launch
// option: a full Simulation frame also advances House/trigger/fog authorities,
// which are not yet federated. Only the fixture may copy those read inputs.
#[cfg(any(test, feature = "test-support"))]
pub mod native_worker_tests {
    use super::*;
    use super::super::{ObjectKind,StableIdLane};
    #[cfg(test)]
    use super::super::FrameEffects;
    use super::super::native_namespace::{NativeDictionary,NativeNamespacePlan};
    use crate::sim::house_state::HouseState;
    #[cfg(test)]
    use crate::sim::{command::{Command,CommandEnvelope},occupancy::NativeCellAccess};
    use crate::map::resolved_terrain::SharedCellDummy;
    use crate::rules::{ini_parser::IniFile,ruleset::RuleSet};

    /// Permanent native row + exact isolated cell-envelope handoff. No object
    /// construction, no Limbo/Unlimbo, no clone of a Foot row. Test-only because
    /// the fixture has no external references/managers and no global writers.
    pub fn move_foot(source:&mut Simulation,destination:&mut Simulation,id:u64)
        -> Result<(),String>
    {
        let a=source.federation_numeric_receipt()?;
        let b=destination.federation_numeric_receipt()?;
        if a.grant.session!=b.grant.session || a.grant.lane==b.grant.lane
            || source.session().tick()!=destination.session().tick()
            || source.has_suspended_frame() || destination.has_suspended_frame()
            || source.object_placement_scope_active() || destination.object_placement_scope_active()
            || source.idle_sleep.is_on() || destination.idle_sleep.is_on()
        {return Err("fixture handoff requires distinct committed awake workers".into());}
        NativeDictionary::from_interner(source.interner())?.validate_exact(destination.interner())?;
        let before=source.federation_capture_native_foot()?.states.into_iter().find(|s|s.id==id)
            .ok_or("source Foot missing")?;
        let evidence=source.residency_row_evidence(id)?;
        if !before.live || before.limbo || !before.logic || before.display_entries!=1
            || before.pending_delete || before.tube.is_some() || before.on_bridge
            || before.layer!=crate::sim::movement::locomotor::MovementLayer::Ground
            || evidence.miner || evidence.bomb || evidence.spawn || evidence.slave
            || evidence.capture || evidence.cloak || !evidence.references.is_empty()
            || destination.substrate.entities.get(id).is_some()
            || destination.in_logic_vector(id) || destination.substrate.display.layer_of(id).is_some()
            || !destination.houses.contains_key(&before.house)
            || source.substrate.hidden_occupation.entry_count()!=0
            || destination.substrate.hidden_occupation.entry_count()!=0
            || source.substrate.air_slots.entry_count()!=0
            || destination.substrate.air_slots.entry_count()!=0
            || source.substrate.base_reservations.entries().next().is_some()
            || destination.substrate.base_reservations.entries().next().is_some()
        {return Err("fixture cannot safely move this native Foot/membership".into());}
        // Reject inbound references too, not merely the moving actor's links.
        for sim in [&*source,&*destination] {
            let actors=sim.federation_capture_native_foot()?.actors;
            // Validate stable ID integrity, including stores not projected as Foot.
            if sim.federation_identity_inventory()?.values().any(|&kind|kind!="EntityStore") {
                return Err("fixture has a non-Foot native object store".into());
            }
            for (other,category) in actors {
                if !category.is_foot() || sim.residency_row_evidence(other)?.references.iter().any(|r|r.target==id) {
                    return Err("fixture has unsupported actor or inbound pointer".into());
                }
            }
        }
        let source_map=source.federation_capture_native_map()?;
        let destination_map=destination.federation_capture_native_map()?;
        if source_map.addressing!=destination_map.addressing || source_map.globals!=destination_map.globals
            || source_map.cells.len()!=destination_map.cells.len()
            || !source_map.globals.fringe.is_empty() || !source_map.globals.tubes.is_empty()
        {return Err("fixture native maps do not share the same geometry".into());}
        for (a,b) in source_map.cells.iter().zip(&destination_map.cells) {
            let mut checked=a.clone();
            checked.occupants=b.occupants.clone();
            checked.raw_ground=b.raw_ground;
            checked.raw_deck=b.raw_deck;
            if checked!=*b {return Err("fixture has divergent non-occupancy Cell state".into());}
        }
        let coords=source.substrate.occupancy.federation_isolated_cells(
            &source.substrate.raw_cell_occupation,&destination.substrate.occupancy,
            &destination.substrate.raw_cell_occupation,id)?;
        if coords.iter().any(|coord|!source_map.cells.iter().any(|cell|cell.coord()==*coord)) {
            return Err("fixture cell transfer targets nonallocated Cell".into());
        }
        let mut source_tokens=source.federation_idle_planning_tokens()?;
        let mut destination_tokens=destination.federation_idle_planning_tokens()?;
        if let Some(index)=source_tokens.iter().position(|&token| token==id) {
            source_tokens.remove(index);
            if destination_tokens.contains(&id) { return Err("duplicate receiver planning token".into()); }
            destination_tokens.push(id);
        }
        let layer=source.substrate.display.layer_of(id).ok_or("source display layer missing")?;
        // Reserve Logic insertion before changing any storage. All additional
        // operations have been preflighted. Assertion failures abort the test,
        // which has no external observer or published server frontier.
        if !destination.substrate.logic.try_register(id,ObjectKind::Entity,None)
            .map_err(|err|format!("fixture Logic admission: {err:?}"))? {
            return Err("fixture duplicate Logic member".into());
        }
        source.substrate.entities.relocate_foot_storage(&mut destination.substrate.entities,&[id])
            .expect("preflighted Foot row");
        source.substrate.occupancy.federation_move_isolated_cells(&mut source.substrate.raw_cell_occupation,
            &mut destination.substrate.occupancy,&mut destination.substrate.raw_cell_occupation,id,&coords)
            .expect("preflighted native cell envelope");
        assert!(source.substrate.logic.remove_first(id));
        assert!(source.substrate.display.remove(id));
        assert!(destination.substrate.display.submit(id,Some(layer)));
        source.planning.federation_install_idle_tokens(&source_tokens);
        destination.planning.federation_install_idle_tokens(&destination_tokens);
        for sim in [&mut *source,&mut *destination] {
            sim.substrate.occupancy.restore_memberships(&sim.substrate.entities)?;
            sim.path_batch=None; // local immutable derived job cache; never move stale slots
        }
        let after=destination.federation_capture_native_foot()?.states.into_iter().find(|s|s.id==id)
            .ok_or("destination Foot missing")?;
        if before!=after || source.substrate.entities.get(id).is_some() || source.in_logic_vector(id) {
            return Err("fixture handoff changed native row or duplicated membership".into());
        }
        Ok(())
    }

    #[cfg(test)]
    fn frame(sim:&mut Simulation,rules:&RuleSet,commands:Vec<CommandEnvelope>)
        -> (super::super::native_foot::NativeFootFrame,NativeCellAccess)
    {
        let previous=sim.session().tick();
        let (_,journal)=sim.federation_advance_occupancy_audited_frame(&commands,rules,33,&mut FrameEffects::default())
            .expect("native worker frame");
        assert_eq!(sim.session().tick(),previous+1);
        assert_eq!(journal.access.writes.len(),journal.writes.len());
        (sim.federation_capture_native_foot().expect("native worker Foot census"),journal.access)
    }

    pub fn bootstrap_at(left:(u16,u16),right:(u16,u16))
        -> (Simulation,RuleSet,crate::sim::intern::InternedId,u64,u64,super::super::native_numeric::NativeNumericBootstrap) {
        let rules=RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TESTV\n[TESTV]\nStrength=400\nSpeed=5\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n[Clear]\nBuildable=yes\nTrack=100%\nWheel=100%\n"
        )).unwrap();
        let mut a=Simulation::with_seed(17);
        a.bind_shared_cell_dummy(SharedCellDummy::default());
        a.intern_rule_type_ids(&rules);
        let house=a.intern("Americans");
        let dictionary=NativeDictionary::from_interner(a.interner()).unwrap();
        a.federation_install_namespace(&NativeNamespacePlan{lane:StableIdLane::new(0,2).unwrap(),dictionary}).unwrap();
        crate::sim::arena_fixture::flat_arena(&mut a,&rules);
        a.register_house(HouseState::new(house,0,None,true,0,10));
        a.resolve_type_handles(&rules);
        let mover=a.spawn_object("TESTV",house,left.0,left.1,0,&rules).unwrap();
        let other=a.spawn_object("TESTV",house,right.0,right.1,0,&rules).unwrap();
        let boot=a.federation_seal_numeric_bootstrap(29).unwrap();
        (a,rules,house,mover,other,boot)
    }

    #[cfg(test)]
    fn bootstrap() -> (Simulation,RuleSet,crate::sim::intern::InternedId,u64,u64,super::super::native_numeric::NativeNumericBootstrap) {
        bootstrap_at((14,8),(24,24))
    }

    /// Fixture-only receiver, no actor or manager store cloned. Same native
    /// static geometry, copied House inputs and private Dummy, not a complete
    /// production region session.
    pub fn receiver(a:&Simulation,rules:&RuleSet,boot:super::super::native_numeric::NativeNumericBootstrap)
        -> Simulation {
        let dictionary=NativeDictionary::from_interner(a.interner()).unwrap();
        let mut b=Simulation::with_seed(17);
        b.federation_install_namespace(&NativeNamespacePlan{lane:StableIdLane::new(1,2).unwrap(),dictionary}).unwrap();
        b.federation_admit_numeric_receiver(boot).unwrap();
        // One authored map and one native constructor sequence. Static state
        // is taken from the bootstrap; no live actor store is cloned. Dummy
        // is independently bound for this fixture, not global gameplay.
        b.map=a.map.clone();
        let dummy=SharedCellDummy::default();
        dummy.adopt_prepared_load_state(&a.effective_shared_cell_dummy());
        b.bind_shared_cell_dummy(dummy);
        b.session=a.session.clone();
        // Playfield is stored on Simulation, not WorldMap. Both are native
        // movement inputs; copying only the map omitted the Foot precheck.
        b.set_playfield_bounds_for_test(a.playfield_bounds());
        b.set_playfield_size_height_for_test(a.playfield_size_height());
        b.set_input_delay_ticks(0);
        b.houses=a.houses.clone();
        // Per-House power state is derived from the same authored Houses and
        // retained as global House input, like fog/RNG/houses. The receiver
        // must carry the identical bootstrap census; otherwise the handoff
        // shared-owner power digest diverges on lane 1.
        *b.power_states_mut_for_test()=a.power_states().as_map().clone();
        b.resolve_type_handles(rules);
        b
    }

    #[cfg(test)]
    fn run(parallel:bool) -> Vec<Vec<super::super::native_foot::NativeFootState>> {
        use std::sync::mpsc;
        let (mut a,rules,house,mover,other,boot)=bootstrap();
        let mut b=receiver(&a,&rules,boot);
        move_foot(&mut a,&mut b,other).unwrap();
        let a=std::sync::Mutex::new(a);
        let b=std::sync::Mutex::new(b);
        std::thread::scope(|scope| {
            // Persistent OS workers advance their own Simulation in place.
            // Locks are whole-world custody at the barrier, never per Cell.
            // The coordinator does not touch either live world mid-frame.
            let (txa,rxa)=mpsc::channel::<Vec<CommandEnvelope>>();
            let (txb,rxb)=mpsc::channel::<Vec<CommandEnvelope>>();
            let (outa,ina)=mpsc::channel();
            let (outb,inb)=mpsc::channel();
            let rules_ref=&rules;
            let aw=&a;
            let bw=&b;
            scope.spawn(move || {while let Ok(cmds)=rxa.recv(){
                let report=frame(&mut aw.lock().unwrap(),rules_ref,cmds);
                assert!(outa.send(report).is_ok());
            }});
            scope.spawn(move || {while let Ok(cmds)=rxb.recv(){
                let report=frame(&mut bw.lock().unwrap(),rules_ref,cmds);
                assert!(outb.send(report).is_ok());
            }});
            let mut history=Vec::new();
            let mut crossed=None;
            let mut writes=false;
            let start=a.lock().unwrap().federation_capture_native_foot().unwrap().states[0].world;
            for tick in 1..=240 {
                let ca=if tick==1 {vec![CommandEnvelope::new(house,1,Command::Move{entity_id:mover,target_rx:20,target_ry:8})]}else{vec![]};
                let cb=if tick==1 {vec![CommandEnvelope::new(house,1,Command::Move{entity_id:other,target_rx:27,target_ry:24})]}else{vec![]};
                txa.send(ca).unwrap();
                let next_a=if parallel {
                    txb.send(cb).unwrap();
                    ina.recv().unwrap()
                } else {
                    let next=ina.recv().unwrap();
                    txb.send(cb).unwrap();
                    next
                };
                let next_b=inb.recv().unwrap();
                assert_eq!(next_a.0.tick,tick);
                assert_eq!(next_b.0.tick,tick);
                writes|=!next_a.1.writes.is_empty() || !next_b.1.writes.is_empty();
                let mut states=next_a.0.states;
                states.extend(next_b.0.states);
                if crossed.is_none() && states.iter()
                    .any(|s|s.id==mover&&s.physical_anchor().is_some_and(|p|p.0>=16)){
                    let mut source=a.lock().unwrap();
                    let mut dest=b.lock().unwrap();
                    move_foot(&mut source,&mut dest,mover).unwrap();
                    crossed=Some(tick);
                    states=source.federation_capture_native_foot().unwrap().states;
                    states.extend(dest.federation_capture_native_foot().unwrap().states);
                }
                states.sort_by_key(|s|s.id);
                assert_eq!(states.len(),2);
                assert_eq!(states.iter().map(|s|s.id).collect::<std::collections::BTreeSet<_>>().len(),2);
                history.push(states);
            }
            drop(txa);drop(txb);
            let cross=crossed.expect("actual native locomotor never crossed the seam");
            assert!(writes,"no native occupation writer was observed");
            assert!(cross<240 && a.lock().unwrap().entities().get(mover).is_none()
                && b.lock().unwrap().entities().get(mover).is_some());
            let moved=history.last().unwrap().iter().find(|s|s.id==mover).unwrap();
            assert_ne!(moved.world,start);
            assert_ne!(history[cross as usize-1].iter().find(|s|s.id==mover).unwrap().world,moved.world,
                "receiver never advanced the migrated native pose");
            history
        })
    }

    #[test]
    fn relationship_closure_includes_transitive_inbound_edges_and_rejects_missing_targets() {
        let edge = |target| NativeReference {role:"fixture",slot:0,target,target_kind:None};
        let rows=vec![
            NativeRelationshipRow{id:3,references:vec![edge(2)],blockers:vec![]},
            NativeRelationshipRow{id:1,references:vec![],blockers:vec![]},
            NativeRelationshipRow{id:2,references:vec![edge(1)],blockers:vec![]},
            NativeRelationshipRow{id:4,references:vec![],blockers:vec![]},
        ];
        let graph=NativeRelationshipGraph::build(&rows).unwrap();
        assert_eq!(graph.components(),&[vec![1,2,3],vec![4]]);
        assert!(graph.validate_assignments(&BTreeMap::from([(1,0),(2,1),(3,1),(4,2)])).is_err());
        assert!(graph.validate_assignments(&BTreeMap::from([(1,1),(2,1),(3,1),(4,2)])).is_ok());
        assert!(graph.validate_assignments(&BTreeMap::from([(1,1),(2,1),(3,1),(5,2)])).is_err());
        let mut missing=rows.clone();
        missing[0].references.push(edge(99));
        let graph=NativeRelationshipGraph::build(&missing).unwrap();
        assert_eq!(graph.blockers().len(),1);
        assert!(graph.validate_assignments(&BTreeMap::from([(1,1),(2,1),(3,1),(4,2)])).is_err());
        let mut duplicate=rows;
        duplicate.push(duplicate[0].clone());
        assert!(NativeRelationshipGraph::build(&duplicate).is_err());
    }

    #[test]
    fn related_native_batch_rejects_partial_closure_then_moves_actual_rows_and_managers() {
        let (mut a,rules,house,left,right,boot)=bootstrap();
        let mut b=receiver(&a,&rules,boot);
        // This association is carried by the actor on one side only.
        a.substrate.entities.get_mut_for_test(right).unwrap().attach_tether(left);
        let record=Bomb::planted(left,house,0,123,None,None,false);
        a.bombs.insert_for_test(right,record.clone());
        let type_ref=a.entities().get(right).unwrap().type_ref();
        let miner=Miner::new(crate::sim::miner::MinerKind::War,&crate::sim::miner::MinerConfig::default(),17);
        let spawn=SpawnManagerState::constructed(type_ref,None,30,45,0,vec![],0,12);
        let slave=SlaveManager::new(type_ref,[Some(left)],40,50,0);
        a.substrate.miners.residency_records().insert(right,miner.clone());
        a.substrate.spawn_managers.residency_records().insert(right,spawn.clone());
        a.substrate.slave_managers.residency_records().insert(right,slave.clone());
        let (ha,hb)=(a.state_hash(),b.state_hash());
        let (ida,idb)=(a.federation_numeric_receipt().unwrap(),b.federation_numeric_receipt().unwrap());
        let before=a.federation_capture_native_foot().unwrap().states;
        let before_map=a.federation_capture_native_map().unwrap().cells;
        assert!(Simulation::federation_relocate_related_foot(&mut [&mut a,&mut b],
            &BTreeMap::from([(left,0),(right,1)]),None).is_err());
        assert_eq!((ha,hb),(a.state_hash(),b.state_hash()));
        assert_eq!(a.bombs.record(right),Some(&record));
        assert_eq!(a.bomb_observation(10).carriers,vec![right]);
        // The supplied Cell lease is deliberately wrong. Even a complete
        // object assignment must not mutate or partially publish a batch.
        assert!(Simulation::federation_relocate_related_foot(&mut [&mut a,&mut b],
            &BTreeMap::from([(left,1),(right,1)]),Some(&BTreeMap::new())).is_err());
        assert_eq!((ha,hb),(a.state_hash(),b.state_hash()));
        let report=Simulation::federation_relocate_related_foot(&mut [&mut a,&mut b],
            &BTreeMap::from([(left,1),(right,1)]),None).unwrap();
        assert_eq!(report.moved,vec![(left,0,1),(right,0,1)]);
        assert!(!report.cells.is_empty());
        assert!(a.entities().is_empty());
        assert!(a.bombs.record(right).is_none());
        assert!(a.bomb_observation(10).carriers.is_empty());
        assert_eq!(b.bombs.record(right),Some(&record));
        assert_eq!(b.substrate.miners.get(right),Some(&miner));
        assert_eq!(b.substrate.spawn_managers.get(right),Some(&spawn));
        assert_eq!(b.substrate.slave_managers.get(right),Some(&slave));
        assert!(a.substrate.miners.get(right).is_none());
        assert!(a.substrate.spawn_managers.get(right).is_none());
        assert!(a.substrate.slave_managers.get(right).is_none());
        assert_eq!(b.bomb_observation(10).carriers,vec![right]);
        assert_eq!(b.federation_capture_native_foot().unwrap().states,before);
        assert_eq!(b.federation_capture_native_map().unwrap().cells,before_map);
        assert_eq!((ida,idb),(a.federation_numeric_receipt().unwrap(),b.federation_numeric_receipt().unwrap()));
        // Move back without replacing manager records or advancing clocks.
        Simulation::federation_relocate_related_foot(&mut [&mut a,&mut b],
            &BTreeMap::from([(left,0),(right,0)]),None).unwrap();
        assert_eq!(a.bombs.record(right),Some(&record));
        assert_eq!(a.substrate.miners.get(right),Some(&miner));
        assert_eq!(a.substrate.spawn_managers.get(right),Some(&spawn));
        assert_eq!(a.substrate.slave_managers.get(right),Some(&slave));
        assert_eq!(a.federation_capture_native_foot().unwrap().states,before);
        assert!(b.entities().is_empty());
        assert_eq!(a.session().tick(),0);
        assert_eq!(b.session().tick(),0);
    }

    #[test]
    fn native_planning_token_order_survives_split_merge_and_rejects_unproven_custody() {
        let (mut a,rules,_,left,right,boot)=bootstrap_at((6,8),(26,24));
        let mut b=receiver(&a,&rules,boot);
        let original=a.federation_idle_planning_tokens().unwrap();
        assert_eq!(original,vec![left,right],"both native constructors register their tokens");
        assert!(b.federation_idle_planning_tokens().unwrap().is_empty());
        assert_eq!(a.playfield_bounds(),b.playfield_bounds());
        assert_eq!(a.playfield_size_height(),b.playfield_size_height());
        // Move the FIRST registered token away; appending it on merge
        // would incorrectly reverse the original constructor order.
        let split=BTreeMap::from([(left,1),(right,0)]);
        let report=Simulation::federation_relocate_related_foot(&mut [&mut a,&mut b],&split,None).unwrap();
        assert_eq!(report.planning_tokens,original);
        assert_eq!(a.federation_idle_planning_tokens().unwrap(),vec![right]);
        assert_eq!(b.federation_idle_planning_tokens().unwrap(),vec![left]);
        assert!(Simulation::federation_certify_idle_planning_order(&[&a,&b],None).is_err());
        assert!(Simulation::federation_certify_idle_planning_order(&[&a,&b],Some(&[left,left])).is_err());
        let prior=(a.state_hash(),b.state_hash());
        let merge=BTreeMap::from([(left,0),(right,0)]);
        assert!(Simulation::federation_relocate_related_foot_with_planning_order(
            &mut [&mut a,&mut b],&merge,None,Some(&[left])).is_err());
        assert_eq!((a.state_hash(),b.state_hash()),prior);
        let report=Simulation::federation_relocate_related_foot_with_planning_order(
            &mut [&mut a,&mut b],&merge,None,Some(&original)).unwrap();
        assert_eq!(report.planning_tokens,original);
        assert_eq!(a.federation_idle_planning_tokens().unwrap(),original);
        assert!(b.federation_idle_planning_tokens().unwrap().is_empty());
        super::super::planning::start_empty_planning_path_for_test(&mut a.planning,left);
        let before=(a.state_hash(),b.state_hash());
        assert!(Simulation::federation_relocate_related_foot_with_planning_order(
            &mut [&mut a,&mut b],&split,None,Some(&original)).is_err());
        assert_eq!((a.state_hash(),b.state_hash()),before,"active graph must not be cleared");
    }

    #[test]
    fn related_batch_preserves_suspended_row_without_fabricating_cell_or_logic_membership() {
        let (mut a,rules,_,left,right,boot)=bootstrap();
        let mut b=receiver(&a,&rules,boot);
        let _=a.techno_limbo_with_rules(right,&rules);
        a.substrate.entities.get_mut_for_test(right).unwrap().attach_tether(left);
        let before=a.federation_capture_native_foot().unwrap().states;
        let suspended=before.iter().find(|state|state.id==right).unwrap();
        assert!(suspended.limbo && !suspended.live && !suspended.logic && suspended.display_entries==0);
        Simulation::federation_relocate_related_foot(&mut [&mut a,&mut b],
            &BTreeMap::from([(left,1),(right,1)]),None).unwrap();
        assert_eq!(b.federation_capture_native_foot().unwrap().states,before);
        assert!(a.entities().is_empty());
        assert!(!b.in_logic_vector(right));
    }

    #[test]
    fn monolithic_native_pose_control_for_isolated_movement() {
        let regional=run(false);
        let (mut sim,rules,house,mover,other,_)=bootstrap();
        for (i,expected) in regional.iter().enumerate() {
            let commands=if i==0 {vec![
                CommandEnvelope::new(house,1,Command::Move{entity_id:mover,target_rx:20,target_ry:8}),
                CommandEnvelope::new(house,1,Command::Move{entity_id:other,target_rx:27,target_ry:24})
            ]}else{vec![]};
            let (actual,_)=frame(&mut sim,&rules,commands);
            assert_eq!(actual.states.len(),expected.len());
            for (actual,expected) in actual.states.iter().zip(expected) {
                assert_eq!((actual.id,actual.numeric_id,actual.world,actual.nav),
                    (expected.id,expected.numeric_id,expected.world,expected.nav),
                    "monolithic/regional movement first diverged at {}",i+1);
            }
        }
    }

    #[test]
    fn distinct_native_workers_move_a_real_foot_then_continue_on_receiver() {
        assert_eq!(run(false),run(true),"same partition serial/parallel native Foot history differs");
    }
}
