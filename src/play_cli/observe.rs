//! The versioned responses from the headless match.

use crate::map::entities::EntityCategory;
use crate::sim::production::{BuildQueueState, ProductionCategory};
use serde::Serialize;
use std::collections::BTreeMap;

// Serialization twin of net::dedicated_watch; no net dependency in play-cli.
/// Additive, independently versioned VDS1 art metadata. All filenames are
/// logical retail asset names, never paths or downloaded assets.
#[derive(Debug, Clone, Serialize)]
pub struct ArtCatalog {
    pub version: u32,
    pub theater: String,
    pub entries: Vec<ArtEntry>,
    pub remaps: BTreeMap<String, [[u8; 3]; 16]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtKind { Shp, Voxel }

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtPalette { #[default] Unit, Anim, Theater, Resource }
impl ArtPalette { fn is_unit(&self) -> bool { *self == Self::Unit } }

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct ArtEntry {
    pub kind: ArtKind,
    #[serde(skip_serializing_if = "ArtPalette::is_unit")]
    pub palette: ArtPalette,
    pub names: Vec<String>,
    pub offset: [i32; 2],
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct DrawPose {
    pub art: u16,
    pub frame: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turret_facing: Option<u16>,
}

pub const MAX_ART_ENTRIES: usize = 256;
pub const MAX_EFFECTS: usize = 1024;

pub const MAX_OVERLAY_DRAWS: usize = 4096;
pub const MAX_SCENERY_DRAWS: usize = 2048;

#[derive(Debug, Clone, Serialize)]
pub struct SceneryLayer {
    pub version: u32,
    pub catalog: ArtCatalog,
    pub rows: Vec<SceneryDraw>,
    pub omitted: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all="snake_case")]
pub enum SceneryKind { TerrainObject, Smudge }
#[derive(Debug, Clone, Serialize)]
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
#[derive(Debug, Clone, Serialize)]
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

#[derive(Debug, Clone, Serialize)]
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(rename = "i")]
    pub raw_id: u16,
    #[serde(rename = "d")]
    pub raw_data: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayKind { Resource, Bridge, Wall, Rubble, Other }


#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind { Animation, Projectile }

/// Complete current scene, not a transient event log. Missing UDP baselines
/// never leave orphan effects because the next baseline replaces this layer.
#[derive(Debug, Serialize)]
pub struct EffectLayer {
    pub version: u32,
    pub omitted: u32,
    pub rows: Vec<Effect>,
}

#[derive(Debug, Serialize)]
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



pub const SCHEMA: &str = "vera20k.play.v1";

#[derive(Debug, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Ready {
        schema: &'static str,
        map: String,
        seed: u32,
        observation: Observation,
    },
    State {
        observation: Observation,
    },
    Queued {
        tick: u64,
    },
    BuildOptions {
        options: Vec<BuildOption>,
    },
    Placement {
        valid: bool,
        in_build_area: bool,
        foundation_visible: bool,
        reason: Option<&'static str>,
    },
    Cell {
        x: u16,
        y: u16,
        revealed: bool,
        visible: bool,
        level: Option<u8>,
        land_type: Option<u8>,
    },
    Error {
        message: String,
        fatal: bool,
    },
    Finished {
        reason: FinishReason,
        observation: Observation,
    },
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    Quit,
    Eof,
    TickLimit,
    Victory,
    Defeat,
    MatchEnded,
}

#[derive(Debug, Serialize)]
pub struct Observation {
    pub tick: u64,
    pub binary_frame: u32,
    pub state_hash: String,
    pub map_width: u16,
    pub map_height: u16,
    pub house: House,
    pub units: Vec<Object>,
    /// Non-owned objects in visible cells. This is a diagnostic view of those cells.
    pub contacts: Vec<Object>,
    pub factories: Vec<Factory>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_options: Option<Vec<BuildOption>>,
}

/// Diagnostic full observer view; only for an authorized spectator endpoint.
/// It contains no native Simulation or hidden-state RNG. It is not a player view
/// and does not implement the renderer's full presentation contract yet.
#[derive(Debug, Serialize)]
pub struct ObserverFrame {
    pub tick: u64,
    pub binary_frame: u32,
    pub map_width: u16,
    pub map_height: u16,
    pub objects: Vec<ObserverObject>,
    /// Additive VDS1 presentation metadata. Ordinary CLI observations are unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection: Option<ObserverProjection>,
}

#[derive(Debug, Serialize)]
pub struct ObserverProjection {
    pub version: u32,
    pub map: String,
    pub map_hash: String,
    pub seed: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<ArtCatalog>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effects: Option<EffectLayer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlays: Option<OverlayLayer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ground: Option<crate::util::watch_terrain::GroundPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scenery: Option<SceneryLayer>,
}

#[derive(Debug, Serialize)]
pub struct ObserverObject {
    #[serde(flatten)]
    pub object: Object,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visual: Option<ObserverVisual>,
}

#[derive(Debug, Serialize)]
pub struct ObserverVisual {
    /// Native world pixels at zoom 1 (not the actual sprite/voxel anchor).
    pub world_x: i32,
    pub world_y: i32,
    pub owner_key: String,
    pub facing: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draw: Option<DrawPose>,
    #[serde(skip_serializing_if = "is_false")]
    pub hidden: bool,
}

fn is_false(value: &bool) -> bool { !*value }

#[derive(Debug, Serialize)]
pub struct House {
    pub name: String,
    pub credits: i32,
    pub spent_credits: i32,
    pub power_output: i32,
    pub power_drain: i32,
}

#[derive(Debug, Serialize)]
pub struct Object {
    pub id: u64,
    pub type_name: String,
    pub owner: String,
    pub category: EntityCategory,
    pub x: u16,
    pub y: u16,
    pub health: i32,
}

#[derive(Debug, Serialize)]
pub struct Factory {
    pub category: ProductionCategory,
    pub type_name: String,
    pub progress: u16,
    pub state: BuildQueueState,
    pub queue: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct BuildOption {
    pub type_name: String,
    pub category: ProductionCategory,
    pub cost: i32,
}
