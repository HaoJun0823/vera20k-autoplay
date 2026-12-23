//! DS-C6 private observer transport. Content-addressed replacement pages;
//! no gameplay state, commands, authentication or retransmission requests.
//! The caller validates the reconstructed typed baseline and committed tick.
use crate::util::sha256::sha256_hex;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::{BTreeMap, BTreeSet, VecDeque}, io::{Read, Write}};

pub const DATAGRAM: usize = 1200;
pub const HEADER: usize = 44;
pub const PAYLOAD: usize = DATAGRAM - HEADER;
pub const MAX_MANIFEST: usize = 1024 * 1024;
pub const MAX_PAGE: usize = 64 * 1024;
pub const MAX_SCENE: usize = 8 * 1024 * 1024;
const MAX_REFS: usize = 8192;
const MAX_CACHE_BYTES: usize = 16 * 1024 * 1024;
const MAX_CACHE_PAGES: usize = MAX_REFS * 2;
const ROWS_PER_PAGE: usize = 64;
// Avoid fragmented map/actor pages when their rows can be divided. Leave
// ample space below the observed 1156-byte boundary.
const PAGE_TARGET:usize=1000;
const MAX_PARTIAL: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lane { Manifest, Map, Actor }
impl Lane {
    pub fn magic(self) -> &'static [u8;4] {
        match self { Self::Manifest => b"VDS3", Self::Map => b"VDM3", Self::Actor => b"VDA3" }
    }
    pub fn of(data: &[u8]) -> Option<Self> {
        match data.get(..4)? {
            b"VDS2"|b"VDS3"=>Some(Self::Manifest),
            b"VDM2"|b"VDM3"=>Some(Self::Map),
            b"VDA2"|b"VDA3"=>Some(Self::Actor),
            _=>None,
        }
    }
    fn cap(self) -> usize { if self == Self::Manifest { MAX_MANIFEST } else { MAX_PAGE } }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all="snake_case")]
enum Array { Ground, Overlays, Scenery, Actors, Effects }
impl Array {
    fn lane(self) -> Lane { match self { Self::Ground | Self::Overlays | Self::Scenery => Lane::Map, _ => Lane::Actor } }
    fn cap(self) -> usize { match self { Self::Ground | Self::Overlays => 4096, Self::Scenery => 2048, Self::Actors => 20_000, Self::Effects => 1024 } }
    fn path(self) -> &'static str {
        match self {
            Self::Ground => "/observer/projection/ground/rows",
            Self::Overlays => "/observer/projection/overlays/rows",
            Self::Scenery => "/observer/projection/scenery/rows",
            Self::Actors => "/observer/objects",
            Self::Effects => "/observer/projection/effects/rows",
        }
    }
    // Fixed 32x32 map regions; ground and overlay rows are restored to
    // native row-major order. Other arrays preserve source order.
    fn region(self, v: &Value) -> Option<(u64,u64)> {
        let cell = match self { Self::Ground => v, Self::Overlays => v.get("c")?, _ => return None };
        Some((cell.get(1)?.as_u64()? / 32, cell.get(0)?.as_u64()? / 32))
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ArrayRef { array: Array, count: usize, pages: Vec<String> }
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest { body: Value, arrays: Vec<ArrayRef> }

pub struct Page { pub lane: Lane, pub digest: String, pub compressed: Vec<u8> }
pub struct Bundle { pub manifest: Vec<u8>, pub pages: Vec<Page>, pub raw_bytes: usize }

fn compress(raw: &[u8], cap: usize) -> Option<Vec<u8>> {
    if raw.is_empty() || raw.len() > cap { return None; }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(raw).ok()?;
    let out = encoder.finish().ok()?;
    (out.len() <= cap).then_some(out)
}
fn decompress(bytes: &[u8], cap: usize) -> Option<Vec<u8>> {
    let mut raw = Vec::new();
    ZlibDecoder::new(bytes).take((cap+1) as u64).read_to_end(&mut raw).ok()?;
    (!raw.is_empty() && raw.len() <= cap).then_some(raw)
}
fn valid_digest(s: &str) -> bool { s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) }

