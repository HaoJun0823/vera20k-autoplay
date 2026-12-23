//! DS-C3: a presentation-only native sprite-batch viewport. The background
//! remains a separately verified map raster. Actor and effect quads stay at
//! native world resolution and are drawn by VERA's existing GPU BatchRenderer.
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use std::{collections::{BTreeMap, HashSet}, time::Duration};
use crate::{
    net::dedicated_watch::{Actor, ArtCatalog, ArtKind, Category, DrawPose, Effect, EffectKind, ObserverScene, OverlayKind, SceneryKind, SceneryDraw},
    map::{terrain::{iso_to_screen,TerrainGrid,TerrainCell,TilePlacement,TILE_WIDTH,TILE_HEIGHT},
        theater::TileKey},
    util::watch_terrain::{GroundBase,GroundPatch,GroundRow},
    render::{batch::{BatchRenderer, BatchTexture, DepthAxis, SpriteInstance},
        terrain_instances::{TerrainDrawGrid,TerrainInstances,build_visible_instances},
        tile_atlas::{TileAtlas,build_atlas},
        frame_readback::PendingTextureReadback, gpu::GpuContext},
};
use winit::keyboard::{Key, NamedKey};
use super::watch_art::{ArtFailure, ArtStats, ResolvedSprite, SpriteKey, WatchArt};

const ATLAS_SIDE: u32 = 2048;
const MAX_ATLAS_KEYS: usize = 2048;
const MAX_UPLOAD_BYTES: usize = 8 * 1024 * 1024;
const MAX_ATLAS_UPLOADS: usize = 64;

#[derive(Clone, Copy)]
struct Rect { x: u32, y: u32, w: u32, h: u32 }
type AtlasKey = (SpriteKey, Option<[[u8; 3]; 16]>);

// No in-frame eviction/reuse: every submitted instance refers to an immutable
// slot until the draw has completed. Full page retires at the NEXT composition.
struct Atlas {
    texture: wgpu::Texture,
    batch_texture: BatchTexture,
    slots: BTreeMap<AtlasKey, Rect>,
    cursor: [u32; 2],
    row_height: u32,
    reset_next: bool,
    uploads: usize,
    upload_bytes: usize,
    hits: usize,
    resets: u64,
}

impl Atlas {
    fn new(gpu: &GpuContext, batch: &BatchRenderer) -> Self {
        let (texture, batch_texture) = batch.create_blank_updatable_texture(
            gpu.device(), ATLAS_SIDE, ATLAS_SIDE, wgpu::FilterMode::Nearest);
        let mut atlas = Self { texture, batch_texture, slots: BTreeMap::new(),
            cursor: [1, 3], row_height: 0, reset_next: false,
            uploads: 0, upload_bytes: 0, hits: 0, resets: 0 };
        // Reserved white texel for diagnostic markers, never recycled.
        atlas.write(gpu, Rect { x: 0, y: 0, w: 1, h: 1 }, &[255; 4]);
        atlas
    }

    fn begin(&mut self) {
        if self.reset_next {
            self.slots.clear();
            self.cursor = [1, 3];
            self.row_height = 0;
            self.reset_next = false;
            self.resets += 1;
        }
        self.uploads = 0; self.upload_bytes = 0; self.hits = 0;
    }

    fn write(&mut self, gpu: &GpuContext, r: Rect, bytes: &[u8]) {
        gpu.queue().write_texture(wgpu::TexelCopyTextureInfo {
            texture: &self.texture, mip_level: 0, origin: wgpu::Origin3d { x:r.x,y:r.y,z:0 },
            aspect: wgpu::TextureAspect::All,
        }, bytes, wgpu::TexelCopyBufferLayout {
            offset: 0, bytes_per_row: Some(r.w*4), rows_per_image: Some(r.h),
        }, wgpu::Extent3d { width:r.w,height:r.h,depth_or_array_layers:1 });
    }

