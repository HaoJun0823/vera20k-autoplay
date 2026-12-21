// SPDX-License-Identifier: GPL-3.0-only
//! Immutable model geometry, uploaded once per asset/tier/remap. Per-frame
//! instance data is only a translation and rotation; no simulation state.
use super::{Vertex, voxels};
use crate::assets::pal_file::{Color,Palette};
use std::collections::HashMap;
use wgpu::util::DeviceExt;

const MAX_CACHE_BYTES:u64=96*1024*1024;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Instance{
    origin:[f32;3],
    rotation:[f32;2],
}
impl Instance{
    pub fn new(origin:[f32;3],yaw:f32)->Self{
        let (sin,cos)=yaw.sin_cos();
        Self{origin,rotation:[sin,cos]}
    }
}
#[derive(Clone,Debug,Eq,PartialEq,Hash,Ord,PartialOrd)]
pub(super) struct Key {pub model:String,pub tier:usize,pub house:u8}

struct Resident {buffer:wgpu::Buffer,count:u32,last:u64}
#[derive(Default)]
pub(super) struct Cache{
    meshes:HashMap<Key,Resident>,
    bytes:u64,
    frame:u64,
    uploads:u32,
}
impl Cache{
    pub fn begin_frame(&mut self){self.frame=self.frame.saturating_add(1);self.uploads=0;}
    pub fn queue(&mut self,device:&wgpu::Device,draws:&mut Vec<(Key,Instance)>,key:Key,
        mesh:&voxels::Mesh,instance:Instance,palette:Option<&Palette>,remap:Option<&[Color;16]>)->bool{
        if !self.meshes.contains_key(&key){
            let bytes=mesh.vertices.len() as u64*std::mem::size_of::<Vertex>() as u64;
            if bytes==0||bytes>device.limits().max_buffer_size||bytes>MAX_CACHE_BYTES{return false;}
            while self.bytes+bytes>MAX_CACHE_BYTES {
                let Some(victim)=self.meshes.iter().filter(|(_,v)|v.last<self.frame)
                    .min_by_key(|(_,v)|v.last).map(|(k,_)|k.clone()) else{return false;};
                if let Some(v)=self.meshes.remove(&victim){
                    self.bytes-=u64::from(v.count)*std::mem::size_of::<Vertex>() as u64;
                }
            }
            let mut vertices=Vec::with_capacity(mesh.vertices.len());
            voxels::append_world(&mut vertices,mesh,[0.;3],0.,palette,remap);
            let buffer=device.create_buffer_init(&wgpu::util::BufferInitDescriptor{
                label:Some("Perspective cached VXL"),contents:bytemuck::cast_slice(&vertices),
                usage:wgpu::BufferUsages::VERTEX,
            });
            self.bytes+=bytes;self.uploads+=1;
            self.meshes.insert(key.clone(),Resident{buffer,count:vertices.len() as u32,last:self.frame});
        }
        self.meshes.get_mut(&key).unwrap().last=self.frame;
        draws.push((key,instance));true
    }
    pub fn report(&self,instances:usize,cached_vertices:usize,transient_vertices:usize,model_vertices:usize,far:f32,loads:usize,budget:usize){
        if self.frame%120==0{
            log::info!("Perspective performance: instances={instances} cached_vertices={cached_vertices} transient_vertices={transient_vertices} total_vertices={} model_vertices={model_vertices} far={far} budget={budget} loaded_assets={loads} resident_meshes={} resident_mib={} uploads_this_frame={}",cached_vertices+transient_vertices,self.meshes.len(),self.bytes/(1024*1024),self.uploads);
        }
    }
    pub fn draw(&self,pass:&mut wgpu::RenderPass<'_>,draws:&[(Key,Instance)],instances:&wgpu::Buffer){
        pass.set_vertex_buffer(1,instances.slice(..));
        let mut start=0;
        while start<draws.len(){
            let key=&draws[start].0;
            let end=start+draws[start..].iter().take_while(|(k,_)|k==key).count();
            if let Some(m)=self.meshes.get(key){
                pass.set_vertex_buffer(0,m.buffer.slice(..));
                pass.draw(0..m.count,start as u32..end as u32);
            }
            start=end;
        }
    }
}
