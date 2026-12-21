// SPDX-License-Identifier: GPL-3.0-only
//! Optional local model pack. Never affects the tactical asset manager.
use super::{Vertex, voxels};
use crate::app::renderer_state::RendererState;
use crate::assets::{hva_file::HvaFile, vxl_file::VxlFile};
use crate::render::batch::BatchTexture;
use serde_json::Value;
use std::{collections::HashMap, path::{Path, PathBuf}};

const MAX_BYTES: u64 = 32 * 1024 * 1024;
const MAX_MODELS: usize = 256;
const MAX_RESIDENT_VERTICES:usize=6_000_000;
const MAX_NEW_MODELS_PER_FRAME:usize=2;
const MAX_GLB_VERTICES: usize = 240_000;
const MAX_TEXTURE: u32 = 2048;

pub(super) enum Model {
    Vxl(voxels::LodSet),
    Glb { mesh: Vec<([f32;3],[f32;2])>, texture: BatchTexture, tint: [f32;3],radius:f32 },
}
impl Model {
    pub fn len(&self)->usize {match self {Self::Vxl(mesh)=>mesh.len(),Self::Glb{mesh,..}=>mesh.len()}}
    pub fn radius(&self)->f32{match self{Self::Vxl(m)=>m.radius,Self::Glb{radius,..}=>*radius}}
}
pub(super) struct Pack {
    root: Option<PathBuf>,
    cache: HashMap<String,Option<Model>>,
    last_used: HashMap<String,u64>,
    frame: u64,
    deferred: std::collections::HashSet<String>,
    new_loads:usize,
    upgrades:std::collections::HashSet<String>,
}
fn id_ok(id:&str)->bool {
    !id.is_empty() && id.len()<=64 && id.bytes().all(|c|c.is_ascii_alphanumeric()||matches!(c,b'_'|b'-'))
}
fn read_file(root:&Path,path:&Path)->Option<Vec<u8>> {
    let path=path.canonicalize().ok()?;
    if !path.starts_with(root) || !path.is_file() || path.metadata().ok()?.len()>MAX_BYTES {return None;}
    std::fs::read(path).ok().filter(|b|b.len() as u64<=MAX_BYTES)
}
/// VXL header (32), one palette prefix byte, then 256 RGB triples.
/// The supplied community VXL uses the original 6-bit palette encoding.
fn embedded_palette(bytes: &[u8]) -> Option<Box<[[u8; 3]; 256]>> {
    if u32_at(bytes, 16)? == 0 { return None; }
    let raw = bytes.get(33..801)?;
    let six_bit = raw.iter().all(|&v| v <= 63);
    let convert = |v: u8| if six_bit { v << 2 } else { v };
    let palette = std::array::from_fn(|i| [
        convert(raw[i * 3]), convert(raw[i * 3 + 1]), convert(raw[i * 3 + 2]),
    ]);
    palette.iter().any(|c| *c != palette[0]).then(|| Box::new(palette))
}

