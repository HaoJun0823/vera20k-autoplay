// SPDX-License-Identifier: GPL-3.0-only
//! Opt-in offline battlefield camera. Keep the tactical renderer and the
//! simulation as they are. The experimental perspective pass uses the
//! committed presentation frame, the indexed SHP atlas and TMP color atlas.
//! No retail asset files, map formats, simulation commands or hashes change.

mod buildings;
mod math;
mod assets;
mod voxels;

use crate::app::input::state::FirstPersonCamera;
use crate::app::input::first_person::{AimPick,AimDecision};
use crate::render::unit_atlas::VxlLayer;
use crate::app::presentation::world::{PresentationMatch, PresentationMatchMut};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::assets::pal_file::Palette;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::terrain::{TerrainCell, TerrainGrid};
use crate::map::theater::TileKey;
use crate::render::sprite_atlas::{ShpPaletteContext, ShpSpriteKey, source_palette_indexed};
use crate::rules::house_colors::NO_REMAP;
use crate::ui::game_screen::GameScreen;
use math::{FAR, LEPTONS, NEAR};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

const MAX_VERTICES: usize = 450_000;
const MAX_VOXEL_VERTICES: usize = 360_000;
const MAX_VOXEL_MODELS: usize = 64;
const MAX_BUILDING_PROFILES: usize = 512;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Vertex {
    position: [f32; 3],
    uv: [f32; 2],
    color: [f32; 3],
    mode: u32,
    palette: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraUniform {
    eye: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    forward: [f32; 4],
    projection: [f32; 4],
}

fn vec4(v: [f32; 3]) -> [f32; 4] {
    [v[0], v[1], v[2], 0.0]
}

impl CameraUniform {
    fn new(camera: FirstPersonCamera, eye: [f32; 3], aspect: f32) -> Self {
        let [right, up, forward] = math::camera_basis(camera.yaw, camera.pitch);
        let scale = 1.0 / (65.0_f32.to_radians() * 0.5).tan();
        Self {
            eye: vec4(eye),
            right: vec4(right),
            up: vec4(up),
            forward: vec4(forward),
            projection: [scale / aspect.max(0.01), scale, NEAR, FAR],
        }
    }
}

/// Two triangles. All quads have the same texture orientation. CullMode=None
/// is necessary for sprite cards and vertical terrain seams.
fn quad(
    out: &mut Vec<Vertex>,
    positions: [[f32; 3]; 4],
    uv: [[f32; 2]; 4],
    color: [f32; 3],
    mode: u32,
    palette: u32,
) {
    for i in [0, 1, 2, 0, 2, 3] {
        out.push(Vertex { position: positions[i], uv: uv[i], color, mode, palette });
    }
}

fn visible_cell(grid: Option<&ResolvedTerrainGrid>, cell: &TerrainCell) -> bool {
    grid
        .and_then(|g| g.cell(cell.rx, cell.ry))
        .is_none_or(|cell| !cell.outside_playfield)
}

fn cell_height(
    grid: Option<&ResolvedTerrainGrid>,
    rx: u16,
    ry: u16,
    local: [i32; 2],
    fallback: u8,
) -> f32 {
    let (level, slope) = grid
        .and_then(|g| g.cell(rx, ry))
        .map_or((fallback, 0), |c| (c.level, c.slope_type));
    let x = i32::from(rx) * 256 + local[0];
    let y = i32::from(ry) * 256 + local[1];
    crate::util::lepton::ground_height_leptons(level, slope, x, y)
        .unwrap_or_else(|_| crate::util::lepton::flat_ground_height_leptons(level)) as f32
        / LEPTONS
}

fn ground_color(cell: &TerrainCell) -> [f32; 3] {
    let rgb = std::array::from_fn(|i| {
        (f32::from(cell.radar_left[i]) + f32::from(cell.radar_right[i])) / 510.0
    });
    if rgb == [0.0; 3] { [0.28, 0.31, 0.26] } else { rgb }
}

fn tile_corners(cell: &TerrainCell, grid: Option<&ResolvedTerrainGrid>) -> [[f32; 3]; 4] {
    let x = f32::from(cell.rx);
    let y = f32::from(cell.ry);
    let z = |u, v| cell_height(grid, cell.rx, cell.ry, [u, v], cell.z);
    [[x, y, z(0, 0)], [x + 1.0, y, z(255, 0)],
     [x + 1.0, y + 1.0, z(255, 255)], [x, y + 1.0, z(0, 255)]]
}

/// Rectify the 60x30 TMP diamond into a world-space cell. Its encoded last
/// row has no pixels; the widest row is 14, not 15. Sampling mathematical
/// tips (and clamping each atlas coordinate independently) can sample the
/// transparent mask, stretch one triangle and expose the solid underlay.
/// Use one affine, inset parallelogram entirely inside the raster diamond.
fn tile_uv(uv: crate::render::tile_atlas::TileUV) -> Option<[[f32; 2]; 4]> {
    let points = [[30.0, 0.5], [58.0, 14.5], [30.0, 28.5], [2.0, 14.5]];
    let points = points.map(|p| {
        [p[0] - uv.draw_offset[0], p[1] - uv.draw_offset[1]]
    });
    if points.iter().flatten().any(|p| !p.is_finite())
        || points.iter().any(|p| (0..2).any(|i| {
            p[i] < 0.0 || p[i] >= uv.pixel_size[i] || !uv.pixel_size[i].is_finite()
        }))
    {
        return None;
    }
    Some(points.map(|p| std::array::from_fn(|i| {
        uv.uv_origin[i] + p[i] / uv.pixel_size[i] * uv.uv_size[i]
    })))
}

/// Presentation-only terrain sample under a building or its contact shadow.
fn ground_at(grid: Option<&ResolvedTerrainGrid>, xy: [f32; 2], fallback: f32) -> f32 {
    let [x, y] = xy;
    if !x.is_finite() || !y.is_finite()
        || x < 0.0 || y < 0.0 || x >= f32::from(u16::MAX) || y >= f32::from(u16::MAX)
    {
        return fallback;
    }
    let (rx, ry) = (x.floor() as u16, y.floor() as u16);
    let Some(cell) = grid.and_then(|g| g.cell(rx, ry)) else { return fallback; };
    if cell.outside_playfield { return fallback; }
    cell_height(grid, rx, ry,
        [(x.fract() * LEPTONS) as i32, (y.fract() * LEPTONS) as i32], cell.level)
}

/// Fixed map-space foundation shadow. The SHP wings may rotate with the
/// viewer, but the shadow footprint must not rotate with them.
fn contact_shadow(
    out: &mut Vec<Vertex>,
    center: [f32; 3],
    foundation: [f32; 2],
    grid: Option<&ResolvedTerrainGrid>,
) {
    let [rx, ry] = foundation.map(|s| s.max(1.0) * 0.5 + 0.2);
    let corners = [[-rx, -ry], [rx, -ry], [rx, ry], [-rx, ry]].map(|p| {
        let xy = [center[0] + p[0], center[1] + p[1]];
        [xy[0], xy[1], ground_at(grid, xy, center[2]) + 0.012]
    });
    quad(out, corners, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        [1.0; 3], 4, 0);
}

fn terrain_vertices(
    out: &mut Vec<Vertex>,
    terrain: &TerrainGrid,
    grid: Option<&ResolvedTerrainGrid>,
    atlas: &crate::render::tile_atlas::TileAtlas,
    eye: [f32; 3],
    revealed: impl Fn(u16,u16)->bool,
) {
    // Fill local sectors only. The game terrain remains a separate owner.
    let local = |c: &&TerrainCell| {
        (f32::from(c.rx) - eye[0]).abs() <= FAR + 1.0
            && (f32::from(c.ry) - eye[1]).abs() <= FAR + 1.0
            && visible_cell(grid, c)
    };
    let cells: HashMap<_, _> = terrain.cells.iter().filter(local)
        .map(|c| ((i32::from(c.rx), i32::from(c.ry)), c)).collect();
    // Iterate the grid in stable order; the map serves only as a point lookup.
    for cell in terrain.cells.iter().filter(local) {
        if out.len() + 36 > MAX_VERTICES / 2 { break; }
        let corners = tile_corners(cell, grid);
        if !revealed(cell.rx,cell.ry) {
            quad(out,corners.map(|mut p|{p[2]=0.;p}),[[0.;2];4],[0.;3],0,0);
            continue;
        }
        let solid = ground_color(cell);
        // Rectified TMP samples are inside the opaque diamond. Draw exactly
        // one surface, not a second almost-coplanar solid plane: the latter
        // can reveal triangular depth seams at grazing camera angles.
        if let Some(uv) = atlas.get_uv(TileKey {
            tile_id: cell.tile_id, sub_tile: cell.sub_tile, variant: cell.variant,
        }).and_then(tile_uv) {
            quad(out, corners, uv, cell.tint, 1, 0);
        } else {
            quad(out, corners, [[0.0; 2]; 4], solid, 0, 0);
        }
        // Approximate vertical cliff faces using the adjacent cell's actual
        // corner heights. Only the higher cell emits the shared side.
        let x = i32::from(cell.rx);
        let y = i32::from(cell.ry);
        for (neighbor, a, b, na, nb) in [
            ((x, y - 1), 0, 1, 3, 2),
            ((x + 1, y), 1, 2, 0, 3),
            ((x, y + 1), 2, 3, 1, 0),
            ((x - 1, y), 3, 0, 2, 1),
        ] {
            let Some(other) = cells.get(&neighbor) else { continue };
            if !revealed(other.rx,other.ry) { continue; }
            let below = tile_corners(other, grid);
            let (mut low_a, mut low_b) = (corners[a], corners[b]);
            low_a[2] = low_a[2].min(below[na][2]);
            low_b[2] = low_b[2].min(below[nb][2]);
            if corners[a][2] - low_a[2] > 0.01 || corners[b][2] - low_b[2] > 0.01 {
                quad(out, [corners[a], corners[b], low_b, low_a],
                    [[0.0; 2]; 4], solid.map(|v| v * 0.65), 0, 0);
            }
        }
    }
}

fn camera_eye(
    camera: &mut FirstPersonCamera,
    terrain: &TerrainGrid,
    grid: Option<&ResolvedTerrainGrid>,
    tactical_center: [f32; 2],
) -> Option<[f32; 3]> {
    let desired = camera.xy;
    // Start on the visible RTS view's center. If a key moves outside the
    // playable diamond, snap only the camera back to the nearest map cell.
    let cell = terrain.cells.iter().filter(|c| visible_cell(grid, c))
        .min_by(|a, b| {
            let distance = |c: &TerrainCell| {
                let [dx, dy] = if let Some(xy) = desired {
                    [f32::from(c.rx) + 0.5 - xy[0], f32::from(c.ry) + 0.5 - xy[1]]
                } else {
                    [c.screen_x + 30.0 - tactical_center[0], c.screen_y + 15.0 - tactical_center[1]]
                };
                dx * dx + dy * dy
            };
            distance(a).total_cmp(&distance(b))
        })?;
    let [x, y] = desired.filter(|p| {
        p[0].floor() == f32::from(cell.rx) && p[1].floor() == f32::from(cell.ry)
    }).unwrap_or([f32::from(cell.rx) + 0.5, f32::from(cell.ry) + 0.5]);
    camera.xy = Some([x, y]);
    let z = cell_height(grid, cell.rx, cell.ry,
        [((x.fract() * 256.0) as i32).clamp(0, 255), ((y.fract() * 256.0) as i32).clamp(0, 255)], cell.z);
    Some([x, y, z + camera.eye_height])
}

/// Möller–Trumbore, two-sided because existing sprite cards are two-sided.
fn ray_triangle(eye:[f32;3],dir:[f32;3],a:[f32;3],b:[f32;3],c:[f32;3])->Option<f32>{
    let (o,d,a,b,c)=(glam::Vec3::from_array(eye),glam::Vec3::from_array(dir),glam::Vec3::from_array(a),glam::Vec3::from_array(b),glam::Vec3::from_array(c));
    let e=b-a;let f=c-a;let p=d.cross(f);let det=e.dot(p);
    if det.abs()<1e-7{return None;}let inv=1./det;
    let q=o-a;let u=q.dot(p)*inv;if !(0.0..=1.0).contains(&u){return None;}
    let r=q.cross(e);let v=d.dot(r)*inv;if v<0.||u+v>1.{return None;}
    let t=f.dot(r)*inv;(t.is_finite() && (NEAR..=FAR).contains(&t)).then_some(t)
}
struct PickRay {eye:[f32;3],dir:[f32;3],depth:f32,pick:Option<AimPick>}
impl PickRay {
    fn geometry(&mut self,verts:&[Vertex],target:Option<u64>){
        for t in verts.chunks_exact(3) {
            if let Some(d)=ray_triangle(self.eye,self.dir,t[0].position,t[1].position,t[2].position)
                && d<self.depth {
                self.depth=d;
                self.pick=Some(AimPick{target,point:std::array::from_fn(|i|self.eye[i]+d*self.dir[i])});
            }
        }
    }
}
fn crosshair(out:&mut Vec<Vertex>,camera:FirstPersonCamera,eye:[f32;3],decision:AimDecision){
    let [right,up,forward]=math::camera_basis(camera.yaw,camera.pitch);
    let color=match decision{AimDecision::Attack(_)=>[0.35,1.,0.4],AimDecision::OutOfRange=>[1.,0.28,0.18],AimDecision::Forbidden=>[0.85,0.85,0.85]};
    let point=|x:f32,y:f32|std::array::from_fn(|i|eye[i]+forward[i]*(NEAR+0.006)+right[i]*x+up[i]*y);
    for (x0,y0,x1,y1) in [(-0.005,-0.00045,-0.0015,0.00045),(0.0015,-0.00045,0.005,0.00045),(-0.00045,-0.005,0.00045,-0.0015),(-0.00045,0.0015,0.00045,0.005)]{
        quad(out,[point(x0,y0),point(x1,y0),point(x1,y1),point(x0,y1)],[[0.;2];4],color,0,0);
    }
}

pub(crate) struct FirstPersonRenderer {
    pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    camera_layout: wgpu::BindGroupLayout,
    depth: Option<((u32, u32), wgpu::TextureView)>,
    voxel_meshes: HashMap<String, Option<voxels::Mesh>>,
    pack: assets::Pack,
    building_profiles: HashMap<(String, u16, u32, u32), buildings::Profile>,
    unit_palette: Option<Palette>,
}

impl FirstPersonRenderer {
    fn new(renderer: &RendererState, palette: Option<Palette>) -> Self {
        let device = renderer.gpu.device();
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("First-person camera"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("First-person preview"),
            source: wgpu::ShaderSource::Wgsl(include_str!("preview.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("First-person preview"),
            bind_group_layouts: &[Some(&camera_layout), Some(renderer.batch_renderer.texture_bind_group_layout())],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x3, 1 => Float32x2, 2 => Float32x3, 3 => Uint32, 4 => Uint32
        ];
        let make_pipeline = |shadow: bool| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(if shadow { "First-person contact shadow" } else { "First-person preview" }),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: renderer.gpu.surface_format(),
                    blend: shadow.then_some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(!shadow),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let pipeline = make_pipeline(false);
        let shadow_pipeline = make_pipeline(true);
        Self {
            pipeline, shadow_pipeline, camera_layout, depth: None,
            voxel_meshes: HashMap::new(), pack: assets::Pack::new(), building_profiles: HashMap::new(), unit_palette: palette,
        }
    }

    fn draw(
        &mut self, renderer: &RendererState, state: PresentationMatch<'_>,
        camera: &mut FirstPersonCamera, size: (u32, u32), tactical_center: [f32; 2],
        encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView,
    ) -> Option<()> {
        let runtime = state.sim_runtime.presentation()?;
        let sim = runtime.view();
        let rules = &runtime.resources.rules;
        let terrain = state.match_presentation.map_view().terrain_grid()?;
        let grid = sim.resolved_terrain();
        let atlas = state.match_presentation.atlases().tile_atlas()?;
        let sprites = state.match_presentation.atlases().sprite_atlas();
        let units = state.match_presentation.atlases().unit_atlas();
        let frame = state.match_presentation.frame(state.sim_runtime)?;
        let viewer=sim.session().current_house()?;
        let revealed=|x,y|sim.fog().shows_objects_to(viewer,x,y,sim.effective_fog_of_war(Some(viewer)),grid);
        let eye = if let Some(id)=camera.actor {
            let actor=frame.object(id)?;
            if !actor.is_object_alive()||actor.in_limbo()||actor.inside_transport||actor.in_tube
                || !sim.control_projection().can_order(actor.owner()) || actor.category()==EntityCategory::Structure {return None;}
            let p=crate::sim::movement::ground_pose::position_world_coord(&actor.position);
            let mut eye=[p.x as f32/LEPTONS,p.y as f32/LEPTONS,p.z as f32/LEPTONS];
            camera.xy=Some([eye[0],eye[1]]);
            if camera.third_person {
                let (sin,cos)=camera.yaw.sin_cos();
                eye[0]-=cos*2.6;eye[1]-=sin*2.6;eye[2]+=1.65;
                // Never let the trailing optical camera go below the terrain.
                eye[2]=eye[2].max(ground_at(grid,[eye[0],eye[1]],eye[2])+0.35);
            } else {eye[2]+=0.58;}
            eye
        } else {camera_eye(camera,terrain,grid,tactical_center)?};
        camera.pick=None;
        let camera_uniform = CameraUniform::new(*camera, eye, size.0 as f32 / size.1.max(1) as f32);

        let mut vertices = Vec::new();
        terrain_vertices(&mut vertices, terrain, grid, atlas, eye, revealed);
        let mut ray=PickRay{eye,dir:math::camera_basis(camera.yaw,camera.pitch)[2],depth:FAR,pick:None};
        ray.geometry(&vertices,None);
        let mut glb_draws: Vec<(String,Vec<Vertex>)>=Vec::new();
        let terrain_end = vertices.len() as u32;
        let mut shadows = Vec::new();
        let mut pages: Vec<Vec<Vertex>> = (0..sprites.map_or(0, |a| a.pages().len()))
            .map(|_| Vec::new()).collect();
        let mut voxel_count = 0usize;
        let mut glb_count = 0usize;
        let mut sprite_count = 0usize;
        // Developer A/B: keep corrected terrain while comparing the old
        // flat card against the new grounded building geometry.
        let flat_buildings = std::env::var_os("VERA_FP_FLAT_BUILDINGS")
            .is_some_and(|value| value == "1");
        for actor in frame.objects() {
            if !actor.is_object_alive() || actor.in_limbo() || actor.inside_transport || actor.in_tube
                || actor.seen.translucent_fog_concealed || actor.seen.visual_character==5 || actor.seen.disguised_to_observer
                || !revealed(actor.position.rx(),actor.position.ry())
                || (camera.actor==Some(actor.stable_id()) && !camera.third_person) {
                continue;
            }
            let coord = crate::sim::movement::ground_pose::position_world_coord(&actor.position);
            let mut center = [coord.x as f32 / LEPTONS, coord.y as f32 / LEPTONS, coord.z as f32 / LEPTONS];
            if (center[0] - eye[0]).hypot(center[1] - eye[1]) > FAR {
                continue;
            }
            let type_id = sim.interner().resolve(actor.type_ref());
            let kind = sim.interner().object_type(actor.type_ref(), rules);
            let owner = sim.interner().resolve(actor.owner());
            let house = state.match_presentation.effective_house_color_map()
                .get(owner).copied().unwrap_or(NO_REMAP);

            let structure=actor.category()==EntityCategory::Structure;
            let mut model_center=center;
            if let Some(k)=kind.filter(|_|structure) {
                let [w,d,_]=rules.building_dimensions(k);
                model_center[0]+=(w as f32/LEPTONS-1.)*0.5;
                model_center[1]+=(d as f32/LEPTONS-1.)*0.5;
                model_center[2]=ground_at(grid,[model_center[0],model_center[1]],center[2]);
            }
            let remap=(house!=NO_REMAP).then(||rules.house_color_ramps.ramp(house));
            let yaw=if structure {0.}else{voxels::yaw(actor.pose.body)};
            let can_fit=|n:usize|n>0 && voxel_count+n<=MAX_VOXEL_VERTICES
                && vertices.len()+shadows.len()+sprite_count+glb_count+n<=MAX_VERTICES-24;
            // Explicit object ID first, then the ART Image alias. Both are
            // optional. A load/parse/budget failure leaves the ordinary path.
            let alias=kind.map(|k|k.image.as_str()).filter(|v|!v.is_empty()&&!v.eq_ignore_ascii_case(type_id));
            let external=[Some(type_id),alias].into_iter().flatten().find_map(|id|{
                // Return only a key here; borrow the pack again for drawing.
                self.pack.get(renderer,id).map(|(key,_)|key.to_owned())
            });
            if let Some(key)=external
                && let Some((_,model))=self.pack.get(renderer,&key)
                && can_fit(model.len()) {
                match model {
                    assets::Model::Vxl(m)=>{
                        let start=vertices.len();
                        voxels::append_world(&mut vertices,m,model_center,yaw,self.unit_palette.as_ref(),remap);
                        if camera.actor!=Some(actor.stable_id()){ray.geometry(&vertices[start..],Some(actor.stable_id()));}
                    }
                    assets::Model::Glb{mesh,tint,..}=>{
                        let mut data=Vec::with_capacity(mesh.len());
                        assets::append_glb(&mut data,mesh,*tint,model_center,yaw);
                        if camera.actor!=Some(actor.stable_id()){ray.geometry(&data,Some(actor.stable_id()));}
                        glb_count += data.len();
                        glb_draws.push((key,data));
                    }
                }
                voxel_count+=model.len();
                continue;
            }
            // Original VXL body, independently posed turret and barrel.
            // HVA frame zero is provisional; no mutation of animation state.
            if actor.is_voxel() && let Some(units)=units {
                let gun=actor.current_turret_index();
                let mut rendered_body=false;
                for (part,part_yaw,ground) in [(VxlLayer::Body,yaw,true),(VxlLayer::Turret,voxels::yaw(actor.pose.turret),false),(VxlLayer::Barrel,voxels::yaw(actor.pose.turret),false)] {
                    if part!=VxlLayer::Body&&!rendered_body {break;}
                    let key=format!("{type_id}:{gun}:{part:?}");
                    if self.voxel_meshes.len()>=MAX_VOXEL_MODELS && !self.voxel_meshes.contains_key(&key){continue;}
                    let mesh=self.voxel_meshes.entry(key).or_insert_with(||{
                        let source=units.perspective_part(type_id,gun,part)?;
                        voxels::surface(source.vxl(),source.hva(),false,ground)
                    });
                    let Some(mesh)=mesh else{continue;};
                    let count=mesh.vertices.len();
                    if voxel_count+count>MAX_VOXEL_VERTICES||vertices.len()+shadows.len()+sprite_count+glb_count+count>MAX_VERTICES-24{continue;}
                    let start=vertices.len();
                    voxels::append_world(&mut vertices,mesh,model_center,part_yaw,self.unit_palette.as_ref(),remap);
                    if camera.actor!=Some(actor.stable_id()){ray.geometry(&vertices[start..],Some(actor.stable_id()));}
                    voxel_count+=count;
                    if part==VxlLayer::Body{rendered_body=true;}
                }
                if rendered_body{continue;}
            }
            let Some(sprites) = sprites else { continue; };
            let structure = actor.category() == EntityCategory::Structure;
            if structure && kind.is_some_and(|k| k.wall) { continue; }
            let frame_index = if structure {
                actor.structure_art().and_then(|art|
                    u16::try_from(art.gate_open_body_frame.unwrap_or(art.current_body_frame)).ok())
                    .unwrap_or(0)
            } else {
                crate::app::presentation::instances::resolve_object_shp_frame(
                    state, Some(rules), type_id, actor, None,
                ).unwrap_or(0)
            };
            let mut key = ShpSpriteKey {
                palette_context: ShpPaletteContext::Legacy,
                type_id: type_id.into(),
                facing: 0,
                frame: frame_index,
                house_color: house,
            };
            let entry = sprites.get(&key).or_else(|| {
                key.frame = 0;
                sprites.get(&key)
            });
            let Some(entry) = entry else { continue; };
            let Some(page) = pages.get_mut(usize::from(entry.page)) else { continue; };
            if entry.pixel_size.iter().any(|p| !p.is_finite() || *p < 1.0) { continue; }
            let [u, v] = entry.uv_origin;
            let [w, h] = entry.uv_size;
            // Keep sampling within the actual frame, not its neighboring
            // atlas allocation, on a close perspective view.
            let [du, dv] = [w / entry.pixel_size[0] * 0.5, h / entry.pixel_size[1] * 0.5];
            let uv = [[u+du, v+dv], [u+w-du, v+h-dv]];
            let mode = if source_palette_indexed(entry.source_palette) { 2 } else { 3 };

            if let Some(kind) = kind.filter(|_| structure) {
                let [fw, fd, logical_height] = rules.building_dimensions(kind);
                let foundation = [fw as f32 / LEPTONS, fd as f32 / LEPTONS].map(|s| s.max(1.0));
                center[0] += (foundation[0] - 1.0) * 0.5;
                center[1] += (foundation[1] - 1.0) * 0.5;
                if flat_buildings {
                    if vertices.len() + shadows.len() + sprite_count + glb_count + 6 > MAX_VERTICES { continue; }
                    let card = math::billboard(center, eye, camera.yaw,
                        math::billboard_size(entry.pixel_size, logical_height.max(0) as f32 / LEPTONS));
                    let [[u0, v0], [u1, v1]] = uv;
                    let before=page.len();
                    quad(page, card, [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
                        [1.0; 3], mode, entry.source_palette);
                    if camera.actor!=Some(actor.stable_id()){ray.geometry(&page[before..],Some(actor.stable_id()));}
                    sprite_count += 6;
                    continue;
                }
                center[2] = ground_at(grid, [center[0], center[1]], center[2]);

                let profile_key = (type_id.to_owned(), key.frame,
                    entry.pixel_size[0].to_bits(), entry.pixel_size[1].to_bits());
                let fallback;
                let profile = if self.building_profiles.len() < MAX_BUILDING_PROFILES
                    || self.building_profiles.contains_key(&profile_key)
                {
                    self.building_profiles.entry(profile_key).or_insert_with(|| {
                        let indices = (entry.pixel_size[0] * entry.pixel_size[1] <= 2_000_000.0)
                            .then(|| sprites.frame_indices(&key)).flatten();
                        buildings::Profile::new(entry.pixel_size, foundation, indices.as_deref())
                    })
                } else {
                    fallback = buildings::Profile::new(entry.pixel_size, foundation, None);
                    &fallback
                };
                if vertices.len() + shadows.len() + sprite_count + glb_count + profile.max_vertices() + 6 > MAX_VERTICES {
                    continue;
                }
                let before = page.len();
                profile.append(page, center, eye, camera.yaw, foundation,
                    logical_height.max(0) as f32 / LEPTONS, uv, mode, entry.source_palette,
                    |xy| ground_at(grid, xy, center[2]));
                if camera.actor!=Some(actor.stable_id()){ray.geometry(&page[before..],Some(actor.stable_id()));}
                sprite_count += page.len() - before;
                contact_shadow(&mut shadows, center, foundation, grid);
            } else {
                if vertices.len() + shadows.len() + sprite_count + glb_count + 6 > MAX_VERTICES { continue; }
                let card = math::billboard(center, eye, camera.yaw,
                    math::billboard_size(entry.pixel_size, 0.0));
                let [[u0, v0], [u1, v1]] = uv;
                let before=page.len();
                quad(page, card, [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
                    [1.0; 3], mode, entry.source_palette);
                if camera.actor!=Some(actor.stable_id()){ray.geometry(&page[before..],Some(actor.stable_id()));}
                sprite_count += 6;
            }
        }

        let voxel_end = vertices.len() as u32;
        vertices.extend(shadows);
        let shadow_end = vertices.len() as u32;
        let mut draws = Vec::new();
        for (page, data) in pages.into_iter().enumerate() {
            if !data.is_empty() {
                let start = vertices.len() as u32;
                vertices.extend(data);
                draws.push((page, start..vertices.len() as u32));
            }
        }
        let mut glb_ranges=Vec::new();
        for (key,data) in glb_draws {
            let start=vertices.len() as u32;
            vertices.extend(data);
            glb_ranges.push((key,start..vertices.len() as u32));
        }
        camera.pick=ray.pick.filter(|p|p.target.is_some()|| {
            let [x,y,_]=p.point;
            x>=0. && y>=0. && x<65536. && y<65536. && revealed(x.floor() as u16,y.floor() as u16)
        });
        // Only the home runtime owns live entities. The published copy is
        // intentionally detached; query a matching kept answer while lent.
        let decision = camera.preview_aim(state.sim_runtime);
        let hud_start=vertices.len() as u32;
        if camera.actor.is_some(){crosshair(&mut vertices,*camera,eye,decision);}
        let hud_end=vertices.len() as u32;
        let device = renderer.gpu.device();
        if self.depth.as_ref().is_none_or(|(old, _)| *old != size) {
            self.depth = Some((size, renderer.gpu.create_depth_texture_of(size)));
        }
        let depth = &self.depth.as_ref()?.1;
        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("First-person camera data"), contents: bytemuck::bytes_of(&camera_uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("First-person camera group"), layout: &self.camera_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: camera_buffer.as_entire_binding() }],
        });
        let vertex_buffer = (!vertices.is_empty()).then(|| device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("First-person world vertices"), contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        }));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("First-person preview"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view, resolve_target: None, depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.18, g: 0.24, b: 0.30, a: 1.0 }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth, stencil_ops: None, depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store,
                }),
            }),
            timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
        });
        if let Some(buffer) = &vertex_buffer {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &camera_group, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.set_bind_group(1, &atlas.texture.bind_group, &[]);
            if terrain_end != 0 { pass.draw(0..terrain_end, 0..1); }
            // Contact shadows blend with terrain color, but never write
            // depth or cover foreground units drawn after them.
            if shadow_end > voxel_end {
                pass.set_pipeline(&self.shadow_pipeline);
                pass.draw(voxel_end..shadow_end, 0..1);
                pass.set_pipeline(&self.pipeline);
            }
            if voxel_end > terrain_end { pass.draw(terrain_end..voxel_end, 0..1); }
            for (key,range) in glb_ranges {
                if let Some(texture)=self.pack.texture(&key){
                    pass.set_bind_group(1,&texture.bind_group,&[]);
                    pass.draw(range,0..1);
                }
            }
            if let Some(sprites) = sprites {
                for (page, range) in draws {
                    if let Some(page) = sprites.pages().get(page) {
                        pass.set_bind_group(1, &page.bind_group, &[]);
                        pass.draw(range, 0..1);
                    }
                }
            }
            if hud_end>hud_start {
                pass.set_bind_group(1,&atlas.texture.bind_group,&[]);
                pass.draw(hud_start..hud_end,0..1);
            }
        }
        Some(())
    }
}

