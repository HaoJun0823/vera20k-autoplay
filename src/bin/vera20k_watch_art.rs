//! DS-C2.2: local, indexed sprite/voxel art for a read-only VDS1 scene.
//! No SimHost, scenario runtime, replay, or network-supplied asset bytes.
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, path::Path};
use vera20k::{
    assets::{asset_manager::{AssetManager, MediaArchiveMode}, pal_file::Palette,
        shp_file::ShpFile, vpl_file::VplFile},
    map::{source::load_map_ini_by_name_or_path_with_assets, theater::load_scenario_theater},
    net::dedicated_watch::{ArtCatalog, ArtEntry, ArtKind, ArtPalette, DrawPose},
    render::{unit_atlas::composite_observer_vxl_cpu, vxl_raster::VxlRenderParams},
    rules::{object_image::read_map_theater, voxel_asset_catalog::VoxelPart},
};

const MAX_SPRITE: u32 = 1024;
const MAX_CACHE_BYTES: usize = 32 * 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 512;
const MAX_MODELS: usize = 32;
const NEW_RASTERS_PER_FRAME: usize = 12;

#[derive(Default, Debug, serde::Serialize)]
pub struct ArtStats {
    pub shp: usize,
    pub voxel: usize,
    pub structures: usize,
    pub infantry: usize,
    pub fallback: usize,
    pub hidden: usize,
    pub clipped: usize,
    pub deferred: usize,
    pub animations: usize,
    pub projectiles: usize,
    pub effects_skipped: usize,
    pub effects_clipped: usize,
    pub effects_deferred: usize,
    pub effects_omitted: u32,
    pub overlays: usize,
    pub resources: usize,
    pub resource_draw_signature: u64,
    pub resource_deferred: usize,
    pub bridges: usize,
    pub overlays_clipped: usize,
    pub overlays_missing: usize,
    pub overlays_deferred: usize,
    pub overlays_omitted: u32,
    pub terrain_objects: usize,
    pub smudges: usize,
    pub scenery_clipped: usize,
    pub scenery_missing: usize,
    pub scenery_deferred: usize,
    pub scenery_omitted: u32,
}

pub struct IndexedSprite {
    pub width: u32,
    pub height: u32,
    pub offset: [i32; 2],
    pub pixels: Vec<u8>,
}
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SpriteKey(ArtEntry, u32, u8, u8);
type Ramp = [[u8; 3]; 16];

pub struct ResolvedSprite<'a> {
    pub key: SpriteKey,
    pub sprite: &'a IndexedSprite,
    pub palette: &'a Palette,
    pub ramp: Option<Ramp>,
    pub origin: [i32; 2],
}

impl ResolvedSprite<'_> {
    /// Converted only on GPU atlas miss; transparent index zero stays clear.
    pub fn rgba(&self) -> Vec<u8> {
        self.sprite.pixels.iter().flat_map(|&index| {
            if index == 0 { return [0, 0, 0, 0]; }
            let c = self.palette.color(index);
            let [r, g, b] = if (16..32).contains(&index) {
                self.ramp.map_or([c.r, c.g, c.b], |ramp| ramp[usize::from(index - 16)])
            } else { [c.r, c.g, c.b] };
            [r, g, b, 255]
        }).collect()
    }
}
struct Cached {
    sprite: Option<IndexedSprite>,
    last_used: u64,
}