impl Pack {
    pub fn new()->Self {
        let root=std::env::var_os("VERA_FIRST_PERSON_ASSETS").and_then(|p|PathBuf::from(p).canonicalize().ok());
        Self{root,cache:HashMap::new(),last_used:HashMap::new(),frame:0,deferred:Default::default(),new_loads:0,upgrades:Default::default()}
    }
    pub fn begin_frame(&mut self) {
        self.frame=self.frame.saturating_add(1);
        self.deferred.clear();
        self.new_loads=0;self.upgrades.clear();
        // Old unused entries can be evicted; make_room also evicts only
        // entries not referenced by any draw in this frame.
        if self.cache.values().filter(|m|m.is_some()).count()>=MAX_MODELS {
            let frame=self.frame;
            let stale:Vec<_>=self.last_used.iter().filter(|(_,last)|frame.saturating_sub(**last)>90)
                .map(|(id,_)|id.clone()).collect();
            for id in stale {self.cache.remove(&id);self.last_used.remove(&id);}
        }
    }
    /// A temporarily deferred asset is not a missing/invalid asset. The
    /// caller must not replace it with a different-perspective SHP.
    pub fn is_deferred(&self,id:&str)->bool{self.deferred.contains(&id.to_ascii_uppercase())}
    fn make_room(&mut self,extra:usize)->bool {
        loop {
            let count=self.cache.values().filter(|v|v.is_some()).count();
            let vertices=self.cache.values().filter_map(|v|v.as_ref()).map(Model::len).sum::<usize>();
            if count<MAX_MODELS&&vertices.saturating_add(extra)<=MAX_RESIDENT_VERTICES{return true;}
            let victim=self.last_used.iter().filter(|(_,at)|**at<self.frame)
                .min_by(|(a,at),(b,bt)|at.cmp(bt).then_with(||a.cmp(b))).map(|(id,_)|id.clone());
            let Some(victim)=victim else{return false;};
            self.cache.remove(&victim);self.last_used.remove(&victim);
        }
    }
    pub fn get(&mut self,renderer:&RendererState,id:&str,requested:usize)->Option<(&str,&Model)> {
        if !id_ok(id){return None;}
        let id=id.to_ascii_uppercase();
        if self.deferred.contains(&id){return None;}
        let root=self.root.clone()?;
        let requested=requested.min(3);
        let existing=self.cache.contains_key(&id);
        let upgrade=matches!(self.cache.get(&id),Some(Some(Model::Vxl(lods))) if requested<lods.requested);
        if existing&&self.cache.get(&id).is_some_and(|m|m.is_some()){
            // Protect a currently used low tier while a detail upgrade waits.
            self.last_used.insert(id.clone(),self.frame);
        }
        if !existing||(upgrade&&self.upgrades.insert(id.clone())){
            let base=root.join("assets_3d").join(&id);
            let has_glb=!existing&&base.with_extension("glb").is_file();
            let has_vxl=base.with_extension("vxl").is_file();
            if !has_glb&&!has_vxl{
                if !existing&&self.cache.len()<4096{self.cache.insert(id.clone(),None);}
                return self.cache.get_key_value(&id).and_then(|(id,v)|Some((id.as_str(),v.as_ref()?)));
            }
            let reserve=if has_glb{MAX_GLB_VERTICES.max([303_000,63_000,18_000,3_000][requested])}
                else{[303_000,63_000,18_000,3_000][requested]};
            if self.new_loads>=MAX_NEW_MODELS_PER_FRAME||!self.make_room(reserve){
                // Never hide a previously admitted coarse model while an
                // upgrade is waiting for budget. Initial loads may defer.
                if !existing{self.deferred.insert(id.clone());}
            }else{
                self.new_loads+=1;
                let model=(if has_glb{read_file(&root,&base.with_extension("glb")).and_then(|b|glb(renderer,&b))}else{None})
                    .or_else(||read_file(&root,&base.with_extension("vxl")).and_then(|b|{
                        let vxl=VxlFile::from_bytes(&b).ok()?;
                        let hva=read_file(&root,&base.with_extension("hva")).and_then(|h|HvaFile::from_bytes(&h).ok());
                        let mesh=voxels::LodSet::new(&vxl,hva.as_ref(),embedded_palette(&b),requested)?;
                        Some(Model::Vxl(mesh))
                    }));
                if let Some(m)=model{
                    if self.make_room(m.len()){
                        log::debug!("Perspective external model {id}: {} vertices requested tier {requested}",m.len());
                        self.cache.insert(id.clone(),Some(m));
                    }else if !existing{self.deferred.insert(id.clone());}
                }else if !existing{
                    log::debug!("No supported perspective model for {id}; using retail art");
                    self.cache.insert(id.clone(),None);
                }
            }
        }
        if self.cache.get(&id).is_some_and(|m|m.is_some()){self.last_used.insert(id.clone(),self.frame);}
        self.cached(&id)
    }
    pub fn cached(&self,id:&str)->Option<(&str,&Model)>{
        self.cache.get_key_value(id).and_then(|(id,v)|Some((id.as_str(),v.as_ref()?)))
    }
    pub fn radius_hint(&self,id:&str)->Option<f32>{
        self.cache.get(&id.to_ascii_uppercase())?.as_ref().map(Model::radius)
    }
    pub fn loads(&self)->usize{self.new_loads}
    pub fn texture(&self,id:&str)->Option<&BatchTexture>{
        match self.cache.get(id)?.as_ref()? {Model::Glb{texture,..}=>Some(texture),_=>None}
    }
}

