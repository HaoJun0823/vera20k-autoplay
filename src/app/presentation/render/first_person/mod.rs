// SPDX-License-Identifier: GPL-3.0-only
//! Opt-in offline battlefield camera. Keep the tactical renderer and the
//! simulation as they are. The experimental perspective pass uses the
//! committed presentation frame, the indexed SHP atlas and TMP color atlas.
//! No retail asset files, map formats, simulation commands or hashes change.

mod math;
mod voxels;

use crate::app::input::state::FirstPersonCamera;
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
const MAX_VOXEL_VERTICES: usize = 160_000;
const MAX_VOXEL_MODELS: usize = 64;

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

/// The TMP diamond's four texture coordinates: top, right, bottom, left.
/// Its stored image may contain cliff/shore extra planes; remove their
/// displacement before mapping the original 60x30 diamond to the ground.
fn tile_uv(uv: crate::render::tile_atlas::TileUV) -> [[f32; 2]; 4] {
    [[30.0, 0.0], [60.0, 15.0], [30.0, 30.0], [0.0, 15.0]].map(|p| {
        std::array::from_fn(|i| {
            let size = uv.pixel_size[i].max(1.0);
            let at = (p[i] - uv.draw_offset[i]).clamp(0.5, (size - 0.5).max(0.5));
            uv.uv_origin[i] + at / size * uv.uv_size[i]
        })
    })
}

fn terrain_vertices(
    out: &mut Vec<Vertex>,
    terrain: &TerrainGrid,
    grid: Option<&ResolvedTerrainGrid>,
    atlas: &crate::render::tile_atlas::TileAtlas,
    eye: [f32; 3],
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
        let solid = ground_color(cell);
        // A solid underlay keeps the TMP diamond's transparent edge pixels
        // from opening visible cracks in the preview.
        let base = corners.map(|mut p| { p[2] -= 0.003; p });
        quad(out, base, [[0.0; 2]; 4], solid, 0, 0);
        if let Some(uv) = atlas.get_uv(TileKey {
            tile_id: cell.tile_id, sub_tile: cell.sub_tile, variant: cell.variant,
        }) {
            quad(out, corners, tile_uv(uv), cell.tint, 1, 0);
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

pub(crate) struct FirstPersonRenderer {
    pipeline: wgpu::RenderPipeline,
    camera_layout: wgpu::BindGroupLayout,
    depth: Option<((u32, u32), wgpu::TextureView)>,
    voxel_meshes: HashMap<String, Vec<voxels::LocalVertex>>,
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
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("First-person preview"),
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
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, camera_layout, depth: None, voxel_meshes: HashMap::new(), unit_palette: palette }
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
        let eye = camera_eye(camera, terrain, grid, tactical_center)?;
        let camera_uniform = CameraUniform::new(*camera, eye, size.0 as f32 / size.1.max(1) as f32);

        let mut vertices = Vec::new();
        terrain_vertices(&mut vertices, terrain, grid, atlas, eye);
        let mut pages: Vec<Vec<Vertex>> = (0..sprites.map_or(0, |a| a.pages.len()))
            .map(|_| Vec::new()).collect();
        let mut voxel_count = 0usize;
        let mut sprite_count = 0usize;
        for actor in frame.objects() {
            if !actor.is_object_alive() || actor.in_limbo() || actor.inside_transport || actor.in_tube {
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

            // Static true-volume hulls, from the same parsed VXL used by the
            // tactical atlas. Animated HVA and separately posed guns remain
            // future work; no invented proprietary model data.
            if actor.is_voxel() {
                if let Some(body) = units.and_then(|a| a.perspective_body(type_id)) {
                    if self.voxel_meshes.len() >= MAX_VOXEL_MODELS
                        && !self.voxel_meshes.contains_key(type_id)
                    {
                        continue;
                    }
                    let mesh = self.voxel_meshes.entry(type_id.to_owned())
                        .or_insert_with(|| voxels::surface(body));
                    if voxel_count + mesh.len() <= MAX_VOXEL_VERTICES
                        && vertices.len() + sprite_count + mesh.len() <= MAX_VERTICES
                    {
                        let yaw = f32::from(actor.primary_facing) * std::f32::consts::TAU / 65536.0;
                        voxels::append_world(&mut vertices, mesh, center, yaw, self.unit_palette.as_ref());
                        voxel_count += mesh.len();
                    }
                }
                continue;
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
            if entry.pixel_size.iter().any(|p| !p.is_finite() || *p <= 0.0)
                || vertices.len() + sprite_count + 6 > MAX_VERTICES { continue; }
            let logical_height = if structure {
                kind.map_or(0.0, |kind| {
                    let [w, d, h] = rules.building_dimensions(kind);
                    center[0] += (w as f32 / LEPTONS - 1.0) * 0.5;
                    center[1] += (d as f32 / LEPTONS - 1.0) * 0.5;
                    h.max(0) as f32 / LEPTONS
                })
            } else { 0.0 };
            let card = math::billboard(center, eye, camera.yaw,
                math::billboard_size(entry.pixel_size, logical_height));
            let [u, v] = entry.uv_origin;
            let [w, h] = entry.uv_size;
            // Keep sampling within the actual frame, not its neighboring
            // atlas allocation, on a close perspective view.
            let [du, dv] = [w / entry.pixel_size[0] * 0.5, h / entry.pixel_size[1] * 0.5];
            let uv = [[u+du, v+dv], [u+w-du, v+dv], [u+w-du, v+h-dv], [u+du, v+h-dv]];
            let mode = if source_palette_indexed(entry.source_palette) { 2 } else { 3 };
            quad(page, card, uv, [1.0; 3], mode, entry.source_palette);
            sprite_count += 6;
        }

        let terrain_end = vertices.len() as u32;
        let mut draws = Vec::new();
        for (page, data) in pages.into_iter().enumerate() {
            if !data.is_empty() {
                let start = vertices.len() as u32;
                vertices.extend(data);
                draws.push((page, start..vertices.len() as u32));
            }
        }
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
            if let Some(sprites) = sprites {
                for (page, range) in draws {
                    if let Some(page) = sprites.pages.get(page) {
                        pass.set_bind_group(1, &page.texture.bind_group, &[]);
                        pass.draw(range, 0..1);
                    }
                }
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
    let _ = preview.draw(renderer, match_state.as_view(), &mut camera, size, tactical_center, encoder, view);
    match_state.input.first_person = Some(camera);
    match_state.match_presentation.first_person_renderer = Some(preview);
}