pub struct WatchArt {
    assets: AssetManager,
    palette: Palette,
    anim_palette: Option<Palette>,
    theater_palette: Palette,
    tile_lookup: vera20k::map::theater::TilesetLookup,
    ground_light: vera20k::map::lighting::LightingProfileUnits,
    resource_palette: Palette,
    theater: String,
    vpl: Option<VplFile>,
    models: BTreeMap<String, Option<VoxelPart>>,
    cache: BTreeMap<SpriteKey, Cached>,
    bytes: usize,
    stamp: u64,
    budget: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtFailure { Missing, Deferred }

impl WatchArt {
    pub fn load(root: &Path, map: &str, map_hash: &str) -> Result<Self> {
        let mut assets = AssetManager::new(root, MediaArchiveMode::STOCK_DIGITAL)?;
        // The map identity comes from both a local INI and the independently
        // generated C2.1 backdrop metadata. Packet data never selects a path.
        let loaded = load_map_ini_by_name_or_path_with_assets(root, map, &assets)?;
        ensure!(format!("{:016x}", loaded.ini.content_hash()).eq_ignore_ascii_case(map_hash),
            "watch retail map hash does not match backdrop");
        let theater = read_map_theater(&loaded.ini);
        let ground_light=vera20k::map::lighting::parse_lighting_profiles(&loaded.ini).normal;
        let data = load_scenario_theater(&mut assets, &theater, &loaded.ini, false)?
            .context("watch theater unavailable")?;
        let anim_palette = assets.get_ref("anim.pal").and_then(|data| Palette::from_bytes(data).ok());
        let vpl = assets.get_ref("voxels.vpl").and_then(|data| VplFile::from_bytes(data).ok());
        Ok(Self {
            assets, palette: data.unit_palette, anim_palette, theater, vpl,
            theater_palette: data.iso_palette, resource_palette: data.tiberium_palette,
            tile_lookup: data.lookup, ground_light,
            models: BTreeMap::new(), cache: BTreeMap::new(),
            bytes: 0, stamp: 0, budget: 0,
        })
    }

    pub fn ground_lights(&self,rows:&[vera20k::util::watch_terrain::GroundRow])
        ->vera20k::map::lighting::CellLightGrid {
        vera20k::map::lighting::build_cell_light_grid_from_heights_and_units_with_detail(
            rows.iter().map(|row|((row.0,row.1),row.5)),self.ground_light.into(),2)
    }

    pub fn load_ground_images(&self,needed:&std::collections::HashSet<vera20k::map::theater::TileKey>)
        ->std::collections::HashMap<vera20k::map::theater::TileKey,vera20k::map::theater::TileImage> {
        vera20k::map::theater::load_tile_images(&self.assets,&self.tile_lookup,&self.theater_palette,needed)
    }

    pub fn begin_frame(&mut self) {
        self.budget = NEW_RASTERS_PER_FRAME;
    }

    fn shp(&self, entry: &ArtEntry, frame: u32) -> Option<IndexedSprite> {
        // The first existing native candidate wins. Never substitute a
        // different image just because its unrelated frame index is valid.
        let bytes = entry.names.iter().find_map(|name| self.assets.get_ref(name))?;
        let [cw, ch] = ShpFile::canvas_size_from_bytes(bytes).ok()?;
        if u32::from(cw) > MAX_SPRITE || u32::from(ch) > MAX_SPRITE { return None; }
        let index = usize::try_from(frame).ok()?;
        if index >= usize::from(ShpFile::frame_count_from_bytes(bytes).ok()?) { return None; }
        let [x, y, w, h] = ShpFile::frame_bounds_from_bytes(bytes, index).ok()?;
        if !(1..=MAX_SPRITE as i32).contains(&w) || !(1..=MAX_SPRITE as i32).contains(&h)
            || x.abs() > 4096 || y.abs() > 4096 { return None; }
        let pixels = ShpFile::decode_frame(bytes, index).ok()?;
        if pixels.len() != w as usize * h as usize { return None; }
        Some(IndexedSprite { width: w as u32, height: h as u32,
            offset: [x - i32::from(cw) / 2, y - i32::from(ch) / 2], pixels })
    }

    fn voxel(&self, entry: &ArtEntry, part: &VoxelPart, frame: u32, facing: u8, turret: u8) -> Option<IndexedSprite> {
        let params = VxlRenderParams { frame, facing, ..Default::default() };
        let sprite = composite_observer_vxl_cpu(&self.assets, part.vxl(), part.hva(),
            entry.names.first()?, &params, turret, self.vpl.as_ref());
        if !(1..=MAX_SPRITE).contains(&sprite.width) || !(1..=MAX_SPRITE).contains(&sprite.height)
            || !sprite.offset_x.is_finite() || !sprite.offset_y.is_finite()
            || sprite.offset_x.abs() > 4096. || sprite.offset_y.abs() > 4096.
            || sprite.palette_indices.len() != sprite.width as usize * sprite.height as usize {
            return None;
        }
        Some(IndexedSprite { width: sprite.width, height: sprite.height,
            offset: [sprite.offset_x as i32, sprite.offset_y as i32], pixels: sprite.palette_indices })
    }

