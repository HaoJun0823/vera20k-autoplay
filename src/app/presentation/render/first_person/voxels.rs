// SPDX-License-Identifier: GPL-3.0-only
//! Static mesh extraction, in preview cell coordinates (X,Y horizontal,Z up).
//! Keep the exact source voxel grid. Only merge coplanar faces with the same
//! palette index; never downsample the artwork to meet a frame budget.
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

fn build(model: &VxlFile, hva: Option<&HvaFile>, custom: bool, vertex_cap:usize) -> Option<Vec<LocalVertex>> {
    let mut out = Vec::new();
    let root_scale = model.limbs.first()?.scale;
    for (limb_index, limb) in model.limbs.iter().enumerate() {
        let original = [limb.size_x, limb.size_y, limb.size_z].map(usize::from);
        if original.contains(&0) || !limb.bounds.iter().all(|v| v.is_finite() && v.abs() < 8192.0) { return None; }
        let dims = original;
        let mut solid = vec![EMPTY; dims[0] * dims[1] * dims[2]];
        for v in &limb.voxels {
            let p = [v.x,v.y,v.z].map(usize::from);
            if (0..3).any(|i| p[i] >= original[i]) { return None; }
            solid[index(p, dims)] = u16::from(v.color_index);
        }
        let steps: [f32; 3] = std::array::from_fn(|i| (limb.bounds[i+3]-limb.bounds[i]) / dims[i] as f32);
        if steps.iter().any(|v| *v <= 0.0 || !v.is_finite()) { return None; }
        let bone = hva.and_then(|h| h.get_transform(0, limb_index as u32)).map(|m| (m,root_scale))
            .or_else(|| custom.then_some((&limb.transform, limb.scale)));
        let transform = |p: [f32;3]| -> [f32;3] {
            let p: [f32;3] = std::array::from_fn(|i| limb.bounds[i] + p[i] * steps[i]);
            let p = if let Some((m,scale)) = bone {
                std::array::from_fn(|i| m[4*i]*p[0] + m[4*i+1]*p[1] + m[4*i+2]*p[2] + m[4*i+3]*scale)
            } else { p };
            [p[0]*MODEL_SCALE,-p[1]*MODEL_SCALE,p[2]*MODEL_SCALE]
        };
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
    Some(out)
}

pub(super) fn surface(model: &VxlFile, hva: Option<&HvaFile>, custom: bool, ground: bool) -> Option<Mesh> {
    let mut vertices=build(model,hva,custom,MAX_LOCAL_VERTICES)?;
    let ground_shift=if ground {-vertices.iter().map(|v|v.pos[2]).fold(f32::INFINITY,f32::min)}else{0.};
    for v in &mut vertices{v.pos[2]+=ground_shift;}
    let radius=vertices.iter().map(|v|v.pos.iter().map(|x|x*x).sum::<f32>())
        .fold(0.,f32::max).sqrt();
    Some(Mesh { vertices, palette:None, ground_shift,radius })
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
            palette:None,ground_shift:0.,radius:1.};
        let mut out=vec![];
        append_posed(&mut out,&mesh,[3.,4.,0.5],0.,std::f32::consts::FRAC_PI_2,None,None);
        assert!((out[0].position[0]-3.).abs()<1e-5);
        assert!((out[0].position[2]-1.5).abs()<1e-5);
    }
    #[test] fn native_yaw_cardinal() {
        assert!((yaw(0).sin()+1.0).abs()<1e-6);
        assert!(yaw(16384).abs()<1e-6);
    }
}
