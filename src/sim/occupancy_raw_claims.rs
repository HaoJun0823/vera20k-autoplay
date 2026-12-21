// SPDX-License-Identifier: GPL-3.0-only
//! Conflict components of real raw-occupation pages. A vehicle's multiple
//! reservation cells are admitted atomically by one job, never independently.
use super::{Cell, Region, Page, OccupancyCells, region};
use super::super::{
    RawCellOccupation, RawCellOccupationGrid, MovementLayer, InternedId,
    VEHICLE_OCCUPATION_BIT, raw_walk_head_blocked, raw_vehicle_claim_blocked,
};
use std::collections::{BTreeMap, BTreeSet};

type Plane = (Cell, MovementLayer);

#[derive(Clone, Copy, Debug, Default)]
pub struct RegionClaimStats {
    pub regions: usize,
    pub cells: usize,
    pub batches: u64,
    pub worker_batches: u64,
    pub jobs: u64,
    pub largest_job: usize,
    pub requests: u64,
    pub serial_candidates: u64,
    pub single_component_runs: u64,
    pub accepted: u64,
    pub rejected: u64,
    pub boundary_requests: u64,
    pub joint_batches: u64,
    pub joint_jobs: u64,
    pub joint_requests: u64,
    pub joint_accepted: u64,
}

#[derive(Clone, Copy, Debug)]
pub enum RegionClaim {
    Infantry {
        clear: Plane, clear_mask: u8, head: Plane, head_mask: u8,
        owner: InternedId, blocked: bool,
    },
    Vehicle {
        claim: Plane, handoff: Option<Plane>, corner: Option<Plane>,
        unmark_start: Option<Plane>, unmark_handoff: Option<Plane>,
        ares_form: bool, blocked: bool,
    },
}

#[derive(Clone, Copy)]
struct Edit {
    plane: Plane,
    mask: u8,
    owner: Option<InternedId>,
    put: bool,
}

impl RegionClaim {
    fn cells(self, mut visit: impl FnMut(Cell)) {
        match self {
            Self::Infantry { clear, head, .. } => {
                visit(clear.0); visit(head.0);
            }
            Self::Vehicle { claim, handoff, corner, unmark_start, unmark_handoff, .. } => {
                for (at, _) in [Some(claim), handoff, corner, unmark_start, unmark_handoff].into_iter().flatten() {
                    visit(at);
                }
            }
        }
    }

    fn first(self) -> Cell {
        match self {
            Self::Infantry { head, .. } => head.0,
            Self::Vehicle { claim, .. } => claim.0,
        }
    }

    fn admit(self, read: impl Fn(Plane) -> (u8, Option<InternedId>), claimed: &BTreeSet<Cell>) -> bool {
        match self {
            Self::Infantry { head, head_mask, owner, blocked, .. } => {
                let (bits, held_owner) = read(head);
                let ground = if head.1 == MovementLayer::Bridge {
                    read((head.0, MovementLayer::Ground)).0
                } else { bits };
                !blocked && !claimed.contains(&head.0)
                    && !raw_walk_head_blocked(bits, ground, held_owner, head_mask, owner)
            }
            Self::Vehicle { claim, handoff, corner, blocked, .. } => {
                !blocked && [Some(claim), handoff, corner].into_iter().flatten().all(|plane|
                    !claimed.contains(&plane.0) && !raw_vehicle_claim_blocked(read(plane).0))
            }
        }
    }

    fn reserve(self, claimed: &mut BTreeSet<Cell>) {
        if let Self::Vehicle { claim, handoff, corner, .. } = self {
            claimed.extend([Some(claim), handoff, corner].into_iter().flatten().map(|p| p.0));
        }
    }

