// SPDX-License-Identifier: GPL-3.0-only
//! Unreliable private observer feed. All page planning, compression and
//! paced UDP sends run outside the host's authoritative scheduling loop.
use anyhow::{Result, ensure};
use serde_json::{Value,json};
use std::{collections::BTreeSet, net::{SocketAddr,UdpSocket},
    sync::{Arc,atomic::{AtomicU64,Ordering},mpsc::{self,SyncSender}},
    thread,time::{Duration,Instant}};
use vera20k_util::util::watch_pages::{self,Lane};

struct Picture {instance:u64,generation:u64,sequence:u64,tick:u64,body:Value}
#[derive(Default)]
struct Counters {
    sent:AtomicU64, dropped:AtomicU64, map_pages:AtomicU64, actor_pages:AtomicU64,
    map_reused:AtomicU64, wire_bytes:AtomicU64, raw_bytes:AtomicU64,
    encode_us:AtomicU64, send_us:AtomicU64, max_encode_us:AtomicU64, max_send_us:AtomicU64,
    budget_dropped:AtomicU64, queue_dropped:AtomicU64,
    map_fragments:AtomicU64,actor_fragments:AtomicU64,manifest_fragments:AtomicU64,
    host_publish_us:AtomicU64, max_host_publish_us:AtomicU64,
}
const KEYFRAME_INTERVAL:u64=5;
const BYTES_PER_SEC:usize=4*1024*1024;
// Leave room for the next one-second host publication. Never sleep in host.
const MAX_WIRE:usize=3*1024*1024;
const DEADLINE:Duration=Duration::from_millis(900);