    fn slot(&mut self, gpu: &GpuContext, resolved: &ResolvedSprite<'_>) -> Result<Rect, ArtFailure> {
        let key = (resolved.key.clone(), resolved.ramp);
        if let Some(&slot) = self.slots.get(&key) { self.hits += 1; return Ok(slot); }
        let (w,h) = (resolved.sprite.width, resolved.sprite.height);
        let bytes = w as usize * h as usize * 4;
        if self.uploads >= MAX_ATLAS_UPLOADS || self.upload_bytes + bytes > MAX_UPLOAD_BYTES {
            return Err(ArtFailure::Deferred);
        }
        if self.slots.len() >= MAX_ATLAS_KEYS || self.reset_next {
            self.reset_next = true; return Err(ArtFailure::Deferred);
        }
        let [mut x,mut y] = self.cursor;
        let mut row = self.row_height;
        if x + w + 1 >= ATLAS_SIDE {
            x = 1; y += row + 2; row = 0;
        }
        if y + h + 1 >= ATLAS_SIDE {
            self.reset_next = true; return Err(ArtFailure::Deferred);
        }
        let slot = Rect { x,y,w,h };
        self.write(gpu, slot, &resolved.rgba());
        self.cursor = [x+w+2,y];
        self.row_height = row.max(h);
        self.slots.insert(key, slot);
        self.uploads += 1; self.upload_bytes += bytes;
        Ok(slot)
    }
}

#[derive(Default, Debug, serde::Serialize)]
pub struct GpuStats {
    pub sprite_instances: usize,
    pub sprite_draw_calls: u32,
    pub atlas_hits: usize,
    pub atlas_uploads: usize,
    pub atlas_upload_bytes: usize,
    pub atlas_resets: u64,
    pub ground_instances: usize,
    pub ground_missing: usize,
    pub ground_changed_rows: usize,
    pub ground_atlas_rebuilds: u64,
    pub ground_native_z: bool,
}

pub struct Presented {
    pub stats: ArtStats,
    pub gpu: GpuStats,
    pub readback: Option<RgbaImage>,
}

#[derive(Clone, Copy)]
struct View {
    camera: [f32;2],
    extent: [f32;2],
    viewport: [f32;4],
    zoom: f32,
}

impl View {
    fn visible(&self, pos: [f32;2], size: [f32;2]) -> bool {
        pos[0] + size[0] > self.camera[0] && pos[1] + size[1] > self.camera[1]
            && pos[0] < self.camera[0] + self.extent[0]
            && pos[1] < self.camera[1] + self.extent[1]
    }
}

fn sprite(position: [f32;2], size: [f32;2], uv: [f32;4], tint: [f32;3]) -> SpriteInstance {
    SpriteInstance { position, size, uv_origin:[uv[0],uv[1]], uv_size:[uv[2],uv[3]],
        depth:0.5, tint, alpha:1.0, ..Default::default() }
}

