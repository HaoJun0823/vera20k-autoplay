// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.
//
//! 12A.1: disposable, owner-local native fixture creation at committed
//! boundaries. No network API, no replacement of native migration or damage.
use super::*;
use crate::native_probe::{self, GatePair, transfer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind { Handoff, March, Pursuit }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    kind: Kind, vertical: bool, start: u64, end: u64, interval: u64, units: usize,
}
impl std::str::FromStr for Spec {
    type Err=String;
    fn from_str(s:&str)->Result<Self>{
        let v:Vec<_>=s.split(':').collect();
        if v.len()!=6{return Err("fixture: handoff|march|pursuit:x|y:START:END:INTERVAL:UNITS".into());}
        let kind=match v[0]{"handoff"=>Kind::Handoff,"march"=>Kind::March,"pursuit"=>Kind::Pursuit,_=>return Err("unknown fixture kind".into())};
        let vertical=match v[1]{"x"=>false,"y"=>true,_=>return Err("fixture axis must be x or y".into())};
        let n:Vec<u64>=v[2..].iter().map(|x|x.parse::<u64>()).collect::<std::result::Result<_,_>>().map_err(|_|"invalid fixture numbers")?;
        if n[0]==0||n[1]<n[0]||n[2]==0||!(1..=16).contains(&n[3]){return Err("invalid fixture window or gate count".into());}
        Ok(Self{kind,vertical,start:n[0],end:n[1],interval:n[2],units:n[3] as usize})
    }
}
impl std::fmt::Display for Spec {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        let kind=match self.kind{Kind::Handoff=>"handoff",Kind::March=>"march",Kind::Pursuit=>"pursuit"};
        write!(f,"{}:{}:{}:{}:{}:{}",kind,if self.vertical{"y"}else{"x"},self.start,self.end,self.interval,self.units)
    }
}
impl Spec {
    pub(super) fn validate(self,grid:Grid,limit:u64)->Result<()>{
        let cols=grid.world().width/grid.pitch();
        let rows=grid.world().height/grid.pitch();
        let links=if self.vertical{rows/2*cols}else{cols/2*rows};
        if grid.size()<32||links==0||self.end>=limit
            || (self.end-self.start)/self.interval+1>4096/(links as u64*self.units as u64){
            return Err("fixture needs adjacent owners, tile >=32, a future frame after each wave, and <=4096 slots".into());
        }
        Ok(())
    }
    pub(super) fn due(self,frame:u64)->bool{
        frame>=self.start&&frame<=self.end&&(frame-self.start)%self.interval==0
    }
}

