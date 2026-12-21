// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Committed boundary observations and attack-across-region pursuit.
//! No synthetic projectiles, cloned targets or coordinator-side damage math.
use super::*;
use crate::identity::Error;
use vera20k_core::sim::mission::MissionType;

const MAX_PURSUITS:usize=128;
const MAX_PURSUIT_FRAMES:u64=4096;
const HALO_INTERVAL:u64=16;
const STRATEGIC_INTERVAL:u64=128;
const HALO_RADIUS:i32=3;
const MAX_HALO_MEMBERS:usize=4096;
const MAX_HALO_ROWS:usize=256;

#[derive(Clone,Copy,Debug)]
struct Pursuit { player:usize,target:GlobalId,target_player:usize,destination:usize,deadline:u64,engaged:Option<(NativeKey,NativeKey)> }
#[derive(Clone,Copy,Debug)]
pub(super) enum Order { Attack(Route,Route), Stop(Route) }
#[derive(Clone,Copy,Debug)]
struct Row { local_id:u64,player:usize,world:WorldCell,ai_ready:bool,sight:i32 }
#[derive(Debug)]
pub(super) struct Halo { frame:u64,partial:bool,rows:Vec<Row> }

#[derive(Clone,Copy,Debug,Default)]
pub(super) struct Counts {
    pub started:u64,pub ai_started:u64,pub cancelled:u64,pub dispatched:u64,
    pub latched:u64,pub refused:u64,pub halo_partial:u64,pub rendezvous:u64,pub resumed:u64,pub strategic_raids:u64,
}
pub(super) struct Combat {
    pursuits:BTreeMap<GlobalId,Pursuit>,
    orders:Vec<Vec<Order>>,
    halos:Vec<Option<Halo>>,
    counts:Counts,
    pub(super) committed:Counts,
}
impl Combat {
    pub(super) fn new(regions:usize)->Self{Self{
        pursuits:BTreeMap::new(),orders:vec![vec![];regions],
        halos:(0..regions).map(|_|None).collect(),
        counts:Counts::default(),committed:Counts::default(),
    }}
    pub(super) fn active_count(&self)->usize{self.pursuits.len()}
    pub(super) fn active(&self,id:GlobalId)->bool{self.pursuits.contains_key(&id)}
    pub(super) fn travelling(&self,id:GlobalId)->bool{
        self.pursuits.get(&id).is_some_and(|p|p.engaged.is_none())
    }
    pub(super) fn cancel(&mut self,id:GlobalId){
        if self.pursuits.remove(&id).is_some(){self.counts.cancelled+=1;}
    }
    pub(super) fn take_orders(&mut self,region:usize)->Vec<Order>{std::mem::take(&mut self.orders[region])}
    pub(super) fn publish(&mut self,region:usize,halo:Halo)->Result<()>{
        if self.halos[region].is_some(){return Err("duplicate committed combat halo".into());}
        if halo.partial{self.counts.halo_partial+=1;}
        self.halos[region]=Some(halo);Ok(())
    }
    pub(super) fn commit(&mut self){self.committed=self.counts;}
    pub(super) fn note(&mut self,r:Route,t:Route,accepted:bool,latched:bool){
        if accepted{self.counts.dispatched+=1;}else{
            self.counts.refused+=1;
            if self.pursuits.get(&r.id).is_some_and(|p|p.target==t.id&&p.engaged==Some((r.native,t.native))){
                self.cancel(r.id);
            }
        }
        if latched{self.counts.latched+=1;}
    }
}