pub fn build(mut body: Value) -> Option<Bundle> {
    let mut arrays = Vec::new();
    let mut pages = Vec::new();
    let mut unique = BTreeSet::new();
    let mut raw_bytes = 0usize;
    for array in [Array::Ground, Array::Overlays, Array::Scenery, Array::Actors, Array::Effects] {
        let Some(target) = body.pointer_mut(array.path()) else { continue; };
        let rows = std::mem::take(target);
        let Value::Array(rows) = rows else { return None; };
        let count = rows.len();
        if count > array.cap() { return None; }
        let mut regions = BTreeMap::<(u64,u64),Vec<Value>>::new();
        for row in rows {
            let region = match array {
                Array::Ground | Array::Overlays => array.region(&row)?,
                _ => (0,0),
            };
            regions.entry(region).or_default().push(row);
        }
        let mut refs = Vec::new();
        for rows in regions.values() {
            for chunk in rows.chunks(ROWS_PER_PAGE) {
                add_pages(chunk,array.lane(),&mut refs,&mut pages,&mut unique,&mut raw_bytes)?;
            }
        }
        arrays.push(ArrayRef {array,count,pages:refs});
    }
    let manifest = Manifest {body, arrays};
    if !manifest.valid() { return None; }
    let raw = serde_json::to_vec(&manifest).ok()?;
    raw_bytes = raw_bytes.checked_add(raw.len())?;
    if raw_bytes > MAX_SCENE { return None; }
    Some(Bundle { manifest:compress(&raw,MAX_MANIFEST)?, pages, raw_bytes })
}
fn add_pages(rows:&[Value],lane:Lane,refs:&mut Vec<String>,pages:&mut Vec<Page>,
    unique:&mut BTreeSet<(Lane,String)>,raw_bytes:&mut usize)->Option<()> {
    let raw=serde_json::to_vec(rows).ok()?;
    let compressed=compress(&raw,MAX_PAGE);
    if rows.len()>1 && compressed.as_ref().is_none_or(|p|p.len()>PAGE_TARGET) {
        let middle=rows.len()/2;
        add_pages(&rows[..middle],lane,refs,pages,unique,raw_bytes)?;
        return add_pages(&rows[middle..],lane,refs,pages,unique,raw_bytes);
    }
    // A single unusually large row may still be fragmented, never truncated.
    let compressed=compressed?;
    *raw_bytes=raw_bytes.checked_add(raw.len())?;
    if *raw_bytes>MAX_SCENE || refs.len()>=MAX_REFS {return None;}
    let digest=sha256_hex(&raw);
    if unique.insert((lane,digest.clone())) {
        pages.push(Page{lane,digest:digest.clone(),compressed});
    }
    refs.push(digest);
    Some(())
}
impl Manifest {
    fn valid(&self) -> bool {
        let mut used = BTreeSet::new();
        let mut refs = 0usize;
        for a in &self.arrays {
            if !used.insert(a.array) || self.body.pointer(a.array.path()) != Some(&Value::Null)
                || a.count > a.array.cap() || a.pages.len() > a.count
                || a.pages.len() < a.count.div_ceil(ROWS_PER_PAGE)
                || !a.pages.iter().all(|s|valid_digest(s)) { return false; }
            refs += a.pages.len();
            if refs > MAX_REFS { return false; }
        }
        // A present array must be paged, never bypass the page caps.
        [Array::Ground,Array::Overlays,Array::Scenery,Array::Actors,Array::Effects].into_iter()
            .all(|a|self.body.pointer(a.path()).is_none() || used.contains(&a))
    }
}
pub fn packets(lane: Lane, instance:u64, generation:u64, seq:u64, tick:u64, bytes:&[u8]) -> impl Iterator<Item=Vec<u8>> + '_ {
    let count = bytes.len().div_ceil(PAYLOAD);
    let stride=bytes.len().div_ceil(count.max(1));
    bytes.chunks(stride.max(1)).enumerate().map(move |(index,chunk)| {
        let mut out = Vec::with_capacity(HEADER+chunk.len());
        out.extend_from_slice(lane.magic());
        for v in [instance,generation,seq,tick] { out.extend_from_slice(&v.to_be_bytes()); }
        out.extend_from_slice(&(index as u16).to_be_bytes());
        out.extend_from_slice(&(count as u16).to_be_bytes());
        out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        out.extend_from_slice(chunk);
        out
    })
}

