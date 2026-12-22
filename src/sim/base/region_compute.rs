// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Shared bounded, order-restoring compute scheduler. The owner classifier
//! runs outside the pool; workers receive only immutable inputs and a
//! detached Dummy scope. No subsystem authority is transferred.
use crate::map::resolved_terrain::{DetachedRun, SharedCellDummy};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionComputeBatch {
    pub owner: Option<u16>,
    pub decisions: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionComputeReceipt {
    pub candidates: usize,
    pub batches: Vec<RegionComputeBatch>,
}

/// Pure compute on region chunks, then scatter every produced decision into
/// its original index exactly once. No worker executes the classifier,
/// publishes an audit event, or touches a native mutable store.
pub fn compute_by_region<T: Send>(
    owners: &[Option<u16>], width: usize, dummy: &SharedCellDummy,
    compute: impl Fn(&mut DetachedRun, usize) -> T + Sync,
) -> (Vec<T>, RegionComputeReceipt) {
    assert!(width > 0);
    let mut grouped = BTreeMap::<Option<u16>, Vec<usize>>::new();
    for (index, &owner) in owners.iter().enumerate() {
        grouped.entry(owner).or_default().push(index);
    }
    let work: Vec<_> = grouped.iter().flat_map(|(&owner, indices)| {
        indices.chunks(width).map(move |chunk| (owner, chunk))
    }).collect();
    let answers = crate::sim::parallel::map(&work, |&(owner, chunk)| {
        let mut detached = dummy.detach();
        let rows: Vec<_> = chunk.iter().map(|&index| (index, compute(&mut detached,index))).collect();
        (RegionComputeBatch { owner, decisions: rows.len() }, rows)
    });
    let mut report = RegionComputeReceipt { candidates: owners.len(), batches: Vec::new() };
    let mut ordered: Vec<Option<T>> = (0..owners.len()).map(|_| None).collect();
    for (batch, rows) in answers {
        for (index, decision) in rows {
            assert!(ordered[index].replace(decision).is_none(), "duplicate region decision");
        }
        report.batches.push(batch);
    }
    (ordered.into_iter().map(|entry| entry.expect("missing region decision")).collect(), report)
}
