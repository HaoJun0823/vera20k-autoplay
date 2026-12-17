//! Opt-in, bounded per-frame topology receipts (diagnostics only).
//! Only the simulation thread installs a frame; emit after the frame returns,
//! never from inside a repair. No world fields, snapshot, or hash inputs.
use super::zone_incremental::ZoneRepairKind;
use crate::util::time::Instant;
use std::cell::RefCell;

const TARGET: &str = "vera_topology_trace";
const CAPACITY: usize = 1024;

thread_local! {
    static FRAME: RefCell<Option<Receipt>> = const { RefCell::new(None) };
}

#[derive(Debug, Clone)]
struct Placement {
    ordinal: usize,
    house: u32,
    building: String,
    site: (i16, i16),
}

#[derive(Debug, Clone, Copy)]
struct Publication {
    cell: (u16, u16),
    old: (u8, u8), // class, level
    new: (u8, u8),
}

#[derive(Debug)]
struct Event {
    ordinal: usize,
    placement: Option<Placement>,
    callsite: &'static str,
    cell: (i16, i16),
    kind: ZoneRepairKind,
    publication: Option<Publication>,
    decision: &'static str,
    rebuild: &'static str,
    base_us: u64,
    projection_us: u64,
    projection_cells: Option<usize>,
    redirect_us: u64,
    hierarchy_us: u64,
    hierarchy_replaced: bool,
    total_us: u64,
}

struct Receipt {
    tick: u64,
    events: Vec<Event>,
    next_ordinal: usize,
    next_placement: usize,
    dropped: usize,
    placement: Option<Placement>,
    callsite: &'static str,
    publication: Option<Publication>,
    capturing_publication: bool,
    current: Option<usize>,
}

impl Receipt {
    fn new(tick: u64) -> Self {
        Self {
            tick,
            events: Vec::new(),
            next_ordinal: 0,
            next_placement: 0,
            dropped: 0,
            placement: None,
            callsite: "other",
            publication: None,
            capturing_publication: false,
            current: None,
        }
    }
}

/// RAII: even a failed/early-return frame clears its thread-local state.
pub struct Frame {
    installed: bool,
    committed: bool,
}

pub fn begin_frame(tick: u64) -> Frame {
    let installed = log::log_enabled!(target: TARGET, log::Level::Debug)
        && FRAME.with_borrow_mut(|slot| {
            if slot.is_some() {
                return false;
            }
            *slot = Some(Receipt::new(tick));
            true
        });
    Frame { installed, committed: false }
}

impl Frame {
    pub fn finish(mut self, committed: bool) {
        self.committed = committed;
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        if !self.installed {
            return;
        }
        let receipt = FRAME.take();
        if let Some(receipt) = receipt {
            if receipt.events.is_empty() && receipt.dropped == 0 {
                return;
            }
            // One record per event, after the simulation transaction. Ordinal
            // ties rebuild and hierarchy costs to the same actual repair.
            log::debug!(target: TARGET,
                "zone_trace_frame tick={} committed={} events={} dropped={}",
                receipt.tick, self.committed, receipt.events.len(), receipt.dropped);
            for event in receipt.events {
                let (placement, house, building, site) = match event.placement.as_ref() {
                    Some(p) => (Some(p.ordinal), Some(p.house), p.building.as_str(), Some(p.site)),
                    None => (None, None, "-", None),
                };
                log::debug!(target: TARGET,
                    "zone_trace tick={} ordinal={} placement={:?} house={:?} building={:?} site={:?} callsite={} cell={:?} kind={:?} old={:?} new={:?} decision={} rebuild={} base_us={} projection_us={} projection_cells={:?} redirect_us={} hierarchy_us={} hierarchy_replaced={} total_us={}",
                    receipt.tick, event.ordinal, placement, house, building, site,
                    event.callsite, event.cell, event.kind,
                    event.publication.map(|p| p.old), event.publication.map(|p| p.new),
                    event.decision, event.rebuild, event.base_us, event.projection_us,
                    event.projection_cells, event.redirect_us, event.hierarchy_us, event.hierarchy_replaced, event.total_us);
            }
        }
    }
}