#[derive(Default)]
struct Cache { rows:BTreeMap<String,Vec<u8>>, fifo:VecDeque<String>, bytes:usize }
impl Cache {
    fn insert(&mut self, digest:String, raw:Vec<u8>) {
        if self.rows.contains_key(&digest) { return; }
        while self.bytes + raw.len() > MAX_CACHE_BYTES || self.rows.len() >= MAX_CACHE_PAGES {
            let Some(old)=self.fifo.pop_front() else { return; };
            if let Some(v)=self.rows.remove(&old) { self.bytes-=v.len(); }
        }
        self.bytes+=raw.len();
        self.fifo.push_back(digest.clone());
        self.rows.insert(digest,raw);
    }
}
struct Partial {tick:u64, stride:usize, body:Vec<u8>, seen:Vec<bool>, missing:usize}
struct Pending {seq:u64, tick:u64, manifest_bytes:usize, manifest:Manifest, missing:BTreeSet<(Lane,String)>}
pub struct Complete {pub generation:u64,pub sequence:u64,pub tick:u64,pub body:Value}
#[derive(Debug,Default,Clone,Copy)]
pub struct Stats {
    pub map_pages:u64,pub actor_pages:u64,pub map_bytes:u64,pub actor_bytes:u64,
    pub manifest_bytes:u64,pub missing_scenes:u64,pub incomplete:u64,pub rejected:u64,
    pub stale:u64,pub pages_reused:u64,
    pub datagrams:u64,pub map_fragments:u64,pub actor_fragments:u64,pub manifest_fragments:u64,
}
#[derive(Default)]
pub struct Ingress {
    generation:u64, newest_manifest:u64,
    partial:BTreeMap<(Lane,u64),Partial>,
    retired:BTreeMap<Lane,u64>,
    map:Cache, actor:Cache, pending:Option<Pending>,
    pub stats:Stats,
}
impl Ingress {
    pub fn waiting(&self)->bool { self.pending.is_some() }
    fn cache(&self,lane:Lane)->&Cache { if lane==Lane::Map {&self.map} else {&self.actor} }
    fn reject(&mut self)->Option<Complete> { self.stats.rejected+=1; None }
    pub fn ingest(&mut self, instance:u64, data:&[u8])->Option<Complete> {
        let Some(lane)=Lane::of(data) else {return self.reject();};
        if data.len()<=HEADER || data.len()>DATAGRAM {return self.reject();}
        let word=|i:usize| u64::from_be_bytes(data[i..i+8].try_into().expect("header"));
        let half=|i:usize| u16::from_be_bytes(data[i..i+2].try_into().expect("header")) as usize;
        let (id,generation,seq,tick)=(word(4),word(12),word(20),word(28));
        let (index,count,total)=(half(36),half(38),u32::from_be_bytes(data[40..44].try_into().expect("header")) as usize);
        if id!=instance || generation==0 || seq==0 || total==0 || total>lane.cap()
            || count!=total.div_ceil(PAYLOAD) || index>=count {return self.reject();}
        let stride=if data[3]==b'3' {total.div_ceil(count)}else{PAYLOAD};
        let offset=index*stride;
        if offset>=total || data.len()!=HEADER+(total-offset).min(stride) {return self.reject();}
        self.stats.datagrams+=1;
        match lane {Lane::Map=>self.stats.map_fragments+=1,Lane::Actor=>self.stats.actor_fragments+=1,
            Lane::Manifest=>self.stats.manifest_fragments+=1}
        if generation<self.generation {self.stats.stale+=1;return None;}
        if generation>self.generation {
            self.generation=generation; self.newest_manifest=0;
            self.partial.clear(); self.retired.clear(); self.pending=None;
            self.map=Cache::default(); self.actor=Cache::default();
        }
        if lane==Lane::Manifest && (seq<=self.retired.get(&lane).copied().unwrap_or(0) || seq<self.newest_manifest) {
            self.stats.stale+=1;return None;
        }
        let key=(lane,seq);
        if !self.partial.contains_key(&key) {
            if self.partial.len()>=MAX_PARTIAL {
                // Retire oldest incomplete message in its own lane; no
                // allocation proportional to the advertised sequence gap.
                if let Some(old)=self.partial.keys().copied().min_by_key(|(l,s)| (*l==Lane::Manifest,*s)) {
                    self.partial.remove(&old);
                    self.stats.incomplete+=1;
                }
            }
            self.partial.insert(key,Partial{tick,stride,body:vec![0;total],seen:vec![false;count],missing:count});
        }
        let p=self.partial.get_mut(&key)?;
        if p.tick!=tick || p.stride!=stride || p.body.len()!=total || (p.seen[index] && p.body[offset..offset+data.len()-HEADER]!=data[HEADER..]) {
            self.partial.remove(&key);
            let retired=self.retired.entry(lane).or_default(); *retired=(*retired).max(seq);
            return self.reject();
        }
        if p.seen[index] {return None;}
        p.body[offset..offset+data.len()-HEADER].copy_from_slice(&data[HEADER..]);
        p.seen[index]=true; p.missing-=1;
        if p.missing!=0 {return None;}
        let p=self.partial.remove(&key)?;
        if lane==Lane::Manifest {
            let retired=self.retired.entry(lane).or_default(); *retired=(*retired).max(seq);
            let before=self.partial.len();
            self.partial.retain(|(l,s),_|*l!=lane || *s>seq);
            self.stats.incomplete+=(before-self.partial.len()) as u64;
        }
        let Some(raw)=decompress(&p.body,lane.cap()) else {return self.reject();};
        if lane==Lane::Manifest {
            self.stats.manifest_bytes+=p.body.len() as u64;
            let Ok(m)=serde_json::from_slice::<Manifest>(&raw) else {return self.reject();};
            if !m.valid() || m.body["instance"].as_u64()!=Some(instance)
                || m.body["generation"].as_u64()!=Some(generation) || m.body["tick"].as_u64()!=Some(tick) {
                return self.reject();
            }
            if self.pending.take().is_some() {self.stats.missing_scenes+=1;self.stats.incomplete+=1;}
            self.newest_manifest=seq;
            let mut missing=BTreeSet::new();
            for a in &m.arrays {
                for digest in &a.pages {
                    let l=a.array.lane();
                    if !self.cache(l).rows.contains_key(digest) {missing.insert((l,digest.clone()));}
                    else {self.stats.pages_reused+=1;}
                }
            }
            self.pending=Some(Pending{seq,tick,manifest_bytes:raw.len(),manifest:m,missing});
        } else {
            if !raw.starts_with(b"[") || !raw.ends_with(b"]") {return self.reject();}
            let digest=sha256_hex(&raw);
            if lane==Lane::Map {
                self.stats.map_pages+=1; self.stats.map_bytes+=p.body.len() as u64;
                self.map.insert(digest.clone(),raw);
            } else {
                self.stats.actor_pages+=1; self.stats.actor_bytes+=p.body.len() as u64;
                self.actor.insert(digest.clone(),raw);
            }
            if let Some(p)=self.pending.as_mut() {p.missing.remove(&(lane,digest));}
        }
        self.finish()
    }
    fn finish(&mut self)->Option<Complete> {
        if self.pending.as_ref().is_none_or(|p|!p.missing.is_empty()) {return None;}
        let p=self.pending.take()?;
        let mut body=p.manifest.body;
        let mut bytes=p.manifest_bytes;
        for a in p.manifest.arrays {
            let mut rows=Vec::with_capacity(a.count);
            for digest in a.pages {
                let Some(raw)=self.cache(a.array.lane()).rows.get(&digest) else {self.stats.missing_scenes+=1; return None;};
                bytes+=raw.len();
                if bytes>MAX_SCENE {return self.reject();}
                let Ok(mut page)=serde_json::from_slice::<Vec<Value>>(raw) else {return self.reject();};
                if page.is_empty() || page.len()>ROWS_PER_PAGE || rows.len()+page.len()>a.count {return self.reject();}
                rows.append(&mut page);
            }
            if rows.len()!=a.count {return self.reject();}
            if matches!(a.array,Array::Ground|Array::Overlays) {
                rows.sort_by_key(|r|{
                    let cell=if a.array==Array::Ground {r}else{&r["c"]};
                    (cell.get(1).and_then(Value::as_u64),cell.get(0).and_then(Value::as_u64))
                });
            }
            *body.pointer_mut(a.array.path())?=Value::Array(rows);
        }
        Some(Complete{generation:self.generation,sequence:p.seq,tick:p.tick,body})
    }
}

