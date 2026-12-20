// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Route worker terminal messages to a predicted impact-center mailbox or
//! the global fallback mailbox. The owner drains all queues by Logic order.
//! A center is NOT a damage footprint: blasts, death chains and extension
//! effects may reach arbitrary regions. This module grants no write authority.

use super::BulletPostFlight;
use crate::sim::projectile::{projectile_region, ProjectileCoord, RegionEventStats};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

type Region = (i32, i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Mailbox {
    Global,
    Center(Region),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    SameCenter(Region),
    CrossCenter { origin: Region, destination: Region },
    MultiCenter,
    Expiry,
    Deferred,
}

fn classify_centers(origin: ProjectileCoord, mut impacts: impl Iterator<Item = ProjectileCoord>) -> Route {
    let Some(first) = impacts.next() else { return Route::Expiry; };
    let center = projectile_region(first);
    if impacts.any(|impact| projectile_region(impact) != center) {
        Route::MultiCenter
    } else if projectile_region(origin) == center {
        Route::SameCenter(center)
    } else {
        Route::CrossCenter { origin: projectile_region(origin), destination: center }
    }
}

impl Route {
    fn mailbox(self) -> Mailbox {
        match self {
            Self::SameCenter(center) | Self::CrossCenter { destination: center, .. } => Mailbox::Center(center),
            _ => Mailbox::Global,
        }
    }
    fn note(self, stats: &mut RegionEventStats) {
        stats.messages += 1;
        match self {
            Self::SameCenter(_) => stats.same_center += 1,
            Self::CrossCenter { .. } => stats.cross_center += 1,
            Self::MultiCenter => stats.multi_center += 1,
            Self::Expiry => stats.expires += 1,
            Self::Deferred => stats.deferred += 1,
        }
    }
}

fn route(post: &BulletPostFlight) -> Route {
    match post {
        BulletPostFlight::Prepared(_, prepared) => classify_centers(
            prepared.before.position(), prepared.detonations.iter().map(|d| d.impact),
        ),
        BulletPostFlight::Deferred(_) => Route::Deferred,
    }
}

/// Generic queue join. Each mailbox can retain an independent ordered stream,
/// but the current authority consumes their heads in original Logic order.
/// Stable IDs and coordinates are never used as the ordering key.
fn drain<T>(mut mailboxes: BTreeMap<Mailbox, Vec<(usize, T)>>, total: usize) -> (Vec<T>, bool) {
    if total == 0 { return (Vec::new(), false); }
    // Heavy volleys often leave a dense range of terminal Logic orders.
    // In that case avoid every mailbox sort and heap operation. The range
    // is bounded relative to actual messages, not to all flying bullets.
    let mut min = usize::MAX;
    let mut max = 0;
    for (order, _) in mailboxes.values().flatten() {
        min = min.min(*order);
        max = max.max(*order);
    }
    if let Some(span) = max.checked_sub(min).and_then(|width| width.checked_add(1)) {
        if span <= total.saturating_mul(2) {
            let mut indexed: Vec<Option<T>> = std::iter::repeat_with(|| None).take(span).collect();
            for (order, event) in mailboxes.into_values().flatten() {
                assert!(indexed[order - min].replace(event).is_none(), "unique terminal Logic orders");
            }
            let output: Vec<_> = indexed.into_iter().flatten().collect();
            debug_assert_eq!(output.len(), total);
            return (output, true);
        }
    }
    let mut streams: Vec<_> = mailboxes.values_mut().map(|queue| {
        queue.sort_unstable_by_key(|(order, _)| *order);
        std::mem::take(queue).into_iter().peekable()
    }).collect();
    let mut heads = BinaryHeap::with_capacity(streams.len());
    for (index, stream) in streams.iter_mut().enumerate() {
        if let Some(&(order, _)) = stream.peek() {
            heads.push(Reverse((order, index)));
        }
    }
    let mut output = Vec::with_capacity(total);
    let mut previous = None;
    while let Some(Reverse((order, index))) = heads.pop() {
        debug_assert!(previous.is_none_or(|last| last < order), "unique terminal Logic orders");
        previous = Some(order);
        let (actual, event) = streams[index].next().expect("mailbox head");
        debug_assert_eq!(order, actual);
        output.push(event);
        if let Some(&(next, _)) = streams[index].peek() {
            heads.push(Reverse((next, index)));
        }
    }
    debug_assert_eq!(output.len(), total);
    (output, false)
}

pub(super) fn route_terminal_events(
    messages: impl IntoIterator<Item = (usize, BulletPostFlight)>,
) -> (Vec<BulletPostFlight>, RegionEventStats) {
    let mut stats = RegionEventStats { batches: 1, ..Default::default() };
    let mut mailboxes = BTreeMap::<Mailbox, Vec<_>>::new();
    for (order, event) in messages {
        let route = route(&event);
        route.note(&mut stats);
        let queue = mailboxes.entry(route.mailbox()).or_default();
        queue.push((order, event));
        stats.peak_depth = stats.peak_depth.max(queue.len());
    }
    stats.mailboxes = mailboxes.len() as u64;
    let (ordered, dense) = drain(mailboxes, stats.messages as usize);
    if !ordered.is_empty() {
        stats.dense_batches = u64::from(dense);
        stats.heap_batches = u64::from(!dense);
    }
    (ordered, stats)
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;

    #[test]
    fn signed_centers_and_multi_impact_use_conservative_routes() {
        let pos = |x| ProjectileCoord::new(x, 0, 0);
        assert_eq!(classify_centers(pos(-1), [pos(-2)].into_iter()), Route::SameCenter((-1, 0)));
        assert_eq!(classify_centers(pos(-1), [pos(0)].into_iter()), Route::CrossCenter { origin: (-1, 0), destination: (0, 0) });
        assert_eq!(classify_centers(pos(0), [pos(64 * 256), pos(64 * 256 + 1)].into_iter()), Route::CrossCenter { origin: (0, 0), destination: (1, 0) });
        assert_eq!(classify_centers(pos(0), [pos(0), pos(64 * 256)].into_iter()), Route::MultiCenter);
        assert_eq!(classify_centers(pos(0), std::iter::empty()), Route::Expiry);
    }

    #[test]
    fn mailbox_join_restores_interleaved_logic_orders_not_region_or_id_order() {
        let mut mailboxes = BTreeMap::new();
        mailboxes.insert(Mailbox::Center((2, 0)), vec![(8, 50), (2, 99)]);
        mailboxes.insert(Mailbox::Center((-1, 0)), vec![(6, 1), (0, 79)]);
        mailboxes.insert(Mailbox::Global, vec![(9, 5), (3, 40)]);
        assert_eq!(drain(mailboxes.clone(), 6), (vec![79, 99, 40, 1, 50, 5], true));
        for queue in mailboxes.values_mut() {
            for (order, _) in queue { *order *= 1000; }
        }
        assert_eq!(drain(mailboxes, 6), (vec![79, 99, 40, 1, 50, 5], false));
        assert!(drain::<u64>(BTreeMap::new(), 0).0.is_empty());
    }
}