/// Draw last into the existing composition, before screenshot capture. If
/// assets or a home frame are unavailable, keep the already-drawn RTS frame.
/// The normal pipeline is intentionally still executed in this prototype.
pub(super) fn draw_preview(
    renderer: &RendererState,
    match_state: &mut PresentationMatchMut<'_>,
    process_assets: &ProcessAssets,
    screen: &GameScreen,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
) {
    let Some(mut camera) = match_state.input.first_person else { return; };
    if match_state.session_mode() != crate::app::match_runtime::session::SessionMode::Skirmish
        || match_state.live_network.is_some() || match_state.as_view().menu_open()
        || match_state.as_view().has_scenario_exit()
    {
        return;
    }
    let size = renderer.composition_size(screen);
    if size.0 == 0 || size.1 == 0 { return; }
    let zoom = match_state.input.zoom_level().max(0.01);
    let tactical_center = [
        match_state.input.camera_x() + renderer.render_width(screen) as f32 / zoom * 0.5,
        match_state.input.camera_y() + renderer.render_height(screen) as f32 / zoom * 0.5,
    ];
    let mut preview = match_state.match_presentation.first_person_renderer.take().unwrap_or_else(|| {
        let palette = process_assets.manager().and_then(|assets| {
            crate::map::theater::load_theater_unit_and_iso_palettes(
                assets, match_state.match_presentation.map_view().theater_name(),
            ).map(|(unit, _iso)| unit)
        });
        FirstPersonRenderer::new(renderer, palette)
    });
    let rendered=preview.draw(renderer, match_state.as_view(), &mut camera, size, tactical_center, encoder, view).is_some();
    if rendered {match_state.input.first_person=Some(camera);}
    else if camera.actor.is_some(){match_state.input.exit_first_person();}
    match_state.match_presentation.first_person_renderer = Some(preview);
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;
    use crate::render::tile_atlas::TileUV;

    #[test]
    fn picking_prefers_nearest_drawn_triangle_and_rejects_backwards_ray() {
        let triangle = |x| [[x, -1., -1.], [x, 1., -1.], [x, 0., 1.]];
        let mut ray = PickRay { eye: [0.; 3], dir: [1., 0., 0.], depth: FAR, pick: None };
        let vertices = |x| triangle(x).map(|position| Vertex {
            position, uv: [0.; 2], color: [1.; 3], mode: 0, palette: 0,
        });
        ray.geometry(&vertices(10.), Some(1));
        ray.geometry(&vertices(2.), Some(2));
        ray.geometry(&vertices(5.), None);
        ray.geometry(&vertices(-1.), Some(3));
        assert_eq!(ray.pick.unwrap().target, Some(2));
        assert!((ray.depth - 2.).abs() < 1e-5);
    }

    #[test]
    fn rectified_tile_uses_only_the_opaque_tmp_diamond() {
        let uv = tile_uv(TileUV {
            uv_origin: [0.0; 2], uv_size: [1.0; 2], pixel_size: [60.0, 30.0],
            draw_offset: [0.0; 2], has_z_data: false,
        }).unwrap();
        // The diagonals coincide, so there is no independent triangle warp.
        for axis in 0..2 {
            assert!((uv[0][axis] + uv[2][axis] - uv[1][axis] - uv[3][axis]).abs() < 0.00001);
        }
        for i in 0..=100 {
            for j in 0..=100 {
                let (a, b) = (i as f32 / 100.0, j as f32 / 100.0);
                let p: [f32; 2] = std::array::from_fn(|k|
                    uv[0][k] + a * (uv[1][k] - uv[0][k]) + b * (uv[3][k] - uv[0][k]));
                let x = (p[0] * 60.0).floor() as i32;
                let y = (p[1] * 30.0).floor() as i32;
                assert!((0..29).contains(&y));
                let row_width = 4 * (y + 1).min(29 - y);
                assert!(((60 - row_width) / 2..(60 + row_width) / 2).contains(&x),
                    "TMP sample escaped its diamond: ({x}, {y})");
            }
        }
    }

    #[test]
    fn rectified_tile_respects_extra_plane_offsets() {
        let uv = tile_uv(TileUV {
            uv_origin: [0.0; 2], uv_size: [1.0; 2], pixel_size: [76.0, 60.0],
            draw_offset: [-8.0, -20.0], has_z_data: false,
        }).unwrap();
        assert!((uv[0][0] * 76.0 - 38.0).abs() < 0.0001);
        assert!((uv[0][1] * 60.0 - 20.5).abs() < 0.0001);
        assert!(tile_uv(TileUV {
            uv_origin: [0.0; 2], uv_size: [1.0; 2], pixel_size: [12.0, 10.0],
            draw_offset: [0.0; 2], has_z_data: false,
        }).is_none());
    }
}
