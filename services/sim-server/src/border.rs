// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Federation-only, read-only cardinal seam exchange. Each link has exactly
//! one writer and one reader. It is not a reliable migration/command channel.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use crate::topology::{Grid, Viewport};
use crate::battle_view::{Row, Sample};

pub const WIDTH: u32 = 4;
pub const INTERVAL: u64 = 6;

/// A source-side strip of the projected lattice. Not a traversability test.
pub fn strip(grid: Grid, from: usize, to: usize) -> Option<Viewport> {
    let a = grid.tile(from)?;
    let b = grid.tile(to)?;
    let pitch = grid.pitch();
    if a.v == b.v && a.u+pitch == b.u {
        Some(Viewport { u:a.u+pitch-WIDTH, v:a.v, width:WIDTH, height:pitch })
    } else if a.v == b.v && b.u+pitch == a.u {
        Some(Viewport { u:a.u, v:a.v, width:WIDTH, height:pitch })
    } else if a.u == b.u && a.v+pitch == b.v {
        Some(Viewport { u:a.u, v:a.v+pitch-WIDTH, width:pitch, height:WIDTH })
    } else if a.u == b.u && b.v+pitch == a.v {
        Some(Viewport { u:a.u, v:a.v, width:pitch, height:WIDTH })
    } else { None }
}

#[derive(Debug)]
pub struct Summary {
    pub source: usize,
    pub destination: usize,
    pub rect: Viewport,
    pub frame: u64,
    pub tick: u64,
    pub partial: bool,
    pub lattice_positions: usize,
    pub cell_members: usize,
    pub rows: Vec<Row>,
}

type Slot = Arc<Mutex<Option<Arc<Summary>>>>;

#[derive(Debug, Default)]
pub struct LinkReport {
    pub peer: usize,
    pub captures: u64,
    pub skipped_publishes: u64,
    pub polls: u64,
    pub busy_reads: u64,
    pub updates: u64,
    pub last_capture: Option<Arc<Summary>>,
    pub received: Option<Arc<Summary>>,
    pub capture_work: Duration,
    pub poll_work: Duration,
}

#[derive(Debug)]
pub struct Report {
    pub region: usize,
    pub links: Vec<LinkReport>,
}

struct Peer {
    rect: Viewport,
    remote_rect: Viewport,
    tx: Slot,
    rx: Slot,
    report: LinkReport,
}

pub(crate) struct Port {
    region: usize,
    peers: Vec<Peer>,
}

/// Build directed pair slots once, before loading native worlds. No shared
/// global queue, no diagonal or wraparound link, no per-frame coordinator.
pub(crate) fn ports(grid: Grid) -> Vec<Port> {
    let mut ports: Vec<_> = (0..grid.count()).map(|region| Port { region, peers:Vec::new() }).collect();
    for a in 0..grid.count() {
        for b in a+1..grid.count() {
            let Some(ab) = strip(grid,a,b) else { continue; };
            let ba = strip(grid,b,a).expect("reciprocal cardinal strip");
            let a_to_b: Slot = Arc::new(Mutex::new(None));
            let b_to_a: Slot = Arc::new(Mutex::new(None));
            ports[a].peers.push(Peer { rect:ab, remote_rect:ba, tx:a_to_b.clone(), rx:b_to_a.clone(),
                report:LinkReport {peer:b,..LinkReport::default()} });
            ports[b].peers.push(Peer { rect:ba, remote_rect:ab, tx:b_to_a, rx:a_to_b,
                report:LinkReport {peer:a,..LinkReport::default()} });
        }
    }
    ports
}