fn u32_at(bytes:&[u8],at:usize)->Option<u32>{Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))}
fn field(v:&Value,key:&str)->Option<usize>{usize::try_from(v.get(key)?.as_u64()?).ok()}
fn entry<'a>(doc:&'a Value,key:&str,i:usize)->Option<&'a Value>{doc.get(key)?.as_array()?.get(i)}
fn view<'a,'d>(doc:&'d Value,bin:&'a [u8],i:usize)->Option<(&'a [u8],&'d Value)> {
    let v=entry(doc,"bufferViews",i)?;
    if field(v,"buffer").unwrap_or(0)!=0 {return None;}
    let offset=field(v,"byteOffset").unwrap_or(0);
    Some((bin.get(offset..offset.checked_add(field(v,"byteLength")?)?)?,v))
}
fn accessor<'a>(doc:&Value,bin:&'a [u8],i:usize,element:usize,kind:&str,component:usize)->Option<(&'a [u8],usize,usize)>{
    let a=entry(doc,"accessors",i)?;
    if a.get("sparse").is_some()||a.get("type")?.as_str()?!=kind||field(a,"componentType")?!=component{return None;}
    let (data,v)=view(doc,bin,field(a,"bufferView")?)?;
    let count=field(a,"count")?;
    if count==0||count>MAX_GLB_VERTICES{return None;}
    let stride=field(v,"byteStride").unwrap_or(element);
    if stride<element{return None;}
    let offset=field(a,"byteOffset").unwrap_or(0);
    let end=offset.checked_add((count-1).checked_mul(stride)?)?.checked_add(element)?;
    Some((data.get(offset..end)?,stride,count))
}
fn floats<const N:usize>(bytes:&[u8],stride:usize,i:usize)->Option<[f32;N]>{
    let mut out=[0.;N];
    for (j,v) in out.iter_mut().enumerate(){*v=f32::from_bits(u32_at(bytes,i.checked_mul(stride)?.checked_add(j*4)?)?);}
    out.iter().all(|v|v.is_finite()).then_some(out)
}

