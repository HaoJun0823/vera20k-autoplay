//! First spatial federation ownership/phase contract. This is not a second
//! simulation, does not mutate native state, and does not publish frame commits.
//! The future coordinator must own the actual native stores and use these
//! checks before publishing an independently validated native transaction.

use std::collections::{BTreeMap, BTreeSet};

use super::Simulation;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RegionId(pub u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnershipEpoch(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhaseStamp {
    pub frame: u64,
    pub epoch: OwnershipEpoch,
    /// Native ordered phase ordinal supplied by the coordinator, not a tick.
    pub phase: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContractError {
    InvalidEpoch,
    InvalidRegion,
    InvalidActor,
    DuplicateActor,
    UnknownRegion,
    UnknownActor,
    UnsupportedNativeState,
    InvalidBoundary,
    WrongStamp,
    DuplicateReceipt,
    WrongWorkset,
    MissingReceipt,
    CrossOwnerWrite,
    Poisoned,
}

/// Immutable directory for one ownership epoch. Creating it is validation of
/// an assignment, not a transfer of the entity store or authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerDirectory {
    epoch: OwnershipEpoch,
    regions: BTreeSet<RegionId>,
    owners: BTreeMap<u64, RegionId>,
}

impl OwnerDirectory {
    pub fn new(
        epoch: OwnershipEpoch,
        regions: impl IntoIterator<Item = RegionId>,
        assignments: impl IntoIterator<Item = (u64, RegionId)>,
    ) -> Result<Self, ContractError> {
        if epoch.0 == 0 { return Err(ContractError::InvalidEpoch); }
        let mut unique = BTreeSet::new();
        for region in regions {
            if !unique.insert(region) { return Err(ContractError::InvalidRegion); }
        }
        if unique.len() < 2 { return Err(ContractError::InvalidRegion); }
        let mut owners = BTreeMap::new();
        for (actor, region) in assignments {
            if actor == 0 { return Err(ContractError::InvalidActor); }
            if !unique.contains(&region) { return Err(ContractError::UnknownRegion); }
            if owners.insert(actor, region).is_some() {
                return Err(ContractError::DuplicateActor);
            }
        }
        Ok(Self { epoch, regions: unique, owners })
    }

    pub fn epoch(&self) -> OwnershipEpoch { self.epoch }

    pub fn regions(&self) -> impl Iterator<Item = RegionId> + '_ {
        self.regions.iter().copied()
    }

    pub fn owner(&self, actor: u64) -> Option<RegionId> {
        self.owners.get(&actor).copied()
    }

    pub fn actors(&self) -> impl Iterator<Item = (u64, RegionId)> + '_ {
        self.owners.iter().map(|(&id, &region)| (id, region))
    }

    /// Audit the existing native store at a frame boundary. This merely
    /// proposes a vertical split of current live map entities. Limbo/death/
    /// off-map rows require explicit ownership rules, so refuse instead of
    /// silently omitting them. Other registries, footprint/target closure
    /// and region transfer are NOT certified by this read-only audit.
    pub fn propose_native_vertical_split(
        sim: &Simulation, epoch: OwnershipEpoch, seam_x: u16,
    ) -> Result<Self, ContractError> {
        let terrain = sim.resolved_terrain().ok_or(ContractError::InvalidBoundary)?;
        if seam_x == 0 || seam_x >= terrain.width() {
            return Err(ContractError::InvalidBoundary);
        }
        if sim.has_suspended_frame() {
            return Err(ContractError::UnsupportedNativeState);
        }
        let mut assignments = Vec::new();
        for (id, entity, hot) in sim.entities().iter_with_hot() {
            let x = entity.position.rx();
            let y = entity.position.ry();
            if !hot.is_alive() || !hot.status().is_active() || hot.status().in_limbo()
                || !hot.status().in_playfield()
                || x >= terrain.width() || y >= terrain.height()
            {
                return Err(ContractError::UnsupportedNativeState);
            }
            assignments.push((id, RegionId(u16::from(x >= seam_x))));
        }
        Self::new(epoch, [RegionId(0), RegionId(1)], assignments)
    }
}

/// Explicit workset for a single candidate parallel phase. The caller must
/// derive it from the native eligible turn set, not all live entities.
/// The contract cannot by itself establish that a phase is independent.
#[derive(Debug)]
pub struct PhaseReceipts<'a> {
    directory: &'a OwnerDirectory,
    stamp: PhaseStamp,
    work: BTreeMap<RegionId, BTreeSet<u64>>,
    received: BTreeMap<RegionId, Receipt>,
    poisoned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub stamp: PhaseStamp,
    pub region: RegionId,
    /// Exactly one visit per planned actor, no foreign visit.
    pub visited: Vec<u64>,
    /// Actor mutations declared by this worker. Cross-region effects must
    /// instead enter a native ordered-resolution corridor (not this receipt).
    pub writes: Vec<u64>,
}

impl<'a> PhaseReceipts<'a> {
    pub fn begin(
        directory: &'a OwnerDirectory, stamp: PhaseStamp,
        workset: impl IntoIterator<Item = u64>,
    ) -> Result<Self, ContractError> {
        if stamp.epoch != directory.epoch || stamp.frame == 0 {
            return Err(ContractError::WrongStamp);
        }
        // Every region, including one with no work, must acknowledge the phase.
        let mut work: BTreeMap<_, BTreeSet<_>> = directory.regions.iter()
            .map(|&region| (region, BTreeSet::new())).collect();
        for id in workset {
            let region = directory.owner(id).ok_or(ContractError::UnknownActor)?;
            if !work.get_mut(&region).expect("validated owner").insert(id) {
                return Err(ContractError::DuplicateActor);
            }
        }
        Ok(Self { directory, stamp, work, received: BTreeMap::new(), poisoned: false })
    }

