// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Optional local dedicated-server presentation protocol. No native IDs,
//! simulation state, or legacy lockstep messages are serialized here.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Write};

pub const VERSION: u32 = 2;
pub const MAX_PACKET: usize = 4 * 1024 * 1024;
pub const MAX_ROWS: usize = 2048;
pub const MAX_CELLS: u32 = 4096;
pub const MAX_COMMANDS: usize = 32;
pub const MAX_NAME: usize = 96;
pub const MAX_BUILD_ROWS:usize=512;
pub const MAX_EFFECTS:usize=256;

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
    /// Original unsliced map and matching native rules, for the square flat-map profile.
    pub world_content:Option<[u64;2]>,
    pub home_focus:Option<Cell>,
}
impl Manifest {
    pub fn dimensions(&self)->Option<(u32,u32)>{
        if self.version!=VERSION || self.session==0 || !(16..=500).contains(&self.tile_size)
            || !self.cols.checked_mul(self.rows).is_some_and(|n|n>0&&n<=32&&n as usize==self.content.len()){
            return None;
        }
        Some((self.cols*self.tile_size*2,self.rows*self.tile_size*2))
    }
    pub fn bootstrap_content(&self)->Option<[u64;2]> {
        self.dimensions()?;
        if self.home_focus.is_some_and(|c|self.unproject(c).is_none_or(|(r,_,_)|r!=0)){return None;}
        if let Some(content)=self.world_content {
            if self.cols!=self.rows || self.cols*self.tile_size>500
                || self.content.iter().any(|pair|pair[1]!=content[1]) { return None; }
            Some(content)
        } else { self.content.first().copied() }
    }
    pub fn display_size(&self)->u32 {
        if self.world_content.is_some(){self.cols*self.tile_size}else{self.tile_size}
    }
    /// Project into the unsliced native map lattice (or diagnostic home tile).
    pub fn display_project(&self,x:u16,y:u16)->Option<Cell>{
        self.bootstrap_content()?;
        let n=self.display_size() as i32;let(x,y)=(i32::from(x),i32::from(y));
        if !(1..2*n).contains(&x)||!(1..2*n).contains(&y)||(x-y).abs()>=n||x+y<=n||x+y>3*n{return None;}
        Some(Cell{u:(x-y+n)as u32,v:(x+y-n-1)as u32})
    }
    pub fn display_cell(&self,c:Cell)->Option<(u16,u16)>{
        let(region,x,y)=self.unproject(c)?;
        if self.world_content.is_none(){return (region==0).then_some((x,y));}
        let n=self.display_size() as i32;
        let x=u16::try_from((c.u+c.v+1)/2).ok()?;
        let y=u16::try_from((c.v as i32-c.u as i32+2*n+1)/2).ok()?;
        (self.display_project(x,y)==Some(c)).then_some((x,y))
    }
    pub fn display_xy(&self,a:&Actor)->Option<[i32;2]>{self.display_position(a.cell,a.native_xy)}
    pub fn display_position(&self,cell:Cell,native_xy:[i32;2])->Option<[i32;2]>{
        let (x,y)=self.display_cell(cell)?;
        Some([i32::from(x)*256+native_xy[0].rem_euclid(256),
            i32::from(y)*256+native_xy[1].rem_euclid(256)])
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
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub struct Effect {pub region:u32,pub serial:u64,pub name:String,pub cell:Cell,pub native_xy:[i32;2],pub height:i32,pub stage:i32}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub struct Overlay {pub cell:Cell,pub kind:Option<u16>,pub data:u8}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub struct BuildOption {pub name:String,pub category:u8,pub cost:i32,pub enabled:bool,pub limited:bool}
#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub struct BuildItem {pub name:String,pub category:u8,pub state:u8}
#[derive(Clone,Default,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub struct Production {pub options:Vec<BuildOption>,pub queue:Vec<BuildItem>,pub ready:Vec<BuildItem>,pub power:[i32;2]}
impl Production{
    fn valid(&self)->bool{
        let name=|n:&str|!n.is_empty()&&n.len()<=MAX_NAME;
        self.options.len()<=MAX_BUILD_ROWS&&self.queue.len()<=MAX_BUILD_ROWS&&self.ready.len()<=MAX_BUILD_ROWS
        &&self.options.iter().all(|o|name(&o.name)&&o.category<6)
        &&self.queue.iter().chain(&self.ready).all(|o|name(&o.name)&&o.category<6&&o.state<4)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Patch {
    pub stamp:Stamp, pub baseline:Option<Stamp>, pub rect:Rect, pub partial:bool,
    /// A removal is absence from this visible interest, NEVER an assertion of death.
    pub remove:Vec<Id>, pub upsert:Vec<Actor>, pub player:Player,
    /// Complete known-cell mask for this bounded interest. Omission is shroud.
    pub fog:Vec<FogCell>,
    pub overlays:Vec<Overlay>,pub production:Production,pub effects:Vec<Effect>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Move{actor:Id,epoch:u64,target:Cell}, Stop{actor:Id,epoch:u64}, Deploy{actor:Id,epoch:u64},
    Attack{actor:Id,epoch:u64,target:Id,target_epoch:u64},
    ForceAttackCell{actor:Id,epoch:u64,target:Cell},
    QueueProduction{type_name:String}, CancelProduction{type_name:String,all:bool}, PlaceBuilding{type_name:String,cell:Cell},
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order { pub request:u64,pub command:Command }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Admission { pub request:u64,pub sequence:Option<u64>,pub frame:Option<u64> }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt { pub sequence:u64,pub frame:u64,pub admitted:bool }
/// Managed-launch command journal only (no token or hidden simulation data).
/// Records are individually length-framed; not a deterministic save/replay.
#[derive(Debug, Serialize, Deserialize)]
pub enum JournalEvent {
    Order{baseline:Option<Stamp>,order:Order},
    Admission(Admission),
    Receipt(Receipt),
    Truncated,
}
#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    Hello{version:u32,token:String,bootstrap_content:[u64;2]},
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
    pub overlays:Vec<Overlay>,pub production:Production,pub effects:Vec<Effect>,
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
        // Validate the entire packet before mutating the replica. A delta no
        // longer needs a deep clone of all unchanged actors and type strings.
        let is_delta=p.baseline.is_some();
        let mut next_len=if is_delta{self.actors.len()}else{0};
        let mut touched=std::collections::BTreeSet::new();
        for &id in &p.remove{
            if !touched.insert(id)||!self.actors.contains_key(&id){return Err("unknown or duplicate view removal".into());}
            next_len-=1;
        }
        for a in &p.upsert{
            let x=a.native_xy[0].div_euclid(256);let y=a.native_xy[1].div_euclid(256);
            if a.id.session!=manifest.session||a.id.serial==0||a.id.origin>=manifest.cols*manifest.rows
                ||a.player.is_some_and(|p|p>=120)||a.type_name.is_empty()||a.type_name.len()>MAX_NAME
                ||x<0||y<0||x>u16::MAX as i32||y>u16::MAX as i32
                ||manifest.project(a.region,x as u16,y as u16)!=Some(a.cell)||!p.rect.contains(a.cell)
                ||self.actors.get(&a.id).is_some_and(|old|old.epoch>a.epoch
                    ||((old.region!=a.region||old.player!=a.player)&&old.epoch==a.epoch))
                ||!touched.insert(a.id){return Err("invalid view actor".into());}
            if !is_delta||!self.actors.contains_key(&a.id){next_len+=1;}
        }
        if next_len>MAX_ROWS{return Err("replica cap".into());}
        // Interest dimensions have already been validated and cap at 4096
        // cells. Two fixed masks replace per-visible-cell tree allocations.
        let rect=p.rect;
        let index=|c:Cell|rect.contains(c).then(||((c.v-rect.v)*rect.width+(c.u-rect.u)) as usize);
        let mut cells=[0u8;MAX_CELLS as usize];
        for f in &p.fog{
            let i=index(f.cell).ok_or("invalid fog mask")?;
            if manifest.unproject(f.cell).is_none()||cells[i]!=0{return Err("invalid fog mask".into());}
            cells[i]=if f.visible{2}else{1};
        }
        let mut changed=[false;MAX_CELLS as usize];
        let visible=|c|index(c).is_some_and(|i|cells[i]==2);
        if p.overlays.len()>MAX_CELLS as usize||!p.production.valid()||p.overlays.iter().any(|o|{
            let Some(i)=index(o.cell)else{return true;};
            if cells[i]!=2||changed[i]{return true;}
            changed[i]=true;false
        }){return Err("invalid visible overlay or production".into());}
        let mut effects=std::collections::BTreeSet::new();
        if p.effects.len()>MAX_EFFECTS||p.effects.iter().any(|e|{
            let x=u16::try_from(e.native_xy[0].div_euclid(256)).ok();
            let y=u16::try_from(e.native_xy[1].div_euclid(256)).ok();
            e.serial==0||e.name.is_empty()||e.name.len()>MAX_NAME||!(0..=4096).contains(&e.stage)
                ||x.zip(y).and_then(|(x,y)|manifest.project(e.region,x,y))!=Some(e.cell)
                ||!visible(e.cell)||!effects.insert((e.region,e.serial))
        }){return Err("invalid visible effect".into());}
        // All validation succeeded, including late fog/effect checks.
        if !is_delta{self.actors.clear();}
        for id in p.remove{self.actors.remove(&id);}
        for a in p.upsert{self.actors.insert(a.id,a);}
        self.effects=p.effects;
        self.production=p.production;self.overlays=p.overlays;
        self.fog=p.fog;self.rect=Some(p.rect);self.stamp=Some(p.stamp);
        self.partial=p.partial;self.player=Some(p.player);Ok(())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    fn manifest()->Manifest{Manifest{version:VERSION,session:42,cols:2,rows:1,tile_size:32,content:vec![[1,2],[3,2]],world_content:None,home_focus:None}}
    fn actor(region:u32,epoch:u64)->Actor{
        let m=manifest();Actor{id:Id{session:42,origin:0,serial:8},epoch,region,player:Some(0),
            type_name:"MTNK".into(),cell:m.project(region,32,32).unwrap(),native_xy:[8192,8192],
            height:0,level:0,facing:64,health:400,strength:400}
    }
    fn picture(generation:u64,frame:u64,region:u32)->Patch{
        let a=actor(region,generation-1);
        Patch{stamp:Stamp{generation,frame},baseline:None,rect:Rect{u:region*64,v:0,width:64,height:64},
            partial:false,remove:vec![],overlays:vec![],production:Production::default(),effects:vec![],fog:vec![FogCell{cell:a.cell,visible:true}],upsert:vec![a],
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
    fn global_native_map_projection_preserves_subcells_and_identity(){
        let mut m=manifest();m.rows=2;m.content.extend([[4,2],[5,2]]);m.world_content=Some([9,2]);
        assert_eq!(m.bootstrap_content(),Some([9,2]));
        for r in 0..4{for x in 1..64{for y in 1..64{
            if let Some(c)=m.project(r,x,y){
                let (gx,gy)=m.display_cell(c).unwrap();
                assert_eq!(m.display_project(gx,gy),Some(c));
                let mut a=actor(0,0);a.region=r;a.cell=c;a.native_xy=[i32::from(x)*256+17,i32::from(y)*256+93];
                assert_eq!(m.display_xy(&a),Some([i32::from(gx)*256+17,i32::from(gy)*256+93]));
            }
        }}}
        m.content[3][1]=7;assert_eq!(m.bootstrap_content(),None);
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
    fn delta_removals_are_atomic_even_after_late_validation(){
        let m=manifest();let mut r=Replica::default();
        let mut initial=picture(1,3,0);
        let mut other=initial.upsert[0].clone();other.id.serial+=1;
        initial.upsert.push(other.clone());r.apply(&m,initial).unwrap();
        let first=r.stamp;
        let mut bad=picture(1,6,0);bad.baseline=first;bad.remove.push(other.id);
        bad.upsert[0].health=123;bad.fog.push(bad.fog[0]);
        assert!(r.apply(&m,bad).is_err());
        assert_eq!(r.stamp,first);assert_eq!(r.actors.len(),2);
        assert_eq!(r.actors[&actor(0,0).id].health,400);
        let mut ok=picture(1,6,0);ok.baseline=first;ok.remove.push(other.id);
        r.apply(&m,ok).unwrap();assert_eq!(r.actors.len(),1);
        assert!(!r.actors.contains_key(&other.id));
    }
    #[test]
    fn hidden_effect_or_overlay_and_oversized_production_are_atomic_refusals(){
        let m=manifest();let mut r=Replica::default();
        r.apply(&m,picture(1,3,0)).unwrap();
        let mut bad=picture(1,6,0);bad.fog[0].visible=false;
        bad.overlays.push(Overlay{cell:bad.fog[0].cell,kind:Some(102),data:7});
        assert!(r.apply(&m,bad).is_err());assert_eq!(r.stamp.unwrap().frame,3);
        let mut bad=picture(1,6,0);bad.fog[0].visible=false;
        let a=&bad.upsert[0];
        bad.effects.push(Effect{region:0,serial:9,name:"EXPLOSION".into(),cell:a.cell,native_xy:a.native_xy,height:0,stage:0});
        assert!(r.apply(&m,bad).is_err());
        let mut bad=picture(1,6,0);
        bad.production.options=vec![BuildOption{name:"MTNK".into(),category:3,cost:500,enabled:true,limited:false};MAX_BUILD_ROWS+1];
        assert!(r.apply(&m,bad).is_err());assert_eq!(r.stamp.unwrap().frame,3);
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