// Native TMP atlas and the engine's terrain traversal/Z pipeline. The
// renderer owns only presentation rows; no ResolvedTerrainGrid or world.
// Ground instances are retained while view and complete patch are unchanged.
const MAX_TILE_PAIRS:usize=2048;
const MAX_TILE_IMAGE_BYTES:usize=128*1024*1024;
struct GroundRender {
    patch:GroundPatch,
    requested:HashSet<TileKey>,
    atlas:TileAtlas,
    grid:TerrainDrawGrid,
    buffer:Option<(wgpu::Buffer,u32)>,
    view:Option<[f32;4]>,
    missing:usize,
    rebuilds:u64,
}
fn make_ground_grid(rows:&[GroundRow],art:&WatchArt)->TerrainDrawGrid {
    // Local map-authored normal lighting at authoritative current levels.
    // The native RGB tint is used; dynamic point lights and Convert LUT
    // history are deliberately not fabricated.
    let lights=art.ground_lights(rows);
    let mut cells=Vec::with_capacity(rows.len());
    let (mut min_x,mut min_y,mut max_x,mut max_y)=(f32::INFINITY,f32::INFINITY,f32::NEG_INFINITY,f32::NEG_INFINITY);
    for &GroundRow(rx,ry,tile_id,sub_tile,variant,z) in rows {
        let (screen_x,screen_y)=iso_to_screen(rx,ry,z);
        min_x=min_x.min(screen_x);min_y=min_y.min(screen_y);
        max_x=max_x.max(screen_x+TILE_WIDTH);max_y=max_y.max(screen_y+TILE_HEIGHT);
        cells.push(TerrainCell {screen_x,screen_y,tile_id,sub_tile,z,rx,ry,variant,
            tint:lights.light_and_tint_at((rx,ry)).1,radar_left:[0;3],radar_right:[0;3]});
    }
    cells.sort_unstable_by(|a,b|a.screen_y.total_cmp(&b.screen_y));
    TerrainDrawGrid::new(TerrainGrid {cells,world_width:(max_x-min_x).max(1.),
        world_height:(max_y-min_y).max(1.),origin_x:min_x,origin_y:min_y,
        bridge_middle_tiles:None,deformation_tiles:Vec::new(),ice_tiles:Vec::new()})
}
impl GroundRender {
    fn update(slot:&mut Option<Self>,base:&GroundBase,patch:&GroundPatch,
        art:&WatchArt,gpu:&GpuContext,batch:&BatchRenderer,view:View)->Result<()> {
        if slot.as_ref().is_none_or(|g|&g.patch!=patch) {
            let rows=base.apply(patch).context("ground patch does not match local terrain template, references missing cell, or is incomplete")?;
            let mut requests=slot.as_ref().map_or_else(HashSet::new,|g|g.requested.clone());
            for &GroundRow(_,_,tile_id,sub_tile,_,_) in &rows {
                requests.insert(TileKey {tile_id,sub_tile,variant:0});
                ensure!(requests.len()<=MAX_TILE_PAIRS,"watch TMP atlas pair budget exceeded");
            }
            let new_atlas=slot.as_ref().is_none_or(|g|g.requested!=requests);
            let grid=make_ground_grid(&rows,art);
            if new_atlas {
                let images=art.load_ground_images(&requests);
                ensure!(!images.is_empty(),"no local TMP art decoded");
                let bytes=images.values().try_fold(0usize,|sum,img|
                    sum.checked_add(img.rgba.len()+img.depth.len()+img.mip_mask.len()))
                    .context("TMP decode size overflow")?;
                ensure!(bytes<=MAX_TILE_IMAGE_BYTES,"watch TMP decode budget exceeded");
                let rebuilds=slot.as_ref().map_or(1,|g|g.rebuilds+1);
                let atlas=build_atlas(gpu.device(),gpu.queue(),batch,&images);
                *slot=Some(Self {patch:patch.clone(),requested:requests,atlas,grid,
                    view:None,buffer:None,missing:0,rebuilds});
            } else if let Some(g)=slot.as_mut() {
                g.patch=patch.clone();g.grid=grid;g.view=None;g.buffer=None;
            }
            let g=slot.as_mut().context("missing terrain render state")?;
            g.missing=g.grid.grid().cells.iter().filter(|cell|g.atlas.get_uv(TileKey {
                tile_id:cell.tile_id,sub_tile:cell.sub_tile,variant:cell.variant}).is_none()).count();
        }
        let g=slot.as_mut().context("missing terrain render state")?;
        let key=[view.camera[0],view.camera[1],view.extent[0],view.extent[1]];
        if g.view!=Some(key) {
            let uv=|tile_id,sub_tile,variant|g.atlas.get_uv(TileKey {tile_id,sub_tile,variant})
                .map(|u|TilePlacement {uv_origin:u.uv_origin,uv_size:u.uv_size,
                    pixel_size:u.pixel_size,draw_offset:u.draw_offset});
            let instances=build_visible_instances(&g.grid,None,key[0],key[1],key[2],key[3],
                Some(&uv),None,TerrainInstances::default());
            g.buffer=batch.create_instance_buffer(gpu,&instances.normal);
            g.view=Some(key);
        }
        Ok(())
    }
}

pub struct Renderer {
    surface_size: [u32;2],
    batch: BatchRenderer,
    background: BatchTexture,
    ground: Option<GroundRender>,
    atlas: Atlas,
    depth: wgpu::TextureView,
    origin: [f32;2],
    world: [f32;2],
    crop: [f32;3],
}

