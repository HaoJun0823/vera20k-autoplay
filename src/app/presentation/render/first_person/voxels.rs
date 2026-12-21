// SPDX-License-Identifier: GPL-3.0-only
//! Static mesh extraction, in preview cell coordinates (X,Y horizontal,Z up).
//! Full-detail native meshes and screen-space LOD for optional static models.
use super::Vertex;
use crate::assets::{hva_file::HvaFile, pal_file::{Color, Palette}, vxl_file::VxlFile};

pub(super) const MAX_LOCAL_VERTICES: usize = 2_000_000;
const MODEL_SCALE: f32 = 1.0 / (30.0 * std::f32::consts::SQRT_2);
const EMPTY: u16 = 256;

#[derive(Clone, Copy)]
pub(super) struct LocalVertex {
    pub pos: [f32; 3],
    pub index: u8,
    pub shade: f32,
    pub uv: [f32; 2],
}

pub(super) struct Mesh {
    pub vertices: Vec<LocalVertex>,
    pub palette: Option<Box<[[u8; 3]; 256]>>,
    pub ground_shift: f32,
    pub radius:f32,
    pub bounds: [[f32;3];2],
    pub voxel_step: f32,
}

fn index(p: [usize; 3], dims: [usize; 3]) -> usize {
    (p[2] * dims[1] + p[1]) * dims[0] + p[0]
}

// Return each maximal same-color rectangle exactly once. No internal faces.
fn rectangles(mask: &mut [u16], width: usize, height: usize, mut emit: impl FnMut(usize, usize, usize, usize, u8) -> bool) -> bool {
    for y in 0..height {
        let mut x = 0;
        while x < width {
            let color = mask[y * width + x];
            if color == EMPTY { x += 1; continue; }
            let w = (x..width).take_while(|&i| mask[y * width + i] == color).count();
            let h = (y..height).take_while(|&j| (x..x+w).all(|i| mask[j*width+i] == color)).count();
            if !emit(x, y, w, h, color as u8) { return false; }
            for j in y..y+h { mask[j*width+x..j*width+x+w].fill(EMPTY); }
            x += w;
        }
    }
    true
}