#[derive(Default)]
struct MapState {
    generation:u64, revision:u64, last_full:u64,
    layers:Option<[Value;3]>, sent_pages:BTreeSet<String>,
}
impl MapState {
    fn prepare(&mut self,picture:&mut Picture) {
        if self.generation!=picture.generation {
            *self=Self {generation:picture.generation,..Self::default()};
        }
        let Some(p)=picture.body.pointer_mut("/observer/projection").and_then(Value::as_object_mut) else {return;};
        const FIELDS:[&str;3]=["overlays","ground","scenery"];
        if FIELDS.iter().any(|n|p.get(*n).is_none_or(Value::is_null)) {return;}
        if self.layers.as_ref().is_none_or(|old|FIELDS.iter().enumerate().any(|(i,n)|p.get(*n)!=Some(&old[i]))) {
            self.revision=self.revision.saturating_add(1);
            self.layers=Some(FIELDS.map(|n|p.get(n).expect("checked map fields").clone()));
        }
        p.insert("map_revision".into(),Value::from(self.revision));
    }
    fn keyframe(&self,seq:u64)->bool {self.last_full==0 || seq.saturating_sub(self.last_full)>=KEYFRAME_INTERVAL}
}
pub struct Watch {tx:SyncSender<Picture>,counters:Arc<Counters>,sequence:u64}
impl Watch {
    pub fn start(target:SocketAddr,allow_lan:bool)->Result<Self> {
        ensure!(target.ip().is_loopback() || allow_lan,"non-loopback watch requires --allow-lan-watch; full observer data is not private");
        ensure!(target.port()!=0,"watch target port must be nonzero");
        let socket=if target.is_ipv4(){UdpSocket::bind("0.0.0.0:0")?}else{UdpSocket::bind("[::]:0")?};
        socket.set_nonblocking(true)?;
        if target.is_ipv4() && allow_lan {socket.set_broadcast(true)?;}
        let (tx,rx)=mpsc::sync_channel::<Picture>(1);
        let counters=Arc::new(Counters::default());
        let totals=Arc::clone(&counters);
        let _sender=thread::Builder::new().name("dedicated-watch".into()).spawn(move || {
            let mut map=MapState::default();
            let mut serial=0u64;
            while let Ok(mut picture)=rx.recv() {
                let start=Instant::now();
                map.prepare(&mut picture);
                let body=std::mem::take(&mut picture.body);
                let bundle=watch_pages::build(body);
                let encode=micros(start.elapsed());
                totals.encode_us.fetch_add(encode,Ordering::Relaxed);
                totals.max_encode_us.fetch_max(encode,Ordering::Relaxed);
                let Some(bundle)=bundle else {totals.dropped.fetch_add(1,Ordering::Relaxed);continue;};
                totals.raw_bytes.fetch_add(bundle.raw_bytes as u64,Ordering::Relaxed);
                let full=map.keyframe(picture.sequence);
                let current:BTreeSet<String>=bundle.pages.iter().filter(|p|p.lane==Lane::Map).map(|p|p.digest.clone()).collect();
                let selected:Vec<_>=bundle.pages.iter().filter(|p|p.lane==Lane::Actor || full || !map.sent_pages.contains(&p.digest)).collect();
                let skipped=bundle.pages.len()-selected.len();
                let wire=wire_size(bundle.manifest.len())+selected.iter().map(|p|wire_size(p.compressed.len())).sum::<usize>();
                if wire>MAX_WIRE || start.elapsed()>=DEADLINE {
                    totals.budget_dropped.fetch_add(1,Ordering::Relaxed);
                    totals.dropped.fetch_add(1,Ordering::Relaxed);continue;
                }
                let send_start=Instant::now();
                let mut paced=Pacer{start:send_start,deadline:start+DEADLINE,bytes:0,packets:0};
                // Send manifest first; pages are independently identified by
                // lane/message serial and matched to manifest content hashes.
                let result=(||->Result<()>{
                    paced.send(&socket,target,&picture,Lane::Manifest,picture.sequence,&bundle.manifest,&totals)?;
                    for page in selected {
                        serial=serial.checked_add(1).ok_or_else(||anyhow::anyhow!("watch serial exhausted"))?;
                        paced.send(&socket,target,&picture,page.lane,serial,&page.compressed,&totals)?;
                        let n=if page.lane==Lane::Map {&totals.map_pages}else{&totals.actor_pages};
                        n.fetch_add(1,Ordering::Relaxed);
                    }
                    Ok(())
                })();
                let send=micros(send_start.elapsed());
                totals.send_us.fetch_add(send,Ordering::Relaxed);
                totals.max_send_us.fetch_max(send,Ordering::Relaxed);
                if result.is_ok() {
                    totals.sent.fetch_add(1,Ordering::Relaxed);
                    totals.map_reused.fetch_add(skipped as u64,Ordering::Relaxed);
                    // Only a successful attempt may suppress future sends.
                    // A late join/loss recovers via repeated full map pages.
                    if !current.is_empty() {if full {map.last_full=picture.sequence;} map.sent_pages=current;}
                } else {
                    totals.dropped.fetch_add(1,Ordering::Relaxed);
                    if Instant::now()>=paced.deadline {totals.budget_dropped.fetch_add(1,Ordering::Relaxed);}
                }
            }
        })?;
        Ok(Self{tx,counters,sequence:0})
    }
    pub fn publish(&mut self,instance:u64,generation:u64,tick:u64,body:Value) {
        let Some(sequence)=self.sequence.checked_add(1) else {return;};
        self.sequence=sequence;
        if self.tx.try_send(Picture{instance,generation,sequence,tick,body}).is_err() {
            self.counters.dropped.fetch_add(1,Ordering::Relaxed);
            self.counters.queue_dropped.fetch_add(1,Ordering::Relaxed);
        }
    }
    pub fn record_host_publish(&self,elapsed:Duration) {
        let us=micros(elapsed);
        self.counters.host_publish_us.fetch_add(us,Ordering::Relaxed);
        self.counters.max_host_publish_us.fetch_max(us,Ordering::Relaxed);
    }
    pub fn counts(&self)->(u64,u64) {
        (self.counters.sent.load(Ordering::Relaxed),self.counters.dropped.load(Ordering::Relaxed))
    }
    pub fn metrics(&self)->Value {
        let c=&self.counters;
        let read=|v:&AtomicU64|v.load(Ordering::Relaxed);
        json!({"transport":"VDS3","map_pages":read(&c.map_pages),"actor_pages":read(&c.actor_pages),
            "map_pages_reused":read(&c.map_reused),"wire_bytes":read(&c.wire_bytes),"raw_bytes":read(&c.raw_bytes),
            "encode_us":read(&c.encode_us),"max_encode_us":read(&c.max_encode_us),
            "send_us":read(&c.send_us),"max_send_us":read(&c.max_send_us),
            "budget_dropped":read(&c.budget_dropped),"queue_dropped":read(&c.queue_dropped),
            "map_fragments":read(&c.map_fragments),"actor_fragments":read(&c.actor_fragments),
            "manifest_fragments":read(&c.manifest_fragments),"host_publish_us":read(&c.host_publish_us),"max_host_publish_us":read(&c.max_host_publish_us),
            "budget_bytes_per_second":BYTES_PER_SEC,"max_picture_wire_bytes":MAX_WIRE})
    }
}
fn micros(d:Duration)->u64 {d.as_micros().min(u128::from(u64::MAX)) as u64}
fn wire_size(n:usize)->usize {n+n.div_ceil(watch_pages::PAYLOAD)*watch_pages::HEADER}
struct Pacer {start:Instant,deadline:Instant,bytes:usize,packets:usize}
impl Pacer {
    fn send(&mut self,socket:&UdpSocket,target:SocketAddr,p:&Picture,lane:Lane,seq:u64,body:&[u8],c:&Counters)->Result<()> {
        for packet in watch_pages::packets(lane,p.instance,p.generation,seq,p.tick,body) {
            ensure!(Instant::now()<self.deadline,"watch publication deadline");
            ensure!(socket.send_to(&packet,target)?==packet.len(),"short UDP send");
            self.bytes+=packet.len(); self.packets+=1;
            c.wire_bytes.fetch_add(packet.len() as u64,Ordering::Relaxed);
            match lane {Lane::Map=>&c.map_fragments,Lane::Actor=>&c.actor_fragments,Lane::Manifest=>&c.manifest_fragments}
                .fetch_add(1,Ordering::Relaxed);
            if self.packets%8==0 {
                let due=Duration::from_secs_f64(self.bytes as f64/BYTES_PER_SEC as f64);
                if let Some(wait)=due.checked_sub(self.start.elapsed()) {thread::sleep(wait);}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unchanged_map_keeps_revision_and_periodic_repeat() {
        let body=json!({"observer":{"projection":{"overlays":{"rows":[1]},"ground":{"rows":[]},"scenery":{"rows":[]}}}});
        let mut state=MapState::default();
        let mut p=Picture{instance:1,generation:1,sequence:1,tick:1,body:body.clone()};
        state.prepare(&mut p); assert_eq!(p.body["observer"]["projection"]["map_revision"],1);
        assert!(state.keyframe(1)); state.last_full=1;
        p.body=body.clone();state.prepare(&mut p);assert!(!state.keyframe(2));
        assert_eq!(p.body["observer"]["projection"]["map_revision"],1);
        assert!(state.keyframe(6));
        p.body["observer"]["projection"]["ground"]["rows"]=json!([2]);state.prepare(&mut p);
        assert_eq!(p.body["observer"]["projection"]["map_revision"],2);
        p.generation=2; state.prepare(&mut p); assert_eq!(state.revision,1);assert!(state.keyframe(7));
    }
}