/// Immutable, ordered scan geometry computed once at boot, not every capture.
pub(super) fn halo_cells(grid:Grid,region:usize,gates:&[LocalCell])->Vec<(u16,u16)>{
    let mut cells=BTreeSet::new();
    for gate in gates{
        for dx in -HALO_RADIUS..=HALO_RADIUS{for dy in -HALO_RADIUS..=HALO_RADIUS{
            if let(Ok(x),Ok(y))=(u16::try_from(i32::from(gate.x)+dx),u16::try_from(i32::from(gate.y)+dy)){
                cells.insert((x,y));
            }
        }}
    }
    cells.into_iter().filter(|&(x,y)|grid.project(region,LocalCell{x,y}).is_some()).collect()
}
/// Native cell-list reads near actual traversable gates. Never scan all
/// live entities. A bounded incomplete halo is not authoritative for AI.
pub(super) fn observe(engine:&Engine,grid:Grid,region:usize,houses:&[(InternedId,usize)],
    cells:&[(u16,u16)],frame:u64)->Option<Halo>{
    if frame%HALO_INTERVAL!=0{return None;}
    let sim=&engine.runtime().simulation;
    let mut seen=BTreeSet::new();let mut rows=Vec::new();let mut members=0;let mut partial=false;
    'cells: for &(x,y) in cells{
        for member in sim.occupancy().get(x,y).into_iter().flat_map(|c|c.iter()){
            if members==MAX_HALO_MEMBERS{partial=true;break 'cells;}
            members+=1;
            let id=member.entity_id;
            if !seen.insert(id)||!sim.entities().is_live_on_map(id)||sim.object_is_pending_delete(id){continue;}
            let Some(actor)=sim.entities().get(id)else{continue;};
            let Some((_,player))=houses.iter().find(|(house,_)|*house==actor.owner())else{continue;};
            let Some(world)=grid.project(region,LocalCell{x:actor.position.rx(),y:actor.position.ry()})else{continue;};
            let Some(ty)=engine.runtime().resources.rules.object(sim.resolve(actor.type_ref()))else{continue;};
            let ai_ready=*player!=0 && sim.houses().get(&actor.owner()).is_some_and(|h|
                !h.federation_foreign()&&!h.is_human()&&!h.is_defeated()&&!h.multiplay_passive())
                && sim.entities().current_mission(id)==Some(MissionType::Guard)
                && sim.entities().is_locomotor_resting(id)
                && transfer_eligible(engine,actor.owner(),id);
            if rows.len()==MAX_HALO_ROWS{partial=true;break 'cells;}
            rows.push(Row{local_id:id,player:*player,world,ai_ready,sight:ty.sight});
        }
    }
    rows.sort_by_key(|r|r.local_id);
    Some(Halo{frame,partial,rows})
}
fn transfer_eligible(engine:&Engine,owner:InternedId,id:u64)->bool{
    crate::native_probe::transfer::eligible(engine.runtime(),owner,id)
}
/// Native x/y distance expressed in the projected lattice: du²+dv²
/// equals twice the native cell-distance squared. Conservative sight cap.
fn in_contact(a:Row,b:Row)->bool{
    let u=u64::from(a.world.u.abs_diff(b.world.u));
    let v=u64::from(a.world.v.abs_diff(b.world.v));
    let sight=a.sight.clamp(0,6) as u64;
    sight>0 && u*u+v*v<=2*sight*sight
}

impl Book {
    pub(super) fn can_pursue(&self,r:Route,t:Route)->bool{
        !self.ledger.ended()&&!self.ledger.eliminated(r.player)&&!self.ledger.eliminated(t.player)
            && r.player!=t.player && self.players.get(t.player).is_some()
            && !self.travel.active(r.id)&&!self.combat.travelling(r.id)
            && self.actors.get(&r.id).is_some_and(|a|crate::native_probe::transfer::Tank::parse(&a.type_name).is_some())
            && self.travel.can_reach_region(r,t.native.region)
    }
    pub(super) fn start_pursuit(&mut self,r:Route,t:Route,frame:u64,ai:bool)->bool{
        self.start_pursuit_from(r,t,frame,ai,None)
    }
    fn start_pursuit_from(&mut self,r:Route,t:Route,frame:u64,ai:bool,origin:Option<WorldCell>)->bool{
        if self.combat.pursuits.len()>=MAX_PURSUITS || !self.can_pursue(r,t)
            || !self.travel.queue_region_from(r,t.native.region,frame,origin){return false;}
        self.combat.pursuits.insert(r.id,Pursuit{player:r.player,target:t.id,target_player:t.player,
            destination:t.native.region,deadline:frame.saturating_add(MAX_PURSUIT_FRAMES),engaged:None});
        self.combat.counts.started+=1;if ai{self.combat.counts.ai_started+=1;}true
    }
    /// Plan against the last globally committed identity directory. Busy
    /// actors remain fenced until the ongoing native handoff commits.
    pub(super) fn plan_pursuits(&mut self,frame:u64){
        // Mutual pursuits would otherwise swap regions indefinitely.
        // Pick the lower global identity as the stationary rendezvous
        // owner, independent of worker scheduling. Only the peer travels.
        let anchors:BTreeSet<_>=self.combat.pursuits.iter().filter_map(|(&id,p)|
            (id<p.target&&self.combat.pursuits.get(&p.target).is_some_and(|q|q.target==id)).then_some(id)
        ).collect();
        for(id,mut p)in std::mem::take(&mut self.combat.pursuits){
            let r=self.directory.current(id);
            let t=self.directory.current(p.target);
            if r==Err(Error::Busy)||t==Err(Error::Busy){
                self.combat.pursuits.insert(id,p);continue;
            }
            let (r,t)=match(r,t){
                (Ok(r),Ok(t)) if !self.ledger.ended()&&!self.ledger.eliminated(r.player)&&!self.ledger.eliminated(t.player)
                    && r.player==p.player && t.player==p.target_player && frame<=p.deadline=>(r,t),
                (r,_)=>{
                    self.travel.cancel(id);
                    if let Ok(r)=r{if r.player==p.player&&(p.engaged.is_none()||frame<=p.deadline){self.combat.orders[r.native.region].push(Order::Stop(r));}}
                    self.combat.counts.cancelled+=1;continue;
                }
            };
            if r.native.region==t.native.region{
                self.travel.cancel(id);
                if p.engaged!=Some((r.native,t.native)){
                    self.combat.orders[r.native.region].push(Order::Attack(r,t));
                    p.engaged=Some((r.native,t.native));
                    // An engaged attack is no longer a travelling journey.
                    p.deadline=frame.saturating_add(MAX_PURSUIT_FRAMES);
                }
                self.combat.pursuits.insert(id,p);continue;
            }
            if p.engaged.take().is_some(){
                p.deadline=frame.saturating_add(MAX_PURSUIT_FRAMES);
                self.combat.counts.resumed+=1;
                p.destination=r.native.region; // force a fresh route below
            }
            if anchors.contains(&id){
                if self.travel.active(id){
                    self.travel.cancel(id);
                    self.combat.orders[r.native.region].push(Order::Stop(r));
                    self.combat.counts.rendezvous+=1;
                }
                p.destination=r.native.region;
                self.combat.pursuits.insert(id,p);continue;
            }
            if p.destination!=t.native.region{
                self.travel.cancel(id);
                if !self.travel.queue_region(r,t.native.region,frame){
                    self.combat.orders[r.native.region].push(Order::Stop(r));self.combat.counts.cancelled+=1;continue;
                }
                p.destination=t.native.region;
            }else if !self.travel.active(id){
                self.combat.orders[r.native.region].push(Order::Stop(r));self.combat.counts.cancelled+=1;continue;
            }
            self.combat.pursuits.insert(id,p);
        }
    }
    /// Narrow FFA seam contact policy. The loader currently uses no teams.
    /// Choose at most one eligible free AI tank per region per sample, only
    /// an enemy within a conservative native sight-distance cap. No global
    /// fog or strategic AI knowledge is inferred from these internal rows.
    pub(super) fn commit_halos(&mut self,frame:u64)->Result<()>{
        if frame%HALO_INTERVAL!=0{return Ok(());}
        let halos=std::mem::replace(&mut self.combat.halos,(0..self.grid.count()).map(|_|None).collect());
        // Synthetic tests or a non-native Book need not publish any halos.
        if self.profiles.is_empty()&&halos.iter().all(Option::is_none){return Ok(());}
        if halos.iter().any(|h|h.as_ref().is_none_or(|h|h.frame!=frame)){return Err("incomplete combat halo watermark".into());}
        let mut proposals=Vec::new();let mut raids=Vec::new();
        for(region,halo)in halos.iter().enumerate(){
            let halo=halo.as_ref().expect("verified halo");
            if halo.partial{continue;}
            let mut best:Option<((u64,GlobalId,GlobalId),Route,Route,WorldCell)>=None;
            for a in halo.rows.iter().filter(|a|a.ai_ready).take(16){
                let Ok(Some(r))=self.directory.by_native(NativeKey{region,local_id:a.local_id})else{continue;};
                if r.player!=a.player || self.players.get(r.player).is_none_or(|p|p.seat.kind!=SeatKind::Computer){continue;}
                for(peer,remote)in halos.iter().enumerate(){
                    if crate::border::strip(self.grid,region,peer).is_none(){continue;}
                    let remote=remote.as_ref().expect("verified peer");
                    if remote.partial{continue;}
                    for b in remote.rows.iter().filter(|b|b.player!=a.player&&in_contact(*a,**b)){
                        let Ok(Some(t))=self.directory.by_native(NativeKey{region:peer,local_id:b.local_id})else{continue;};
                        if t.player!=b.player||self.combat.active(r.id)||!self.can_pursue(r,t){continue;}
                        let u=u64::from(a.world.u.abs_diff(b.world.u));
                        let v=u64::from(a.world.v.abs_diff(b.world.v));
                        let key=(u*u+v*v,r.id,t.id);
                        if best.as_ref().is_none_or(|(old,_,_,_)|key<*old){best=Some((key,r,t,a.world));}
                    }
                }
            }
            if let Some((_,r,t,origin))=best{proposals.push((r,t,origin));}
            else if frame%STRATEGIC_INTERVAL==0{
                let mut raid:Option<((u32,GlobalId,usize),Route,usize,WorldCell)>=None;
                for a in halo.rows.iter().filter(|a|a.ai_ready).take(16){
                    let Ok(Some(r))=self.directory.by_native(NativeKey{region,local_id:a.local_id})else{continue;};
                    if r.player!=a.player||self.travel.active(r.id)||self.combat.active(r.id)
                        ||self.players.get(r.player).is_none_or(|p|p.seat.kind!=SeatKind::Computer){continue;}
                    let mask=self.ledger.raid_regions(r.player,region);
                    for dest in 0..self.grid.count(){
                        if mask&(1u32<<dest)==0||!self.travel.can_reach_region(r,dest){continue;}
                        let src=self.grid.tile(region).expect("valid owner");
                        let dst=self.grid.tile(dest).expect("valid peer");
                        let key=(src.u.abs_diff(dst.u)+src.v.abs_diff(dst.v),r.id,dest);
                        if raid.as_ref().is_none_or(|(old,_,_,_)|key<*old){raid=Some((key,r,dest,a.world));}
                    }
                }
                if let Some((_,r,dest,origin))=raid{raids.push((r,dest,origin));}
            }
        }
        proposals.sort_by_key(|(r,t,_)|(r.id,t.id));
        if frame<self.limit{
            for(r,t,origin)in proposals{self.start_pursuit_from(r,t,frame+1,true,Some(origin));}
            raids.sort_by_key(|(r,dest,_)|(r.id,*dest));
            for(r,dest,origin)in raids{
                if !self.combat.active(r.id)&&self.travel.queue_region_from(r,dest,frame+1,Some(origin)){
                    self.combat.counts.strategic_raids+=1;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::native_probe::{Candidate,GatePair};

    fn fixture()->(Shared,Route,Route,Route){
        let grid=Grid::new(2,1,32).unwrap();
        let players=roster(&[1,1]).into_iter().map(|seat|Player{
            seat,native_house:format!("House{}",seat.local_slot)}).collect();
        let c=|region,x,y|Candidate{region,tangent:32,depth:0,
            world:grid.project(region,LocalCell{x,y}).unwrap(),local:LocalCell{x,y}};
        let a=c(0,32,32);let b=c(1,32,32);
        let travel=Travel::new(BTreeMap::from([
            ((0,1),vec![GatePair{source:a,destination:b}]),
            ((1,0),vec![GatePair{source:b,destination:a}]),
        ]));
        let initial=vec![Delta{full:true,changes:vec![
            Change{local_id:10,value:Some((Some(0),"MTNK".into()))},
            Change{local_id:11,value:Some((Some(1),"HTNK".into()))}]},
            Delta{full:true,changes:vec![Change{local_id:10,value:Some((Some(2),"LTNK".into()))}]}];
        let proxies=[crate::identity::ProxyBinding{region:1,player:0,native_house:"HumanProxy".into()}];
        let shared=Book::new_with_travel(grid,players,99,100,initial,&proxies,travel).unwrap();
        let route=|region,local_id|lock(&shared).unwrap().directory.by_native(NativeKey{region,local_id}).unwrap().unwrap();
        let r=route(0,10);let ai=route(0,11);let t=route(1,10);
        (shared,r,ai,t)
    }
    #[test]
    fn remote_attack_is_fenced_until_native_owner_matches_then_dispatched_once(){
        let(shared,r,_,t)=fixture();
        let mut b=lock(&shared).unwrap();
        let intent=Intent::Attack{actor:r.id,epoch:r.epoch,target:t.id,target_epoch:t.epoch};
        assert!(matches!(b.resolve(&intent).unwrap().1,NativeIntent::Pursue(..)));
        assert!(b.start_pursuit(r,t,1,false));
        b.plan_pursuits(1);
        assert!(b.combat.take_orders(0).is_empty());
        let tx=b.directory.begin(r.player,r.id,r.epoch,1).unwrap();
        b.plan_pursuits(2);
        assert!(b.combat.active(r.id));assert!(b.combat.take_orders(1).is_empty());
        // Model a verified native transfer receipt, not a native combat test.
        let dest=NativeKey{region:1,local_id:50};
        b.directory.staged(tx,dest).unwrap();b.directory.request_activation(tx).unwrap();
        b.directory.activated(tx,dest).unwrap();
        let route=b.directory.finalized(tx,dest,r.native).unwrap();
        b.actors.get_mut(&r.id).unwrap().route=route;
        b.plan_pursuits(3);
        assert!(!b.travel.active(r.id));
        let orders=b.combat.take_orders(1);
        assert!(matches!(orders.as_slice(),[Order::Attack(x,y)] if *x==route&&*y==t));
        b.plan_pursuits(4);assert!(b.combat.take_orders(1).is_empty());
    }

    #[test]
    fn engaged_target_migrating_again_resumes_pursuit_without_reissuing_each_frame(){
        let(shared,r,_,t)=fixture();
        let mut b=lock(&shared).unwrap();
        assert!(b.start_pursuit(r,t,1,false));
        let tx=b.directory.begin(r.player,r.id,r.epoch,1).unwrap();
        let dst=NativeKey{region:1,local_id:50};
        b.directory.staged(tx,dst).unwrap();b.directory.request_activation(tx).unwrap();
        b.directory.activated(tx,dst).unwrap();
        let moved=b.directory.finalized(tx,dst,r.native).unwrap();
        b.plan_pursuits(2);
        assert!(b.combat.active(r.id));assert!(!b.combat.travelling(r.id));
        assert_eq!(b.combat.take_orders(1).len(),1);
        b.plan_pursuits(3);assert!(b.combat.take_orders(1).is_empty());
        b.directory.add_proxy(crate::identity::ProxyBinding{region:0,player:t.player,native_house:"Other".into()}).unwrap();
        let tx=b.directory.begin(t.player,t.id,t.epoch,0).unwrap();
        let dst=NativeKey{region:0,local_id:77};
        b.directory.staged(tx,dst).unwrap();b.directory.request_activation(tx).unwrap();
        b.directory.activated(tx,dst).unwrap();b.directory.finalized(tx,dst,t.native).unwrap();
        b.plan_pursuits(4);
        assert!(b.combat.travelling(r.id));assert!(b.travel.active(r.id));
        assert_eq!(b.combat.counts.resumed,1);
        assert_eq!(b.directory.current(r.id).unwrap(),moved);
    }
    #[test]
    fn reciprocal_pursuits_choose_one_traveller(){
        let(shared,_,a,b)=fixture();
        let mut book=lock(&shared).unwrap();
        assert!(book.start_pursuit(a,b,1,true));assert!(book.start_pursuit(b,a,1,true));
        book.plan_pursuits(1);
        assert_ne!(book.travel.active(a.id),book.travel.active(b.id));
        let anchor=a.id.min(b.id);
        assert!(!book.travel.active(anchor));
        assert_eq!(book.combat.counts.rendezvous,1);
    }

    #[test]
    fn capture_of_target_cancels_journey_without_attacking_new_owner(){
        let(shared,r,_,t)=fixture();
        let mut b=lock(&shared).unwrap();
        assert!(b.start_pursuit(r,t,1,false));
        b.directory.rebind_owner(t.id,Some(0)).unwrap();
        b.plan_pursuits(2);
        assert!(!b.travel.active(r.id));assert!(!b.combat.active(r.id));
        assert!(matches!(b.combat.take_orders(0).as_slice(),[Order::Stop(x)] if *x==r));
        assert!(b.combat.take_orders(1).is_empty());
        assert!(b.resolve(&Intent::Attack{actor:r.id,epoch:r.epoch,target:t.id,target_epoch:t.epoch}).is_err());
    }

    #[test]
    fn target_transfer_rebinds_to_new_native_identity_not_old_numeric_id(){
        let(shared,r,_,t)=fixture();
        let mut b=lock(&shared).unwrap();
        b.directory.add_proxy(crate::identity::ProxyBinding{
            region:0,player:t.player,native_house:"TargetProxy".into()}).unwrap();
        assert!(b.start_pursuit(r,t,1,false));
        let tx=b.directory.begin(t.player,t.id,t.epoch,0).unwrap();
        b.plan_pursuits(2);assert!(b.combat.take_orders(0).is_empty());
        let dest=NativeKey{region:0,local_id:99};
        b.directory.staged(tx,dest).unwrap();b.directory.request_activation(tx).unwrap();
        b.directory.activated(tx,dest).unwrap();
        let new=b.directory.finalized(tx,dest,t.native).unwrap();
        b.actors.get_mut(&t.id).unwrap().route=new;
        b.plan_pursuits(3);
        assert!(matches!(b.combat.take_orders(0).as_slice(),[Order::Attack(a,b)] if *a==r&&*b==new));
        assert_eq!(new.id,t.id);assert_ne!(new.epoch,t.epoch);
    }

    fn halo(frame:u64,r:Route,world:WorldCell,partial:bool)->Halo{
        Halo{frame,partial,rows:vec![Row{local_id:r.native.local_id,player:r.player,world,ai_ready:true,sight:5}]}
    }
    #[test]
    fn committed_halos_admit_mutual_ai_contact_in_canonical_order(){
        let(shared,_,a,b)=fixture();
        let mut book=lock(&shared).unwrap();
        // Simulate opposite worker completion order.
        book.combat.publish(1,halo(16,b,WorldCell{u:64,v:33},false)).unwrap();
        book.combat.publish(0,halo(16,a,WorldCell{u:63,v:32},false)).unwrap();
        book.commit_halos(16).unwrap();
        assert!(book.combat.active(a.id));assert!(book.combat.active(b.id));
        assert_eq!(book.combat.counts.ai_started,2);
        assert_eq!(book.combat.committed.ai_started,0);
        book.combat.commit();assert_eq!(book.combat.committed.ai_started,2);
    }

    #[test]
    fn partial_halo_cannot_start_ai_contact_and_missing_peer_fails_closed(){
        let(shared,_,a,b)=fixture();
        let mut book=lock(&shared).unwrap();
        book.combat.publish(0,halo(16,a,WorldCell{u:63,v:32},true)).unwrap();
        book.combat.publish(1,halo(16,b,WorldCell{u:64,v:33},false)).unwrap();
        book.commit_halos(16).unwrap();assert!(!book.combat.active(a.id));assert!(!book.combat.active(b.id));
        book.combat.publish(0,halo(32,a,WorldCell{u:63,v:32},false)).unwrap();
        assert!(book.commit_halos(32).is_err());
    }
}
