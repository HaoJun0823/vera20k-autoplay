//! Private VDS1 legacy and VDS2 paged observer ingress. No Simulation or player commands.
//! One bounded incomplete frame; publish only a fully validated, newer frame.
//! Loss may drop an entire baseline without affecting any later baseline.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::collections::BTreeSet;

pub const DATAGRAM: usize = 1200;
const HEADER: usize = 44;
const PAYLOAD: usize = DATAGRAM - HEADER;
const MAX_FRAME: usize = 512 * 1024;
const MAX_OBJECTS: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FrameKey {
    pub generation: u64,
    pub sequence: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Starting, Recovering, Running, Paused, Ended, Faulted,
}

impl Phase {
    pub fn live(self) -> bool {
        matches!(self, Self::Running | Self::Paused | Self::Ended)
    }
}

#[derive(Debug, Deserialize)]
pub struct Baseline {
    schema: String,
    pub instance: u64,
    pub generation: u64,
    pub phase: Phase,
    pub tick: u64,
    pub observer: Option<ObserverScene>,
}

#[derive(Debug, Deserialize)]
pub struct ObserverScene {
    pub tick: u64,
    pub binary_frame: u32,
    pub map_width: u16,
    pub map_height: u16,
    pub projection: Projection,
    pub objects: Vec<Actor>,
}

#[derive(Debug, Deserialize)]
pub struct Projection {
    pub version: u32,
    pub map: String,
    pub map_hash: String,
    pub seed: u64,
    #[serde(default)]
    pub art: Option<ArtCatalog>,
    #[serde(default)]
    pub effects: Option<EffectLayer>,
    #[serde(default)]
    pub overlays: Option<OverlayLayer>,
    #[serde(default)]
    pub ground: Option<crate::util::watch_terrain::GroundPatch>,
    #[serde(default)]
    pub scenery: Option<SceneryLayer>,
    #[serde(default)]
    pub map_revision: Option<u64>,
}