impl Port {
    /// Produce only source-owned observations. Native state never leaves its
    /// owner. A contended output drops the sample; no waiting or unbounded queue.
    pub(crate) fn capture(&mut self, mut produce: impl FnMut(Viewport) -> Sample) {
        for peer in &mut self.peers {
            let start = Instant::now();
            let sample = produce(peer.rect);
            let index = sample.index.expect("border cell-list scan");
            let partial = sample.partial();
            let summary = Arc::new(Summary { source:self.region, destination:peer.report.peer,
                rect:peer.rect, frame:sample.frame, tick:sample.tick, partial,
                lattice_positions:index.lattice_positions,cell_members:index.cell_members,rows:sample.rows });
            peer.report.captures += 1;
            peer.report.last_capture = Some(summary.clone());
            match peer.tx.try_lock() {
                Ok(mut slot) => *slot = Some(summary),
                Err(_) => peer.report.skipped_publishes += 1,
            }
            peer.report.capture_work += start.elapsed();
        }
    }

    /// Snapshot latest remote state into owner-local cache. Independent
    /// source frame/tick: never compare it against this owner's frame.
    pub(crate) fn poll(&mut self) {
        for peer in &mut self.peers {
            let start = Instant::now();
            peer.report.polls += 1;
            match peer.rx.try_lock() {
                Ok(slot) => {
                    if let Some(sample) = slot.as_ref() {
                        if sample.source == peer.report.peer && sample.destination == self.region
                            && sample.rect == peer.remote_rect
                            && peer.report.received.as_ref().is_none_or(|old|
                                sample.frame > old.frame && sample.tick >= old.tick)
                        {
                            peer.report.received = Some(sample.clone());
                            peer.report.updates += 1;
                        }
                    }
                }
                Err(_) => peer.report.busy_reads += 1,
            }
            peer.report.poll_work += start.elapsed();
        }
    }

    pub(crate) fn finish(self) -> Report {
        Report {region:self.region, links:self.peers.into_iter().map(|p| p.report).collect()}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle_view::{Query, Scope, IndexStats};

    fn sample(region: usize, rect: Viewport, frame: u64) -> Sample {
        Sample {region, query:Query {generation:0,rect,scope:Scope::Indexed}, frame, tick:frame+100,
            total_slots:0, scanned:0, index:Some(IndexStats::default()), matched:0, rows:Vec::new()}
    }

    #[test]
    fn cardinal_topology_and_bounded_strips() {
        let grid = Grid::new(3,2,500).unwrap();
        let all = ports(grid);
        assert_eq!(all.iter().map(|p| p.peers.len()).sum::<usize>(),14);
        assert!(strip(grid,2,3).is_none());
        assert!(strip(grid,0,4).is_none());
        assert!(strip(grid,0,0).is_none());
        for p in &all {
            for e in &p.peers {
                assert_eq!(e.rect.width*e.rect.height,4000);
                assert_eq!(grid.tile(p.region).unwrap().intersection(e.rect),Some(e.rect));
            }
        }
    }

    #[test]
    fn independent_latest_value_and_busy_drops() {
        let mut all = ports(Grid::new(2,1,32).unwrap());
        let mut b = all.pop().unwrap();
        let mut a = all.pop().unwrap();
        a.capture(|rect| sample(0,rect,0));
        b.poll();
        assert_eq!(b.peers[0].report.received.as_ref().unwrap().frame,0);
        a.capture(|rect| sample(0,rect,6));
        a.capture(|rect| sample(0,rect,12));
        b.poll();
        b.poll();
        assert_eq!(b.peers[0].report.updates,2);
        assert_eq!(b.peers[0].report.received.as_ref().unwrap().frame,12);
        let slot = a.peers[0].tx.clone();
        let guard = slot.lock().unwrap();
        a.capture(|rect| sample(0,rect,18));
        b.poll();
        drop(guard);
        assert_eq!(a.peers[0].report.skipped_publishes,1);
        assert_eq!(b.peers[0].report.busy_reads,1);
        b.poll();
        assert_eq!(b.peers[0].report.received.as_ref().unwrap().frame,12);
        a.capture(|rect| sample(0,rect,24));
        b.poll();
        assert_eq!(b.finish().links[0].received.as_ref().unwrap().frame,24);
        assert_eq!(a.finish().links[0].captures,5);
    }
}