fn build(model: &VxlFile, hva: Option<&HvaFile>, custom: bool, vertex_cap:usize, stride:usize) -> Option<(Vec<LocalVertex>,f32)> {
    let mut out = Vec::new();
    let mut voxel_step=0.0f32;
    let root_scale = model.limbs.first()?.scale;
    for (limb_index, limb) in model.limbs.iter().enumerate() {
        let original = [limb.size_x, limb.size_y, limb.size_z].map(usize::from);
        if original.contains(&0) || !limb.bounds.iter().all(|v| v.is_finite() && v.abs() < 8192.0) { return None; }
        let dims = original.map(|v|v.div_ceil(stride));
        let mut solid = vec![EMPTY; dims[0] * dims[1] * dims[2]];
        for v in &limb.voxels {
            let p = [v.x,v.y,v.z].map(usize::from);
            if (0..3).any(|i| p[i] >= original[i]) { return None; }
            // Stable representative: first source voxel in file order. Never average
            // palette indices or lose occupancy by sampling only one coordinate.
            let at=index(p.map(|v|v/stride),dims);
            if solid[at]==EMPTY {solid[at]=u16::from(v.color_index);}
        }
        let steps: [f32; 3] = std::array::from_fn(|i| (limb.bounds[i+3]-limb.bounds[i]) / original[i] as f32);
        if steps.iter().any(|v| *v <= 0.0 || !v.is_finite()) { return None; }
        let bone = hva.and_then(|h| h.get_transform(0, limb_index as u32)).map(|m| (m,root_scale))
            .or_else(|| custom.then_some((&limb.transform, limb.scale)));
        let transform = |p: [f32;3]| -> [f32;3] {
            let p: [f32;3] = std::array::from_fn(|i| limb.bounds[i] + (p[i]*stride as f32).min(original[i] as f32) * steps[i]);
            let p = if let Some((m,scale)) = bone {
                std::array::from_fn(|i| m[4*i]*p[0] + m[4*i+1]*p[1] + m[4*i+2]*p[2] + m[4*i+3]*scale)
            } else { p };
            [p[0]*MODEL_SCALE,-p[1]*MODEL_SCALE,p[2]*MODEL_SCALE]
        };
        let origin=transform([0.;3]);
        // Bound the largest transformed coarse cell edge (in world cells).
        for axis in 0..3 {
            let mut unit=[0.;3];unit[axis]=1.;
            let edge=transform(unit);
            voxel_step=voxel_step.max((0..3).map(|i|(edge[i]-origin[i]).powi(2)).sum::<f32>().sqrt());
        }
        for axis in 0..3 {
            let a=(axis+1)%3; let b=(axis+2)%3;
            let mut mask=vec![EMPTY; dims[a]*dims[b]];
            for sign in [-1isize,1] {
                for slice in 0..dims[axis] {
                    for j in 0..dims[b] { for i in 0..dims[a] {
                        let mut p=[0;3]; p[axis]=slice;p[a]=i;p[b]=j;
                        let color=solid[index(p,dims)];
                        let next=slice as isize+sign;
                        let visible=color != EMPTY && (next<0 || next>=dims[axis] as isize || {
                            p[axis]=next as usize;solid[index(p,dims)]==EMPTY
                        });
                        mask[j*dims[a]+i]=if visible {color} else {EMPTY};
                    }}
                    let shade=if axis==2 && sign>0 {1.0} else if axis==2 {0.53} else if axis==0 {0.75} else {0.88};
                    if !rectangles(&mut mask,dims[a],dims[b],|i,j,w,h,color| {
                        if out.len()+6>vertex_cap {return false;}
                        let mut p=[0.0;3];p[axis]=slice as f32+if sign>0 {1.0}else{0.0};
                        p[a]=i as f32;p[b]=j as f32;
                        let mut q=[p;4];q[1][a]+=w as f32;q[2][a]+=w as f32;q[2][b]+=h as f32;q[3][b]+=h as f32;
                        for k in [0,1,2,0,2,3] {
                            out.push(LocalVertex {pos:transform(q[k]),index:color,shade,uv:[0.;2]});
                        }
                        true
                    }) { return None; }
                }
            }
        }
    }
    if out.is_empty() || out.iter().any(|v| !v.pos.iter().all(|x| x.is_finite() && x.abs()<512.0)) { return None; }
    Some((out,voxel_step))
}

pub(super) fn surface(model: &VxlFile, hva: Option<&HvaFile>, custom: bool, ground: bool) -> Option<Mesh> {
    surface_stride(model,hva,custom,ground,1)
}
fn surface_stride(model: &VxlFile, hva: Option<&HvaFile>, custom: bool, ground: bool, stride:usize) -> Option<Mesh> {
    let (mut vertices,voxel_step)=build(model,hva,custom,MAX_LOCAL_VERTICES,stride)?;
    let ground_shift=if ground {-vertices.iter().map(|v|v.pos[2]).fold(f32::INFINITY,f32::min)}else{0.};
    for v in &mut vertices{v.pos[2]+=ground_shift;}
    let radius=vertices.iter().map(|v|v.pos.iter().map(|x|x*x).sum::<f32>())
        .fold(0.,f32::max).sqrt();
    let mut bounds=[[f32::INFINITY;3],[f32::NEG_INFINITY;3]];
    for v in &vertices {for i in 0..3{bounds[0][i]=bounds[0][i].min(v.pos[i]);bounds[1][i]=bounds[1][i].max(v.pos[i]);}}
    Some(Mesh { vertices, palette:None, ground_shift,radius,bounds,voxel_step })
}