/// A per-slot receipt, independently audited against actual lifecycle and
/// transaction completion. Zero/None is never interpreted as a crossing.
#[derive(Clone, Debug)]
pub struct Attempt {
    pub frame:u64,pub source:usize,pub destination:usize,pub gate:usize,
    pub source_x:u16,pub source_y:u16,pub dest_x:u16,pub dest_y:u16,
    pub source_arrived:bool,
    pub source_status:&'static str,pub dest_status:&'static str,
    pub source_diagnostics:String,pub handoff_status:&'static str,
    pub source_id:Option<u64>,pub target_id:Option<u64>,
    pub global:Option<GlobalId>,pub target_global:Option<GlobalId>,pub queued:bool,
    pub crossed_frame:Option<u64>,pub dest_id:Option<u64>,
    pub accepted:u64,pub latched:u64,pub first_accepted_frame:Option<u64>,pub first_latched_frame:Option<u64>,
}
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Counts {
    pub attempted:u64,pub spawned:u64,pub eligible:u64,pub target_spawned:u64,pub queued:u64,
    pub crossed:u64,pub attack_accepted:u64,pub attack_latched:u64,
}
#[derive(Clone, Debug)]
pub(super) struct Observation {
    index:usize, region:usize, status:&'static str, id:Option<u64>, arrived:bool, diagnostics:String,
}
pub(super) struct State {
    pub spec:Spec, pub pairs:Vec<GatePair>, rows:Vec<Observation>,
    attempts:Vec<Attempt>, tracked:BTreeMap<GlobalId,usize>, pub counts:Counts,
}
impl State {
    pub(super) fn new(spec:Spec,grid:Grid,travel:&Travel)->Result<Self>{
        let pairs=travel.fixture_pairs(grid,spec.vertical,spec.units)?;
        Ok(Self{spec,pairs,rows:vec![],attempts:vec![],tracked:BTreeMap::new(),counts:Counts::default()})
    }
    pub(super) fn record(&mut self,rows:Vec<Observation>){self.rows.extend(rows);}
    pub(super) fn finish(self)->Vec<Attempt>{self.attempts}
    pub(super) fn handoff_status(&mut self,id:GlobalId,status:&'static str){
        if let Some(&i)=self.tracked.get(&id){
            let a=&mut self.attempts[i];
            if a.crossed_frame.is_none(){a.handoff_status=status;}
        }
    }
    pub(super) fn crossed(&mut self,id:GlobalId,region:usize,local_id:u64,frame:u64){
        if let Some(&i)=self.tracked.get(&id){
            let a=&mut self.attempts[i];
            if a.destination==region&&a.crossed_frame.is_none(){
                a.handoff_status="committed";a.crossed_frame=Some(frame);a.dest_id=Some(local_id);self.counts.crossed+=1;
            }
        }
    }
    pub(super) fn attack(&mut self,frame:u64,r:Route,t:Route,accepted:bool,latched:bool){
        if let Some(&i)=self.tracked.get(&r.id){
            let a=&mut self.attempts[i];
            if a.target_global==Some(t.id)&&a.crossed_frame.is_some_and(|f|f<frame){
                if accepted{a.accepted+=1;self.counts.attack_accepted+=1;a.first_accepted_frame.get_or_insert(frame);}
                if latched{a.latched+=1;self.counts.attack_latched+=1;a.first_latched_frame.get_or_insert(frame);}
            }
        }
    }
    /// The normal lifecycle directory has already consumed source/target
    /// births. Fence only verified native arrivals, not synthetic receipts.
    pub(super) fn commit(&mut self,b:&mut Book,frame:u64)->Result<()>{
        if !self.spec.due(frame){
            if !self.rows.is_empty(){return Err("unexpected fixture receipts".into());}
            return Ok(());
        }
        let mut rows=BTreeMap::new();
        for r in std::mem::take(&mut self.rows){
            if rows.insert((r.index,r.region),r).is_some(){return Err("duplicate fixture receipt".into());}
        }
        for (index,pair) in self.pairs.iter().copied().enumerate(){
            let src=rows.remove(&(index,pair.source.region)).ok_or("missing fixture source receipt")?;
            let dst=rows.remove(&(index,pair.destination.region)).ok_or("missing fixture destination receipt")?;
            let mut a=Attempt{frame,source:src.region,destination:dst.region,gate:index,
                source_x:pair.source.local.x,source_y:pair.source.local.y,dest_x:pair.destination.local.x,dest_y:pair.destination.local.y,
                source_arrived:src.arrived,source_status:src.status,dest_status:dst.status,source_id:src.id,target_id:dst.id,source_diagnostics:src.diagnostics,handoff_status:"not_queued",
                global:None,target_global:None,queued:false,crossed_frame:None,dest_id:None,accepted:0,latched:0,first_accepted_frame:None,first_latched_frame:None};
            self.counts.attempted+=1;
            self.counts.spawned+=src.id.is_some() as u64;
            self.counts.target_spawned+=dst.id.is_some() as u64;
            self.counts.eligible+=(src.status=="ready") as u64;
            let target=if let Some(tid)=dst.id{
                let t=b.directory.by_native(NativeKey{region:dst.region,local_id:tid}).map_err(|e|format!("{e:?}"))?.ok_or("missing fixture defender lifecycle")?;
                if t.player==0{return Err("fixture defender is friendly".into());}
                a.target_global=Some(t.id);Some(t)
            }else{None};
            if let Some(id)=src.id{
                let r=b.directory.by_native(NativeKey{region:src.region,local_id:id}).map_err(|e|format!("{e:?}"))?.ok_or("missing fixture actor lifecycle")?;
                if r.player!=0{return Err("wrong fixture actor player".into());}
                a.global=Some(r.id);
                if let Some(t)=target{
                    if src.status=="ready"&&dst.status=="ready"&&b.travel.fixture_gate_available(pair){
                        a.queued=b.start_pursuit(r,t,frame+1,false);
                    }
                }else if self.spec.kind!=Kind::Pursuit&&src.status=="ready"&&dst.status=="ready"
                    &&!b.ledger.ended()&&!b.ledger.eliminated(0)&&b.travel.fixture_gate_available(pair){
                    let target=parking(b.grid,pair,self.spec.vertical,frame,self.spec)?;
                    a.queued=b.travel.queue(r,target,frame+1);
                }
                if a.queued{
                    a.handoff_status="queued";
                    // For handoff/pursuit, a verified resting source may
                    // be fenced immediately. Otherwise normal native
                    // approach/arrival must complete first, as in march.
                    b.travel.assign_fixture_gate(r.id,pair,self.spec.kind!=Kind::March&&src.arrived)?;
                    self.counts.queued+=1;
                    if self.tracked.insert(r.id,self.attempts.len()).is_some(){return Err("duplicate fixture actor".into());}
                }
            }
            self.attempts.push(a);
        }
        if !rows.is_empty(){return Err("unrecognized fixture receipts".into());}
        Ok(())
    }
}

