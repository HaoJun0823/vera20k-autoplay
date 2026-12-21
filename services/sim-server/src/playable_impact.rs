// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Reliable strict-frame transport for native ground splash fragments.
//! Source emits at frame F; destinations consume after F+1 handoffs,
//! before F+1 ordinary native step. Every packet has exactly one receiver.
use super::*;
use vera20k_core::sim::combat::world_receiver::federation_impact::{self,Window,FragmentReceipt,KillAward};
use vera20k_core::sim::projectile::ProjectileCoord;

const MAX_DEST_PACKETS:usize=8192;
const MAX_CREDITS:usize=8192;

pub(super) fn window(grid:Grid,region:usize)->Window{
    let tile=grid.tile(region).expect("validated region");
    let world=grid.world();
    Window{size:grid.size(),padding:grid.padding(),neighbours:[tile.u>0,tile.u+tile.width<world.width,
        tile.v>0,tile.v+tile.height<world.height]}
}

#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
struct Key {frame:u64,origin:usize,ordinal:usize}
#[derive(Clone,Debug)]
pub(super) struct Packet{
    key:Key,deliver_frame:u64,region:usize,impact:ProjectileCoord,damage:i32,warhead:String,spread_bits:u64,
    player:Option<usize>,source:Option<GlobalId>,source_type:Option<String>,excluded:Arc<[GlobalId]>,
}
#[derive(Debug)]
struct Emission {note:federation_impact::Note,player:Option<usize>}
#[derive(Debug)]
pub(super) struct Sources {notes:Vec<Emission>,unsupported:u64,overflow:bool}
pub(super) fn source_batch(batch:federation_impact::Batch,houses:&[(InternedId,usize)])->Sources{
    Sources{unsupported:batch.unsupported,overflow:batch.overflow,notes:batch.notes.into_iter().map(|mut note|{
        let player=note.source_house.and_then(|owner|houses.iter().find(|(id,_)|*id==owner).map(|(_,p)|*p));
        note.source_house=None;
        Emission{note,player}
    }).collect()}
}

#[derive(Clone,Debug)]
pub(super) struct Receipt {key:Key,receipt:FragmentReceipt,empty:bool}
struct Stage {frame:u64,sources:Sources,received:Vec<Receipt>}
#[derive(Clone,Copy,Debug,PartialEq,Eq,PartialOrd,Ord)]
struct CreditKey {impact:Key,receiver:usize,ordinal:usize}
#[derive(Clone,Debug)]
struct Credit {key:CreditKey,frame:u64,source:GlobalId,player:usize,type_name:String,award:KillAward}
pub(super) struct CreditDelivery {credit:Credit,local_id:u64}
pub(super) struct CreditReceipt {key:CreditKey,applied:bool}
impl CreditDelivery {
    pub(super) fn execute(self,lane:&Lane,engine:&mut Engine)->CreditReceipt{
        let c=self.credit;
        let applied=lane.house(c.player).is_some_and(|owner|{
            let rt=engine.runtime_mut();
            rt.simulation.federation_award_remote_kill(&rt.resources.rules,self.local_id,owner,&c.type_name,c.award)
        });
        CreditReceipt{key:c.key,applied}
    }
}