/// A pack model retains the finest surviving mesh and bounded coarse tiers.
/// Tier choice depends only on projected voxel size, not remaining frame budget.
pub(super) struct LodSet { tiers:[Option<Mesh>;4], pub radius:f32 }
impl LodSet {
    pub fn new(model:&VxlFile,hva:Option<&HvaFile>,palette:Option<Box<[[u8;3];256]>>)->Option<Self>{
        let tiers:[Option<Mesh>;4]=std::array::from_fn(|i|{
            let mut mesh=surface_stride(model,hva,true,true,1<<i)?;
            mesh.palette=palette.clone();
            Some(mesh)
        });
        let radius=tiers.iter().flatten().map(|m|m.radius).fold(0.,f32::max);
        (radius>0.).then_some(Self{tiers,radius})
    }
    pub fn len(&self)->usize{self.tiers.iter().flatten().map(|m|m.vertices.len()).sum()}
    pub fn select(&self,view:&super::CameraUniform,center:[f32;3],yaw:f32,height:u32,previous:Option<usize>,force_full:bool)->(usize,&Mesh){
        let (first,fine)=self.tiers.iter().enumerate().find_map(|(i,m)|m.as_ref().map(|m|(i,m))).expect("nonempty VXL LOD set");
        let (sin,cos)=yaw.sin_cos();
        let dx=view.eye[0]-center[0];let dy=view.eye[1]-center[1];
        let eye=[dx*cos+dy*sin,-dx*sin+dy*cos,view.eye[2]-center[2]];
        let gap=(0..3).map(|i|(fine.bounds[0][i]-eye[i]).max(eye[i]-fine.bounds[1][i]).max(0.).powi(2)).sum::<f32>().sqrt();
        // Protect nearby silhouettes, even when the model center is far away.
        if force_full||gap<3.0{return (first,fine);}
        let fx=view.forward[0]*cos+view.forward[1]*sin;
        let fy=-view.forward[0]*sin+view.forward[1]*cos;
        let depth=(0..3).map(|i|{
            let f=[fx,fy,view.forward[2]][i];
            (fine.bounds[if f<0. {1}else{0}][i]-eye[i])*f
        }).sum::<f32>();
        let pixels=height as f32*0.5*view.projection[1]/depth.max(super::NEAR);
        let steps=self.tiers.each_ref().map(|m|m.as_ref().map(|m|m.voxel_step*pixels));
        let tier=select_tier(steps,previous).unwrap_or(first);
        (tier,self.tiers[tier].as_ref().unwrap())
    }
}
fn select_tier(steps:[Option<f32>;4],previous:Option<usize>)->Option<usize>{
    let first=steps.iter().position(Option::is_some)?;
    // Coarsen below 1.45 px, refine above 2.15 px. Stable across camera jitter.
    (first..4).rev().find(|&i|steps[i].is_some_and(|px|px<=if previous.is_some_and(|p|i<=p){2.15}else{1.45})).or(Some(first))
}

/// VXL model +X faces east; native facing 0 points north.
pub(super) fn yaw(facing: u16) -> f32 {
    f32::from(facing)*std::f32::consts::TAU/65536.0-std::f32::consts::FRAC_PI_2
}

