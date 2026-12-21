// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Optional local dedicated-server presentation protocol. No native IDs,
//! simulation state, or legacy lockstep messages are serialized here.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Write};

pub const VERSION: u32 = 1;
pub const MAX_PACKET: usize = 4 * 1024 * 1024;
pub const MAX_ROWS: usize = 2048;
pub const MAX_CELLS: u32 = 4096;
pub const MAX_COMMANDS: usize = 32;
pub const MAX_NAME: usize = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Id { pub session: u64, pub origin: u32, pub serial: u64 }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell { pub u: u32, pub v: u32 }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect { pub u: u32, pub v: u32, pub width: u32, pub height: u32 }
impl Rect {
    pub fn valid(self, width:u32, height:u32)->bool {
        self.width != 0 && self.height != 0
            && self.width.checked_mul(self.height).is_some_and(|n| n<=MAX_CELLS)
            && self.u.checked_add(self.width).is_some_and(|n|n<=width)
            && self.v.checked_add(self.height).is_some_and(|n|n<=height)
    }
    pub fn contains(self,c:Cell)->bool {
        c.u.checked_sub(self.u).is_some_and(|n|n<self.width)
            && c.v.checked_sub(self.v).is_some_and(|n|n<self.height)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version:u32, pub session:u64, pub cols:u32, pub rows:u32, pub tile_size:u32,
    /// Static content identities, one pair per region, in allocation order.
    pub content:Vec<[u64;2]>,
}
impl Manifest {
    pub fn dimensions(&self)->Option<(u32,u32)>{
        if self.version!=VERSION || self.session==0 || !(16..=500).contains(&self.tile_size)
            || !self.cols.checked_mul(self.rows).is_some_and(|n|n>0&&n<=32&&n as usize==self.content.len()){
            return None;
        }
        Some((self.cols*self.tile_size*2,self.rows*self.tile_size*2))
    }
    pub fn unproject(&self,c:Cell)->Option<(u32,u16,u16)>{
        let(w,h)=self.dimensions()?;if c.u>=w||c.v>=h{return None;}
        let n=self.tile_size;let pitch=n*2;
        let region=c.v/pitch*self.cols+c.u/pitch;
        let(u,v)=(c.u%pitch,c.v%pitch);
        if (u+v)%2!=1{return None;}
        let x=((u+v+1)/2)as u16;
        let y=u16::try_from((v as i32-u as i32+2*n as i32+1)/2).ok()?;
        (self.project(region,x,y)==Some(c)).then_some((region,x,y))
    }
    pub fn project(&self,region:u32,x:u16,y:u16)->Option<Cell>{
        self.dimensions()?;
        if region>=self.cols*self.rows{return None;}
        let n=self.tile_size as i32;let(x,y)=(i32::from(x),i32::from(y));
        if !(1..2*n).contains(&x)||!(1..2*n).contains(&y)||(x-y).abs()>=n||x+y<=n||x+y>3*n{return None;}
        Some(Cell{u:region%self.cols*self.tile_size*2+(x-y+n)as u32,
            v:region/self.cols*self.tile_size*2+(x+y-n-1)as u32})
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    pub id:Id, pub epoch:u64, pub region:u32, pub player:Option<u32>,
    pub type_name:String, pub cell:Cell, pub native_xy:[i32;2], pub height:i32,
    pub level:u8, pub facing:u8, pub health:i32, pub strength:i32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player { pub frame:u64,pub cash:i32,pub available:i32,pub eliminated:bool,pub outcome:Outcome }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome { Running, Winner(u32), Draw }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp { pub generation:u64,pub frame:u64 }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FogCell {pub cell:Cell,pub visible:bool}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Patch {
    pub stamp:Stamp, pub baseline:Option<Stamp>, pub rect:Rect, pub partial:bool,
    /// A removal is absence from this visible interest, NEVER an assertion of death.
    pub remove:Vec<Id>, pub upsert:Vec<Actor>, pub player:Player,
    /// Complete known-cell mask for this bounded interest. Omission is shroud.
    pub fog:Vec<FogCell>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Move{actor:Id,epoch:u64,target:Cell}, Stop{actor:Id,epoch:u64}, Deploy{actor:Id,epoch:u64},
    Attack{actor:Id,epoch:u64,target:Id,target_epoch:u64},
    ForceAttackCell{actor:Id,epoch:u64,target:Cell},
    QueueProduction{type_name:String}, PlaceBuilding{type_name:String,cell:Cell},
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order { pub request:u64,pub command:Command }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Admission { pub request:u64,pub sequence:Option<u64>,pub frame:Option<u64> }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt { pub sequence:u64,pub frame:u64,pub admitted:bool }
#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    Hello{version:u32,token:String,home_content:[u64;2]},
    Poll{rect:Rect,baseline:Option<Stamp>,commands:Vec<Order>},
}
#[derive(Debug, Serialize, Deserialize)]
pub enum Response {
    Hello(Manifest),
    Poll{committed:u64,patch:Option<Patch>,admissions:Vec<Admission>,receipts:Vec<Receipt>},
    Rejected,
}
pub fn write_packet<W:Write,T:Serialize>(out:&mut W,value:&T)->Result<(),String>{
    let data=serde_json::to_vec(value).map_err(|e|e.to_string())?;
    if data.is_empty()||data.len()>MAX_PACKET{return Err("federation packet size".into());}
    out.write_all(&(data.len() as u32).to_le_bytes()).and_then(|_|out.write_all(&data))
        .and_then(|_|out.flush()).map_err(|e|e.to_string())
}
pub fn read_packet<R:Read,T:serde::de::DeserializeOwned>(input:&mut R)->Result<T,String>{
    let mut len=[0;4];input.read_exact(&mut len).map_err(|e|e.to_string())?;
    let n=u32::from_le_bytes(len)as usize;
    if n==0||n>MAX_PACKET{return Err("federation packet size".into());}
    let mut data=vec![0;n];input.read_exact(&mut data).map_err(|e|e.to_string())?;
    serde_json::from_slice(&data).map_err(|e|e.to_string())
}

/// Transport-side replica; validates atomically, never applies partial
/// packets or interprets interest eviction as gameplay destruction.
#[derive(Clone,Default,Debug)]
pub struct Replica {
    pub stamp:Option<Stamp>,pub rect:Option<Rect>,pub partial:bool,
    pub actors:BTreeMap<Id,Actor>,pub player:Option<Player>,pub fog:Vec<FogCell>,
}
impl Replica {
    pub fn apply(&mut self,manifest:&Manifest,p:Patch)->Result<(),String>{
        let(w,h)=manifest.dimensions().ok_or("invalid manifest")?;
        if !p.rect.valid(w,h)||p.stamp.generation==0||p.stamp.frame==0||p.player.frame!=p.stamp.frame
            ||p.upsert.len()>MAX_ROWS||p.remove.len()>MAX_ROWS||p.fog.len()>MAX_CELLS as usize
            ||self.stamp.is_some_and(|s|p.stamp.frame<=s.frame||p.stamp.generation<s.generation)
            ||p.baseline.is_some()&&(p.baseline!=self.stamp||self.rect!=Some(p.rect)
                ||p.baseline.is_some_and(|s|s.generation!=p.stamp.generation))
            ||p.baseline.is_none()&&!p.remove.is_empty(){return Err("view baseline mismatch".into());}
        let mut next=if p.baseline.is_some(){self.actors.clone()}else{BTreeMap::new()};
        let mut touched=std::collections::BTreeSet::new();
        for id in p.remove{
            if !touched.insert(id)||next.remove(&id).is_none(){return Err("unknown or duplicate view removal".into());}
        }
        for a in p.upsert{
            let x=a.native_xy[0].div_euclid(256);let y=a.native_xy[1].div_euclid(256);
            if a.id.session!=manifest.session||a.id.serial==0||a.id.origin>=manifest.cols*manifest.rows
                ||a.player.is_some_and(|p|p>=120)||a.type_name.is_empty()||a.type_name.len()>MAX_NAME
                ||x<0||y<0||x>u16::MAX as i32||y>u16::MAX as i32
                ||manifest.project(a.region,x as u16,y as u16)!=Some(a.cell)||!p.rect.contains(a.cell)
                ||self.actors.get(&a.id).is_some_and(|old|old.epoch>a.epoch
                    ||((old.region!=a.region||old.player!=a.player)&&old.epoch==a.epoch))
                ||!touched.insert(a.id){return Err("invalid view actor".into());}
            next.insert(a.id,a);
        }
        if next.len()>MAX_ROWS{return Err("replica cap".into());}
        let mut cells=std::collections::BTreeSet::new();
        if p.fog.iter().any(|f|!p.rect.contains(f.cell)||manifest.unproject(f.cell).is_none()||!cells.insert((f.cell.u,f.cell.v))){
            return Err("invalid fog mask".into());
        }
        self.fog=p.fog;self.actors=next;self.rect=Some(p.rect);self.stamp=Some(p.stamp);
        self.partial=p.partial;self.player=Some(p.player);Ok(())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    fn manifest()->Manifest{Manifest{version:VERSION,session:42,cols:2,rows:1,tile_size:32,content:vec![[1,2],[3,2]]}}
    fn actor(region:u32,epoch:u64)->Actor{
        let m=manifest();Actor{id:Id{session:42,origin:0,serial:8},epoch,region,player:Some(0),
            type_name:"MTNK".into(),cell:m.project(region,32,32).unwrap(),native_xy:[8192,8192],
            height:0,level:0,facing:64,health:400,strength:400}
    }
    fn picture(generation:u64,frame:u64,region:u32)->Patch{
        let a=actor(region,generation-1);
        Patch{stamp:Stamp{generation,frame},baseline:None,rect:Rect{u:region*64,v:0,width:64,height:64},
            partial:false,remove:vec![],fog:vec![FogCell{cell:a.cell,visible:true}],upsert:vec![a],
            player:Player{frame,cash:100,available:100,eliminated:false,outcome:Outcome::Running}}
    }
    #[test]
    fn projection_is_exact_across_seam(){
        let m=manifest();
        for r in 0..2{for x in 1..64{for y in 1..64{
            if let Some(c)=m.project(r,x,y){assert_eq!(m.unproject(c),Some((r,x,y)));}
        }}}
        assert!(m.unproject(Cell{u:0,v:0}).is_none());
    }
    #[test]
    fn baseline_and_global_identity_across_interest_changes(){
        let m=manifest();let mut r=Replica::default();
        r.apply(&m,picture(1,3,0)).unwrap();
        let first=r.stamp.unwrap();let id=actor(0,0).id;
        let mut delta=picture(1,6,0);delta.baseline=Some(first);delta.upsert[0].health=200;
        r.apply(&m,delta).unwrap();assert_eq!(r.actors[&id].health,200);
        let mut stale=picture(1,9,0);stale.baseline=Some(first);
        assert!(r.apply(&m,stale).is_err());assert_eq!(r.stamp.unwrap().frame,6);
        r.apply(&m,picture(2,9,1)).unwrap();assert_eq!(r.actors.len(),1);
        assert_eq!(r.actors[&id].epoch,1);assert_eq!(r.actors[&id].region,1);
    }
    #[test]
    fn malformed_fog_and_duplicate_rows_leave_replica_unchanged(){
        let m=manifest();let mut r=Replica::default();
        r.apply(&m,picture(1,3,0)).unwrap();
        let mut bad=picture(2,6,1);bad.fog.push(bad.fog[0]);
        assert!(r.apply(&m,bad).is_err());assert_eq!(r.stamp.unwrap().frame,3);
        let mut duplicate=picture(2,6,1);duplicate.upsert.push(duplicate.upsert[0].clone());
        assert!(r.apply(&m,duplicate).is_err());
        assert_eq!(r.actors[&actor(0,0).id].region,0);
    }
    #[test]
    fn bounded_packets_roundtrip_and_reject_oversize(){
        let m=manifest();let mut bytes=Vec::new();
        write_packet(&mut bytes,&Response::Hello(m.clone())).unwrap();
        assert!(matches!(read_packet::<_,Response>(&mut bytes.as_slice()).unwrap(),Response::Hello(other) if other==m));
        let mut oversized=((MAX_PACKET+1)as u32).to_le_bytes().as_slice().to_vec();
        assert!(read_packet::<_,Response>(&mut oversized.as_slice()).is_err());
        oversized.clear();
    }
}