#[derive(Clone,Copy,Debug,Default)]
pub(super) struct Counts {
    pub emitted:u64,pub unsupported:u64,pub routed:u64,pub delivered:u64,pub empty:u64,
    pub records:u64,pub excluded:u64,pub retired:u64,pub unattributed:u64,pub pending:u64,pub foreign_centers:u64,pub credit_queued:u64,pub credit_applied:u64,pub credit_skipped:u64,pub credit_pending:u64,
}
pub(super) struct Relay {
    pending:Vec<Vec<Packet>>,expected:Vec<Vec<Key>>,
    staged:Vec<Option<Stage>>,
    counts:Counts,pub(super) committed:Counts,
    credit_sources:Vec<BTreeMap<Key,(GlobalId,usize,String)>>,
    credits:Vec<Credit>,credit_ready:Vec<Vec<CreditDelivery>>,
    credit_expected:Vec<Vec<CreditKey>>,credit_frame:u64,
}
impl Relay {
    pub(super) fn new(regions:usize)->Self{Self{
        pending:vec![vec![];regions],expected:vec![vec![];regions],
        staged:(0..regions).map(|_|None).collect(),
        counts:Counts::default(),committed:Counts::default(),
        credit_sources:vec![BTreeMap::new();regions],credits:vec![],
        credit_ready:(0..regions).map(|_|vec![]).collect(),
        credit_expected:vec![vec![];regions],credit_frame:0}}
    fn take(&mut self,region:usize,frame:u64)->Result<Vec<Packet>>{
        if self.pending[region].iter().any(|p|p.deliver_frame!=frame||p.region!=region){
            return Err("impact delivery frame mismatch".into());
        }
        Ok(std::mem::take(&mut self.pending[region]))
    }
    pub(super) fn stage(&mut self,region:usize,frame:u64,sources:Sources,received:Vec<Receipt>)->Result<()>{
        if self.staged[region].is_some(){return Err("duplicate impact stage".into());}
        if received.iter().any(|r|r.receipt.awards.len()>r.receipt.receiver_records){
            return Err("kill award exceeds native receiver count".into());
        }
        if sources.overflow||sources.notes.len()>federation_impact::MAX_NOTES{
            return Err("native impact journal capacity exceeded".into());
        }
        // Exact ordered acknowledgement list; a duplicate, stale, missing
        // or forged packet receipt cannot publish this frame.
        if !self.pending[region].is_empty()||!received.iter().map(|r|r.key).eq(self.expected[region].iter().copied()){
            return Err("incomplete or duplicate impact receipt".into());
        }
        self.staged[region]=Some(Stage{frame,sources,received});
        Ok(())
    }
    pub(super) fn stage_credits(&mut self,region:usize,receipts:Vec<CreditReceipt>)->Result<()>{
        if !self.credit_ready[region].is_empty()||
            !receipts.iter().map(|r|r.key).eq(self.credit_expected[region].iter().copied()){
            return Err("missing or duplicate kill credit receipt".into());
        }
        self.credit_expected[region].clear();
        for receipt in receipts{
            if receipt.applied{self.counts.credit_applied+=1;}else{self.counts.credit_skipped+=1;}
        }
        Ok(())
    }
    /// Metadata only, after lifecycle reconciliation but before fencing new
    /// handoffs. Local victim IDs that survived now have canonical global
    /// identities, including newly born or just transferred units.
    fn commit(&mut self,grid:Grid,directory:&Directory,actors:&BTreeMap<GlobalId,Actor>,frame:u64,required:bool)->Result<()>{
        if !required&&self.staged.iter().all(Option::is_none){return Ok(());}
        if self.staged.iter().any(|s|s.as_ref().is_none_or(|s|s.frame!=frame)){
            return Err("incomplete impact commit watermark".into());
        }
        if self.credit_expected.iter().any(|v|!v.is_empty())||self.credit_ready.iter().any(|v|!v.is_empty()){
            return Err("incomplete kill credit delivery".into());
        }
        for origin in 0..grid.count(){
            let stage=self.staged[origin].take().expect("verified impact stage");
            self.expected[origin].clear();
            self.counts.unsupported+=stage.sources.unsupported;
            for delivered in stage.received{
                self.counts.delivered+=1;
                if delivered.empty{self.counts.empty+=1;}
                self.counts.records+=delivered.receipt.receiver_records as u64;
                self.counts.excluded+=delivered.receipt.excluded_records as u64;
                self.counts.retired+=delivered.receipt.retired_receivers as u64;
                if !delivered.receipt.awards.is_empty(){
                    let (source,player,type_name)=self.credit_sources[origin].get(&delivered.key)
                        .ok_or("unbound native kill award")?.clone();
                    for (ordinal,award) in delivered.receipt.awards.into_iter().enumerate(){
                        if award.points<=0||award.recipient_cost<=0{continue;}
                        if self.credits.len()>=MAX_CREDITS{return Err("native kill credit capacity exceeded".into());}
                        self.credits.push(Credit{key:CreditKey{impact:delivered.key,receiver:origin,ordinal},
                            frame:frame+1,source,player,type_name:type_name.clone(),award});
                        self.counts.credit_queued+=1;
                    }
                }
            }
            self.credit_sources[origin].clear();
            for (ordinal,emission) in stage.sources.notes.into_iter().enumerate(){
                let n=emission.note;
                self.counts.emitted+=1;
                if !window(grid,origin).contains(n.impact){self.counts.foreign_centers+=1;}
                if emission.player.is_none(){self.counts.unattributed+=1;}
                let source=directory.by_native(NativeKey{region:origin,local_id:n.source_id})
                    .map_err(|e|format!("{e:?}"))?.map(|r|r.id);
                let source_type=source.and_then(|id|actors.get(&id))
                    .filter(|a|Some(a.route.player)==emission.player&&crate::native_probe::transfer::Tank::parse(&a.type_name).is_some())
                    .map(|a|a.type_name.clone());
                let mut excluded=BTreeSet::new();
                for id in n.local_victims{
                    if let Some(r)=directory.by_native(NativeKey{region:origin,local_id:id})
                        .map_err(|e|format!("{e:?}"))?{excluded.insert(r.id);}
                }
                let excluded:Arc<[_]>=excluded.into_iter().collect::<Vec<_>>().into();
                for region in recipients(grid,origin,n.impact,n.spread_bits)?{
                    if self.pending[region].len()>=MAX_DEST_PACKETS{return Err("impact destination capacity exceeded".into());}
                    let [x,y,z]=grid.translate_leptons(origin,region,[n.impact.x,n.impact.y,n.impact.z])
                        .ok_or("impact coordinate overflow")?;
                    self.pending[region].push(Packet{key:Key{frame,origin,ordinal},deliver_frame:frame+1,region,
                        impact:ProjectileCoord::new(x,y,z),damage:n.damage,warhead:n.warhead.clone(),
                        spread_bits:n.spread_bits,player:emission.player,source,source_type:source_type.clone(),excluded:excluded.clone()});
                    self.counts.routed+=1;
                }
            }
        }
        for region in 0..grid.count(){
            self.pending[region].sort_by_key(|p|p.key);
            self.expected[region]=self.pending[region].iter().map(|p|p.key).collect();
            self.credit_sources[region]=self.pending[region].iter().filter_map(|p|
                Some((p.key,(p.source?,p.player?,p.source_type.clone()?)))).collect();
        }
        self.counts.pending=self.pending.iter().map(|v|v.len() as u64).sum();
        if self.counts.delivered.checked_add(self.counts.pending)!=Some(self.counts.routed){
            return Err("impact delivery conservation failed".into());
        }
        self.counts.credit_pending=self.credits.len() as u64;
        if self.counts.credit_applied+self.counts.credit_skipped+self.counts.credit_pending!=self.counts.credit_queued{
            return Err("kill credit conservation failed".into());
        }
        self.committed=self.counts;
        Ok(())
    }
}
/// A conservative projection of the native CellSpread sweep, not the
/// damage radius itself. Destination native cell collection is exact.
fn recipients(grid:Grid,origin:usize,impact:ProjectileCoord,spread_bits:u64)->Result<Vec<usize>>{
    let spread=f64::from_bits(spread_bits);
    if !spread.is_finite()||spread<=0.0||spread>federation_impact::MAX_SPREAD{
        return Err("invalid impact radius".into());
    }
    let tile=grid.tile(origin).ok_or("invalid impact origin")?;
    let(u,v)=window(grid,origin).axes(impact);
    let pitch=i64::from(grid.pitch())*256;
    // Core only journals proven adjacent terminal points. Revalidate
    // geometry independently here; source padding is never a destination.
    let w=window(grid,origin);
    if !w.contains(impact)&&!w.adjacent_center(impact,spread){
        return Err("impact center outside eligible emitting neighbourhood".into());
    }
    let u=u+i64::from(tile.u)*256;let v=v+i64::from(tile.v)*256;
    let pad=(spread.ceil() as i64+1)*512;
    Ok((0..grid.count()).filter(|&other|{
        if other==origin{return false;}
        let t=grid.tile(other).expect("validated region");
        let x=i64::from(t.u)*256;let y=i64::from(t.v)*256;
        u+pad>=x&&u-pad<x+pitch&&v+pad>=y&&v-pad<y+pitch
    }).collect())
}