    // Same raw writes as the ordered path. Ares last-plane state is set by
    // the final Mark and consumed by the first Clear. The actor replay still
    // performs the actual entity-side AltOccupation writes.
    fn edits(self, mut visit: impl FnMut(Edit)) {
        match self {
            Self::Infantry { clear, clear_mask, head, head_mask, owner, .. } => {
                visit(Edit { plane: clear, mask: clear_mask, owner: Some(owner), put: false });
                if head_mask != 0 {
                    visit(Edit { plane: head, mask: head_mask, owner: Some(owner), put: true });
                }
            }
            Self::Vehicle { claim, handoff, unmark_start, unmark_handoff, ares_form, .. } => {
                for plane in handoff.into_iter().chain([claim]) {
                    visit(Edit { plane, mask: VEHICLE_OCCUPATION_BIT, owner: None, put: true });
                }
                let mut last = ares_form.then_some(claim.1);
                for (at, layer) in unmark_start.into_iter().chain(unmark_handoff) {
                    let previous = last.take();
                    // Original order is deck Clear followed by ground Clear.
                    for plane in [MovementLayer::Bridge, MovementLayer::Ground] {
                        if layer == plane || previous == Some(plane) {
                            visit(Edit { plane: (at, plane), mask: VEHICLE_OCCUPATION_BIT, owner: None, put: false });
                        }
                    }
                }
            }
        }
    }
}

fn read_cell(cell: Option<&RawCellOccupation>, layer: MovementLayer) -> (u8, Option<InternedId>) {
    cell.map_or((0, None), |c| match layer {
        MovementLayer::Ground => (c.ground, c.ground_infantry_owner),
        MovementLayer::Bridge => (c.deck, c.deck_infantry_owner),
        _ => (0, None),
    })
}

fn apply(page: &mut Page<RawCellOccupation>, edit: Edit, reset: bool) {
    let (at, layer) = edit.plane;
    let update = |c: &mut RawCellOccupation| {
        if edit.owner.is_some() {
            c.write(layer, edit.mask, if edit.put { edit.owner } else { None }, edit.put, true, reset);
        } else {
            let bits = if layer == MovementLayer::Bridge { &mut c.deck } else { &mut c.ground };
            if edit.put { *bits |= edit.mask; } else { *bits &= !edit.mask; }
        }
    };
    if edit.put {
        update(page.entry(at).or_default());
    } else if let Some(cell) = page.get_mut(&at) {
        update(cell);
        if cell.ground == 0 && cell.deck == 0
            && cell.ground_infantry_owner.is_none() && cell.deck_infantry_owner.is_none() {
            page.remove(&at);
        }
    }
}

fn root(parents: &mut [usize], i: usize) -> usize {
    let mut node = i;
    while parents[node] != node { node = parents[node]; }
    let mut current = i;
    while parents[current] != current {
        let next = parents[current];
        parents[current] = node;
        current = next;
    }
    node
}

struct Job<T> {
    pages: BTreeMap<Region, Page<RawCellOccupation>>,
    requests: Vec<(usize, RegionClaim, Option<T>)>,
    answers: Vec<(usize, bool)>,
}
impl<T> Default for Job<T> {
    fn default() -> Self {
        Self { pages: BTreeMap::new(), requests: Vec::new(), answers: Vec::new() }
    }
}

pub(in crate::sim::occupancy) fn commit(grid: &mut RawCellOccupationGrid, requests: &[RegionClaim]) -> Option<Vec<bool>> {
    commit_with::<()>(grid, requests, None, |_| {})
}