#[cfg(all(test,tests_util))]
mod tests {
    use super::*;
    use serde_json::json;

    fn picture(generation:u64,tick:u64,count:usize)->Value {
        let actors:Vec<_>=(0..count).map(|i|json!({
            "id":i+1,"type_name":"MTNK","owner":"AI","category":"Unit","x":i%512,"y":i/512,
            "health":100,"visual":{"world_x":i*20,"world_y":i*10,"owner_key":"HouseA","facing":0}
        })).collect();
        json!({"schema":"vera20k.dedicated.watch.v1","instance":7,"generation":generation,
            "phase":"running","tick":tick,"observer":{"tick":tick,"objects":actors,
            "projection":{"ground":{"rows":[[0,0,1,0,0,0],[40,0,1,0,0,0],[0,1,2,0,0,0]]},
                "overlays":{"rows":[{"c":[1,1]},{"c":[35,1]}]},"scenery":{"rows":[]},
                "effects":{"rows":[]}}}})
    }
    fn feed(ingress:&mut Ingress,lane:Lane,g:u64,seq:u64,tick:u64,bytes:&[u8])->Option<Complete> {
        packets(lane,7,g,seq,tick,bytes).collect::<Vec<_>>().into_iter().rev()
            .filter_map(|packet|ingress.ingest(7,&packet)).last()
    }
    #[test]
    fn boundary_fragment_is_not_a_one_byte_tail() {
        let data=vec![7;PAYLOAD+1];
        let packets:Vec<_>=packets(Lane::Map,7,1,1,1,&data).collect();
        assert_eq!(packets.len(),2);
        assert_eq!(packets[0].len(),HEADER+579);
        assert_eq!(packets[1].len(),HEADER+578);
        assert_eq!(&packets[0][..4],b"VDM3");
    }