/// Supported subset matches a static embedded, single-material GLB. Unknown
/// scene transforms, skins, material extensions, JPEG or external buffers
/// deliberately fail to VXL/SHP rather than produce incorrect geometry.
fn glb(renderer:&RendererState,bytes:&[u8])->Option<Model>{
    if bytes.get(..4)?!=b"glTF"||u32_at(bytes,4)?!=2||u32_at(bytes,8)? as usize!=bytes.len(){return None;}
    let n=u32_at(bytes,12)? as usize;let jend=20usize.checked_add(n)?;
    if bytes.get(16..20)?!=b"JSON"||bytes.get(jend+4..jend+8)?!=b"BIN\0"{return None;}
    let doc:Value=serde_json::from_slice(bytes.get(20..jend)?).ok()?;
    let start=jend.checked_add(8)?;
    let bin=bytes.get(start..start.checked_add(u32_at(bytes,jend)? as usize)?)?;
    if doc.get("extensionsRequired").and_then(Value::as_array).is_some_and(|a|!a.is_empty()){return None;}
    let nodes=doc.get("nodes")?.as_array()?;
    if nodes.len()!=1||["matrix","translation","rotation","scale","skin","children"].iter().any(|k|nodes[0].get(*k).is_some()){return None;}
    let prim=entry(&doc,"meshes",field(&nodes[0],"mesh")?)?.get("primitives")?.as_array()?;
    if prim.is_empty() || prim.len() > 128 { return None; }
    let material_id = field(&prim[0], "material")?;
    let mut mesh = Vec::new();
    for p in prim {
    if field(p,"material")? != material_id || field(p,"mode").unwrap_or(4)!=4{return None;}
    let a=p.get("attributes")?;
    let (positions,ps,pc)=accessor(&doc,bin,field(a,"POSITION")?,12,"VEC3",5126)?;
    let (uvs,us,uc)=accessor(&doc,bin,field(a,"TEXCOORD_0")?,8,"VEC2",5126)?;
    if uc!=pc{return None;}
    let ix=field(p,"indices")?;
    let component=field(entry(&doc,"accessors",ix)?,"componentType")?;
    let width=match component{5121=>1,5123=>2,5125=>4,_=>return None};
    let (indices,is,count)=accessor(&doc,bin,ix,width,"SCALAR",component)?;
    if count%3!=0 || mesh.len().checked_add(count)? > MAX_GLB_VERTICES {return None;}
    mesh.reserve(count);
    for i in 0..count {
        let data=indices.get(i*is..i*is+width)?;
        let index=match width{1=>usize::from(data[0]),2=>usize::from(u16::from_le_bytes(data.try_into().ok()?)),_=>u32::from_le_bytes(data.try_into().ok()?) as usize};
        if index>=pc{return None;}
        let [x,y,z]=floats::<3>(positions,ps,index)?;
        if [x,y,z].iter().any(|v|v.abs()>512.){return None;}
        // GLB is Y-up; the preview is Z-up. Reverse horizontal Z as
        // in the community VXL->world basis, preserving handedness.
        mesh.push(([x,-z,y],floats::<2>(uvs,us,index)?));
    }
    }
    let ground=mesh.iter().map(|v|v.0[2]).fold(f32::INFINITY,f32::min);
    let min_x=mesh.iter().map(|v|v.0[0]).fold(f32::INFINITY,f32::min);
    let max_x=mesh.iter().map(|v|v.0[0]).fold(f32::NEG_INFINITY,f32::max);
    let min_y=mesh.iter().map(|v|v.0[1]).fold(f32::INFINITY,f32::min);
    let max_y=mesh.iter().map(|v|v.0[1]).fold(f32::NEG_INFINITY,f32::max);
    for v in &mut mesh {
        v.0[0]-=(min_x+max_x)*0.5;
        v.0[1]-=(min_y+max_y)*0.5;
        v.0[2]-=ground;
    }
    let material=entry(&doc,"materials",material_id)?;
    if material.get("alphaMode").and_then(Value::as_str)==Some("BLEND"){return None;}
    let pbr=material.get("pbrMetallicRoughness")?;
    let tex=pbr.get("baseColorTexture")?;
    if field(tex,"texCoord").unwrap_or(0)!=0||tex.get("extensions").is_some(){return None;}
    let image=entry(&doc,"images",field(entry(&doc,"textures",field(tex,"index")?)?,"source")?)?;
    if image.get("mimeType")?.as_str()?!="image/png"{return None;}
    let (png,_)=view(&doc,bin,field(image,"bufferView")?)?;
    let dimensions=image::ImageReader::with_format(std::io::Cursor::new(png),image::ImageFormat::Png).into_dimensions().ok()?;
    if dimensions.0==0||dimensions.1==0||dimensions.0>MAX_TEXTURE||dimensions.1>MAX_TEXTURE{return None;}
    let rgba=image::load_from_memory_with_format(png,image::ImageFormat::Png).ok()?.into_rgba8();
    let texture=renderer.batch_renderer.create_texture(&renderer.gpu,rgba.as_raw(),dimensions.0,dimensions.1);
    let mut tint=[1.;3];
    if let Some(f)=pbr.get("baseColorFactor").and_then(Value::as_array) {
        if f.len()!=4{return None;}for i in 0..3{tint[i]=f[i].as_f64()?.clamp(0.,1.) as f32;}
    }
    let radius=mesh.iter().map(|v|v.0.iter().map(|x|x*x).sum::<f32>()).fold(0.,f32::max).sqrt();
    Some(Model::Glb{mesh,texture,tint,radius})
}
pub(super) fn append_glb(out:&mut Vec<Vertex>,mesh:&[([f32;3],[f32;2])],tint:[f32;3],center:[f32;3],yaw:f32){
    let (s,c)=yaw.sin_cos();
    out.extend(mesh.iter().map(|&(p,uv)|Vertex{position:[center[0]+p[0]*c-p[1]*s,center[1]+p[0]*s+p[1]*c,center[2]+p[2]],uv,color:tint,mode:3,palette:0}));
}
#[cfg(all(test, tests_app_presentation_render))]
mod tests{
    use super::*;
    #[test]fn safe_model_ids(){for id in ["GAWEAP","foo_SNO","AB-2"]{assert!(id_ok(id));}for id in ["","../GAWEAP","C:foo","a/b","a\\b"]{assert!(!id_ok(id));}}
    #[test]fn palette_decodes_original_six_bit_rgb() {
        let mut bytes = vec![0; 801];
        bytes[16] = 1;
        bytes[36..39].copy_from_slice(&[63, 17, 1]);
        assert_eq!(embedded_palette(&bytes).unwrap()[1], [252, 68, 4]);
        assert!(embedded_palette(&bytes[..800]).is_none());
    }
    #[test]fn glb_accessor_rejects_overrun(){
        let d=serde_json::json!({"bufferViews":[{"buffer":0,"byteLength":12}],"accessors":[{"bufferView":0,"componentType":5126,"type":"VEC3","count":2}]});
        assert!(accessor(&d,&[0;12],0,12,"VEC3",5126).is_none());
    }
}