/// Project an even number of lattice steps into a tile, preserving parity.
fn shifted(grid:Grid,c:Candidate,vertical:bool,delta:i32)->Option<WorldCell>{
    let mut w=c.world;
    if vertical{w.v=u32::try_from(i64::from(w.v)+i64::from(delta)).ok()?;}
    else{w.u=u32::try_from(i64::from(w.u)+i64::from(delta)).ok()?;}
    grid.unproject(w).filter(|(r,_)|*r==c.region).map(|_|w)
}
fn parking(grid:Grid,p:GatePair,vertical:bool,frame:u64,spec:Spec)->Result<WorldCell>{
    let offset=16+2*((frame-spec.start)/spec.interval%8) as i32;
    shifted(grid,p.destination,vertical,offset).ok_or("fixture parking cell outside tile".into())
}
fn spawn(engine:&mut Engine,owner:InternedId,cell:LocalCell)->Result<Option<u64>>{
    if !native_probe::accepts(engine.runtime(),cell){return Ok(None);}
    let rt=engine.runtime_mut();
    let Some(id)=rt.simulation.spawn_object_with_map_overlays("MTNK",owner,cell.x,cell.y,64,&rt.resources.rules)else{return Ok(None);};
    let sim=&rt.simulation;
    let (actor,core)=sim.entities().get_with_core(id).ok_or("fixture birth missing native record")?;
    let strength=rt.resources.rules.object("MTNK").ok_or("fixture missing stock MTNK rules")?.strength;
    if actor.owner()!=owner||sim.resolve(actor.type_ref())!="MTNK"
        ||(actor.position.rx(),actor.position.ry())!=(cell.x,cell.y)||core.health().current()!=strength
        ||!sim.entities().is_live_on_map(id)||!sim.in_logic_vector(id)
        ||!sim.occupancy().contains_entity(cell.x,cell.y,id)||sim.object_is_pending_delete(id){
        return Err("fixture native birth invariant failed".into());
    }
    Ok(Some(id))
}
/// Create only on the owner thread, after its native step, before standard
/// lifecycle, halo, and ledger capture. No lock is held during placement.
pub(super) fn observe(lane:&Lane,engine:&mut Engine,frame:u64)->Result<Vec<Observation>>{
    let plans={
        let b=lock(&lane.shared)?;
        let Some(state)=b.fixture.as_ref().filter(|s|s.spec.due(frame))else{return Ok(vec![]);};
        let spec=state.spec;
        let ended=b.ledger.ended()||b.ledger.eliminated(0);
        let mine=state.pairs.iter().copied().enumerate().filter(|(_,p)|p.source.region==lane.region||p.destination.region==lane.region)
            .map(|(i,p)|(i,p,b.travel.fixture_gate_available(p))).collect::<Vec<_>>();
        (spec,mine,ended)
    };
    let(spec,pairs,ended)=plans;
    let mut out=Vec::new();
    for(index,pair,available)in pairs{
        let mut o=Observation{index,region:lane.region,status:if ended{"match_ended"}else{"reserved"},id:None,arrived:false,diagnostics:String::new()};
        if available&&!ended{
            if pair.source.region==lane.region{
                let owner=lane.house(0).ok_or("fixture missing player zero binding")?;
                let cell=if spec.kind==Kind::March{
                    let w=shifted(lane.grid,pair.source,spec.vertical,-12).ok_or("fixture march start outside tile")?;
                    lane.grid.unproject(w).ok_or("fixture march start not on lattice")?.1
                }else{pair.source.local};
                if native_probe::accepts(engine.runtime(),cell){
                    o.id=spawn(engine,owner,cell)?;
                    o.status=if let Some(id)=o.id{
                        let (rejection,detail)=transfer::eligibility_diagnostics(engine.runtime(),owner,id);
                        o.diagnostics=detail;
                        if let Some(reason)=rejection{reason}
                        else if engine.runtime_mut().simulation.federation_has_projectile_reference(id){"projectile_reference"}
                        else{
                            let sim=&engine.runtime().simulation;
                            if sim.entities().owner_of(id)!=Some(owner)||!sim.entities().is_live_on_map(id)
                                ||!sim.occupancy().contains_entity(cell.x,cell.y,id){"not_marked"}
                            else{
                                o.arrived=cell==pair.source.local&&transfer::arrived(engine.runtime(),owner,id,cell);
                                "ready"
                            }
                        }
                    }else{"spawn_refused"};
                }else{o.status="blocked";}
            }else if !native_probe::accepts(engine.runtime(),pair.destination.local){o.status="blocked";}
            else if spec.kind!=Kind::Pursuit{o.status="ready";}
            else{
                // Choose an actual live local competitor, not a neutral
                // entity or an observer. No change to its diplomacy or AI.
                let sim=&engine.runtime().simulation;
                let owner=lane.houses.iter().filter(|(_,p)|*p!=0).find_map(|(h,_)|
                    sim.houses().get(h).filter(|v|!v.is_human()&&!v.federation_foreign()&&!v.multiplay_passive()&&!v.is_defeated()).map(|_|*h));
                if let Some(owner)=owner{
                    let w=shifted(lane.grid,pair.destination,spec.vertical,8).ok_or("fixture defender outside tile")?;
                    let cell=lane.grid.unproject(w).ok_or("fixture defender not on lattice")?.1;
                    if native_probe::accepts(engine.runtime(),cell){
                        o.id=spawn(engine,owner,cell)?;
                        o.status=if o.id.is_some(){"ready"}else{"spawn_refused"};
                    }else{o.status="defender_blocked";}
                }else{o.status="no_competitor";}
            }
        }
        out.push(o);
    }
    Ok(out)
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn spec_rejects_bounds_and_zero_interval(){
        let grid=Grid::new(2,2,250).unwrap();
        let s:Spec="handoff:x:80:80:1:8".parse().unwrap();
        assert!(s.validate(grid,600).is_ok());
        assert_eq!(s.to_string(),"handoff:x:80:80:1:8");
        assert!(s.due(80)&&!s.due(81));
        assert!("march:y:1:2:0:1".parse::<Spec>().is_err());
        assert!("pursuit:x:1:99999:1:16".parse::<Spec>().unwrap().validate(grid,100000).is_err());
    }
}