    #[test]
    fn ordinary_large_pages_subdivide_before_fragmentation() {
        let mut body=picture(1,10,8);
        let rows:Vec<_>=(0..64u64).map(|i|json!({"c":[i%16,i/16],
            "noise":sha256_hex(&i.to_be_bytes()),"frame":i})).collect();
        body["observer"]["projection"]["overlays"]["rows"]=json!(rows);
        let bundle=build(body.clone()).unwrap();
        assert!(bundle.pages.iter().filter(|p|p.lane==Lane::Map).count()>3);
        assert!(bundle.pages.iter().all(|p|p.compressed.len()<=PAGE_TARGET));
        let mut ingress=Ingress::default();
        assert!(feed(&mut ingress,Lane::Manifest,1,1,10,&bundle.manifest).is_none());
        let mut result=None;
        for (i,p) in bundle.pages.iter().enumerate() {
            result=feed(&mut ingress,p.lane,1,i as u64+1,10,&p.compressed).or(result);
        }
        assert_eq!(result.unwrap().body,body);
    }

    #[test]
    fn twenty_thousand_actor_picture_exceeds_old_limit_but_round_trips() {
        let body=picture(1,10,20_000);
        assert!(serde_json::to_vec(&body).unwrap().len()>512*1024);
        let bundle=build(body.clone()).unwrap();
        assert!(bundle.pages.iter().filter(|p|p.lane==Lane::Actor).count()>300);
        let mut ingress=Ingress::default();
        assert!(feed(&mut ingress,Lane::Manifest,1,1,10,&bundle.manifest).is_none());
        let mut received=None;
        for (i,p) in bundle.pages.iter().enumerate().rev() {
            received=feed(&mut ingress,p.lane,1,i as u64+1,10,&p.compressed).or(received);
        }
        let received=received.expect("complete exact picture");
        assert_eq!(received.body,body);
        assert_eq!(received.tick,10);
        assert!(!ingress.waiting());
    }
    #[test]
    fn missing_map_page_blocks_new_scenes_until_exact_page_arrives() {
        let first=build(picture(1,10,140)).unwrap();
        let later=build(picture(1,11,140)).unwrap();
        let missing=first.pages.iter().find(|p|p.lane==Lane::Map).unwrap();
        let mut ingress=Ingress::default();
        assert!(feed(&mut ingress,Lane::Manifest,1,1,10,&first.manifest).is_none());
        for (i,p) in first.pages.iter().enumerate() {
            if p.digest!=missing.digest {
                assert!(feed(&mut ingress,p.lane,1,i as u64+1,10,&p.compressed).is_none());
            }
        }
        assert!(ingress.waiting());
        assert!(feed(&mut ingress,Lane::Manifest,1,2,11,&later.manifest).is_none());
        assert_eq!(ingress.stats.missing_scenes,1);
        assert!(ingress.stats.pages_reused>0);
        // A page from the preceding picture is safe ONLY because its lane,
        // generation and exact hash are referenced by the new manifest.
        let complete=feed(&mut ingress,missing.lane,1,100,10,&missing.compressed).unwrap();
        assert_eq!(complete.body,picture(1,11,140));
        let next=build(picture(2,1,140)).unwrap();
        assert!(feed(&mut ingress,Lane::Manifest,2,1,1,&next.manifest).is_none());
        assert!(feed(&mut ingress,missing.lane,1,101,10,&missing.compressed).is_none());
        assert!(ingress.waiting());
    }
    #[test]
    fn changed_map_and_deleted_actor_cannot_use_old_pages() {
        let mut ingress=Ingress::default();
        let first=build(picture(1,10,140)).unwrap();
        assert!(feed(&mut ingress,Lane::Manifest,1,1,10,&first.manifest).is_none());
        let mut old=None;
        for (i,p) in first.pages.iter().enumerate(){
            old=feed(&mut ingress,p.lane,1,i as u64+1,10,&p.compressed).or(old);
        }
        assert!(old.is_some());
        let mut changed=picture(1,11,139);
        changed["observer"]["projection"]["ground"]["rows"]=json!([]);
        let next=build(changed.clone()).unwrap();
        assert!(feed(&mut ingress,Lane::Manifest,1,2,11,&next.manifest).is_none());
        let mut got=None;
        for (i,p) in next.pages.iter().enumerate() {
            if !first.pages.iter().any(|q|q.lane==p.lane && q.digest==p.digest) {
                got=feed(&mut ingress,p.lane,1,100+i as u64,11,&p.compressed).or(got);
            }
        }
        assert_eq!(got.unwrap().body,changed);
    }
    #[test]
    fn invalid_compression_and_oversize_are_bounded() {
        let mut ingress=Ingress::default();
        let bomb=vec![0;MAX_PAGE+1];
        let mut encoder=ZlibEncoder::new(Vec::new(),Compression::fast());
        encoder.write_all(&bomb).unwrap();
        let compressed=encoder.finish().unwrap();
        assert!(feed(&mut ingress,Lane::Map,1,1,1,&compressed).is_none());
        assert_eq!(ingress.stats.rejected,1);
        let invalid=vec![0;MAX_PAGE+1];
        assert!(feed(&mut ingress,Lane::Actor,1,2,1,&invalid).is_none());
        assert!(ingress.stats.rejected>1);
    }
}
