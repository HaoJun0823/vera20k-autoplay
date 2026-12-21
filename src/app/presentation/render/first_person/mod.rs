// SPDX-License-Identifier: GPL-3.0-only
//! Opt-in offline battlefield camera. Keep the tactical renderer and the
//! simulation as they are. The experimental perspective pass uses the
//! committed presentation frame, the indexed SHP atlas and TMP color atlas.
//! No retail asset files, map formats, simulation commands or hashes change.

mod buildings;
mod math;
mod assets;
mod voxels;
mod scenery;
mod gpu_models;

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

// V3's proven submission ceiling applies to ALL perspective draws,
// including cached instances, native VXL, terrain and transient geometry.
const MAX_VERTICES: usize = 600_000;
const MAX_MODEL_VERTICES:usize=480_000;
const MAX_SCENERY_VERTICES:usize=75_000;
const DEFAULT_DRAW_DISTANCE:f32=24.;
fn draw_distance(raw:Option<&str>)->f32{
    raw.and_then(|s|s.parse::<f32>().ok()).filter(|f|f.is_finite())
        .map_or(DEFAULT_DRAW_DISTANCE,|f|f.clamp(16.,FAR))
}
fn vertex_budget(raw:Option<&str>)->usize{
    raw.and_then(|s|s.parse::<usize>().ok()).map_or(MAX_VERTICES,|n|n.clamp(200_000,MAX_VERTICES))
}
fn frame_available(limit:usize,transient:usize,cached:usize)->usize{
    limit.saturating_sub(transient.saturating_add(cached))
}
fn model_share(available:usize,remaining:usize,controlled:bool)->usize{
    if controlled{return available;}
    available.saturating_sub(remaining.saturating_mul(3_000)).max(available/(remaining+1))
}
const MAX_TERRAIN_VERTICES:usize=300_000;
const MAX_VOXEL_MODELS: usize = 96;
const EFFECT_RESERVE:usize=6000;
const HUD_RESERVE:usize=4096;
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
        let scale = 1.0 / (camera.fov_degrees.to_radians() * 0.5).tan();
        Self {
            eye: vec4(eye),
            right: vec4(right),
            up: vec4(up),
            forward: vec4(forward),
            projection: [scale / aspect.max(0.01), scale, NEAR, FAR],
        }
    }
    fn quad_visible(&self,points:[[f32;3];4])->bool{
        let center=std::array::from_fn(|i|points.iter().map(|p|p[i]).sum::<f32>()*0.25);
        let radius=points.iter().map(|p|(0..3).map(|i|(p[i]-center[i]).powi(2)).sum::<f32>()).fold(0.,f32::max).sqrt();
        self.sphere_visible(center,radius+0.01)
    }
    /// Conservative frustum rejection of a model sphere.
    /// Never changes the mesh or rejects geometry that intersects the view.
    fn sphere_visible(&self,center:[f32;3],radius:f32)->bool{
        let dot=|axis:[f32;4]|(0..3).map(|i|(center[i]-self.eye[i])*axis[i]).sum::<f32>();
        let z=dot(self.forward);
        if z+radius<NEAR||z-radius>self.projection[3]{return false;}
        let plane=|axis:[f32;4],scale:f32|
            dot(axis).abs()*scale-z<=radius*(1.+scale*scale).sqrt();
        plane(self.right,self.projection[0])&&plane(self.up,self.projection[1])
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
    out:&mut Vec<Vertex>,local_cells:&[&TerrainCell],
    grid:Option<&ResolvedTerrainGrid>,atlas:&crate::render::tile_atlas::TileAtlas,
    view:&CameraUniform,revealed:impl Fn(u16,u16)->bool,budget:usize,
){
    // One local lookup for terrain heights and fog, reused for cliff edges.
    let cells:HashMap<_,_>=local_cells.iter().map(|&c|{
        ((i32::from(c.rx),i32::from(c.ry)),(tile_corners(c,grid),revealed(c.rx,c.ry)))
    }).collect();
    for &cell in local_cells{
        if out.len()+30>budget.min(MAX_TERRAIN_VERTICES){break;}
        let x=i32::from(cell.rx);let y=i32::from(cell.ry);
        let Some(&(corners,visible))=cells.get(&(x,y)) else{continue;};
        if !visible{
            let flat=corners.map(|mut p|{p[2]=0.;p});
            if view.quad_visible(flat){quad(out,flat,[[0.;2];4],[0.;3],0,0);}
            continue;
        }
        let solid=ground_color(cell);
        if view.quad_visible(corners){
            if let Some(uv)=atlas.get_uv(TileKey{tile_id:cell.tile_id,sub_tile:cell.sub_tile,variant:cell.variant}).and_then(tile_uv){
                quad(out,corners,uv,cell.tint,1,0);
            }else{quad(out,corners,[[0.;2];4],solid,0,0);}
        }
        for (neighbor,a,b,na,nb) in [((x,y-1),0,1,3,2),((x+1,y),1,2,0,3),((x,y+1),2,3,1,0),((x-1,y),3,0,2,1)]{
            let Some(&(below,true))=cells.get(&neighbor) else{continue;};
            let mut low_a=corners[a];let mut low_b=corners[b];
            low_a[2]=low_a[2].min(below[na][2]);low_b[2]=low_b[2].min(below[nb][2]);
            if corners[a][2]-low_a[2]>0.01||corners[b][2]-low_b[2]>0.01{
                let side=[corners[a],corners[b],low_b,low_a];
                if view.quad_visible(side){quad(out,side,[[0.;2];4],solid.map(|v|v*0.65),0,0);}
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
#[derive(Clone,Copy,Debug)]
struct WorldBounds{min:[f32;3],max:[f32;3]}
impl WorldBounds{
    fn from_vertices(verts:&[Vertex])->Option<Self>{
        let first=verts.first()?.position;
        let mut bounds=Self{min:first,max:first};
        for v in verts{
            for i in 0..3{
                bounds.min[i]=bounds.min[i].min(v.position[i]);
                bounds.max[i]=bounds.max[i].max(v.position[i]);
            }
        }
        Some(bounds)
    }
    /// Project the geometry's enclosing box, including its near-plane
    /// intersections. This is a targeting bracket, not a through-wall outline.
    fn screen_rect(self,uniform:&CameraUniform,size:(u32,u32))->Option<[f32;4]>{
        let points:[[f32;3];8]=std::array::from_fn(|n|{
            let p:[f32;3]=std::array::from_fn(|i|if n&(1<<i)==0{self.min[i]}else{self.max[i]});
            let dot=|axis:[f32;4]|(0..3).map(|i|(p[i]-uniform.eye[i])*axis[i]).sum::<f32>();
            [dot(uniform.right),dot(uniform.up),dot(uniform.forward)]
        });
        let mut bounds=[f32::INFINITY,f32::INFINITY,f32::NEG_INFINITY,f32::NEG_INFINITY];
        let mut add=|p:[f32;3]|{
            if p[2]<NEAR||!p.iter().all(|v|v.is_finite()){return;}
            let x=(0.5+0.5*p[0]*uniform.projection[0]/p[2])*size.0 as f32;
            let y=(0.5-0.5*p[1]*uniform.projection[1]/p[2])*size.1 as f32;
            bounds[0]=bounds[0].min(x);bounds[1]=bounds[1].min(y);
            bounds[2]=bounds[2].max(x);bounds[3]=bounds[3].max(y);
        };
        for p in points{add(p);}
        for i in 0..8{
            for axis in 0..3{
                let j=i^(1<<axis);if j<=i{continue;}
                let a=points[i];let b=points[j];
                if (a[2]>=NEAR)==(b[2]>=NEAR){continue;}
                let t=(NEAR-a[2])/(b[2]-a[2]);
                add([a[0]+(b[0]-a[0])*t,a[1]+(b[1]-a[1])*t,NEAR]);
            }
        }
        if !bounds.iter().all(|v|v.is_finite()){return None;}
        let max_x=(size.0 as f32-3.).max(3.);let max_y=(size.1 as f32-3.).max(3.);
        Some([(bounds[0]-4.).clamp(3.,max_x),(bounds[1]-4.).clamp(3.,max_y),
              (bounds[2]+4.).clamp(3.,max_x),(bounds[3]+4.).clamp(3.,max_y)])
    }
}
struct PickRay {eye:[f32;3],dir:[f32;3],depth:f32,pick:Option<AimPick>,bounds:Option<WorldBounds>}
impl PickRay {
    fn sphere_intersects(&self,center:[f32;3],radius:f32)->bool{
        let delta=glam::Vec3::from_array(center)-glam::Vec3::from_array(self.eye);
        let direction=glam::Vec3::from_array(self.dir);
        let closest=delta.dot(direction).clamp(0.,self.depth);
        (delta-direction*closest).length_squared()<=radius*radius
    }
    fn voxel_geometry(&mut self,mesh:&voxels::Mesh,center:[f32;3],yaw:f32,target:Option<u64>){
        let (sin,cos)=yaw.sin_cos();
        let local=|p:[f32;3]|[p[0]*cos+p[1]*sin,-p[0]*sin+p[1]*cos,p[2]];
        let origin=local(std::array::from_fn(|i|self.eye[i]-center[i]));
        let dir=local(self.dir);
        let mut lo=0.0f32;let mut hi=self.depth;
        for i in 0..3{
            if dir[i].abs()<1e-7{
                if origin[i]<mesh.bounds[0][i]||origin[i]>mesh.bounds[1][i]{return;}
            }else{
                let a=(mesh.bounds[0][i]-origin[i])/dir[i];
                let b=(mesh.bounds[1][i]-origin[i])/dir[i];
                lo=lo.max(a.min(b));hi=hi.min(a.max(b));if lo>hi{return;}
            }
        }
        let mut updated=false;
        for t in mesh.vertices.chunks_exact(3){
            if let Some(d)=ray_triangle(origin,dir,t[0].pos,t[1].pos,t[2].pos)&&d<self.depth{
                self.depth=d;self.pick=Some(AimPick{target,point:std::array::from_fn(|i|self.eye[i]+d*self.dir[i])});updated=true;
            }
        }
        if updated{
            self.bounds=target.map(|_|{
                let mut b=WorldBounds{min:[f32::INFINITY;3],max:[f32::NEG_INFINITY;3]};
                for n in 0..8{
                    let p:[f32;3]=std::array::from_fn(|i|mesh.bounds[(n>>i)&1][i]);
                    let w=[center[0]+p[0]*cos-p[1]*sin,center[1]+p[0]*sin+p[1]*cos,center[2]+p[2]];
                    for i in 0..3{b.min[i]=b.min[i].min(w[i]);b.max[i]=b.max[i].max(w[i]);}
                }
                b
            });
        }
    }
    fn geometry(&mut self,verts:&[Vertex],target:Option<u64>){
        let mut updated=false;
        for t in verts.chunks_exact(3) {
            if let Some(d)=ray_triangle(self.eye,self.dir,t[0].position,t[1].position,t[2].position)
                && d<self.depth {
                self.depth=d;
                self.pick=Some(AimPick{target,point:std::array::from_fn(|i|self.eye[i]+d*self.dir[i])});
                updated=true;
            }
        }
        if updated{self.bounds=target.and_then(|_|WorldBounds::from_vertices(verts));}
    }
}

/// Pixel-space overlay projected onto a plane directly in front of the
/// camera. No simulation/font atlas dependencies and no tactical cursor.
struct Hud<'a>{out:&'a mut Vec<Vertex>,uniform:&'a CameraUniform,size:(u32,u32)}
impl Hud<'_>{
    fn rect(&mut self,x:f32,y:f32,w:f32,h:f32,color:[f32;3]){
        if w<=0.||h<=0.{return;}
        let z=NEAR+0.001;
        let point=|x:f32,y:f32|{
            let nx=2.*x/self.size.0.max(1) as f32-1.;
            let ny=1.-2.*y/self.size.1.max(1) as f32;
            std::array::from_fn(|i|self.uniform.eye[i]+self.uniform.forward[i]*z+
                self.uniform.right[i]*nx*z/self.uniform.projection[0]+self.uniform.up[i]*ny*z/self.uniform.projection[1])
        };
        let p=[point(x,y),point(x+w,y),point(x+w,y+h),point(x,y+h)];
        quad(self.out,p,[[0.;2];4],color,0,0);
    }
    fn dashed(&mut self,[l,t,r,b]:[f32;4]){
        let color=[1.,0.12,0.12];
        // At most 40 dashes per edge: the HUD has its own bounded reserve.
        for (start,end,other,horizontal) in [(l,r,t,true),(l,r,b,true),(t,b,l,false),(t,b,r,false)]{
            let length=end-start;
            if length<=0.{continue;}
            let periods=(length/14.).ceil().clamp(1.,40.) as usize;
            let step=length/periods as f32;
            for i in 0..periods{
                let p=start+i as f32*step;
                let dash=(step*0.62).max(1.).min(end-p);
                if horizontal{self.rect(p,other,dash,2.,color);}
                else{self.rect(other,p,2.,dash,color);}
            }
        }
    }
    fn text(&mut self,text:&str,x:f32,y:f32,scale:f32){
        // Small independent 3x5 glyphs, sufficient for health percentages.
        for (i,c) in text.chars().enumerate(){
            let glyph=match c{
                '0'=>[7,5,5,5,7],'1'=>[2,6,2,2,7],'2'=>[7,1,7,4,7],
                '3'=>[7,1,7,1,7],'4'=>[5,5,7,1,1],'5'=>[7,4,7,1,7],
                '6'=>[7,4,7,5,7],'7'=>[7,1,2,2,2],'8'=>[7,5,7,5,7],
                '9'=>[7,5,7,1,7],'%'=>[5,1,2,4,5],'H'=>[5,5,7,5,5],'P'=>[6,5,6,4,4],
                _=>[0;5],
            };
            for (row,bits) in glyph.into_iter().enumerate(){
                for col in 0..3{
                    if bits&(1<<(2-col))!=0{
                        let px=x+(i*4+col) as f32*scale;let py=y+row as f32*scale;
                        self.rect(px+1.,py+1.,scale,scale,[0.035,0.04,0.04]);
                        self.rect(px,py,scale,scale,[1.,1.,1.]);
                    }
                }
            }
        }
    }
}
fn health_percent(current:i32,strength:i32)->Option<u32>{
    if strength<=0{return None;}
    Some(((i64::from(current.max(0))*100+i64::from(strength)/2)/i64::from(strength)).clamp(0,100) as u32)
}

fn full_model_fits(vertices:usize,available:usize)->bool{
    vertices>0 && vertices<=available
}
fn aim_color(decision:AimDecision)->[f32;3]{
    match decision{AimDecision::Attack(_)=>[1.,0.12,0.12],_=>[0.15,1.,0.25]}
}
fn crosshair(out:&mut Vec<Vertex>,camera:FirstPersonCamera,eye:[f32;3],uniform:&CameraUniform,decision:AimDecision){
    let [right,up,forward]=math::camera_basis(camera.yaw,camera.pitch);
    // User-specified convention: red is attackable, green is not.
    let color=aim_color(decision);
    let z=NEAR+0.0005;
    let point=|x:f32,y:f32|std::array::from_fn(|i|eye[i]+forward[i]*z
        +right[i]*(camera.aim_ndc[0]*z/uniform.projection[0]+x)
        +up[i]*(camera.aim_ndc[1]*z/uniform.projection[1]+y));
    for (x0,y0,x1,y1) in [(-0.0025,-0.00020,-0.0008,0.00020),(0.0008,-0.00020,0.0025,0.00020),(-0.00020,-0.0025,0.00020,-0.0008),(-0.00020,0.0008,0.00020,0.0025)]{
        quad(out,[point(x0,y0),point(x1,y0),point(x1,y1),point(x0,y1)],[[0.;2];4],color,0,0);
    }
}

/// Real effect sprites, centered at the published world position. No pick
/// triangles: explosions and bullets must never intercept attack targeting.
fn effect_card(page:&mut Vec<Vertex>,entry:&crate::render::sprite_atlas::ShpSpriteEntry,mut center:[f32;3],eye:[f32;3],yaw:f32){
    if entry.pixel_size.iter().any(|p|!p.is_finite()||*p<1.){return;}
    let size=math::billboard_size(entry.pixel_size,0.);
    center[2]-=size[1]*0.5;
    let card=math::billboard(center,eye,yaw,size);
    let [u,v]=entry.uv_origin;let [w,h]=entry.uv_size;
    let [du,dv]=[w/entry.pixel_size[0]*0.5,h/entry.pixel_size[1]*0.5];
    quad(page,card,[[u+du,v+dv],[u+w-du,v+dv],[u+w-du,v+h-dv],[u+du,v+h-dv]],[1.;3],
        if source_palette_indexed(entry.source_palette){2}else{3},entry.source_palette);
}

fn beam_quad(out:&mut Vec<Vertex>,from:[f32;3],to:[f32;3],eye:[f32;3],width:f32,color:[f32;3]) {
    let a=glam::Vec3::from_array(from);let b=glam::Vec3::from_array(to);
    let view=glam::Vec3::from_array(eye)-(a+b)*0.5;
    let side=(b-a).cross(view).normalize_or_zero()*width;
    if side.length_squared()<1e-12{return;}
    quad(out,[(a-side).to_array(),(a+side).to_array(),(b+side).to_array(),(b-side).to_array()],[[0.;2];4],color,0,0);
}

pub(crate) struct FirstPersonRenderer {
    pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    model_pipeline: wgpu::RenderPipeline,
    gpu_models:gpu_models::Cache,
    camera_layout: wgpu::BindGroupLayout,
    depth: Option<((u32, u32), wgpu::TextureView)>,
    voxel_meshes: HashMap<String, Option<voxels::Mesh>>,
    pack: assets::Pack,
    building_profiles: HashMap<(String, u16, u32, u32), buildings::Profile>,
    unit_palette: Option<Palette>,
    lod_debug:HashMap<u64,u8>,
    draw_distance:f32,
    use_gpu_instances:bool,
    vertex_budget:usize,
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
        let instance_attributes=wgpu::vertex_attr_array![5 => Float32x3,6 => Float32x2];
        let base_layout=||Some(wgpu::VertexBufferLayout{
            array_stride:std::mem::size_of::<Vertex>() as u64,
            step_mode:wgpu::VertexStepMode::Vertex,attributes:&attributes,
        });
        let main_buffers=[base_layout()];
        let model_buffers=[base_layout(),Some(wgpu::VertexBufferLayout{
            array_stride:std::mem::size_of::<gpu_models::Instance>() as u64,
            step_mode:wgpu::VertexStepMode::Instance,attributes:&instance_attributes,
        })];
        let make_pipeline = |shadow: bool, instanced:bool| device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(if shadow { "First-person contact shadow" } else { "First-person preview" }),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some(if instanced {"vs_model"}else{"vs_main"}),
                buffers: if instanced {&model_buffers[..]}else{&main_buffers[..]},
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
        let pipeline = make_pipeline(false,false);
        let model_pipeline=make_pipeline(false,true);
        let shadow_pipeline = make_pipeline(true,false);
        Self {
            pipeline, shadow_pipeline, model_pipeline,gpu_models:Default::default(), camera_layout, depth: None,
            voxel_meshes: HashMap::new(), pack: assets::Pack::new(), building_profiles: HashMap::new(), unit_palette: palette,lod_debug:HashMap::new(),
            draw_distance:draw_distance(std::env::var("VERA_FP_DRAW_DISTANCE").ok().as_deref()),
            // Start with the V3-style single CPU batch; compare instanced GPU
            // submission on the same budget without changing the scene/LOD.
            use_gpu_instances:std::env::var_os("VERA_FP_GPU_INSTANCING").is_some_and(|v|v=="1"),
            vertex_budget:vertex_budget(std::env::var("VERA_FP_VERTEX_BUDGET").ok().as_deref()),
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
                let distance=camera.tps_distance;
                let actor_z=eye[2];
                let now=crate::util::time::Instant::now();
                if let (Some(previous),Some(at))=(camera.follow_eye,camera.follow_at){
                    eye=math::follow(previous,eye,now.saturating_duration_since(at).as_secs_f32());
                }
                camera.follow_eye=Some(eye);camera.follow_at=Some(now);
                // Smooth the anchor only. Mouse yaw rotates the orbit instantly,
                // independent from chassis and turret facing.
                eye[0]-=cos*distance;eye[1]-=sin*distance;eye[2]+=distance*0.50;
                eye[2]=eye[2].max(ground_at(grid,[eye[0],eye[1]],actor_z)+0.35);
            } else {eye[2]+=0.58;}
            eye
        } else {camera_eye(camera,terrain,grid,tactical_center)?};
        camera.pick=None;
        let mut camera_uniform = CameraUniform::new(*camera, eye, size.0 as f32 / size.1.max(1) as f32);
        let far=self.draw_distance;
        camera_uniform.projection[3]=far;
        let local_cells:Vec<_>=terrain.cells.iter().filter(|c|
            (f32::from(c.rx)-eye[0]).abs()<=far+1.&&(f32::from(c.ry)-eye[1]).abs()<=far+1.&&visible_cell(grid,c)
        ).collect();

        self.pack.begin_frame();
        self.gpu_models.begin_frame();
        let mut model_draws:Vec<(gpu_models::Key,gpu_models::Instance)>=Vec::new();
        let mut model_vertices=0usize;
        let device=renderer.gpu.device();
        let max_vertices=self.vertex_budget.min((device.limits().max_buffer_size/std::mem::size_of::<Vertex>() as u64) as usize);
        if max_vertices<=EFFECT_RESERVE+HUD_RESERVE+6{return None;}
        let model_limit=(max_vertices*4/5).min(MAX_MODEL_VERTICES);
        let geometry_budget=max_vertices.saturating_sub(EFFECT_RESERVE+HUD_RESERVE+6);
        let mut vertices = Vec::new();
        terrain_vertices(&mut vertices,&local_cells,grid,atlas,&camera_uniform,revealed,(max_vertices/2).min(geometry_budget));
        let mut ray=PickRay{eye,dir:math::ray_direction(math::camera_basis(camera.yaw,camera.pitch),camera.aim_ndc,[camera_uniform.projection[0],camera_uniform.projection[1]]),depth:far,pick:None,bounds:None};
        ray.geometry(&vertices,None);
        let mut glb_draws: Vec<(String,Vec<Vertex>)>=Vec::new();
        let terrain_end = vertices.len() as u32;
        let mut shadows = Vec::new();
        let mut pages: Vec<Vec<Vertex>> = (0..sprites.map_or(0, |a| a.pages().len()))
            .map(|_| Vec::new()).collect();
        let mut glb_count = 0usize;
        let mut sprite_count = 0usize;
        let mut scenery_vertices=Vec::new();
        if let Some(overlay_atlas)=state.match_presentation.atlases().overlay_atlas(){
            let scenery_budget=geometry_budget.saturating_sub(vertices.len()).min(MAX_SCENERY_VERTICES).min(max_vertices/8);
            scenery::append(&mut scenery_vertices,overlay_atlas,&local_cells,grid,
                &mut self.pack,renderer,self.unit_palette.as_ref(),&mut vertices,&mut glb_draws,&mut glb_count,
                &sim,rules,state.match_presentation.effective_house_color_map(),
                state.match_presentation.house_color_map(),
                state.match_presentation.effects().lighting().grid(),viewer,
                eye,camera.yaw,&camera_uniform,size.1,revealed,&mut ray,
                scenery_budget,self.use_gpu_instances,&mut self.gpu_models,&mut model_draws,&mut model_vertices);
            sprite_count+=scenery_vertices.len();
        }
        let mut voxel_count=model_vertices+glb_count+vertices.len().saturating_sub(terrain_end as usize);
        // Developer A/B: keep corrected terrain while comparing the old
        // flat card against the new grounded building geometry.
        let flat_buildings = std::env::var_os("VERA_FP_FLAT_BUILDINGS")
            .is_some_and(|value| value == "1");
        // Controlled vehicle gets its complete model first, then nearby
        // actors; distant city scenery cannot exhaust its model budget.
        let mut actors:Vec<_>=frame.objects().filter(|actor|{
            if !actor.is_object_alive()||actor.in_limbo()||actor.inside_transport||actor.in_tube
                ||actor.seen.translucent_fog_concealed||actor.seen.visual_character==5||actor.seen.disguised_to_observer
                ||!revealed(actor.position.rx(),actor.position.ry())||(camera.actor==Some(actor.stable_id())&&!camera.third_person){return false;}
            let p=crate::sim::movement::ground_pose::position_world_coord(&actor.position);
            let center=[p.x as f32/LEPTONS,p.y as f32/LEPTONS,p.z as f32/LEPTONS];
            if camera.actor==Some(actor.stable_id()){return true;}
            let distance=(center[0]-eye[0]).hypot(center[1]-eye[1]);
            if distance>far+2.{return false;}
            let structure=actor.category()==EntityCategory::Structure;
            let radius=if structure{
                let size=sim.interner().object_type(actor.type_ref(),rules)
                    .map(|k|rules.building_dimensions(k)).unwrap_or([0;3]);
                // Broad phase only: allow for the isometric foundation
                // offset and model art taller than its logical height.
                size.map(|v|v.max(0) as f32/LEPTONS).iter().sum::<f32>().max(10.)+2.
            }else{4.};
            camera_uniform.sphere_visible(center,radius)
        }).collect();
        actors.sort_by(|a,b|{
            let distance=|actor:&crate::app::presentation::frame::ObjectRecord|{
                let p=crate::sim::movement::ground_pose::position_world_coord(&actor.position);
                (p.x as f32/LEPTONS-eye[0]).hypot(p.y as f32/LEPTONS-eye[1])
            };
            (camera.actor!=Some(a.stable_id())).cmp(&(camera.actor!=Some(b.stable_id())))
                .then_with(||distance(a).total_cmp(&distance(b)))
        });
        let lod_debug=std::env::var_os("VERA_FP_LOD_DEBUG").is_some_and(|v|v=="1");
        let actor_count=actors.len();
        for (actor_index,actor) in actors.into_iter().enumerate() {
            if !actor.is_object_alive() || actor.in_limbo() || actor.inside_transport || actor.in_tube
                || actor.seen.translucent_fog_concealed || actor.seen.visual_character==5 || actor.seen.disguised_to_observer
                || !revealed(actor.position.rx(),actor.position.ry())
                || (camera.actor==Some(actor.stable_id()) && !camera.third_person) {
                continue;
            }
            let coord = crate::sim::movement::ground_pose::position_world_coord(&actor.position);
            let mut center = [coord.x as f32 / LEPTONS, coord.y as f32 / LEPTONS, coord.z as f32 / LEPTONS];
            if camera.actor!=Some(actor.stable_id())&&(center[0] - eye[0]).hypot(center[1] - eye[1]) > far+2. {
                continue;
            }
            let type_id = sim.interner().resolve(actor.type_ref());
            let kind = sim.interner().object_type(actor.type_ref(), rules);
            let owner = sim.interner().resolve(actor.owner());
            let house = state.match_presentation.effective_house_color_map()
                .get(owner).copied().unwrap_or(NO_REMAP);

            let structure=actor.category()==EntityCategory::Structure;
            // Walls are CellClass overlays. Do not give a wall placeholder
            // a second body or resurrect a removed overlay from an actor.
            if structure&&kind.is_some_and(|k|k.wall){continue;}
            let mut model_center=center;
            if let Some(k)=kind.filter(|_|structure) {
                let [w,d,_]=rules.building_dimensions(k);
                model_center[0]+=(w as f32/LEPTONS-1.)*0.5;
                model_center[1]+=(d as f32/LEPTONS-1.)*0.5;
                model_center[2]=ground_at(grid,[model_center[0],model_center[1]],center[2]);
            }
            let remap=(house!=NO_REMAP).then(||rules.house_color_ramps.ramp(house));
            let yaw=if structure {0.}else{voxels::yaw(actor.pose.body)};
            let world_available=frame_available(geometry_budget,vertices.len()+shadows.len()+sprite_count+glb_count,model_vertices);
            let available=world_available.min(model_limit.saturating_sub(voxel_count));
            let controlled=camera.actor==Some(actor.stable_id());
            let preferred=model_share(available,actor_count-actor_index-1,controlled);
            if world_available<6{break;}
            let alias=kind.map(|k|k.image.as_str()).filter(|v|!v.is_empty()&&!v.eq_ignore_ascii_case(type_id));
            let deployed=(actor.category()==EntityCategory::Infantry&&actor.is_fully_deployed())
                .then(||format!("{type_id}_DEPLOYED"));
            // Only generate coarse grids for distant assets. A camera
            // approach requests higher tiers subject to the per-frame load quota.
            let footprint_radius=kind.filter(|_|structure).map(|k|{
                let [w,d,_]=rules.building_dimensions(k);
                (w as f32/LEPTONS).hypot(d as f32/LEPTONS)*0.5+1.
            }).unwrap_or(1.5);
            let gap=((model_center[0]-eye[0]).hypot(model_center[1]-eye[1])-footprint_radius).max(0.);
            let requested=if controlled{0}else{voxels::distance_tier(gap,None)};
            let mut external=None;
            let mut deferred=false;
            let mut offscreen=false;
            for id in [deployed.as_deref(),Some(type_id),alias].into_iter().flatten(){
                if !controlled&&self.pack.radius_hint(id).is_some_and(|r|!camera_uniform.sphere_visible(model_center,r)){
                    offscreen=true;break;
                }
                if let Some((key,_))=self.pack.get(renderer,id,requested){
                    external=Some(key.to_owned());break;
                }
                if self.pack.is_deferred(id){deferred=true;break;}
            }
            let report=|statuses:&mut HashMap<u64,u8>,tier:u8|{
                if (statuses.len()<4096||statuses.contains_key(&actor.stable_id()))
                    && statuses.insert(actor.stable_id(),tier)!=Some(tier)&&lod_debug
                {
                    log::info!("Perspective LOD actor={} type={} tier={} available={}",actor.stable_id(),type_id,tier,available);
                }
            };
            if offscreen{continue;}
            if deferred{report(&mut self.lod_debug,11);continue;}
            if let Some(key)=external{
                if let Some((_,model))=self.pack.cached(&key){
                    if !camera_uniform.sphere_visible(model_center,model.radius()){continue;}
                    match model{
                        assets::Model::Vxl(lods)=>{
                            let previous=self.lod_debug.get(&actor.stable_id()).copied().filter(|v|*v<4).map(usize::from);
                            let Some((tier,m))=lods.select(&camera_uniform,model_center,yaw,size.1,previous,controlled,preferred,available)
                            else{report(&mut self.lod_debug,12);continue;};
                            // GPU residency is not a draw budget exemption.
                            let count=m.vertices.len();
                            let key=gpu_models::Key{model:key.clone(),tier,house:house.0};
                            let cached=self.use_gpu_instances&&self.gpu_models.queue(device,&mut model_draws,key,m,
                                    gpu_models::Instance::new(model_center,yaw),self.unit_palette.as_ref(),remap);
                            if cached {model_vertices+=count;}
                            else if full_model_fits(count,available){
                                voxels::append_world(&mut vertices,m,model_center,yaw,self.unit_palette.as_ref(),remap);
                            }else{report(&mut self.lod_debug,12);continue;}
                            voxel_count+=count;
                            report(&mut self.lod_debug,tier as u8);
                            if camera.actor!=Some(actor.stable_id())&&ray.sphere_intersects(model_center,m.radius){
                                ray.voxel_geometry(m,model_center,yaw,Some(actor.stable_id()));
                            }
                            if structure && world_available>=count+6 {
                                let footprint=kind.map(|k|rules.building_dimensions(k)).map(|[w,d,_]|[w as f32/LEPTONS,d as f32/LEPTONS]);
                                if let Some(f)=footprint{contact_shadow(&mut shadows,model_center,f,grid);}
                            }
                        }
                        assets::Model::Glb{mesh,tint,..} if mesh.len()<=available=>{
                            report(&mut self.lod_debug,10);
                            let mut data=Vec::with_capacity(mesh.len());
                            assets::append_glb(&mut data,mesh,*tint,model_center,yaw);
                            if camera.actor!=Some(actor.stable_id())&&ray.sphere_intersects(model_center,model.radius()){
                                ray.geometry(&data,Some(actor.stable_id()));
                            }
                            glb_count+=data.len();voxel_count+=data.len();
                            glb_draws.push((key,data));
                            if structure && world_available>=mesh.len()+6 {
                                if let Some(k)=kind{
                                    let [w,d,_]=rules.building_dimensions(k);
                                    contact_shadow(&mut shadows,model_center,[w as f32/LEPTONS,d as f32/LEPTONS],grid);
                                }
                            }
                        }
                        _=>{report(&mut self.lod_debug,12);}
                    }
                }
                // Resource exists and parsed: budget pressure is not a
                // license to show the original isometric SHP.
                continue;
            }
            report(&mut self.lod_debug,13);
            // Original VXL body, independently posed turret and barrel.
            // HVA frame zero is provisional; no mutation of animation state.
            if actor.is_voxel() {
                if available<6{continue;}
                let gun=crate::rules::voxel_frame_catalog::object_voxel_turret_index(kind,actor.current_turret_index());
                let draws_gun=crate::rules::voxel_frame_catalog::object_draws_turret_parts(kind,gun);
                let catalog=rules.loaded_voxel_model(type_id);
                let mut rendered_body=false;
                let mut native_body_available=false;
                let actor_start=vertices.len();
                let mut gun_center=model_center;
                let mut native_radius=0.0f32;
                let (sin,cos)=yaw.sin_cos();
                let offset=rules.art().get(type_id).map_or([0;3],|art|art.effective_turret_offset(rules.phobos()));
                let [ox,oy,oz]=offset.map(|v|v as f32/LEPTONS);
                gun_center[0]+=ox*cos+oy*sin;gun_center[1]+=ox*sin-oy*cos;gun_center[2]+=oz;
                for (part,part_yaw,ground) in [(VxlLayer::Body,yaw,true),(VxlLayer::Turret,voxels::yaw(actor.pose.turret),false),(VxlLayer::Barrel,voxels::yaw(actor.pose.turret),false)] {
                    if part!=VxlLayer::Body&&(!rendered_body||!draws_gun){break;}
                    let slot=if ground{0}else{gun};
                    let key=format!("{type_id}:{slot}:{part:?}");
                    if self.voxel_meshes.values().filter(|m|m.is_some()).count()>=MAX_VOXEL_MODELS && !self.voxel_meshes.contains_key(&key){continue;}
                    if self.voxel_meshes.len()>=1024&&!self.voxel_meshes.contains_key(&key){continue;}
                    let mesh=self.voxel_meshes.entry(key).or_insert_with(||{
                        let from_catalog=catalog.and_then(|m|{
                            if ground{return m.main();}
                            let (turret,barrel)=if crate::rules::voxel_frame_catalog::object_indexed_turret_count(kind)>0 {
                                m.indexed_parts(usize::try_from(gun).ok()?)
                            }else{(m.auxiliary(),m.barrel())};
                            if part==VxlLayer::Turret{turret}else{barrel}
                        });
                        let owned=units.and_then(|u|u.perspective_part(type_id,gun,part));
                        let source=from_catalog.or(owned.as_ref())?;
                        voxels::surface(source.vxl(),source.hva(),false,ground)
                    });
                    let Some(mesh)=mesh else{continue;};
                    if ground{native_body_available=true;}
                    let count=mesh.vertices.len();
                    if count>frame_available(geometry_budget,vertices.len()+shadows.len()+sprite_count+glb_count,model_vertices)
                        ||voxel_count.saturating_add(count)>model_limit{continue;}
                    voxel_count+=count;
                    let pos=if ground{model_center}else{gun_center};
                    let pitch=if part==VxlLayer::Barrel{
                        let step=crate::render::vxl_raster::voxel_facing_step_u16(actor.pose.barrel) as i8-8;
                        f32::from(step)*std::f32::consts::PI/16.
                    } else {0.};
                    native_radius=native_radius.max(mesh.radius+(0..3).map(|i|(pos[i]-model_center[i]).powi(2)).sum::<f32>().sqrt());
                    voxels::append_posed(&mut vertices,mesh,pos,part_yaw,pitch,self.unit_palette.as_ref(),remap);
                    if ground{rendered_body=true;gun_center[2]+=mesh.ground_shift;}
                }
                if rendered_body{
                    if camera.actor!=Some(actor.stable_id())&&ray.sphere_intersects(model_center,native_radius){ray.geometry(&vertices[actor_start..],Some(actor.stable_id()));}
                    continue;
                }
                if native_body_available{continue;}
            }
            let Some(sprites) = sprites else { continue; };
            let structure = actor.category() == EntityCategory::Structure;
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
                    if vertices.len() + shadows.len() + sprite_count + glb_count + model_vertices + 6 > geometry_budget { continue; }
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
                if vertices.len() + shadows.len() + sprite_count + glb_count + model_vertices + profile.max_vertices() + 6 > geometry_budget {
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
                if vertices.len() + shadows.len() + sprite_count + glb_count + model_vertices + 6 > geometry_budget { continue; }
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

        // Read only retained effects and the committed frame. Never evaluate
        // owner-relative anim coordinates through the detached EntityStore.
        let world=sim.simulation();
        let effect_visible=|p:[f32;3]|p[0]>=0.&&p[1]>=0.&&p[0]<65536.&&p[1]<65536.
            && (p[0]-eye[0]).hypot(p[1]-eye[1])<far
            && camera_uniform.sphere_visible(p,2.)
            && revealed(p[0].floor() as u16,p[1].floor() as u16);
        let mut remaining=EFFECT_RESERVE;
        if let Some(atlas)=sprites {
            let colors=state.match_presentation.effective_house_color_map();
            let local_scheme=colors.get(sim.interner().resolve(viewer)).copied().unwrap_or(NO_REMAP);
            for (_,bullet) in world.projectiles().iter() {
                if remaining<6 {break;}
                if world.display_layers().layer_of(bullet.id()).is_none()||bullet.awaiting_anim(){continue;}
                let Some(id)=bullet.payload().projectile_type() else{continue;};
                let Some(kind)=sim.interner().projectile_type(id,rules) else{continue;};
                if kind.inviso {continue;}
                // Conservative fog: a concealed or expired source is not
                // allowed to reveal its firing location.
                if !frame.object(bullet.source_id()).is_some_and(|o|!o.seen.translucent_fog_concealed
                    && revealed(o.position.rx(),o.position.ry())){continue;}
                let pos=bullet.position();let center=[pos.x,pos.y,pos.z].map(|p|p as f32/LEPTONS);
                if !effect_visible(center){continue;}
                let scheme=bullet.firer_house().and_then(|h|colors.get(sim.interner().resolve(h)).copied()).unwrap_or(local_scheme);
                let index=crate::sim::projectile::projectile_shp_frame(bullet,kind,sim.session().binary_frame(),rules.ares_form());
                if let Some(entry)=atlas.projectile_sprite(sim.interner().resolve(id),kind,index,scheme)
                    && let Some(page)=pages.get_mut(usize::from(entry.page))
                {effect_card(page,entry,center,eye,camera.yaw);remaining-=6;}
            }
            for (&id,anim) in world.anims() {
                if remaining<6{break;}
                if world.display_layers().layer_of(id).is_none()||anim.is_building_anim()
                    ||anim.runtime().delay_remaining!=0||anim.hidden_for(Some(viewer))
                    ||anim.draw_runtime().special_hidden||anim.completed()
                    ||sim.fog().is_object_fogged(viewer,id){continue;}
                if anim.owner_entity().is_some_and(|owner|!frame.object(owner).is_some_and(|o|
                    !o.seen.translucent_fog_concealed&&revealed(o.position.rx(),o.position.ry()))){continue;}
                let Some(pos)=frame.anim_coord(id) else{continue;};
                let center=[pos.x,pos.y,pos.z].map(|p|p as f32/LEPTONS);
                if !effect_visible(center){continue;}
                let name=sim.interner().resolve(anim.type_id());
                let config=rules.art().anim_runtime_config(name);
                if config.is_some_and(|c|c.psi_warning||c.tiled||c.is_veins){continue;}
                let Ok(index)=u16::try_from(anim.runtime().current_frame.wrapping_add(config.map_or(0,|c|c.start))) else{continue;};
                let palette=crate::render::sprite_atlas::anim_palette_key(anim,config,sim.interner(),colors,Some(rules),local_scheme);
                let (context,scheme)=palette.unwrap_or((ShpPaletteContext::GlobalAnim,crate::rules::house_colors::HouseColorIndex(0)));
                let key=ShpSpriteKey{palette_context:context,type_id:name.to_ascii_uppercase().into(),facing:0,frame:index,house_color:scheme};
                if let Some(entry)=atlas.get(&key)&&let Some(page)=pages.get_mut(usize::from(entry.page)){
                    effect_card(page,entry,center,eye,camera.yaw);remaining-=6;
                }
            }
        }
        for laser in state.match_presentation.effects().lasers().draws() {
            if remaining<6{break;}
            if laser.duration<=0||laser.age>=laser.duration{continue;}
            let from=[laser.from.x,laser.from.y,laser.from.z].map(|p|p as f32/LEPTONS);
            let to=[laser.to.x,laser.to.y,laser.to.z].map(|p|p as f32/LEPTONS);
            if !effect_visible(from)||!effect_visible(to){continue;}
            // Do not expose a beam across cells outside revealed space.
            let cells=crate::app::input::first_person::ray_cells([from[0],from[1]],[to[0],to[1]]);
            if cells.is_empty()||!cells.into_iter().all(|(x,y)|revealed(x,y)){continue;}
            let rgb=laser.color.inner().map(|c|f32::from(c)/255.);
            beam_quad(&mut vertices,from,to,eye,(laser.width.max(1) as f32/85.).clamp(0.012,0.12),rgb);
            remaining-=6;
        }
        let voxel_end = vertices.len() as u32;
        vertices.extend(shadows);
        let shadow_end = vertices.len() as u32;
        let scenery_start=vertices.len() as u32;
        vertices.extend(scenery_vertices);
        let scenery_end=vertices.len() as u32;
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
        camera.aim_ready=true;
        // Only the home runtime owns live entities. The published copy is
        // intentionally detached; query a matching kept answer while lent.
        let decision = camera.preview_aim(state.sim_runtime);
        let hud_start=vertices.len() as u32;
        if let Some(actor_id)=camera.actor{
            let actor_health=|id|{
                let actor=frame.object(id)?;
                let kind=sim.interner().object_type(actor.type_ref(),rules)?;
                health_percent(actor.health.current(),kind.strength)
            };
            let mut hud=Hud{out:&mut vertices,uniform:&camera_uniform,size};
            let scale=(size.1 as f32/360.).clamp(2.,4.);
            if let Some(percent)=actor_health(actor_id){
                let text=format!("HP {percent}%");
                hud.text(&text,14.,(size.1 as f32-5.*scale-14.).max(2.),scale);
            }
            if let Some(target)=camera.pick.and_then(|p|p.target)
                && let Some(rect)=ray.bounds.and_then(|b|b.screen_rect(&camera_uniform,size))
            {
                if decision==AimDecision::Attack(crate::sim::combat::TargetKind::Entity(target)){
                    hud.dashed(rect);
                }
                if let Some(percent)=actor_health(target){
                    let text=format!("{percent}%");
                    let width=text.len() as f32*4.*scale;
                    let x=((rect[0]+rect[2]-width)*0.5).clamp(3.,(size.0 as f32-width-3.).max(3.));
                    let y=if rect[1]>5.*scale+8.{rect[1]-5.*scale-6.}else{(rect[3]+6.).min((size.1 as f32-5.*scale-3.).max(3.))};
                    hud.text(&text,x,y,scale);
                }
            }
            crosshair(&mut vertices,*camera,eye,&camera_uniform,decision);
        }
        let hud_end=vertices.len() as u32;
        if lod_debug {self.gpu_models.report(model_draws.len(),model_vertices,vertices.len(),voxel_count,far,self.pack.loads(),max_vertices);}
        let sky_start=hud_end;
        let z=far*0.99;
        let point=|x:f32,y:f32|std::array::from_fn(|i|eye[i]+camera_uniform.forward[i]*z+
            camera_uniform.right[i]*x*z/camera_uniform.projection[0]+camera_uniform.up[i]*y*z/camera_uniform.projection[1]);
        quad(&mut vertices,[point(-1.01,-1.01),point(1.01,-1.01),point(1.01,1.01),point(-1.01,1.01)],
            [[-0.005,-0.005],[1.005,-0.005],[1.005,1.005],[-0.005,1.005]],[1.;3],5,0);
        let sky_end=vertices.len() as u32;
        debug_assert!(vertices.len()+model_vertices<=max_vertices,"perspective frame geometry exceeded its shared limit");
        model_draws.sort_by(|a,b|a.0.cmp(&b.0));
        let instances:Vec<_>=model_draws.iter().map(|(_,v)|*v).collect();
        let instance_buffer=(!instances.is_empty()).then(||device.create_buffer_init(&wgpu::util::BufferInitDescriptor{
            label:Some("Perspective VXL instances"),contents:bytemuck::cast_slice(&instances),usage:wgpu::BufferUsages::VERTEX,
        }));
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
            pass.set_pipeline(&self.shadow_pipeline);
            pass.draw(sky_start..sky_end,0..1);
            pass.set_pipeline(&self.pipeline);
            if terrain_end != 0 { pass.draw(0..terrain_end, 0..1); }
            // Contact shadows blend with terrain color, but never write
            // depth or cover foreground units drawn after them.
            if shadow_end > voxel_end {
                pass.set_pipeline(&self.shadow_pipeline);
                pass.draw(voxel_end..shadow_end, 0..1);
                pass.set_pipeline(&self.pipeline);
            }
            if voxel_end > terrain_end { pass.draw(terrain_end..voxel_end, 0..1); }
            if let Some(instances)=&instance_buffer{
                pass.set_pipeline(&self.model_pipeline);
                self.gpu_models.draw(&mut pass,&model_draws,instances);
                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0,buffer.slice(..));
            }
            for (key,range) in glb_ranges {
                if let Some(texture)=self.pack.texture(&key){
                    pass.set_bind_group(1,&texture.bind_group,&[]);
                    pass.draw(range,0..1);
                }
            }
            if scenery_end>scenery_start
                && let Some(overlay)=state.match_presentation.atlases().overlay_atlas(){
                pass.set_bind_group(1,&overlay.texture.bind_group,&[]);
                pass.draw(scenery_start..scenery_end,0..1);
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
) -> bool {
    let Some(mut camera) = match_state.input.first_person else { return false; };
    if *screen!=GameScreen::InGame || !crate::app::input::first_person::local_mode(match_state.session_mode())
        || match_state.live_network.is_some() || match_state.as_view().menu_open()
        || match_state.as_view().has_scenario_exit() || match_state.is_input_locked()
        || match_state.paused() || match_state.as_view().is_watching()
        || match_state.match_diagnostics.is_replay_playback()
    {
        return false;
    }
    let size = renderer.composition_size(screen);
    if size.0 == 0 || size.1 == 0 { return false; }
    if camera.actor.is_some()&&camera.third_person{
        camera.set_aim(match_state.input.cursor_position(),renderer.render_size(screen));
    }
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
    rendered
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;
    use crate::render::tile_atlas::TileUV;

    #[test]
    fn cached_voxel_pick_uses_same_yaw_and_bounds(){
        let verts=[[1.,-1.,0.],[1.,1.,0.],[1.,0.,2.]].map(|pos|voxels::LocalVertex{pos,index:0,shade:1.,uv:[0.;2]});
        let m=voxels::Mesh{vertices:verts.to_vec(),palette:None,ground_shift:0.,radius:3.,
            bounds:[[1.,-1.,0.],[1.,1.,2.]],voxel_step:1.};
        let mut ray=PickRay{eye:[3.,0.,1.],dir:[0.,1.,0.],depth:FAR,pick:None,bounds:None};
        ray.voxel_geometry(&m,[3.,4.,0.],std::f32::consts::FRAC_PI_2,Some(9));
        let picked=ray.pick.unwrap();
        assert_eq!(picked.target,Some(9));
        assert!((picked.point[1]-5.).abs()<1e-4);
        assert!(ray.bounds.is_some());
    }

    #[test]
    fn v6_cached_instances_count_against_same_frame_limit(){
        assert_eq!(frame_available(600_000,200_000,300_000),100_000);
        assert_eq!(frame_available(600_000,200_000,500_000),0);
        assert_eq!(model_share(90_000,30,false),2_903);
        assert_eq!(model_share(90_000,30,true),90_000);
        assert_eq!(draw_distance(None),24.);
        assert_eq!(draw_distance(Some("NaN")),24.);
        assert_eq!(draw_distance(Some("64")),FAR);
        assert_eq!(vertex_budget(Some("1")),200_000);
        assert_eq!(vertex_budget(Some("9000000")),600_000);
        // Crowded city: same tier selection and total ceiling whether meshes
        // are cached on GPU or appended to a CPU batch, including terrain.
        for cached_path in [false,true]{
            let (mut transient,mut cached,mut model_count)=(100_000usize,0usize,0usize);
            let limit=MAX_VERTICES-EFFECT_RESERVE-HUD_RESERVE-6;
            for remaining in (0..200).rev(){
                let available=frame_available(limit,transient,cached).min(MAX_MODEL_VERTICES.saturating_sub(model_count));
                let counts=[Some(96_000),Some(32_000),Some(10_000),Some(2_400)];
                if let Some(tier)=voxels::budget_tier(counts,2,model_share(available,remaining,false),available){
                    let n=counts[tier].unwrap();
                    if cached_path{cached+=n;}else{transient+=n;}
                    model_count+=n;
                }
                assert!(transient+cached<=limit);
                assert!(model_count<=MAX_MODEL_VERTICES);
            }
        }
    }

    #[test]
    fn budget_never_substitutes_a_coarser_voxel_mesh(){
        assert!(full_model_fits(60_000,100_000));
        assert!(!full_model_fits(60_000,30_000));
        assert!(full_model_fits(60_000,60_000));
        assert!(!full_model_fits(0,60_000));
    }

    #[test]
    fn full_model_frustum_culling_keeps_intersecting_geometry(){
        let mut camera=FirstPersonCamera::default();camera.yaw=0.;
        let view=CameraUniform::new(camera,[0.;3],1.);
        assert!(view.sphere_visible([4.,0.,0.],0.5));
        assert!(!view.sphere_visible([-4.,0.,0.],0.5));
        assert!(view.sphere_visible([-1.,0.,0.],2.));
        assert!(!view.sphere_visible([4.,50.,0.],1.));
        assert!(view.sphere_visible([4.,4.,0.],4.));
    }
    #[test]
    fn health_percentage_and_projected_target_bracket(){
        assert_eq!(health_percent(73,100),Some(73));
        assert_eq!(health_percent(200,100),Some(100));
        assert_eq!(health_percent(-5,100),Some(0));
        assert_eq!(health_percent(5,0),None);
        let mut camera=FirstPersonCamera::default();
        camera.yaw=0.;camera.pitch=0.;
        let uniform=CameraUniform::new(camera,[0.;3],16./9.);
        let b=WorldBounds{min:[4.,-1.,-1.],max:[5.,1.,1.]};
        let [l,t,r,b]=b.screen_rect(&uniform,(1600,900)).unwrap();
        assert!(l<800.&&r>800.&&t<450.&&b>450.);
        assert!((l+r-1600.).abs()<0.01);
        assert!((t+b-900.).abs()<0.01);
    }

    #[test]
    fn reticle_red_only_for_an_admitted_attack() {
        use crate::sim::combat::TargetKind;
        assert_eq!(aim_color(AimDecision::Attack(TargetKind::Entity(7))),[1.,0.12,0.12]);
        assert_eq!(aim_color(AimDecision::OutOfRange),[0.15,1.,0.25]);
        assert_eq!(aim_color(AimDecision::Forbidden),[0.15,1.,0.25]);
    }
    #[test]
    fn picking_prefers_nearest_drawn_triangle_and_rejects_backwards_ray() {
        let triangle = |x| [[x, -1., -1.], [x, 1., -1.], [x, 0., 1.]];
        let mut ray = PickRay { eye: [0.; 3], dir: [1., 0., 0.], depth: FAR, pick: None, bounds:None };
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