impl Renderer {
    pub fn new(gpu: &GpuContext, image: &RgbaImage,
               origin: [i64;2], factor: u32) -> Result<Self> {
        ensure!(gpu.device().limits().max_texture_dimension_2d >= ATLAS_SIDE, "watch GPU atlas unsupported");
        let batch = BatchRenderer::new(gpu);
        let background = batch.create_texture(gpu, image.as_raw(), image.width(), image.height());
        let atlas = Atlas::new(gpu, &batch);
        let depth = Self::depth(gpu);
        Ok(Self { surface_size:[gpu.config().width,gpu.config().height], batch, background, ground:None, atlas, depth,
            origin: [origin[0] as f32, origin[1] as f32],
            world: [image.width() as f32 * factor as f32, image.height() as f32 * factor as f32],
            crop: [0.,0.,1.] })
    }

    fn depth(gpu: &GpuContext) -> wgpu::TextureView {
        gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("DS native batch depth"), size: wgpu::Extent3d {
                width: gpu.config().width.max(1), height:gpu.config().height.max(1),depth_or_array_layers:1 },
            mip_level_count:1, sample_count:1, dimension:wgpu::TextureDimension::D2,
            format:wgpu::TextureFormat::Depth32Float, usage:wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats:&[], texture_binding_view_dimension:None,
        }).create_view(&Default::default())
    }

    /// Surface ownership and resize stay with the outer desktop client.
    pub fn sync_size(&mut self, gpu: &GpuContext) {
        let size=[gpu.config().width,gpu.config().height];
        if size!=self.surface_size {
            self.surface_size=size;
            self.depth=Self::depth(gpu);
        }
    }

    pub fn camera_key(&mut self, key: &Key) -> bool {
        let mut center = [self.crop[0]+self.crop[2]/2.,self.crop[1]+self.crop[2]/2.];
        let mut scale = self.crop[2];
        match key {
            Key::Character(value) if value.as_str()=="+" || value.as_str()=="=" => scale /= 1.5,
            Key::Character(value) if value.as_str()=="-" => scale *= 1.5,
            Key::Character(value) if value.as_str()=="0" => { scale=1.;center=[0.5,0.5]; },
            Key::Named(NamedKey::ArrowLeft) => center[0] -= scale*0.2,
            Key::Named(NamedKey::ArrowRight) => center[0] += scale*0.2,
            Key::Named(NamedKey::ArrowUp) => center[1] -= scale*0.2,
            Key::Named(NamedKey::ArrowDown) => center[1] += scale*0.2,
            _ => return false,
        }
        scale=scale.clamp(0.0625,1.);
        self.crop=[(center[0]-scale/2.).clamp(0.,1.-scale), (center[1]-scale/2.).clamp(0.,1.-scale),scale];
        true
    }

    fn view(&self) -> View {
        let w=self.surface_size[0].max(1) as f32; let h=self.surface_size[1].max(1) as f32;
        let overview=(w/self.world[0]).min(h/self.world[1]);
        let size=[(self.world[0]*overview).floor().clamp(1.,w),
            (self.world[1]*overview).floor().clamp(1.,h)];
        View { camera:[self.origin[0]+self.world[0]*self.crop[0], self.origin[1]+self.world[1]*self.crop[1]],
            extent:[self.world[0]*self.crop[2],self.world[1]*self.crop[2]],
            viewport:[(w-size[0])/2.,(h-size[1])/2.,size[0],size[1]],
            zoom:overview/self.crop[2] }
    }

    pub fn focus(&mut self,x:f32,y:f32) {
        let scale=self.crop[2].min(0.35);
        let cx=(x-self.origin[0])/self.world[0];
        let cy=(y-self.origin[1])/self.world[1];
        self.crop=[(cx-scale/2.).clamp(0.,1.-scale),(cy-scale/2.).clamp(0.,1.-scale),scale];
    }

    pub fn world_at(&self,x:f64,y:f64)->Option<[f32;3]> {
        let v=self.view();
        let (x,y)=(x as f32-v.viewport[0],y as f32-v.viewport[1]);
        if x<0. || y<0. || x>=v.viewport[2] || y>=v.viewport[3] {return None;}
        Some([v.camera[0]+x/v.zoom,v.camera[1]+y/v.zoom,v.zoom])
    }

    fn real_sprite(&mut self, gpu:&GpuContext, art: &mut WatchArt, catalog: &ArtCatalog, draw: DrawPose,
                   facing:u16, owner: Option<&str>, anchor:[i32;2], view:View)
        -> Result<Option<(SpriteInstance, ArtKind)>, ArtFailure> {
        // Cull obviously distant anchors before decoding anything. The margin
        // covers the validated offset and maximum local frame bounds.
        if !view.visible([anchor[0] as f32-6144.,anchor[1] as f32-6144.],[12288.,12288.]) {
            return Ok(None);
        }
        let resolved = art.resolve(catalog,draw,facing,owner)?;
        let pos = [(anchor[0]+resolved.origin[0]) as f32,(anchor[1]+resolved.origin[1]) as f32];
        let size = [resolved.sprite.width as f32,resolved.sprite.height as f32];
        if !view.visible(pos,size) { return Ok(None); }
        let slot = self.atlas.slot(gpu,&resolved)?;
        let n = ATLAS_SIDE as f32;
        Ok(Some((sprite(pos,size,[slot.x as f32/n,slot.y as f32/n,slot.w as f32/n,slot.h as f32/n],[1.;3]),
            catalog.entries[usize::from(draw.art)].kind)))
    }

    fn marker(actor: &Actor, view: View) -> Option<SpriteInstance> {
        let p=&actor.visual;
        let radius=match actor.category { Category::Structure=>6.,Category::Infantry=>2.,_=>4. };
        let pos=[p.world_x as f32-radius,p.world_y as f32-radius];
        let size=[radius*2.+1.;2];
        if !view.visible(pos,size) { return None; }
        let hash=p.owner_key.bytes().fold(2166136261u32,|h,b|(h^u32::from(b)).wrapping_mul(16777619));
        let colors=[[1.,0.2,0.2],[0.2,0.65,1.],[1.,0.8,0.2],[0.2,1.,0.4],[0.75,0.3,1.]];
        Some(sprite(pos,size,[0.,0.,1./ATLAS_SIDE as f32,1./ATLAS_SIDE as f32],colors[hash as usize % colors.len()]))
    }

    fn instances(&mut self, gpu:&GpuContext, scene:Option<&ObserverScene>, mut art:Option<&mut WatchArt>, view:View)
        -> (Vec<SpriteInstance>, ArtStats) {
        let mut out=Vec::new();
        let mut stats=ArtStats::default();
        self.atlas.begin();
        if let Some(art)=art.as_deref_mut() { art.begin_frame(); }
        let Some(scene)=scene else { return (out,stats); };
        enum Row<'a> { Actor(&'a Actor), Effect(&'a Effect), Scenery(&'a SceneryDraw) }
        let mut rows:Vec<_>=scene.objects.iter().map(Row::Actor).collect();
        if let Some(effects)=&scene.projection.effects {
            stats.effects_omitted=effects.omitted;
            rows.extend(effects.rows.iter().map(Row::Effect));
        }
        if let Some(scenery)=&scene.projection.scenery {
            stats.scenery_omitted=scenery.omitted;
            rows.extend(scenery.rows.iter().filter(|row|row.kind==SceneryKind::TerrainObject).map(Row::Scenery));
        }
        rows.sort_unstable_by_key(|row|match row {
            Row::Actor(a)=>(a.visual.world_y,0u8,a.id),
            Row::Effect(e)=>(e.sort_y,if e.kind==EffectKind::Animation {2} else {3},e.id),
            Row::Scenery(s)=>(s.anchor[1],1u8,s.id),
        });
        let catalog=scene.projection.art.as_ref();
        for row in rows {
            match row {
                Row::Actor(a)=>{
                    if a.visual.hidden {stats.hidden+=1;continue;}
                    let draw = match (art.as_deref_mut(),catalog,a.visual.draw) {
                        (Some(art),Some(catalog),Some(draw))=>self.real_sprite(gpu,art,catalog,draw,a.visual.facing,
                            Some(&a.visual.owner_key),[a.visual.world_x,a.visual.world_y],view),
                        _=>Err(ArtFailure::Missing),
                    };
                    match draw {
                        Ok(Some((instance,kind)))=>{
                            match kind {
                                ArtKind::Shp=>{stats.shp+=1;
                                    if a.category==Category::Structure { stats.structures+=1; }
                                    if a.category==Category::Infantry {stats.infantry+=1;}
                                },
                                ArtKind::Voxel=>stats.voxel+=1,
                            }
                            out.push(instance);
                        },
                        Ok(None)=>stats.clipped+=1,
                        Err(failure)=>{
                            if let Some(marker)=Self::marker(a,view) {
                                stats.fallback+=1;
                                if failure==ArtFailure::Deferred {stats.deferred+=1;}
                                out.push(marker);
                            } else {stats.clipped+=1;}
                        }
                    }
                },
                Row::Scenery(s)=>{
                    let draw=match (art.as_deref_mut(),scene.projection.scenery.as_ref()) {
                        (Some(art),Some(layer))=>self.real_sprite(gpu,art,&layer.catalog,
                            DrawPose {art:s.art,frame:s.frame,turret_facing:None},0,None,s.anchor,view),
                        _=>Err(ArtFailure::Missing),
                    };
                    match draw {
                        Ok(Some((instance,_)))=>{stats.terrain_objects+=1;out.push(instance);},
                        Ok(None)=>stats.scenery_clipped+=1,
                        Err(ArtFailure::Missing)=>stats.scenery_missing+=1,
                        Err(ArtFailure::Deferred)=>stats.scenery_deferred+=1,
                    }
                },
                Row::Effect(e)=>{
                    let draw=match (art.as_deref_mut(),catalog) {
                        (Some(art),Some(catalog))=>self.real_sprite(gpu,art,catalog,e.draw,e.facing,e.owner_key.as_deref(),
                            [e.world_x,e.world_y],view),
                        _=>Err(ArtFailure::Missing),
                    };
                    match draw {
                        Ok(Some((instance,_)))=>{
                            match e.kind {EffectKind::Animation=>stats.animations+=1,EffectKind::Projectile=>stats.projectiles+=1}
                            out.push(instance);
                        },
                        Ok(None)=>stats.effects_clipped+=1,
                        Err(failure)=>{
                            stats.effects_skipped+=1;
                            if failure==ArtFailure::Deferred { stats.effects_deferred+=1; }
                        }
                    }
                }
            }
        }
        // Ground overlays are composited before actor/effect bodies. Resolve
        // actor art first so many ore variants cannot spend its CPU budget.
        // Native high-bridge underpass Z/shadows are not simulated here.
        if let Some(layer)=&scene.projection.overlays {
            stats.overlays_omitted=layer.omitted;
            let mut ground=Vec::new();
            stats.resource_draw_signature=0xcbf29ce484222325;
            let mut cells:Vec<_>=layer.rows.iter().collect();
            cells.sort_unstable_by_key(|row|(row.anchor[1], row.cell));
            if let Some(art)=art.as_deref_mut() { art.begin_frame(); }
            for row in cells {
                let draw=match art.as_deref_mut() {
                    Some(art)=>self.real_sprite(gpu,art,&layer.catalog,
                        DrawPose {art:row.art,frame:u32::from(row.frame),turret_facing:None},
                        0,row.owner.as_deref(),row.anchor,view),
                    None=>Err(ArtFailure::Missing),
                };
                match draw {
                    Ok(Some((instance,_)))=>{
                        stats.overlays+=1;
                        if row.kind==OverlayKind::Resource {
                            stats.resources+=1;
                            // Fold only resource cells actually submitted to
                            // the GPU, in stable depth/cell order.
                            for byte in row.cell[0].to_le_bytes().into_iter()
                                .chain(row.cell[1].to_le_bytes()).chain(row.raw_id.to_le_bytes())
                                .chain([row.raw_data]) {
                                stats.resource_draw_signature=(stats.resource_draw_signature ^ u64::from(byte))
                                    .wrapping_mul(0x100000001b3);
                            }
                        }
                        if row.kind==OverlayKind::Bridge { stats.bridges+=1; }
                        ground.push(instance);
                    },
                    Ok(None)=>stats.overlays_clipped+=1,
                    Err(ArtFailure::Missing)=>stats.overlays_missing+=1,
                    Err(ArtFailure::Deferred)=>{
                        stats.overlays_deferred+=1;
                        if row.kind==OverlayKind::Resource { stats.resource_deferred+=1; }
                    },
                }
            }
            ground.append(&mut out);
            out=ground;
        }
        // Smudges precede overlays and bodies. The full native per-cell
        // interleave on uneven terrain is a later tactical Z integration.
        if let Some(layer)=&scene.projection.scenery {
            let mut smudges=Vec::new();
            if let Some(art)=art.as_deref_mut() { art.begin_frame(); }
            for row in layer.rows.iter().filter(|s|s.kind==SceneryKind::Smudge) {
                let draw=match art.as_deref_mut() {
                    Some(art)=>self.real_sprite(gpu,art,&layer.catalog,
                        DrawPose {art:row.art,frame:row.frame,turret_facing:None},0,None,row.anchor,view),
                    None=>Err(ArtFailure::Missing),
                };
                match draw {
                    Ok(Some((instance,_)))=>{stats.smudges+=1;smudges.push(instance);},
                    Ok(None)=>stats.scenery_clipped+=1,
                    Err(ArtFailure::Missing)=>stats.scenery_missing+=1,
                    Err(ArtFailure::Deferred)=>stats.scenery_deferred+=1,
                }
            }
            smudges.append(&mut out);out=smudges;
        }
        (out,stats)
    }

    pub fn draw(&mut self, gpu:&GpuContext, scene:Option<&ObserverScene>, base:&GroundBase, mut art:Option<&mut WatchArt>,
                want_capture:bool, require_art:bool, require_effects:bool,selected:Option<u64>) -> Result<Option<Presented>> {
        self.sync_size(gpu);
        let Some(frame)=gpu.acquire_frame()? else {return Ok(None);};
        let view=self.view();
        if let Some(scene)=scene {
            let patch=scene.projection.ground.as_ref().context("no live ground projection")?;
            let ground_art=art.as_deref().context("C5 native ground needs local retail assets")?;
            GroundRender::update(&mut self.ground,base,patch,ground_art,gpu,&self.batch,view)?;
        } else {
            // Never present a stale live map as recovery/ended state.
            // Retain the cache for the next valid full map, but draw only
            // the diagnostic overview while no authoritative scene exists.
        }
        let (mut instances,stats)=self.instances(gpu,scene,art,view);
        if let Some(a)=scene.and_then(|s|s.objects.iter().find(|a|Some(a.id)==selected)) {
            let x=a.visual.world_x as f32;let y=a.visual.world_y as f32;
            let r=(10./view.zoom).max(8.);let t=(2./view.zoom).max(1.);
            let uv=[0.,0.,1./ATLAS_SIDE as f32,1./ATLAS_SIDE as f32];
            for (pos,size) in [([x-r,y-r],[2.*r,t]),([x-r,y+r],[2.*r,t]),
                ([x-r,y-r],[t,2.*r]),([x+r,y-r],[t,2.*r])] {
                instances.push(sprite(pos,size,uv,[0.3,1.,0.3]));
            }
        }
        let live_ground=if scene.is_some() { self.ground.as_ref() } else { None };
        let ground_count=live_ground.and_then(|g|g.buffer.as_ref()).map_or(0,|(_,n)|*n as usize);
        let depth_axis=live_ground.map_or(DepthAxis::NONE,|g|DepthAxis {
            origin_y:g.grid.grid().origin_y,world_height:g.grid.grid().world_height});
        let atlas_stats=GpuStats {sprite_instances:instances.len(),sprite_draw_calls:if instances.is_empty() {0} else {1},
            atlas_hits:self.atlas.hits,atlas_uploads:self.atlas.uploads,
            atlas_upload_bytes:self.atlas.upload_bytes,atlas_resets:self.atlas.resets,
            ground_instances:ground_count,ground_missing:live_ground.map_or(0,|g|g.missing),
            ground_changed_rows:live_ground.map_or(0,|g|g.patch.rows.len()),
            ground_atlas_rebuilds:live_ground.map_or(0,|g|g.rebuilds),ground_native_z:live_ground.is_some()};
        self.batch.update_camera(gpu,view.viewport[2],view.viewport[3],view.camera[0],view.camera[1],
            view.zoom,depth_axis);
        self.batch.update_native_z_origin(gpu.queue(),0.,0);
        let background=if live_ground.is_none() {
            self.batch.create_instance_buffer(&self.gpu,&[sprite(self.origin,self.world,[0.,0.,1.,1.],[1.;3])])
        } else {None};
        let actors=self.batch.create_instance_buffer(gpu,&instances);
        let target=frame.texture.create_view(&Default::default());
        let mut encoder=gpu.device().create_command_encoder(&Default::default());
        {
            let mut pass=encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label:Some("DS native sprite-batch viewport"),
                color_attachments:&[Some(wgpu::RenderPassColorAttachment {
                    view:&target,resolve_target:None,depth_slice:None,
                    ops:wgpu::Operations { load:wgpu::LoadOp::Clear(wgpu::Color::BLACK),store:wgpu::StoreOp::Store }
                })],
                depth_stencil_attachment:Some(wgpu::RenderPassDepthStencilAttachment {
                    view:&self.depth,depth_ops:Some(wgpu::Operations {load:wgpu::LoadOp::Clear(1.),store:wgpu::StoreOp::Discard}),
                    stencil_ops:None,
                }),
                timestamp_writes:None,occlusion_query_set:None,multiview_mask:None,
            });
            pass.set_viewport(view.viewport[0],view.viewport[1],view.viewport[2],view.viewport[3],0.,1.);
            if let Some(g)=live_ground {
                // No baked PNG underneath live ground: old cliff/deck
                // pixels cannot survive a changed tile or transparent edge.
                if let Some((buffer,count))=&g.buffer {
                    self.batch.draw_zdepth_range(&mut pass,&g.atlas.zdepth_bind_group,buffer,0..*count);
                }
            } else if let Some((buffer,count))=&background {
                self.batch.draw_passthrough_range(&mut pass,&self.background,buffer,0,*count);
            }
            if let Some((buffer,count))=&actors {
                self.batch.draw_passthrough_range(&mut pass,&self.atlas.batch_texture,buffer,0,*count);
            }
        }
        let capture=want_capture && ground_count>0 && (!require_art || (stats.structures>0 && stats.voxel>0
            && stats.resources>0 && stats.resource_deferred==0 && stats.overlays_omitted==0))
            && (!require_effects || stats.animations+stats.projectiles>0);
        let (width,height)=(frame.texture.width(),frame.texture.height());
        let pending=if capture {
            ensure!(frame.texture.usage().contains(wgpu::TextureUsages::COPY_SRC),
                "native surface cannot be read back on this backend");
            Some(PendingTextureReadback::encode(gpu.device(),&mut encoder,&frame.texture,
                frame.texture.format(),width,height)?)
        } else {None};
        let submitted=gpu.queue().submit([encoder.finish()]);
        frame.present(gpu.queue());
        let readback=if let Some(pending)=pending {
            let mut bytes=pending.finish(gpu.device(),submitted,Duration::from_secs(10))?;
            // Existing frame_readback returns BGRA on all supported formats.
            for pixel in bytes.chunks_exact_mut(4) {pixel.swap(0,2);}
            Some(RgbaImage::from_raw(width,height,bytes).context("watch GPU readback geometry")?)
        } else {None};
        Ok(Some(Presented {stats,gpu:atlas_stats,readback}))
    }
}