pub(super) fn append_world(out:&mut Vec<Vertex>, model:&Mesh, center:[f32;3], yaw:f32, palette:Option<&Palette>, remap:Option<&[Color;16]>) {
    append_posed(out,model,center,yaw,0.,palette,remap);
}
pub(super) fn append_posed(out:&mut Vec<Vertex>,model:&Mesh,center:[f32;3],yaw:f32,pitch:f32,palette:Option<&Palette>,remap:Option<&[Color;16]>) {
    let (sin,cos)=yaw.sin_cos();
    let (sp,cp)=pitch.sin_cos();
    out.extend(model.vertices.iter().map(|v| {
        let [x,y,z]=v.pos;
        let (x,z)=(x*cp-z*sp,x*sp+z*cp);
        let rgb=if (16..32).contains(&v.index) && remap.is_some() {
            let c=remap.unwrap()[usize::from(v.index-16)]; [c.r,c.g,c.b]
        } else if let Some(p)=model.palette.as_ref() {p[usize::from(v.index)]}
        else if let Some(p)=palette {let c=p.color(v.index);[c.r,c.g,c.b]}
        else {[125,138,110]};
        Vertex {position:[center[0]+x*cos-y*sin,center[1]+x*sin+y*cos,center[2]+z],
            uv:v.uv,color:rgb.map(|c| f32::from(c)/255.0*v.shade),mode:0,palette:0}
    }));
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;
    #[test] fn large_source_grid_keeps_adjacent_distinct_colors() {
        use crate::assets::vxl_file::{VxlLimb,VxlVoxel};
        let source=VxlFile{limb_count:1,body_size:0,palette:vec![[0;3];256],
            limbs:vec![VxlLimb{name:"body".into(),scale:1.,bounds:[0.,0.,0.,200.,1.,1.],
                transform:[1.,0.,0.,0.,0.,1.,0.,0.,0.,0.,1.,0.],
                size_x:200,size_y:1,size_z:1,normals_mode:4,native_spans:None,
                voxels:vec![VxlVoxel{x:100,y:0,z:0,color_index:20,normal_index:0},
                    VxlVoxel{x:101,y:0,z:0,color_index:21,normal_index:0}]}]};
        let mesh=surface(&source,None,false,true).unwrap();
        assert!(mesh.vertices.iter().any(|v|v.index==20));
        assert!(mesh.vertices.iter().any(|v|v.index==21));
        assert_eq!(mesh.vertices.len(),60); // two touching voxels, 10 exposed faces
        let coarse=surface_stride(&source,None,false,true,2).unwrap();
        assert_eq!(coarse.vertices.len(),36);
        assert!((coarse.bounds[0][0]-mesh.bounds[0][0]).abs()<1e-5);
        assert!((coarse.bounds[1][0]-mesh.bounds[1][0]).abs()<1e-5);
        assert_eq!(coarse.bounds[0][2],0.);
        let lods=LodSet::new(&source,None,None).unwrap();
        let camera=super::super::FirstPersonCamera::default();
        let view=super::super::CameraUniform::new(camera,[0.;3],1.);
        assert_eq!(lods.select(&view,[4.,0.,0.],0.,1080,None,true).0,0);
    }
    #[test] fn rectangles_merge_only_equal_colors() {
        let mut m=vec![1,1,2,1,1,2,EMPTY,3,3];
        let mut r=Vec::new();
        assert!(rectangles(&mut m,3,3,|x,y,w,h,c| {r.push((x,y,w,h,c));true}));
        assert_eq!(r,vec![(0,0,2,2,1),(2,0,1,2,2),(1,2,2,1,3)]);
        assert!(m.iter().all(|&v| v==EMPTY));
    }
    #[test] fn gun_uses_grounded_body_pivot_and_raises_barrel() {
        let mesh=Mesh{vertices:vec![LocalVertex{pos:[1.,0.,0.],index:0,shade:1.,uv:[0.;2]}],
            palette:None,ground_shift:0.,radius:1.,bounds:[[1.,0.,0.];2],voxel_step:1.};
        let mut out=vec![];
        append_posed(&mut out,&mesh,[3.,4.,0.5],0.,std::f32::consts::FRAC_PI_2,None,None);
        assert!((out[0].position[0]-3.).abs()<1e-5);
        assert!((out[0].position[2]-1.5).abs()<1e-5);
    }
    #[test] fn lod_thresholds_keep_near_and_hysteresis(){
        assert_eq!(select_tier([Some(3.),Some(6.),Some(12.),Some(24.)],None),Some(0));
        assert_eq!(select_tier([Some(0.3),Some(0.6),Some(1.2),Some(2.4)],None),Some(2));
        assert_eq!(select_tier([Some(0.4),Some(0.8),Some(1.6),Some(3.2)],Some(2)),Some(2));
        assert_eq!(select_tier([Some(0.4),Some(0.8),Some(1.6),Some(3.2)],Some(1)),Some(1));
        assert_eq!(select_tier([None,Some(3.),None,Some(10.)],None),Some(1));
    }
    #[test] fn native_yaw_cardinal() {
        assert!((yaw(0).sin()+1.0).abs()<1e-6);
        assert!(yaw(16384).abs()<1e-6);
    }
}