pub struct PlacementScope(Option<Option<Placement>>);

pub fn placement(house: u32, building: &str, site: (i16, i16)) -> PlacementScope {
    PlacementScope(FRAME.with_borrow_mut(|slot| {
        let receipt = slot.as_mut()?;
        let ordinal = receipt.next_placement;
        receipt.next_placement += 1;
        Some(receipt.placement.replace(Placement {
            ordinal, house, building: building.to_owned(), site,
        }))
    }))
}

impl Drop for PlacementScope {
    fn drop(&mut self) {
        if let Some(previous) = self.0.take() {
            FRAME.with_borrow_mut(|slot| {
                if let Some(receipt) = slot.as_mut() {
                    receipt.placement = previous;
                }
            });
        }
    }
}

pub struct CallsiteScope(Option<&'static str>);

pub fn callsite(name: &'static str) -> CallsiteScope {
    CallsiteScope(FRAME.with_borrow_mut(|slot| {
        let receipt = slot.as_mut()?;
        Some(std::mem::replace(&mut receipt.callsite, name))
    }))
}

impl Drop for CallsiteScope {
    fn drop(&mut self) {
        if let Some(previous) = self.0 {
            FRAME.with_borrow_mut(|slot| {
                if let Some(receipt) = slot.as_mut() {
                    receipt.callsite = previous;
                }
            });
        }
    }
}

/// Scope the old/new bytes to the synchronous Recalc + repair pair. Other
/// refreshes need not be followed by repair, and must not leak stale bytes.
pub struct PublicationScope(Option<(bool, Option<Publication>)>);

pub fn publication_scope() -> PublicationScope {
    PublicationScope(FRAME.with_borrow_mut(|slot| {
        let receipt = slot.as_mut()?;
        Some((
            std::mem::replace(&mut receipt.capturing_publication, true),
            receipt.publication.take(),
        ))
    }))
}

impl Drop for PublicationScope {
    fn drop(&mut self) {
        if let Some((capturing, publication)) = self.0.take() {
            FRAME.with_borrow_mut(|slot| {
                if let Some(receipt) = slot.as_mut() {
                    receipt.capturing_publication = capturing;
                    receipt.publication = publication;
                }
            });
        }
    }
}

pub(super) fn capturing_publication() -> bool {
    FRAME.with_borrow(|slot| slot.as_ref().is_some_and(|r| r.capturing_publication))
}

pub(super) fn publication(cell: (u16, u16), old: (u8, u8), new: (u8, u8)) {
    FRAME.with_borrow_mut(|slot| {
        if let Some(receipt) = slot.as_mut().filter(|r| r.capturing_publication) {
            receipt.publication = Some(Publication { cell, old, new });
        }
    });
}

pub(super) struct Repair {
    // Some even for a dropped event, so a nested repair restores its parent.
    previous: Option<Option<usize>>,
    index: Option<usize>,
    started: Option<Instant>,
}

pub(super) fn begin_repair(cell: (i16, i16), kind: ZoneRepairKind) -> Repair {
    FRAME.with_borrow_mut(|slot| {
        let Some(receipt) = slot.as_mut() else {
            return Repair { previous: None, index: None, started: None };
        };
        let ordinal = receipt.next_ordinal;
        receipt.next_ordinal += 1;
        let publication = receipt.publication.take().filter(|p| {
            (i16::try_from(p.cell.0).ok(), i16::try_from(p.cell.1).ok())
                == (Some(cell.0), Some(cell.1))
        });
        let previous = Some(receipt.current.take());
        if receipt.events.len() == CAPACITY {
            receipt.dropped += 1;
            return Repair { previous, index: None, started: None };
        }
        let index = receipt.events.len();
        receipt.events.push(Event {
            ordinal,
            placement: receipt.placement.clone(),
            callsite: receipt.callsite,
            cell,
            kind,
            publication,
            decision: "unfinished",
            rebuild: "none",
            base_us: 0,
            projection_us: 0,
            projection_cells: None,
            redirect_us: 0,
            hierarchy_us: 0,
            hierarchy_replaced: false,
            total_us: 0,
        });
        receipt.current = Some(index);
        Repair { previous, index: Some(index), started: Some(Instant::now()) }
    })
}

fn current_event(update: impl FnOnce(&mut Event)) {
    FRAME.with_borrow_mut(|slot| {
        if let Some(receipt) = slot.as_mut()
            && let Some(index) = receipt.current
        {
            update(&mut receipt.events[index]);
        }
    });
}

pub(super) fn repair_active() -> bool {
    FRAME.with_borrow(|slot| slot.as_ref().is_some_and(|r| r.current.is_some()))
}

pub(super) fn decision(reason: &'static str) {
    current_event(|event| event.decision = reason);
}

pub(super) fn rebuild(mode: &'static str, base_us: u64, projection_us: u64, redirect_us: u64) {
    current_event(|event| {
        event.rebuild = mode;
        event.base_us = base_us;
        event.projection_us = projection_us;
        if mode == "cached" {
            event.redirect_us = redirect_us;
        }
    });
}

pub(super) fn projection_cells(count: usize) {
    current_event(|event| event.projection_cells = Some(count));
}

pub(super) fn redirect(us: u64) {
    current_event(|event| event.redirect_us = us);
}

pub(super) fn hierarchy(us: u64, replaced: bool) {
    current_event(|event| {
        event.hierarchy_us = us;
        event.hierarchy_replaced = replaced;
    });
}

impl Drop for Repair {
    fn drop(&mut self) {
        let Some(previous) = self.previous.take() else { return };
        FRAME.with_borrow_mut(|slot| {
            if let Some(receipt) = slot.as_mut() {
                if let (Some(index), Some(started)) = (self.index, self.started) {
                    receipt.events[index].total_us = micros(started.elapsed());
                }
                receipt.current = previous;
            }
        });
    }
}

pub(super) fn micros(duration: crate::util::time::Duration) -> u64 {
    duration.as_micros().min(u128::from(u64::MAX)) as u64
}

#[cfg(all(test, tests_sim_pathfinding))]
mod tests {
    use super::*;

    #[test]
    fn repairs_are_bound_to_frame_placement_and_callsite() {
        FRAME.set(Some(Receipt::new(123)));
        {
            let _placement = placement(19, "GAWALL", (2, 3));
            let _source = callsite("wall_cleanup");
            let _publication = publication_scope();
            publication((2, 3), (0, 1), (1, 1));
            let _repair = begin_repair((2, 3), ZoneRepairKind::MergeAdjacent);
            decision("no_candidate");
            redirect(8);
            rebuild("full", 10, 20, 0);
            hierarchy(30, false);
        }
        {
            let _repair = begin_repair((3, 3), ZoneRepairKind::MergeAdjacent);
            decision("no_candidate");
            rebuild("cached", 0, 0, 5);
        }
        let r = FRAME.take().unwrap();
        assert_eq!(r.tick, 123);
        assert_eq!(r.events.len(), 2);
        let first = &r.events[0];
        assert_eq!(first.placement.as_ref().unwrap().building, "GAWALL");
        assert_eq!(first.callsite, "wall_cleanup");
        assert_eq!(first.publication.unwrap().new, (1, 1));
        assert_eq!(first.projection_us, 20);
        assert_eq!(first.redirect_us, 8);
        assert_eq!(first.hierarchy_us, 30);
        let second = &r.events[1];
        assert_eq!(second.ordinal, 1);
        assert!(second.placement.is_none());
        assert!(second.publication.is_none());
        assert_eq!(second.callsite, "other");
        assert_eq!(second.redirect_us, 5);
        assert!(!capturing_publication());
    }

    #[test]
    fn trace_capacity_is_bounded_and_dropped_count_is_exact() {
        FRAME.set(Some(Receipt::new(1)));
        for _ in 0..CAPACITY + 3 {
            let _repair = begin_repair((0, 0), ZoneRepairKind::MergeAdjacent);
            decision("adopt");
        }
        let r = FRAME.take().unwrap();
        assert_eq!(r.events.len(), CAPACITY);
        assert_eq!(r.dropped, 3);
        assert!(r.current.is_none());
    }
}
