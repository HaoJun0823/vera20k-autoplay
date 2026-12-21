// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Sample only requested player-visible native cell/air indexes, stage at
//! the existing strict frame fence, publish a latest immutable picture.
use super::*;
use vera20k_core::federation_wire as wire;
use crate::battle_view;
use crate::topology::Viewport;
const INTERVAL:u64=3;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(super) struct Query{generation:u64,rect:wire::Rect,frame:u64}
struct Local {id:u64,player:Option<u32>,type_name:String,cell:wire::Cell,xy:[i32;2],
    height:i32,level:u8,facing:u8,health:i32,strength:i32}
pub(super) struct Sample{query:Query,region:usize,partial:bool,rows:Vec<Local>,fog:Vec<wire::FogCell>}
#[derive(Clone,Debug)]
pub(crate) struct Picture{
    pub stamp:wire::Stamp,pub rect:wire::Rect,pub partial:bool,
    pub actors:BTreeMap<wire::Id,wire::Actor>,pub player:wire::Player,pub fog:Vec<wire::FogCell>,
}
pub(super) struct ViewBook{
    pub manifest:wire::Manifest,
    request:Option<(u64,wire::Rect)>,generation:u64,active:Option<Query>,
    stages:Vec<Option<Sample>>,latest:Option<Arc<Picture>>,
}
impl ViewBook{
    pub(super) fn new(manifest:wire::Manifest,regions:usize)->Self{
        Self{manifest,request:None,generation:0,active:None,
            stages:(0..regions).map(|_|None).collect(),latest:None}
    }
    pub(super) fn request(&mut self,rect:wire::Rect)->Result<Option<Arc<Picture>>>{
        let (w,h)=self.manifest.dimensions().ok_or("invalid view manifest")?;
        if !rect.valid(w,h){return Err("invalid interest rectangle".into());}
        if self.request.is_none_or(|(_,r)|r!=rect){
            self.generation=self.generation.checked_add(1).ok_or("view generations exhausted")?;
            self.request=Some((self.generation,rect));
            self.latest=None;
        }
        Ok(self.latest.clone())
    }
    pub(super) fn plan(&mut self,frame:u64){
        self.active=self.request.filter(|(g,_)|frame%INTERVAL==0||
            self.latest.as_ref().is_none_or(|v|v.stamp.generation!=*g))
            .map(|(generation,rect)|Query{generation,rect,frame});
    }
    pub(super) fn query(&self,frame:u64)->Option<Query>{self.active.filter(|q|q.frame==frame)}
    pub(super) fn stage(&mut self,s:Sample){
        if self.active==Some(s.query)&&s.region<self.stages.len(){
            let region=s.region;self.stages[region]=Some(s);
        }
    }
    pub(super) fn commit(&mut self,dir:&Directory,ledger:&Ledger,frame:u64){
        let Some(q)=self.active.take()else{return;};
        let stages:Vec<_>=self.stages.iter_mut().map(Option::take).collect();
        if q.frame!=frame||self.request!=Some((q.generation,q.rect))
            ||stages.iter().any(|s|s.as_ref().is_none_or(|s|s.query!=q)){return;}
        let Some(p)=ledger.state(0)else{return;};
        let mut picture=Picture{stamp:wire::Stamp{generation:q.generation,frame},rect:q.rect,
            partial:false,actors:BTreeMap::new(),fog:Vec::new(),player:wire::Player{frame,cash:p.cash,available:p.available,
                eliminated:p.eliminated,outcome:match ledger.audit().outcome{
                    MatchOutcome::Running=>wire::Outcome::Running,MatchOutcome::Draw=>wire::Outcome::Draw,
                    MatchOutcome::Winner(p)=>wire::Outcome::Winner(p as u32)}}};
        for s in stages.into_iter().flatten(){
            picture.partial|=s.partial;picture.fog.extend(s.fog);
            for r in s.rows{
                if picture.actors.len()==wire::MAX_ROWS{picture.partial=true;break;}
                let Ok(Some(route))=dir.by_native(NativeKey{region:s.region,local_id:r.id})else{
                    picture.partial=true;continue;
                };
                let player=(route.player!=usize::MAX).then_some(route.player as u32);
                if player!=r.player{picture.partial=true;continue;}
                let id=wire_id(route.id);
                let row=wire::Actor{id,epoch:route.epoch,region:s.region as u32,player,
                    type_name:r.type_name,cell:r.cell,native_xy:r.xy,height:r.height,level:r.level,
                    facing:r.facing,health:r.health,strength:r.strength};
                if picture.actors.insert(id,row).is_some(){picture.partial=true;}
            }
        }
        self.latest=Some(Arc::new(picture));
    }
}
pub(crate) fn wire_id(id:GlobalId)->wire::Id{
    wire::Id{session:id.match_id,origin:id.origin as u32,serial:id.serial}
}
pub(crate) fn native_id(id:wire::Id)->GlobalId{
    GlobalId{match_id:id.session,origin:id.origin as usize,serial:id.serial}
}
pub(super) fn sample(engine:&Engine,grid:Grid,region:usize,houses:&[(InternedId,usize)],q:Query)->Sample{
    let mut result=Sample{query:q,region,partial:false,rows:Vec::new(),fog:Vec::new()};
    let rect=Viewport{u:q.rect.u,v:q.rect.v,width:q.rect.width,height:q.rect.height};
    if !grid.tile(region).is_some_and(|t|battle_view::intersects(t,rect)){return result;}
    let sim=&engine.runtime().simulation;
    let Some(viewer)=houses.iter().find(|(_,p)|*p==0).map(|(h,_)|*h)else{
        result.partial=true;return result;
    };
    if let Some(clip)=grid.tile(region).and_then(|t|t.intersection(rect)){
        for v in clip.v..clip.v+clip.height{
            for u in clip.u..clip.u+clip.width{
                let Some((_,c))=grid.unproject(WorldCell{u,v})else{continue;};
                let fog=sim.fog();
                if fog.shows_objects_to(viewer,c.x,c.y,false,sim.resolved_terrain()){
                    result.fog.push(wire::FogCell{cell:wire::Cell{u,v},
                        visible:fog.shows_objects_to(viewer,c.x,c.y,true,sim.resolved_terrain())});
                }
            }
        }
    }
    let store=sim.entities();let occupancy=sim.occupancy();
    let rows=battle_view::collect_indexed(grid,region,battle_view::Query{
        generation:q.generation,rect,scope:battle_view::Scope::Indexed},q.frame,sim.session().tick(),
        store.slot_count(),|cell|occupancy.get(cell.x,cell.y).into_iter().flat_map(|members|members.iter()).map(|m|m.entity_id),
        store.airborne_ids(),|id|{
            let a=store.get(id)?;
            if !global::human_can_target(engine,viewer,id){return None;}
            let cell=LocalCell{x:a.position.rx(),y:a.position.ry()};
            let world=grid.project(region,cell)?;
            Some(battle_view::Row{local_id:id,cell,world,type_index:a.type_ref().index(),
                local_slot:None,observer:None})
        });
    result.partial=rows.partial();
    for r in rows.rows{
        let Some((a,core))=store.get_with_core(r.local_id)else{result.partial=true;continue;};
        let type_name=sim.resolve(a.type_ref());
        if type_name.is_empty()||type_name.len()>wire::MAX_NAME{result.partial=true;continue;}
        let coord=vera20k_core::sim::movement::ground_pose::position_world_coord(&a.position);
        // Native anchors, including subcell offsets, not rounded lattice cells.
        if coord.x.div_euclid(256)!=i32::from(r.cell.x)||coord.y.div_euclid(256)!=i32::from(r.cell.y){
            result.partial=true;continue;
        }
        result.rows.push(Local{id:r.local_id,player:houses.iter().find(|(h,_)|*h==a.owner()).map(|(_,p)|*p as u32),
            type_name:type_name.to_owned(),cell:wire::Cell{u:r.world.u,v:r.world.v},xy:[coord.x,coord.y],height:coord.z,
            level:a.position.z(),facing:store.body_facing_byte(r.local_id,sim.session().binary_frame()).unwrap_or(0),
            health:core.health().current(),strength:engine.runtime().resources.rules.object(type_name).map_or(0,|t|t.strength)});
    }
    result
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn changing_interest_never_relabels_an_inflight_picture(){
        let m=wire::Manifest{version:wire::VERSION,session:1,cols:2,rows:1,tile_size:32,content:vec![[1,2],[3,2]]};
        let mut b=ViewBook::new(m,2);
        let rect=wire::Rect{u:0,v:0,width:64,height:64};
        assert!(b.request(rect).unwrap().is_none());
        b.plan(1);let old=b.query(1).unwrap();
        assert_eq!(old.generation,1);
        let target=wire::Rect{u:32,v:0,width:64,height:64};
        b.request(target).unwrap();
        assert_eq!(b.query(1),Some(old)); // all owners still capture the same frame
        b.stage(Sample{query:old,region:0,partial:false,rows:vec![],fog:vec![]});
        assert!(b.request(target).unwrap().is_none()); // no publication before commit
        assert!(b.request(wire::Rect{u:0,v:0,width:128,height:64}).is_err());
    }
}