pub(super) struct Delivery {
    packet:Packet,source_local:Option<u64>,excluded:BTreeSet<u64>,profile:Option<HomeProfile>,
}
impl Book {
    pub(super) fn commit_impacts(&mut self,frame:u64)->Result<()>{
        self.relay.commit(self.grid,&self.directory,&self.actors,frame,!self.profiles.is_empty())
    }
    fn impact_native(&self,id:GlobalId)->Option<(usize,NativeKey)>{
        self.travel.post_handoff_native(id).or_else(||self.directory.current(id).ok().map(|r|(r.player,r.native)))
    }
    /// Partition the queued awards once after all handoff phases. Global
    /// identity, current authoritative native key and player must agree.
    pub(super) fn take_credits(shared:&Shared,region:usize,frame:u64)->Result<Vec<CreditDelivery>>{
        let mut b=lock(shared)?;
        if b.relay.credit_frame!=frame{
            let mut credits=std::mem::take(&mut b.relay.credits);
            credits.sort_by_key(|c|c.key);
            for c in credits{
                if c.frame!=frame{return Err("kill credit frame mismatch".into());}
                if let Some((player,key))=b.impact_native(c.source).filter(|(p,_)|*p==c.player){
                    let _=player;
                    b.relay.credit_expected[key.region].push(c.key);
                    b.relay.credit_ready[key.region].push(CreditDelivery{credit:c,local_id:key.local_id});
                }else{b.relay.counts.credit_skipped+=1;}
            }
            b.relay.credit_frame=frame;
        }
        Ok(std::mem::take(&mut b.relay.credit_ready[region]))
    }
    pub(super) fn take_impacts(shared:&Shared,region:usize,frame:u64)->Result<Vec<Delivery>>{
        let mut b=lock(shared)?;
        let packets=b.relay.take(region,frame)?;
        packets.into_iter().map(|packet|{
            let source_local=packet.source.and_then(|id|b.impact_native(id))
                .filter(|(player,key)|Some(*player)==packet.player&&key.region==region).map(|(_,key)|key.local_id);
            let excluded=packet.excluded.iter().filter_map(|&id|b.impact_native(id))
                .filter(|(_,key)|key.region==region).map(|(_,key)|key.local_id).collect();
            let profile=packet.player.map(|player|b.profiles.get(&player).cloned().ok_or("missing impact House profile")).transpose()?;
            Ok(Delivery{packet,source_local,excluded,profile})
        }).collect()
    }
}
impl Delivery {
    pub(super) fn execute(self,lane:&mut Lane,engine:&mut Engine)->Result<Receipt>{
        let packet=self.packet;
        let runtime=engine.runtime();
        if !runtime.simulation.federation_fragment_has_occupants(&runtime.resources.rules,packet.impact,
            packet.damage,&packet.warhead,packet.spread_bits)?{
            return Ok(Receipt{key:packet.key,receipt:FragmentReceipt::default(),empty:true});
        }
        // Reuse the same owner-local lazy foreign House infrastructure as
        // actor travel. No foreign wallet is copied and no duplicate actor.
        let house=match packet.player{
            Some(player)=>Some(lane.ensure_proxy(engine,player,self.profile.ok_or("missing impact profile")?)?),
            None=>None,
        };
        let runtime=engine.runtime_mut();
        let receipt=runtime.simulation.federation_receive_fragment_with_credit(&runtime.resources.rules,packet.impact,
            packet.damage,&packet.warhead,packet.spread_bits,house,self.source_local,&self.excluded,packet.source_type.as_deref(),
            &mut vera20k_core::sim::world::FrameEffects::default())?;
        let empty=receipt.receiver_records==0;
        Ok(Receipt{key:packet.key,receipt,empty})
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    fn center(x:i32,y:i32)->ProjectileCoord{ProjectileCoord::new(x*256+128,y*256+128,0)}
    fn fixture()->(Shared,Route){
        let grid=Grid::new(2,1,32).unwrap();
        let players=roster(&[1,1]).into_iter().map(|seat|Player{
            seat,native_house:format!("House{}",seat.local_slot)}).collect();
        let initial=vec![Delta{full:true,changes:vec![
            Change{local_id:10,value:Some((Some(0),"MTNK".into()))}]},
            Delta{full:true,changes:vec![Change{local_id:10,value:Some((Some(2),"HTNK".into()))}]}];
        let proxies=[crate::identity::ProxyBinding{region:1,player:0,native_house:"HumanProxy".into()}];
        let shared=Book::new_with_travel(grid,players,99,100,initial,&proxies,Travel::default()).unwrap();
        let r=lock(&shared).unwrap().directory.by_native(NativeKey{region:0,local_id:10}).unwrap().unwrap();
        (shared,r)
    }
    fn empty()->Sources{Sources{notes:vec![],unsupported:0,overflow:false}}
    fn emitted(id:u64)->Sources{Sources{unsupported:0,overflow:false,notes:vec![Emission{
        player:None,note:federation_impact::Note{impact:center(47,17),damage:100,warhead:"HE".into(),
            spread_bits:2.0f64.to_bits(),source_id:0,source_house:None,local_victims:vec![id]}
    }]}}
    #[test]
    fn conservative_fanout_reaches_cardinal_and_diagonal_without_source(){
        let grid=Grid::new(2,2,32).unwrap();
        assert_eq!(recipients(grid,0,center(32,32),2.0f64.to_bits()).unwrap(),Vec::<usize>::new());
        assert_eq!(recipients(grid,0,center(47,17),2.0f64.to_bits()).unwrap(),vec![1]);
        assert_eq!(recipients(grid,0,center(63,32),2.0f64.to_bits()).unwrap(),vec![1,2,3]);
        assert!(recipients(grid,0,center(47,17),f64::NAN.to_bits()).is_err());
    }
    #[test]
    fn foreign_terminal_center_routes_to_real_owner_only(){
        let grid=Grid::new(2,1,32).unwrap();
        let impact=center(49,16);
        assert_eq!(recipients(grid,0,impact,2.0f64.to_bits()).unwrap(),vec![1]);
        let [x,y,z]=grid.translate_leptons(0,1,[impact.x,impact.y,impact.z]).unwrap();
        assert!(window(grid,1).contains(ProjectileCoord::new(x,y,z)));
        assert_eq!(ProjectileCoord::new(x,y,z),center(17,48));
        assert!(recipients(grid,0,center(16,49),2.0f64.to_bits()).is_err());
        assert!(recipients(grid,0,center(65,32),2.0f64.to_bits()).is_err());
    }
    #[test]
    fn foreign_center_uses_same_exact_next_frame_receipt(){
        let(shared,r)=fixture();
        let mut source=emitted(r.native.local_id);
        source.notes[0].note.impact=center(49,16);
        {
            let mut b=lock(&shared).unwrap();
            b.relay.stage(0,1,source,vec![]).unwrap();
            b.relay.stage(1,1,empty(),vec![]).unwrap();
            b.commit_impacts(1).unwrap();
            assert_eq!(b.relay.committed.foreign_centers,1);
            assert_eq!(b.relay.committed.pending,1);
        }
        assert!(Book::take_impacts(&shared,0,2).unwrap().is_empty());
        let deliveries=Book::take_impacts(&shared,1,2).unwrap();
        assert_eq!(deliveries.len(),1);
        assert!(window(Grid::new(2,1,32).unwrap(),1).contains(deliveries[0].packet.impact));
        let receipt=Receipt{key:deliveries[0].packet.key,receipt:FragmentReceipt::default(),empty:true};
        let mut b=lock(&shared).unwrap();
        b.relay.stage(0,2,empty(),vec![]).unwrap();
        b.relay.stage(1,2,empty(),vec![receipt]).unwrap();
        b.commit_impacts(2).unwrap();
        assert_eq!(b.relay.committed.delivered,1);
        assert_eq!(b.relay.committed.pending,0);
        assert_eq!(b.relay.committed.foreign_centers,1);
    }
    #[test]
    fn exact_delivery_once_and_handoff_exclusion_follows_global_id(){
        let(shared,r)=fixture();
        {
            let mut b=lock(&shared).unwrap();
            b.relay.stage(1,1,empty(),vec![]).unwrap();
            b.relay.stage(0,1,emitted(r.native.local_id),vec![]).unwrap();
            b.commit_impacts(1).unwrap();
            assert_eq!(b.relay.committed.routed,1);
            // Model the certified handoff before delivery. Local IDs 10
            // in the two worlds are unrelated; the moved victim becomes 50.
            let tx=b.directory.begin(r.player,r.id,r.epoch,1).unwrap();
            let dst=NativeKey{region:1,local_id:50};
            b.directory.staged(tx,dst).unwrap();
            b.directory.request_activation(tx).unwrap();
            b.directory.activated(tx,dst).unwrap();
            b.directory.finalized(tx,dst,r.native).unwrap();
        }
        let deliveries=Book::take_impacts(&shared,1,2).unwrap();
        assert_eq!(deliveries.len(),1);
        let delivery=&deliveries[0];
        assert_eq!(delivery.excluded,BTreeSet::from([50]));
        assert!(!delivery.excluded.contains(&10));
        assert_eq!(delivery.packet.impact,center(15,49));
        assert!(Book::take_impacts(&shared,1,2).unwrap().is_empty());
        let receipt=Receipt{key:delivery.packet.key,receipt:FragmentReceipt{receiver_records:0,excluded_records:1,retired_receivers:0,awards:vec![]},empty:true};
        let mut b=lock(&shared).unwrap();
        assert!(b.relay.stage(1,2,empty(),vec![receipt.clone(),receipt.clone()]).is_err());
        assert!(b.relay.stage(1,2,empty(),vec![]).is_err());
        b.relay.stage(1,2,empty(),vec![receipt]).unwrap();
        b.relay.stage(0,2,empty(),vec![]).unwrap();
        b.commit_impacts(2).unwrap();
        assert_eq!(b.relay.committed.delivered,1);
        assert_eq!(b.relay.committed.excluded,1);
        assert_eq!(b.relay.committed.pending,0);
    }
    #[test]
    fn native_award_is_routed_once_to_current_source_owner(){
        let(shared,r)=fixture();
        let mut source=emitted(99);
        source.notes[0].player=Some(r.player);
        source.notes[0].note.source_id=r.native.local_id;
        let mut b=lock(&shared).unwrap();
        b.relay.stage(0,1,source,vec![]).unwrap();
        b.relay.stage(1,1,empty(),vec![]).unwrap();
        b.commit_impacts(1).unwrap();
        let packet=b.relay.take(1,2).unwrap().pop().unwrap();
        assert_eq!(packet.source,Some(r.id));assert_eq!(packet.source_type.as_deref(),Some("MTNK"));
        let receipt=Receipt{key:packet.key,empty:false,receipt:FragmentReceipt{
            receiver_records:1,retired_receivers:1,excluded_records:0,
            awards:vec![KillAward{points:900,recipient_cost:700}]}};
        b.relay.stage(0,2,empty(),vec![]).unwrap();
        b.relay.stage(1,2,empty(),vec![receipt]).unwrap();
        b.commit_impacts(2).unwrap();
        assert_eq!(b.relay.committed.credit_pending,1);
        let tx=b.directory.begin(r.player,r.id,r.epoch,1).unwrap();
        let dst=NativeKey{region:1,local_id:99};
        b.directory.staged(tx,dst).unwrap();b.directory.request_activation(tx).unwrap();
        b.directory.activated(tx,dst).unwrap();b.directory.finalized(tx,dst,r.native).unwrap();
        drop(b);
        assert!(Book::take_credits(&shared,0,3).unwrap().is_empty());
        let mut credits=Book::take_credits(&shared,1,3).unwrap();
        assert_eq!(credits.len(),1);
        let c=credits.pop().unwrap();
        assert_eq!(c.local_id,99);assert_eq!(c.credit.source,r.id);
        assert_eq!(c.credit.award.points,900);
        assert!(Book::take_credits(&shared,1,3).unwrap().is_empty());
        let mut b=lock(&shared).unwrap();
        assert!(b.relay.stage_credits(1,vec![]).is_err());
        let ack=||CreditReceipt{key:c.credit.key,applied:true};
        assert!(b.relay.stage_credits(1,vec![ack(),ack()]).is_err());
        b.relay.stage_credits(1,vec![ack()]).unwrap();
        assert!(b.relay.stage_credits(1,vec![ack()]).is_err());
        b.relay.stage(0,3,empty(),vec![]).unwrap();
        b.relay.stage(1,3,empty(),vec![]).unwrap();
        b.commit_impacts(3).unwrap();
        assert_eq!(b.relay.committed.credit_applied,1);
        assert_eq!(b.relay.committed.credit_pending,0);
    }
    #[test]
    fn overflow_and_incomplete_watermark_refused(){
        let(shared,_)=fixture();
        let mut b=lock(&shared).unwrap();
        assert!(b.relay.stage(0,1,Sources{overflow:true,..empty()},vec![]).is_err());
        b.relay.stage(0,1,empty(),vec![]).unwrap();
        assert!(b.commit_impacts(1).is_err());
    }
    #[test]
    fn force_fire_only_routes_real_local_cell(){
        let(shared,r)=fixture();let b=lock(&shared).unwrap();
        let target=b.grid.project(0,LocalCell{x:32,y:32}).unwrap();
        assert!(matches!(b.resolve(&Intent::ForceAttackCell{actor:r.id,epoch:r.epoch,target}).unwrap().1,
            NativeIntent::ForceAttackCell(..)));
        let target=b.grid.project(1,LocalCell{x:32,y:32}).unwrap();
        assert!(b.resolve(&Intent::ForceAttackCell{actor:r.id,epoch:r.epoch,target}).is_err());
    }
}
