// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Unreliable, one-way private observer feed. Each picture is an independent
//! baseline, so loss of any picture cannot invalidate the next one.
//! A separate bounded sender can never hold the host's game clock.

use anyhow::{Result, ensure};
use serde_json::Value;
use std::net::{SocketAddr, UdpSocket};
use std::sync::{Arc, atomic::{AtomicU64, Ordering}, mpsc::{self, SyncSender}};
use std::thread;

const MAGIC: &[u8; 4] = b"VDS1";
pub const DATAGRAM: usize = 1200;
pub const HEADER: usize = 44;
pub const MAX_FRAME: usize = 512 * 1024;
const PAYLOAD: usize = DATAGRAM - HEADER;

#[derive(Debug)]
struct PacketFrame {
    instance: u64,
    generation: u64,
    sequence: u64,
    tick: u64,
    body: Vec<u8>,
}

#[derive(Default)]
struct Counters {
    sent: AtomicU64,
    dropped: AtomicU64,
}

pub struct Watch {
    tx: SyncSender<PacketFrame>,
    counters: Arc<Counters>,
    sequence: u64,
}

impl Watch {
    pub fn start(target: SocketAddr, allow_lan: bool) -> Result<Self> {
        ensure!(target.ip().is_loopback() || allow_lan, "non-loopback watch requires --allow-lan-watch; full observer data is not private");
        ensure!(target.port() != 0, "watch target port must be nonzero");
        let socket = if target.is_ipv4() { UdpSocket::bind("0.0.0.0:0")? } else { UdpSocket::bind("[::]:0")? };
        socket.set_nonblocking(true)?;
        if target.is_ipv4() && allow_lan {
            socket.set_broadcast(true)?;
        }
        let (tx, rx) = mpsc::sync_channel::<PacketFrame>(1);
        let counters = Arc::new(Counters::default());
        let totals = Arc::clone(&counters);
        let _sender = thread::Builder::new().name("dedicated-watch".into()).spawn(move || {
            while let Ok(frame) = rx.recv() {
                if send_frame(&socket, target, &frame).is_ok() {
                    totals.sent.fetch_add(1, Ordering::Relaxed);
                } else {
                    totals.dropped.fetch_add(1, Ordering::Relaxed);
                }
            }
        })?;
        Ok(Self { tx, counters, sequence: 0 })
    }

    pub fn publish(&mut self, instance: u64, generation: u64, tick: u64, body: &Value) {
        let Some(sequence) = self.sequence.checked_add(1) else {
            self.counters.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        };
        self.sequence = sequence;
        let Ok(bytes) = serde_json::to_vec(body) else {
            self.counters.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        };
        if bytes.is_empty() || bytes.len() > MAX_FRAME ||
            self.tx.try_send(PacketFrame { instance, generation, sequence, tick, body: bytes }).is_err() {
            self.counters.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn counts(&self) -> (u64, u64) {
        (self.counters.sent.load(Ordering::Relaxed), self.counters.dropped.load(Ordering::Relaxed))
    }
}

fn encode_chunk(frame: &PacketFrame, index: usize, count: usize, chunk: &[u8]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(HEADER + chunk.len());
    packet.extend_from_slice(MAGIC);
    packet.extend_from_slice(&frame.instance.to_be_bytes());
    packet.extend_from_slice(&frame.generation.to_be_bytes());
    packet.extend_from_slice(&frame.sequence.to_be_bytes());
    packet.extend_from_slice(&frame.tick.to_be_bytes());
    packet.extend_from_slice(&(index as u16).to_be_bytes());
    packet.extend_from_slice(&(count as u16).to_be_bytes());
    packet.extend_from_slice(&(frame.body.len() as u32).to_be_bytes());
    packet.extend_from_slice(chunk);
    packet
}

fn send_frame(socket: &UdpSocket, target: SocketAddr, frame: &PacketFrame) -> Result<()> {
    let count = frame.body.len().div_ceil(PAYLOAD);
    ensure!(count > 0 && count <= u16::MAX as usize, "observer frame too large");
    for (index, chunk) in frame.body.chunks(PAYLOAD).enumerate() {
        let packet = encode_chunk(frame, index, count, chunk);
        ensure!(socket.send_to(&packet, target)? == packet.len(), "short UDP send");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_are_independent_bounded_chunks_with_explicit_identity() {
        let frame = PacketFrame { instance: 1, generation: 2, sequence: 3, tick: 4, body: vec![7; PAYLOAD + 1] };
        let chunks: Vec<_> = frame.body.chunks(PAYLOAD).enumerate()
            .map(|(index, bytes)| encode_chunk(&frame, index, 2, bytes)).collect();
        assert_eq!(chunks[0].len(), DATAGRAM);
        assert_eq!(chunks[1].len(), HEADER + 1);
        assert_eq!(&chunks[0][0..4], b"VDS1");
        assert_eq!(&chunks[0][12..20], &2u64.to_be_bytes());
        assert_eq!(&chunks[1][36..38], &1u16.to_be_bytes());
        assert_eq!(&chunks[1][38..40], &2u16.to_be_bytes());
        assert_eq!(&chunks[0][40..44], &((PAYLOAD + 1) as u32).to_be_bytes());
    }
}