/// Optional disjoint actor row accompanying each raw request. Only accepted
/// requests execute their row edit, inside the same conflict-component job.
pub(in crate::sim::occupancy) fn commit_with<T: Send>(
    grid: &mut RawCellOccupationGrid,
    requests: &[RegionClaim],
    payloads: Option<Vec<T>>,
    apply_actor: impl Fn(T) + Sync,
) -> Option<Vec<bool>> {
    assert!(payloads.as_ref().is_none_or(|rows| rows.len() == requests.len()));
    // Conservatively include all possible raw reservation inputs before
    // splitting conflict components; even a refused claim read native bits.
    if grid.entry_dirty.audit.is_some() {
        for &request in requests {
            request.cells(|at|grid.entry_dirty.audit_access(Some(at),false));
        }
    }
    let joint = payloads.is_some();
    let RawCellOccupationGrid {
        cells, writes, entry_dirty, counts_infantry, region_claim_stats: stats, ..
    } = grid;
    let OccupancyCells::Regional(storage) = cells else {
        unreachable!("region claim mode required")
    };
    if requests.len() < 64 {
        stats.serial_candidates += requests.len() as u64;
        return None;
    }
    let mut directory = BTreeMap::<Region, usize>::new();
    let mut parents = Vec::new();
    // Build all nodes before union (no further insertion).
    for &request in requests {
        request.cells(|at| {
            directory.entry(region(at)).or_insert_with(|| {
                let index = parents.len();
                parents.push(index);
                index
            });
        });
    }
    let mut boundary_requests = 0;
    for &request in requests {
        let first = region(request.first());
        let mut boundary = false;
        request.cells(|at| {
            let r = region(at);
            boundary |= r != first;
            let a = root(&mut parents, directory[&first]);
            let b = root(&mut parents, directory[&r]);
            parents[a.max(b)] = a.min(b);
        });
        boundary_requests += u64::from(boundary);
    }
    let components: BTreeSet<_> = directory.values().map(|&i| root(&mut parents, i)).collect();
    // No multi-region speedup is possible when the whole batch is coupled.
    // Leave every byte untouched and let the original ordered pass do it.
    if components.len() < 2 {
        stats.single_component_runs += 1;
        stats.serial_candidates += requests.len() as u64;
        return None;
    }
    stats.batches += 1;
    stats.requests += requests.len() as u64;
    stats.boundary_requests += boundary_requests;
    let mut by_component = BTreeMap::<usize, Job<T>>::new();
    for (r, index) in &directory {
        by_component.entry(root(&mut parents, *index)).or_default().pages
            .insert(*r, storage.pages.remove(r).unwrap_or_default());
    }
    let mut payloads = payloads.map(Vec::into_iter);
    for (index, &request) in requests.iter().enumerate() {
        let group = root(&mut parents, directory[&region(request.first())]);
        by_component.get_mut(&group).expect("claim component").requests.push((index, request, payloads.as_mut().map(|rows| rows.next().expect("one actor row per request"))));
    }
    let mut jobs: Vec<_> = by_component.into_values().collect();
    stats.jobs += jobs.len() as u64;
    stats.largest_job = stats.largest_job.max(jobs.iter().map(|j| j.requests.len()).max().unwrap_or(0));
    if joint {
        stats.joint_batches += 1;
        stats.joint_jobs += jobs.len() as u64;
        stats.joint_requests += requests.len() as u64;
    }
    let reset = *counts_infantry;
    let work = |job: &mut Job<T>| {
        let mut claimed = BTreeSet::new();
        for (index, request, payload) in job.requests.drain(..) {
            let accepted = request.admit(|(at, layer)| read_cell(job.pages[&region(at)].get(&at), layer), &claimed);
            if accepted {
                request.reserve(&mut claimed);
                request.edits(|edit| {
                    apply(job.pages.get_mut(&region(edit.plane.0)).expect("leased dependency"), edit, reset);
                });
                if let Some(row) = payload { apply_actor(row); }
            }
            job.answers.push((index, accepted));
        }
    };
    stats.worker_batches += 1;
    crate::sim::parallel::for_each_mut(&mut jobs, work);
    let mut answers = vec![false; requests.len()];
    for job in jobs {
        for (index, accepted) in job.answers { answers[index] = accepted; }
        for (r, page) in job.pages {
            if !page.is_empty() { storage.pages.insert(r, page); }
        }
    }
    // Publish the derived presence index and dirty sequence only after every
    // lease returns. Rejected requests have no side effects.
    for (&request, &accepted) in requests.iter().zip(&answers) {
        if !accepted { stats.rejected += 1; continue; }
        stats.accepted += 1;
        if joint { stats.joint_accepted += 1; }
        request.edits(|edit| {
            let (at, _) = edit.plane;
            *writes = writes.wrapping_add(1);
            entry_dirty.note(at.0, at.1);
            if storage.pages.get(&region(at)).is_some_and(|p| p.contains_key(&at)) {
                storage.presence.get_or_insert_with(at, || ());
            } else { storage.presence.remove(&at); }
        });
    }
    Some(answers)
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;
    use super::super::{RawCellKey, OBJECT_OCCUPATION_BIT};
    use MovementLayer::{Ground, Bridge};

    // Independent ordered reference using the public grid mutation APIs rather
    // than the component scheduler's admit, reserve or page edit helpers.
    fn serial(grid: &mut RawCellOccupationGrid, requests: &[RegionClaim]) -> Vec<bool> {
        let mut claimed = BTreeSet::new();
        let mut answers = Vec::new();
        let read = |g: &RawCellOccupationGrid, (at, layer): Plane| {
            g.occupant_at(RawCellKey::Real(at.0, at.1), layer)
        };
        for &request in requests {
            let accepted = match request {
                RegionClaim::Infantry { clear, clear_mask, head, head_mask, owner, blocked } => {
                    let (bits, retained) = read(grid, head);
                    let ground = if head.1 == Bridge { read(grid, (head.0, Ground)).0 } else { bits };
                    if blocked || claimed.contains(&head.0)
                        || bits & (head_mask | VEHICLE_OCCUPATION_BIT) != 0
                        || ground & OBJECT_OCCUPATION_BIT != 0
                        || retained.is_some_and(|other| other != owner) {
                        false
                    } else {
                        grid.write_occupant(RawCellKey::Real(clear.0.0, clear.0.1), clear.1, clear_mask, Some(owner), false);
                        grid.write_occupant(RawCellKey::Real(head.0.0, head.0.1), head.1, head_mask, Some(owner), true);
                        true
                    }
                }
                RegionClaim::Vehicle { claim, handoff, corner, unmark_start, unmark_handoff, ares_form, blocked } => {
                    let cells = [Some(claim), handoff, corner];
                    if blocked || cells.into_iter().flatten().any(|p|
                        claimed.contains(&p.0) || read(grid, p).0 & (VEHICLE_OCCUPATION_BIT | 0x1f) != 0) {
                        false
                    } else {
                        claimed.extend(cells.into_iter().flatten().map(|p| p.0));
                        for (at, layer) in handoff.into_iter().chain([claim]) {
                            if layer == Bridge { grid.mark_deck(at.0, at.1, VEHICLE_OCCUPATION_BIT); }
                            else { grid.mark_ground(at.0, at.1, VEHICLE_OCCUPATION_BIT); }
                        }
                        let mut last = ares_form.then_some(claim.1 == Bridge);
                        for (at, layer) in unmark_start.into_iter().chain(unmark_handoff) {
                            let (mut deck, mut ground) = (layer == Bridge, layer != Bridge);
                            if let Some(alt) = last.take() { deck |= alt; ground |= !alt; }
                            if deck { grid.clear_deck(at.0, at.1, VEHICLE_OCCUPATION_BIT); }
                            if ground { grid.clear_ground(at.0, at.1, VEHICLE_OCCUPATION_BIT); }
                        }
                        true
                    }
                }
            };
            answers.push(accepted);
        }
        answers
    }

    #[test]
    fn regional_raw_claims_match_serial_conflicts_and_wire() {
        let owner = InternedId::from_index(3);
        let enemy = InternedId::from_index(4);
        let mut baseline = RawCellOccupationGrid::new();
        baseline.counts_infantry = true;
        baseline.mark_ground_at(RawCellKey::Dummy, OBJECT_OCCUPATION_BIT);
        let mut requests = Vec::new();
        // Eight independent two-region conflict components. The rejected
        // vehicle's empty claim must remain empty even if its corner is busy.
        for g in 0..8u16 {
            let x = 63 + g * 128;
            let a = |y| (x, y);
            let b = |y| (x + 1, y);
            baseline.mark_ground(a(1).0, a(1).1, VEHICLE_OCCUPATION_BIT);
            baseline.mark_deck(a(1).0, a(1).1, VEHICLE_OCCUPATION_BIT);
            baseline.write_occupant(RawCellKey::Real(x, 4), Ground, 4, Some(owner), true);
            baseline.mark_ground(b(8).0, b(8).1, OBJECT_OCCUPATION_BIT);
            requests.extend([
                RegionClaim::Vehicle {
                    claim: (b(1), Bridge), handoff: Some((a(3), Ground)), corner: Some((b(2), Ground)),
                    unmark_start: Some((a(1), Ground)), unmark_handoff: Some((a(3), Ground)),
                    ares_form: true, blocked: false,
                },
                RegionClaim::Infantry {
                    clear: (a(4), Ground), clear_mask: 4, head: (b(2), Ground), head_mask: 4, owner, blocked: false,
                },
                RegionClaim::Infantry {
                    clear: (a(4), Ground), clear_mask: 4, head: (b(4), Ground), head_mask: 4, owner, blocked: false,
                },
                RegionClaim::Infantry {
                    clear: (a(5), Ground), clear_mask: 4, head: (b(4), Ground), head_mask: 8, owner: enemy, blocked: false,
                },
                RegionClaim::Vehicle {
                    claim: (b(5), Ground), handoff: None, corner: Some((b(2), Bridge)),
                    unmark_start: None, unmark_handoff: None, ares_form: false, blocked: false,
                },
                RegionClaim::Infantry {
                    clear: (a(6), Ground), clear_mask: 4, head: (b(6), Ground), head_mask: 4, owner, blocked: true,
                },
                RegionClaim::Infantry {
                    clear: (a(7), Ground), clear_mask: 4, head: (b(8), Bridge), head_mask: 4, owner, blocked: false,
                },
                RegionClaim::Infantry {
                    clear: (a(9), Ground), clear_mask: 4, head: (b(4), Ground), head_mask: 8, owner, blocked: false,
                },
            ]);
        }
        let mut regional = baseline.clone();
        regional.enable_region_claims(true);
        // Repeating one coupled pair cannot dispatch independent jobs.
        // The fallback must leave raw state and generation untouched.
        let one_component = vec![requests[0]; 64];
        assert!(regional.commit_region_claims(&one_component).is_none());
        assert_eq!(regional, baseline);
        assert_eq!(regional.writes(), baseline.writes());
        assert_eq!(regional.region_claim_stats().single_component_runs, 1);
        let mut joint_fallback = regional.clone();
        assert!(joint_fallback.commit_joint_region_claims(
            &one_component, vec![(); one_component.len()],
            |_| panic!("a coupled fallback must not run an actor edit"),
        ).is_none());
        assert_eq!(joint_fallback, baseline);
        assert_eq!(joint_fallback.writes(), baseline.writes());
        assert_eq!(joint_fallback.region_claim_stats().joint_batches, 0);
        baseline.drain_entry_dirty(|_| {});
        regional.drain_entry_dirty(|_| {});
        let expected = serial(&mut baseline, &requests);
        let actual = regional.commit_region_claims(&requests).expect("eight independent components");
        assert_eq!(actual, expected);
        for chunk in actual.chunks_exact(8) {
            assert_eq!(chunk, &[true, false, true, false, false, false, false, true]);
        }
        let stats = regional.region_claim_stats();
        assert_eq!(stats.worker_batches, 1);
        assert_eq!(stats.jobs, 8);
        assert_eq!(stats.largest_job, 8);
        assert_eq!(stats.accepted, 24);
        assert_eq!(stats.rejected, 40);
        assert_eq!(regional, baseline);
        assert_eq!(regional.writes(), baseline.writes());
        let mut a = Vec::new();
        let mut b = Vec::new();
        assert_eq!(baseline.drain_entry_dirty(|at| a.push(at)), regional.drain_entry_dirty(|at| b.push(at)));
        assert_eq!(a, b);
        for request in requests {
            request.cells(|(x, y)| assert_eq!(regional.ground_infantry_count(x, y), baseline.ground_infantry_count(x, y)));
        }
        let bytes = crate::util::save_codec::serialize(&baseline).unwrap();
        assert_eq!(bytes, crate::util::save_codec::serialize(&regional).unwrap());
        let restored: RawCellOccupationGrid = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(!restored.region_claims_enabled());
        regional.enable_region_claims(false);
        assert_eq!(regional, baseline);
        assert_eq!(bytes, crate::util::save_codec::serialize(&regional).unwrap());
    }
}