/// Additive, independently versioned VDS1 art metadata. All filenames are
/// logical retail asset names, never paths or downloaded assets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtCatalog {
    pub version: u32,
    pub theater: String,
    pub entries: Vec<ArtEntry>,
    pub remaps: BTreeMap<String, [[u8; 3]; 16]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtKind { Shp, Voxel }

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtPalette { #[default] Unit, Anim, Theater, Resource }

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ArtEntry {
    pub kind: ArtKind,
    #[serde(default)]
    pub palette: ArtPalette,
    pub names: Vec<String>,
    pub offset: [i32; 2],
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DrawPose {
    pub art: u16,
    pub frame: u32,
    #[serde(default)]
    pub turret_facing: Option<u16>,
}

pub const MAX_ART_ENTRIES: usize = 256;
pub const MAX_EFFECTS: usize = 1024;

pub const MAX_OVERLAY_DRAWS: usize = 4096;
pub const MAX_SCENERY_DRAWS: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneryLayer {
    pub version: u32,
    pub catalog: ArtCatalog,
    pub rows: Vec<SceneryDraw>,
    pub omitted: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum SceneryKind { TerrainObject, Smudge }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneryDraw {
    #[serde(rename="k")]
    pub kind: SceneryKind,
    #[serde(rename="i")]
    pub id: u64,
    #[serde(rename="p")]
    pub anchor: [i32;2],
    #[serde(rename="a")]
    pub art: u16,
    #[serde(rename="f")]
    pub frame: u32,
}


/// Complete current live cell overlay layer. An empty rows array removes all
/// previous overlays. Missing/oversize cells are counted, never ghosted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayLayer {
    pub version: u32,
    pub catalog: ArtCatalog,
    pub occupied: u32,
    pub omitted: u32,
    pub ignored: u32,
    pub resource_cells: u32,
    pub resource_data_sum: u64,
    pub resource_signature: String,
    pub bridge_cells: u32,
    pub bridge_signature: String,
    pub rows: Vec<OverlayDraw>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayDraw {
    #[serde(rename = "c")]
    pub cell: [u16; 2],
    #[serde(rename = "p")]
    pub anchor: [i32; 2],
    #[serde(rename = "a")]
    pub art: u16,
    #[serde(rename = "f")]
    pub frame: u16,
    #[serde(rename = "k")]
    pub kind: OverlayKind,
    #[serde(rename = "o")]
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(rename = "i")]
    pub raw_id: u16,
    #[serde(rename = "d")]
    pub raw_data: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayKind { Resource, Bridge, Wall, Rubble, Other }


#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind { Animation, Projectile }

/// Complete current scene, not a transient event log. Missing UDP baselines
/// never leave orphan effects because the next baseline replaces this layer.
#[derive(Debug, Serialize, Deserialize)]
pub struct EffectLayer {
    pub version: u32,
    pub omitted: u32,
    pub rows: Vec<Effect>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Effect {
    pub id: u64,
    pub kind: EffectKind,
    pub world_x: i32,
    pub world_y: i32,
    pub sort_y: i32,
    pub owner_key: Option<String>,
    pub facing: u16,
    pub draw: DrawPose,
}


fn valid_asset_basename(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

impl ArtEntry {
    pub fn valid(&self) -> bool {
        (1..=8).contains(&self.names.len())
            && self.offset.iter().all(|v| (-1024..=1024).contains(v))
            && self.names.iter().all(|name| match self.kind {
                ArtKind::Voxel => valid_asset_basename(name),
                ArtKind::Shp => name.split_once('.').is_some_and(|(base, ext)|
                    valid_asset_basename(base) && matches!(ext.to_ascii_uppercase().as_str(),
                        "SHP" | "TEM" | "SNO" | "URB" | "DES" | "UBN" | "LUN")),
            })
    }
}

impl ArtCatalog {
    fn valid(&self) -> bool {
        self.version == 1 && matches!(self.theater.to_ascii_uppercase().as_str(),
            "TEMPERATE" | "SNOW" | "URBAN" | "DESERT" | "NEWURBAN" | "LUNAR")
            && self.entries.len() <= MAX_ART_ENTRIES
            && self.entries.iter().all(ArtEntry::valid)
            && self.remaps.len() <= 256
            && self.remaps.keys().all(|key| valid_text(key))
    }
}

#[derive(Debug, Deserialize, Copy, Clone, PartialEq, Eq)]
pub enum Category {
    Unit, Infantry, Structure, Aircraft,
}

#[derive(Debug, Deserialize)]
pub struct Actor {
    pub id: u64,
    pub type_name: String,
    pub owner: String,
    pub category: Category,
    pub x: u16,
    pub y: u16,
    pub health: i32,
    pub visual: Visual,
}

#[derive(Debug, Deserialize)]
pub struct Visual {
    pub world_x: i32,
    pub world_y: i32,
    pub owner_key: String,
    pub facing: u16,
    #[serde(default)]
    pub draw: Option<DrawPose>,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Default,Clone,Copy)]
pub struct Counters {
    pub accepted: u64,
    pub rejected: u64,
    pub stale: u64,
    pub incomplete_dropped: u64,
    pub duplicates: u64,
    pub map_keyframes: u64,
    pub map_references: u64,
    pub missing_map_keyframe: u64,
    pub map_keyframe_bytes: u64,
    pub map_reference_bytes: u64,
}

#[derive(Debug)]
struct Partial {
    key: FrameKey,
    tick: u64,
    body: Vec<u8>,
    seen: Vec<bool>,
    missing: usize,
}

#[derive(Debug)]
pub struct Committed {
    pub key: FrameKey,
    pub baseline: Baseline,
}

// Only a fully validated keyframe may satisfy a reference. One bounded
// cache, scoped by instance (receiver), worker generation and revision.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MapPicture {
    generation:u64,
    revision:u64,
    overlays:OverlayLayer,
    ground:crate::util::watch_terrain::GroundPatch,
    scenery:SceneryLayer,
}

pub struct Receiver {
    instance: u64,
    expected_map_hash: String,
    newest: Option<FrameKey>,
    committed: Option<(FrameKey, u64)>,
    partial: Option<Partial>,
    map_picture: Option<MapPicture>,
    pub waiting_for_map_keyframe: bool,
    pub counters: Counters,
    pub paged: crate::util::watch_pages::Ingress,
    paged_active: bool,
}

fn word(data: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_be_bytes(data.get(offset..offset + 8)?.try_into().ok()?))
}
fn half(data: &[u8], offset: usize) -> Option<usize> {
    Some(u16::from_be_bytes(data.get(offset..offset + 2)?.try_into().ok()?) as usize)
}
fn length(data: &[u8]) -> Option<usize> {
    Some(u32::from_be_bytes(data.get(40..44)?.try_into().ok()?) as usize)
}

fn valid_text(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
}
pub fn valid_map_hash(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Receiver {
    /// The instance id is obtained from the trusted local operator manifest.
    /// Map identity is bound to the independently rendered local background.
    pub fn new(instance: u64, expected_map_hash: String) -> Option<Self> {
        if instance == 0 || !valid_map_hash(&expected_map_hash) {
            return None;
        }
        Some(Self { instance, expected_map_hash, newest: None, committed: None,
            partial: None, map_picture: None, waiting_for_map_keyframe:false, counters: Counters::default(),
            paged:crate::util::watch_pages::Ingress::default(),paged_active:false })
    }

    fn invalid(&mut self) -> Option<Committed> {
        self.counters.rejected += 1;
        None
    }

    /// Already length-bounded loopback TCP replacement. Same native typed
    /// validation as UDP, with its own ordered publication sequence.
    pub fn ingest_reliable(&mut self,sequence:u64,body:serde_json::Value)->Option<Committed> {
        let Ok(body)=serde_json::from_value::<Baseline>(body) else {return self.invalid();};
        let key=FrameKey{generation:body.generation,sequence};
        let tick=body.tick;
        if sequence==0 || key.generation==0 || self.committed.is_some_and(|(old,old_tick)|
            key<=old || (key.generation==old.generation && tick<old_tick)) {
            self.counters.stale+=1;return None;
        }
        self.commit(body,key,tick,0,true)
    }

    pub fn ingest(&mut self, data: &[u8]) -> Option<Committed> {
        if crate::util::watch_pages::Lane::of(data).is_some() {
            self.paged_active=true;
            let complete=self.paged.ingest(self.instance,data);
            self.waiting_for_map_keyframe=self.paged.waiting();
            let c=complete?;
            let key=FrameKey{generation:c.generation,sequence:c.sequence};
            if self.committed.is_some_and(|(old,old_tick)|key<=old ||
                (key.generation==old.generation && c.tick<old_tick)) {
                self.counters.stale+=1;return None;
            }
            let Ok(body)=serde_json::from_value::<Baseline>(c.body) else {return self.invalid();};
            return self.commit(body,key,c.tick,0,true);
        }
        if self.paged_active {return self.invalid();}
        if data.len() <= HEADER || data.len() > DATAGRAM || data.get(..4) != Some(&b"VDS1"[..]) {
            return self.invalid();
        }
        let Some(instance) = word(data, 4) else { return self.invalid(); };
        let Some(generation) = word(data, 12) else { return self.invalid(); };
        let Some(sequence) = word(data, 20) else { return self.invalid(); };
        let Some(tick) = word(data, 28) else { return self.invalid(); };
        let Some(index) = half(data, 36) else { return self.invalid(); };
        let Some(count) = half(data, 38) else { return self.invalid(); };
        let Some(total) = length(data) else { return self.invalid(); };
        if instance != self.instance || generation == 0 || sequence == 0
            || total == 0 || total > MAX_FRAME || count != total.div_ceil(PAYLOAD)
            || index >= count {
            return self.invalid();
        }
        let offset = index * PAYLOAD;
        let expected = (total - offset).min(PAYLOAD);
        if data.len() != HEADER + expected {
            return self.invalid();
        }
        let key = FrameKey { generation, sequence };
        if self.committed.is_some_and(|(old, old_tick)| {
            key <= old || (key.generation == old.generation && tick < old_tick)
        }) || self.newest.is_some_and(|old| key < old) {
            self.counters.stale += 1;
            return None;
        }
        if self.newest.is_none_or(|old| key > old) {
            if self.partial.take().is_some() {
                self.counters.incomplete_dropped += 1;
            }
            self.newest = Some(key);
            self.partial = Some(Partial { key, tick, body: vec![0; total],
                seen: vec![false; count], missing: count });
        }
        // A conflicting duplicate invalidates that baseline; never splice
        // different ticks, lengths or payloads into the same sequence.
        let Some(pending) = self.partial.as_mut() else {
            self.counters.stale += 1;
            return None;
        };
        if pending.key != key || pending.tick != tick || pending.body.len() != total {
            self.partial = None;
            return self.invalid();
        }
        let chunk = &data[HEADER..];
        if pending.seen[index] {
            if &pending.body[offset..offset + expected] != chunk {
                self.partial = None;
                return self.invalid();
            }
            self.counters.duplicates += 1;
            return None;
        }
        pending.body[offset..offset + expected].copy_from_slice(chunk);
        pending.seen[index] = true;
        pending.missing -= 1;
        if pending.missing != 0 {
            return None;
        }
        let pending = self.partial.take()?;
        let Ok(body) = serde_json::from_slice::<Baseline>(&pending.body) else {
            return self.invalid();
        };
        self.commit(body,key,tick,pending.body.len(),false)
    }

    fn commit(&mut self,mut body:Baseline,key:FrameKey,tick:u64,wire_len:usize,paged:bool)->Option<Committed> {
        let generation=key.generation;
        let mut new_map=None;
        let mut reference=false;
        if let Some(scene)=body.observer.as_mut() {
            let p=&mut scene.projection;
            if let Some(revision)=p.map_revision {
                if revision==0 || self.map_picture.as_ref().is_some_and(|old|
                    old.generation==generation && revision<old.revision) {
                    return self.invalid();
                }
                match (&p.overlays,&p.ground,&p.scenery) {
                    (Some(overlays),Some(ground),Some(scenery))=>{
                        let candidate=MapPicture {generation,revision,overlays:overlays.clone(),
                            ground:ground.clone(),scenery:scenery.clone()};
                        if self.map_picture.as_ref().is_some_and(|old|
                            old.generation==generation && old.revision==revision && old!=&candidate) {
                            return self.invalid();
                        }
                        if paged && self.map_picture.as_ref()==Some(&candidate) {
                            reference=true;
                        } else {new_map=Some(candidate);}
                    },
                    (None,None,None)=>{
                        if paged {return self.invalid();}
                        let Some(old)=self.map_picture.as_ref().filter(|m|
                            m.generation==generation && m.revision==revision) else {
                            self.counters.missing_map_keyframe+=1;
                            self.waiting_for_map_keyframe=true;
                            return None;
                        };
                        p.overlays=Some(old.overlays.clone());
                        p.ground=Some(old.ground.clone());
                        p.scenery=Some(old.scenery.clone());
                        reference=true;
                    },
                    _=>return self.invalid(),
                }
            }
        }
        if !self.validate(&body, key, tick) {
            return self.invalid();
        }
        if let Some(map)=new_map {
            self.map_picture=Some(map);
            self.counters.map_keyframes+=1;
            self.counters.map_keyframe_bytes+=wire_len as u64;
        } else if reference {
            self.counters.map_references+=1;
            self.counters.map_reference_bytes+=wire_len as u64;
        }
        self.waiting_for_map_keyframe=false;
        self.committed = Some((key, tick));
        self.counters.accepted += 1;
        Some(Committed { key, baseline: body })
    }

    fn validate(&self, body: &Baseline, key: FrameKey, tick: u64) -> bool {
        if body.schema != "vera20k.dedicated.watch.v1" || body.instance != self.instance
            || body.generation != key.generation || body.tick != tick
            || body.phase.live() != body.observer.is_some() {
            return false;
        }
        let Some(scene) = &body.observer else { return true; };
        if scene.tick != tick || scene.projection.version != 1
            || !valid_map_hash(&scene.projection.map_hash)
            || !scene.projection.map_hash.eq_ignore_ascii_case(&self.expected_map_hash)
            || !valid_text(&scene.projection.map)
            || scene.map_width == 0 || scene.map_height == 0
            || scene.objects.len() > MAX_OBJECTS {
            return false;
        }
        if scene.projection.art.as_ref().is_some_and(|art| !art.valid()) {
            return false;
        }
        if let Some(effects) = &scene.projection.effects {
            let Some(art) = &scene.projection.art else { return false; };
            let mut effect_ids = BTreeSet::new();
            if effects.version != 1 || effects.rows.len() > MAX_EFFECTS
                || !effects.rows.iter().all(|effect|
                    effect.id != 0 && effect_ids.insert((effect.kind, effect.id))
                    && usize::from(effect.draw.art) < art.entries.len()
                    && [effect.world_x, effect.world_y, effect.sort_y].iter().all(|v|
                        (-1_000_000..=1_000_000).contains(v))
                    && effect.owner_key.as_ref().is_none_or(|key| valid_text(key))) {
                return false;
            }
        }
        if let Some(layer) = &scene.projection.overlays {
            let mut cells = BTreeSet::new();
            if layer.version != 1 || !layer.catalog.valid() || layer.rows.len() > MAX_OVERLAY_DRAWS
                || scene.projection.art.as_ref().is_none_or(|art|
                    !art.theater.eq_ignore_ascii_case(&layer.catalog.theater))
                || u64::from(layer.occupied) != layer.rows.len() as u64 + u64::from(layer.omitted) + u64::from(layer.ignored)
                || layer.resource_cells > layer.occupied || layer.bridge_cells > layer.occupied
                || layer.resource_data_sum > u64::from(layer.resource_cells) * 255
                || !valid_map_hash(&layer.resource_signature) || !valid_map_hash(&layer.bridge_signature)
                || !layer.rows.iter().all(|row|
                    row.cell[0] < scene.map_width && row.cell[1] < scene.map_height
                    && cells.insert(row.cell)
                    && layer.catalog.entries.get(usize::from(row.art)).is_some_and(|entry| entry.kind == ArtKind::Shp)
                    && row.anchor.iter().all(|v| (-1_000_000..=1_000_000).contains(v))
                    && row.owner.as_ref().is_none_or(|key| valid_text(key))) {
                return false;
            }
            if layer.rows.iter().filter(|row| row.kind == OverlayKind::Resource).count() > layer.resource_cells as usize
                || layer.rows.iter().filter(|row| row.kind == OverlayKind::Bridge).count() > layer.bridge_cells as usize {
                return false;
            }
        }
        if let Some(ground)=&scene.projection.ground {
            if !ground.valid_for(scene.map_width,scene.map_height) { return false; }
        }
        if let Some(scenery)=&scene.projection.scenery {
            let mut ids=BTreeSet::new();
            if scenery.version!=1 || !scenery.catalog.valid() || scenery.rows.len()>MAX_SCENERY_DRAWS
                || scene.projection.art.as_ref().is_none_or(|a|
                    !a.theater.eq_ignore_ascii_case(&scenery.catalog.theater))
                || !scenery.rows.iter().all(|row|
                    row.id!=0 && ids.insert((row.kind,row.id))
                    && scenery.catalog.entries.get(usize::from(row.art)).is_some_and(|entry|entry.kind==ArtKind::Shp)
                    && row.anchor.iter().all(|v|(-1_000_000..=1_000_000).contains(v))) {
                return false;
            }
        }
        let mut ids = BTreeSet::new();
        scene.objects.iter().all(|actor| {
            let draw_valid = actor.visual.draw.is_none_or(|draw| {
                !actor.visual.hidden && scene.projection.art.as_ref().is_some_and(|catalog|
                    usize::from(draw.art) < catalog.entries.len())
            });
            let hidden_valid = !actor.visual.hidden || scene.projection.art.is_some();
            draw_valid && hidden_valid &&
            actor.id != 0 && ids.insert(actor.id)
                && valid_text(&actor.type_name) && valid_text(&actor.owner)
                && valid_text(&actor.visual.owner_key)
                && (-1_000_000..=1_000_000).contains(&actor.visual.world_x)
                && (-1_000_000..=1_000_000).contains(&actor.visual.world_y)
        })
    }
}

#[cfg(all(test, tests_net))]
mod tests {
    use super::*;

    fn packets(generation: u64, sequence: u64, tick: u64, phase: &str,
               observer: serde_json::Value) -> Vec<Vec<u8>> {
        let body = serde_json::to_vec(&serde_json::json!({
            "schema":"vera20k.dedicated.watch.v1", "instance": 7, "generation":generation,
            "phase":phase, "tick":tick, "observer":observer,
        })).unwrap();
        let count = body.len().div_ceil(PAYLOAD);
        body.chunks(PAYLOAD).enumerate().map(|(index, bytes)| {
            let mut packet = b"VDS1".to_vec();
            for value in [7, generation, sequence, tick] {
                packet.extend(value.to_be_bytes());
            }
            packet.extend((index as u16).to_be_bytes());
            packet.extend((count as u16).to_be_bytes());
            packet.extend((body.len() as u32).to_be_bytes());
            packet.extend(bytes);
            packet
        }).collect()
    }

    fn scene(tick: u64, hash: &str) -> serde_json::Value {
        let objects: Vec<_> = (1..=30).map(|id| serde_json::json!({
            "id":id,"type_name":"MTNK","owner":"AI","category":"Unit","x":5,"y":5,"health":100,
            "visual":{"world_x":100,"world_y":200,"owner_key":"HouseA","facing":0}
        })).collect();
        serde_json::json!({"tick":tick, "binary_frame":tick, "map_width":128, "map_height":128,
            "projection":{"version":1,"map":"Dustbowl.mmx","map_hash":hash,"seed":0},
            "objects":objects})
    }

    #[test]
    fn reliable_view_uses_same_typed_identity_and_stale_barriers() {
        let hash="0123456789abcdef";
        let mut receiver=Receiver::new(7,hash.into()).unwrap();
        let body=|gen,tick,map_hash|serde_json::json!({
            "schema":"vera20k.dedicated.watch.v1","instance":7,
            "generation":gen,"phase":"running","tick":tick,
            "observer":scene(tick,map_hash)});
        assert!(receiver.ingest_reliable(1,body(1,1,hash)).is_some());
        assert!(receiver.ingest_reliable(2,body(1,2,"aaaaaaaaaaaaaaaa")).is_none());
        assert!(receiver.ingest_reliable(3,body(1,3,hash)).is_some());
        assert!(receiver.ingest_reliable(4,body(1,2,hash)).is_none());
        assert!(receiver.ingest_reliable(1,body(2,0,hash)).is_some());
        assert!(receiver.ingest_reliable(5,body(1,4,hash)).is_none());
    }

    #[test]
    fn paged_transport_reassembles_before_typed_validation() {
        use crate::util::watch_pages::{build,packets,Lane};
        let hash="0123456789abcdef";
        let mut receiver=Receiver::new(7,hash.into()).unwrap();
        for (seq,map_hash,expected) in [(1,hash,true),(2,"aaaaaaaaaaaaaaaa",false)] {
            let body=serde_json::json!({"schema":"vera20k.dedicated.watch.v1",
                "instance":7,"generation":1,"phase":"running","tick":seq,
                "observer":scene(seq,map_hash)});
            let bundle=build(body).unwrap();
            let mut got=None;
            for packet in packets(Lane::Manifest,7,1,seq,seq,&bundle.manifest) {
                got=receiver.ingest(&packet).or(got);
            }
            for (i,page) in bundle.pages.iter().enumerate() {
                for packet in packets(page.lane,7,1,seq*100+i as u64,seq,&page.compressed) {
                    got=receiver.ingest(&packet).or(got);
                }
            }
            assert_eq!(got.is_some(),expected);
        }
    }

    #[test]
    fn additive_art_catalog_and_pose_are_validated() {
        let hash = "0123456789abcdef";
        let mut receiver = Receiver::new(7, hash.into()).unwrap();
        let mut row = scene(1, hash);
        row["projection"]["art"] = serde_json::json!({
            "version":1, "theater":"TEMPERATE",
            "entries":[{"kind":"voxel","names":["MTNK"],"offset":[0,0]},
                {"kind":"shp","names":["GACNST.SHP"],"offset":[0,-15]}],
            "remaps":{}
        });
        row["objects"][0]["visual"]["draw"] = serde_json::json!({"art":0,"frame":3});
        let mut received = None;
        for packet in packets(1, 1, 1, "running", row.clone()) {
            received = receiver.ingest(&packet).or(received);
        }
        assert!(received.is_some());

        for (sequence, bad) in [
            (2, serde_json::json!({"kind":"voxel","names":["../MTNK"],"offset":[0,0]})),
            (3, serde_json::json!({"kind":"shp","names":["GACNST.EXE"],"offset":[0,0]})),
        ] {
            let mut invalid = row.clone();
            invalid["projection"]["art"]["entries"][0] = bad;
            for packet in packets(1, sequence, 1, "running", invalid) {
                assert!(receiver.ingest(&packet).is_none());
            }
        }
        row["objects"][0]["visual"]["draw"]["art"] = serde_json::json!(99);
        for packet in packets(1, 4, 1, "running", row.clone()) {
            assert!(receiver.ingest(&packet).is_none());
        }
        row["objects"][0]["visual"]["draw"]["art"] = serde_json::json!(0);
        row["objects"][0]["visual"]["hidden"] = serde_json::json!(true);
        for packet in packets(1, 5, 1, "running", row) {
            assert!(receiver.ingest(&packet).is_none());
        }
    }

    #[test]
    fn map_revision_references_need_matching_validated_keyframe() {
        let hash="0123456789abcdef";
        let mut receiver=Receiver::new(7,hash.into()).unwrap();
        let mut full=scene(1,hash);
        let catalog=serde_json::json!({"version":1,"theater":"TEMPERATE","remaps":{},"entries":[]});
        let p=&mut full["projection"];
        p["art"]=catalog.clone();
        p["map_revision"]=serde_json::json!(1);
        p["overlays"]=serde_json::json!({"version":1,"catalog":catalog.clone(),
            "occupied":0,"omitted":0,"ignored":0,"resource_cells":0,"resource_data_sum":0,
            "resource_signature":hash,"bridge_cells":0,"bridge_signature":hash,"rows":[]});
        p["ground"]=serde_json::json!({"version":1,"base_signature":"0".repeat(64),
            "rows":[[5,6,7,0,1,0]],"omitted":0});
        p["scenery"]=serde_json::json!({"version":1,"catalog":catalog,"rows":[],"omitted":0});
        let mut reference=full.clone();
        for name in ["overlays","ground","scenery"] {
            reference["projection"].as_object_mut().unwrap().remove(name);
        }
        let feed=|rx:&mut Receiver,generation,seq,row| {
            let mut committed=None;
            for packet in packets(generation,seq,1,"running",row) {
                committed=rx.ingest(&packet).or(committed);
            }
            committed
        };
        // A missing first keyframe does not borrow unrelated old map content.
        assert!(feed(&mut receiver,1,1,reference.clone()).is_none());
        assert_eq!(receiver.counters.missing_map_keyframe,1);
        assert!(feed(&mut receiver,1,2,full.clone()).is_some());
        let assembled=feed(&mut receiver,1,3,reference.clone()).unwrap();
        assert_eq!(assembled.baseline.observer.unwrap().projection.ground.unwrap().rows.len(),1);
        assert_eq!(receiver.counters.map_references,1);
        // Partial map layers cannot promote a new revision.
        let mut partial=full.clone();
        partial["projection"]["scenery"]=serde_json::Value::Null;
        assert!(feed(&mut receiver,1,4,partial).is_none());
        // Altering data under an unchanged revision fails.
        let mut conflict=full.clone();
        conflict["projection"]["ground"]["rows"]=serde_json::json!([]);
        assert!(feed(&mut receiver,1,5,conflict).is_none());
        let mut empty=full.clone();
        empty["projection"]["map_revision"]=serde_json::json!(2);
        empty["projection"]["ground"]["rows"]=serde_json::json!([]);
        assert!(feed(&mut receiver,1,6,empty).unwrap().baseline.observer.unwrap()
            .projection.ground.unwrap().rows.is_empty());
        assert!(feed(&mut receiver,1,7,reference.clone()).is_none());
        assert!(feed(&mut receiver,2,8,reference).is_none());
        assert!(feed(&mut receiver,2,9,full).is_some());
    }

    #[test]
    fn overlay_baseline_replaces_cells_and_rejects_invalid_rows() {
        let hash = "0123456789abcdef";
        let mut receiver = Receiver::new(7, hash.into()).unwrap();
        let mut row = scene(1, hash);
        let catalog = serde_json::json!({"version":1,"theater":"TEMPERATE","remaps":{},
            "entries":[{"kind":"shp","palette":"resource","names":["TIB01.TEM"],"offset":[0,-12]}]});
        row["projection"]["art"] = catalog.clone();
        let cell = serde_json::json!({"c":[5,6],"p":[0,180],"a":0,"f":4,"k":"resource","i":100,"d":4});
        row["projection"]["overlays"] = serde_json::json!({
            "version":1,"catalog":catalog,"occupied":1,"omitted":0,"ignored":0,
            "resource_cells":1,"resource_data_sum":4,"resource_signature":hash,
            "bridge_cells":0,"bridge_signature":hash,"rows":[cell.clone()]});
        let feed = |receiver: &mut Receiver, sequence, row| {
            let mut committed = None;
            for packet in packets(1, sequence, 1, "running", row) {
                committed = receiver.ingest(&packet).or(committed);
            }
            committed
        };
        let first = feed(&mut receiver, 1, row.clone()).unwrap();
        assert_eq!(first.baseline.observer.unwrap().projection.overlays.unwrap().rows[0].raw_data, 4);
        for (sequence, field, value) in [
            (2, "a", serde_json::json!(999)),
            (3, "c", serde_json::json!([128,6])),
        ] {
            let mut invalid = row.clone();
            invalid["projection"]["overlays"]["rows"][0][field] = value;
            assert!(feed(&mut receiver, sequence, invalid).is_none());
        }
        let mut duplicate = row.clone();
        duplicate["projection"]["overlays"]["rows"] = serde_json::json!([cell.clone(),cell]);
        duplicate["projection"]["overlays"]["occupied"] = serde_json::json!(2);
        duplicate["projection"]["overlays"]["resource_cells"] = serde_json::json!(2);
        assert!(feed(&mut receiver, 4, duplicate).is_none());
        // Lost complete state is harmless; the next fully received baseline
        // can remove ore with no retransmit, tombstone, or ack.
        let incomplete = packets(1, 5, 1, "running", row.clone());
        assert!(incomplete.len() > 1);
        for packet in &incomplete[1..] { assert!(receiver.ingest(packet).is_none()); }
        let layer = &mut row["projection"]["overlays"];
        layer["rows"] = serde_json::json!([]);
        layer["occupied"] = serde_json::json!(0);
        layer["resource_cells"] = serde_json::json!(0);
        layer["resource_data_sum"] = serde_json::json!(0);
        let empty = feed(&mut receiver, 6, row).unwrap();
        assert!(empty.baseline.observer.unwrap().projection.overlays.unwrap().rows.is_empty());
        assert!(receiver.ingest(&incomplete[0]).is_none());
    }

    #[test]
    fn effect_baseline_replaces_previous_and_rejects_bad_references() {
        let hash = "0123456789abcdef";
        let mut receiver = Receiver::new(7, hash.into()).unwrap();
        let mut row = scene(1, hash);
        row["projection"]["art"] = serde_json::json!({
            "version":1,"theater":"TEMPERATE","remaps":{},
            "entries":[{"kind":"shp","palette":"anim","names":["EXPLOSML.SHP"],"offset":[0,0]}]
        });
        let effect = serde_json::json!({
            "id":100,"kind":"animation","world_x":120,"world_y":200,"sort_y":200,
            "owner_key":null,"facing":0,"draw":{"art":0,"frame":3}
        });
        row["projection"]["effects"] = serde_json::json!({"version":1,"omitted":0,"rows":[effect.clone()]});
        let mut receive = |sequence, tick, row| {
            let mut committed = None;
            for packet in packets(1, sequence, tick, "running", row) {
                committed = receiver.ingest(&packet).or(committed);
            }
            committed
        };
        let committed = receive(1, 1, row.clone()).unwrap();
        assert_eq!(committed.baseline.observer.unwrap().projection.effects.unwrap().rows.len(), 1);
        let mut invalid = row.clone();
        invalid["projection"]["effects"]["rows"][0]["draw"]["art"] = serde_json::json!(999);
        assert!(receive(2, 1, invalid).is_none());
        let mut duplicate = row.clone();
        duplicate["projection"]["effects"]["rows"] = serde_json::json!([effect.clone(),effect]);
        assert!(receive(3, 1, duplicate).is_none());
        let mut missing_catalog = row.clone();
        missing_catalog["projection"]["art"] = serde_json::Value::Null;
        assert!(receive(4, 1, missing_catalog).is_none());
        row["projection"]["effects"]["rows"] = serde_json::json!([]);
        let committed = receive(5, 1, row).unwrap();
        assert!(committed.baseline.observer.unwrap().projection.effects.unwrap().rows.is_empty());
    }

    #[test]
    fn loss_reorder_recovery_and_map_identity() {
        let hash = "0123456789abcdef";
        let mut receiver = Receiver::new(7, hash.into()).unwrap();
        let a = packets(1, 1, 1, "running", scene(1, hash));
        assert!(a.len() > 1);
        assert!(receiver.ingest(&a[0]).is_none());
        let b = packets(1, 2, 2, "running", scene(2, hash));
        let mut output = None;
        for p in b.iter().rev() {
            if let Some(frame) = receiver.ingest(p) { output = Some(frame); }
        }
        assert_eq!(output.unwrap().baseline.tick, 2);
        assert_eq!(receiver.counters.incomplete_dropped, 1);
        for p in a.iter().chain(&b) { assert!(receiver.ingest(p).is_none()); }
        // New generation can restart sequence, publishes no recovering scene.
        let r = packets(2, 1, 2, "recovering", serde_json::Value::Null);
        assert!(receiver.ingest(&r[0]).unwrap().baseline.observer.is_none());
        let wrong = packets(2, 2, 3, "running", scene(3, "aaaaaaaaaaaaaaaa"));
        for p in &wrong { assert!(receiver.ingest(p).is_none()); }
        let good = packets(2, 3, 4, "running", scene(4, hash));
        assert_eq!(good.iter().filter_map(|p| receiver.ingest(p)).count(), 1);
        assert_eq!(receiver.counters.accepted, 3);
    }

    #[test]
    fn malformed_duplicate_and_oversize_never_publish() {
        let hash = "0123456789abcdef";
        let mut receiver = Receiver::new(7, hash.into()).unwrap();
        let a = packets(1, 1, 1, "running", scene(1, hash));
        assert!(receiver.ingest(&a[0]).is_none());
        assert!(receiver.ingest(&a[0]).is_none());
        let mut corrupt = a[0].clone();
        corrupt[HEADER] ^= 1;
        assert!(receiver.ingest(&corrupt).is_none());
        for p in a.iter().skip(1) { assert!(receiver.ingest(p).is_none()); }
        let mut oversized = a[0].clone();
        oversized[40..44].copy_from_slice(&((MAX_FRAME + 1) as u32).to_be_bytes());
        assert!(receiver.ingest(&oversized).is_none());
        assert_eq!(receiver.counters.accepted, 0);
        assert_eq!(receiver.counters.duplicates, 1);
        assert_eq!(receiver.counters.rejected, 2);
    }
}