    pub fn resolve(&mut self, catalog: &ArtCatalog, draw: DrawPose, facing: u16,
                   owner_key: Option<&str>) -> std::result::Result<ResolvedSprite<'_>, ArtFailure> {
        if !catalog.theater.eq_ignore_ascii_case(&self.theater) { return Err(ArtFailure::Missing); }
        let entry = catalog.entries.get(usize::from(draw.art)).ok_or(ArtFailure::Missing)?;
        let mut frame = draw.frame;
        let direction = |value: u16| ((value >> 11) as u8) * 8;
        let (facing, turret) = if entry.kind == ArtKind::Voxel {
            (direction(facing), direction(draw.turret_facing.unwrap_or(facing)))
        } else { (0, 0) };
        let part = if entry.kind == ArtKind::Voxel {
            let name = entry.names.first().ok_or(ArtFailure::Missing)?;
            if !self.models.contains_key(name) {
                if self.budget == 0 { return Err(ArtFailure::Deferred); }
                self.budget -= 1;
                if self.models.len() >= MAX_MODELS { self.models.clear(); }
                self.models.insert(name.clone(), VoxelPart::load(&self.assets, name, false));
            }
            let part = self.models.get(name).and_then(Option::as_ref).ok_or(ArtFailure::Missing)?;
            frame = part.hva().map_or(0, |hva| frame % hva.frame_count.max(1));
            Some(part.clone())
        } else { None };
        let key = SpriteKey(entry.clone(), frame, facing, turret);
        self.stamp = self.stamp.saturating_add(1);
        if !self.cache.contains_key(&key) {
            if self.budget == 0 { return Err(ArtFailure::Deferred); }
            self.budget -= 1;
            let sprite = match part.as_ref() {
                Some(part) => self.voxel(entry, part, frame, facing, turret),
                None => self.shp(entry, frame),
            }.filter(|sprite| sprite.pixels.iter().any(|&index| index != 0));
            let len = sprite.as_ref().map_or(0, |sprite| sprite.pixels.len());
            while self.cache.len() >= MAX_CACHE_ENTRIES || self.bytes + len > MAX_CACHE_BYTES {
                let old = self.cache.iter().min_by_key(|(_, row)| row.last_used)
                    .map(|(key, _)| key.clone()).ok_or(ArtFailure::Missing)?;
                if let Some(row) = self.cache.remove(&old) {
                    self.bytes -= row.sprite.map_or(0, |sprite| sprite.pixels.len());
                }
            }
            self.bytes += len;
            self.cache.insert(key.clone(), Cached { sprite, last_used: self.stamp });
        }
        let row = self.cache.get_mut(&key).ok_or(ArtFailure::Missing)?;
        row.last_used = self.stamp;
        let sprite = row.sprite.as_ref().ok_or(ArtFailure::Missing)?;
        let (palette, ramp) = match entry.palette {
            ArtPalette::Unit => (&self.palette, owner_key.and_then(|owner|
                catalog.remaps.get(&owner.to_ascii_lowercase()).copied())),
            ArtPalette::Anim => (self.anim_palette.as_ref().ok_or(ArtFailure::Missing)?, None),
            ArtPalette::Theater => (&self.theater_palette, None),
            ArtPalette::Resource => (&self.resource_palette, None),
        };
        Ok(ResolvedSprite { key, sprite, palette, ramp, origin: [
            entry.offset[0].saturating_add(sprite.offset[0]),
            entry.offset[1].saturating_add(sprite.offset[1]),
        ] })
    }
}