    fn validate(&self, receipt: &Receipt) -> Result<(), ContractError> {
        if receipt.stamp != self.stamp { return Err(ContractError::WrongStamp); }
        let planned = self.work.get(&receipt.region).ok_or(ContractError::UnknownRegion)?;
        if self.received.contains_key(&receipt.region) {
            return Err(ContractError::DuplicateReceipt);
        }
        let visited: BTreeSet<_> = receipt.visited.iter().copied().collect();
        if visited.len() != receipt.visited.len() || &visited != planned {
            return Err(ContractError::WrongWorkset);
        }
        let mut writes = BTreeSet::new();
        for &id in &receipt.writes {
            if self.directory.owner(id) != Some(receipt.region) {
                return Err(ContractError::CrossOwnerWrite);
            }
            if !planned.contains(&id) || !writes.insert(id) {
                return Err(ContractError::WrongWorkset);
            }
        }
        Ok(())
    }

    /// A rejected, stale or duplicate reply poisons the transaction. No
    /// retry can hide a possibly-partial native mutation.
    pub fn accept(&mut self, receipt: Receipt) -> Result<(), ContractError> {
        if self.poisoned { return Err(ContractError::Poisoned); }
        if let Err(error) = self.validate(&receipt) {
            self.poisoned = true;
            return Err(error);
        }
        self.received.insert(receipt.region, receipt);
        Ok(())
    }

    pub fn abort(&mut self) { self.poisoned = true; }

    /// Completeness check only. Returns receipts in deterministic region ID
    /// order, NOT a gameplay effect order or a committed native frame.
    /// Ordered resolution, global effects, hash and commit remain outside.
    pub fn finish(self) -> Result<Vec<Receipt>, ContractError> {
        if self.poisoned { return Err(ContractError::Poisoned); }
        if self.received.len() != self.work.len() {
            return Err(ContractError::MissingReceipt);
        }
        Ok(self.received.into_values().collect())
    }
}

#[cfg(all(test, tests_sim_world_p_s))]
mod tests {
    use super::*;
    const A: RegionId = RegionId(0);
    const B: RegionId = RegionId(1);
    const STAMP: PhaseStamp = PhaseStamp { frame: 12, epoch: OwnershipEpoch(1), phase: 2 };

    fn directory() -> OwnerDirectory {
        OwnerDirectory::new(STAMP.epoch, [A, B], [(11, A), (12, B)]).unwrap()
    }

    fn receipt(region: RegionId, id: u64) -> Receipt {
        Receipt { stamp: STAMP, region, visited: vec![id], writes: vec![id] }
    }

    #[test]
    fn spatial_directory_rejects_duplicate_or_unknown_owner() {
        assert_eq!(OwnerDirectory::new(STAMP.epoch, [A,B], [(11,A),(11,B)]),
            Err(ContractError::DuplicateActor));
        assert_eq!(OwnerDirectory::new(STAMP.epoch, [A,B], [(11,RegionId(9))]),
            Err(ContractError::UnknownRegion));
        assert_eq!(OwnerDirectory::new(OwnershipEpoch(0), [A,B], [(11,A)]),
            Err(ContractError::InvalidEpoch));
    }

    #[test]
    fn spatial_phase_receipt_order_is_independent_of_arrival() {
        let dir = directory();
        let run = |reverse| {
            let mut phase = PhaseReceipts::begin(&dir, STAMP, [11,12]).unwrap();
            let (a,b) = (receipt(A,11), receipt(B,12));
            if reverse { phase.accept(b).unwrap(); phase.accept(a).unwrap(); }
            else { phase.accept(a).unwrap(); phase.accept(b).unwrap(); }
            phase.finish().unwrap()
        };
        assert_eq!(run(false), run(true));
        assert_eq!(run(false)[0].region, A);
    }

    #[test]
    fn spatial_phase_rejects_stale_duplicate_and_cross_owner_receipts() {
        let dir = directory();
        for error in [ContractError::WrongStamp, ContractError::CrossOwnerWrite,
                      ContractError::WrongWorkset, ContractError::DuplicateReceipt] {
            let mut phase = PhaseReceipts::begin(&dir, STAMP, [11,12]).unwrap();
            let mut bad = receipt(A,11);
            match error {
                ContractError::WrongStamp => bad.stamp.epoch = OwnershipEpoch(2),
                ContractError::CrossOwnerWrite => bad.writes = vec![12],
                ContractError::WrongWorkset => bad.visited = vec![11,11],
                ContractError::DuplicateReceipt => phase.accept(bad.clone()).unwrap(),
                _ => unreachable!(),
            }
            assert_eq!(phase.accept(bad), Err(error));
            assert_eq!(phase.accept(receipt(B,12)), Err(ContractError::Poisoned));
            assert_eq!(phase.finish(), Err(ContractError::Poisoned));
        }
    }

    #[test]
    fn spatial_phase_needs_every_region_even_an_empty_one() {
        let dir = directory();
        let mut phase = PhaseReceipts::begin(&dir, STAMP, [11]).unwrap();
        phase.accept(receipt(A,11)).unwrap();
        assert_eq!(phase.finish(), Err(ContractError::MissingReceipt));
        let mut phase = PhaseReceipts::begin(&dir, STAMP, [11]).unwrap();
        phase.accept(receipt(A,11)).unwrap();
        phase.accept(Receipt { stamp: STAMP, region: B, visited: vec![], writes: vec![] }).unwrap();
        assert_eq!(phase.finish().unwrap().len(), 2);
        let mut phase = PhaseReceipts::begin(&dir, STAMP, [11]).unwrap();
        phase.abort();
        assert_eq!(phase.finish(), Err(ContractError::Poisoned));
    }
}
