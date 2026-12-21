// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Opt-in regional authority adapter for real ordinary Bullet impacts.
//! Only ground Techno receiver fragments of a narrow stock profile.
//! No projectile fabrication, remote mutable actors, or damage formula.
use super::*;
use crate::sim::world::damage_consequences::DamageConsequences;
use crate::sim::movement::locomotor::MovementLayer;
use std::collections::BTreeSet;

pub const MAX_NOTES:usize=2048;
pub const MAX_LOCAL_VICTIMS:usize=1024;
const MAX_FRAGMENT_RECEIVERS:usize=4096;
pub const MAX_SPREAD:f64=4.0;

#[derive(Clone,Copy,Debug)]
pub struct Window {
    /// Logical tile Size, not the LocalSize rectangle. Ordered left/right/top/bottom.
    pub size:u32,
    pub padding:u32,
    pub neighbours:[bool;4],
}
impl Window {
    /// Project native lepton coordinates to local logical lattice axes.
    /// Cell centers agree with Grid::project; do not clamp outside points.
    pub fn axes(self,impact:ProjectileCoord)->(i64,i64){
        let n=i64::from(self.size)*256;
        (i64::from(impact.x)-i64::from(impact.y)+n,
         i64::from(impact.x)+i64::from(impact.y)-n-i64::from(self.padding)*1024-512)
    }
    pub fn touches(self,impact:ProjectileCoord,spread:f64)->bool{
        if !self.neighbours.iter().any(|&v|v)||!spread.is_finite()||spread<=0.0{return false;}
        let (u,v)=self.axes(impact);
        let pitch=i64::from(self.size)*512;
        // Conservative transformed cell-sweep + subcell margin.
        let radius=(spread.min(11.0).ceil() as i64+1)*512;
        u>=-radius&&v>=-radius&&u<pitch+radius&&v<pitch+radius
            && ((self.neighbours[0]&&u<radius)||(self.neighbours[1]&&u>=pitch-radius)
            ||(self.neighbours[2]&&v<radius)||(self.neighbours[3]&&v>=pitch-radius))
    }
    pub fn contains(self,impact:ProjectileCoord)->bool{
        let(u,v)=self.axes(impact);let pitch=i64::from(self.size)*512;
        (0..pitch).contains(&u)&&(0..pitch).contains(&v)
    }
    /// A terminal point may be just inside an adjacent logical owner.
    /// Reject outer-map exits and distant points, even at a corner.
    pub fn adjacent_center(self,impact:ProjectileCoord,spread:f64)->bool{
        if self.contains(impact)||!self.touches(impact,spread){return false;}
        let(u,v)=self.axes(impact);let pitch=i64::from(self.size)*512;
        (u>=0||self.neighbours[0])&&(u<pitch||self.neighbours[1])
            &&(v>=0||self.neighbours[2])&&(v<pitch||self.neighbours[3])
            &&(-pitch..2*pitch).contains(&u)&&(-pitch..2*pitch).contains(&v)
    }
}

#[derive(Clone,Debug)]
pub struct Note {
    pub impact:ProjectileCoord,pub damage:i32,pub warhead:String,pub spread_bits:u64,
    /// Both are native source-world identifiers. The server translates
    /// them before forming an inter-owner message.
    pub source_id:u64,pub source_house:Option<InternedId>,
    pub local_victims:Vec<u64>,
}
#[derive(Clone,Debug,Default)]
pub struct Batch {pub notes:Vec<Note>,pub unsupported:u64,pub overflow:bool}
#[derive(Clone,Debug)]
pub struct Journal {window:Window,batch:Batch,credit:Option<CreditScope>}
#[derive(Clone,Debug)]
struct CreditScope {
    house:InternedId,source_type:String,victims:BTreeSet<u64>,awards:Vec<KillAward>,active:Option<u64>,warhead:InternedId,
}
/// Native RecordKill continuation inputs, not an inferred HP/death count.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct KillAward {pub points:i32,pub recipient_cost:i32}
impl Journal {
    pub(super) fn enter_credit_receiver(&mut self,event:&EntityDamageEvent)->bool{
        let Some(c)=self.credit.as_mut()else{return false;};
        if c.active.is_some()||event.attacker_id!=RAD_NO_ATTACKER||event.source_house!=Some(c.house)
            ||event.warhead_ref!=c.warhead||!c.victims.contains(&event.target_id){return false;}
        c.active=Some(event.target_id);true
    }
    pub(super) fn leave_credit_receiver(&mut self){
        if let Some(c)=self.credit.as_mut(){c.active=None;}
    }
    pub(crate) fn credit_source_type(&self,victim:u64,house:InternedId)->Option<&str>{
        self.credit.as_ref().filter(|c|c.house==house&&c.active==Some(victim)&&c.victims.contains(&victim))
            .map(|c|c.source_type.as_str())
    }
    pub(crate) fn observe_kill(&mut self,victim:u64,house:InternedId,award:KillAward){
        if let Some(c)=self.credit.as_mut(){
            if c.house==house&&c.active==Some(victim)&&c.victims.remove(&victim){c.awards.push(award);}
        }
    }
}
impl Journal {
    pub(super) fn foreign_center(&self,impact:ProjectileCoord)->bool{!self.window.contains(impact)}
    pub(super) fn note_unsupported(&mut self,impact:ProjectileCoord,spread:f64,entered:bool){
        if entered&&self.window.touches(impact,spread){self.batch.unsupported+=1;}
    }
    pub(super) fn observe(&mut self,rules:&RuleSet,warhead:&WarheadType,det:&ProjectileDetonation,
        house:Option<InternedId>,damage:i32,entered:bool,receivers:&[AreaDamageReceiver],
        bullet:Option<&crate::sim::projectile::Projectile>){
        if !entered||!self.window.touches(det.impact,warhead.cell_spread_f64){return;}
        // A local terminal point follows 11M.1. A foreign center needs
        // stronger evidence: a real, ordinary unguided Bullet whose native
        // fuse ended its flight, not a collision with region padding, a
        // missing-target expiry or a synthetic immediate detonation.
        let foreign=!self.window.contains(det.impact);
        let foreign_proved=!foreign||(self.window.adjacent_center(det.impact,warhead.cell_spread_f64)
            && foreign_terminal(self.window,det,bullet));
        if !foreign_proved||!supported(rules,warhead,det.impact,damage)
            || !matches!(det.reason,crate::sim::projectile::ProjectileDetonationReason::ReachedTarget|
                crate::sim::projectile::ProjectileDetonationReason::Collision|
                crate::sim::projectile::ProjectileDetonationReason::Fuse|
                crate::sim::projectile::ProjectileDetonationReason::TargetExpired){
            self.batch.unsupported+=1;return;
        }
        if self.batch.notes.len()==MAX_NOTES{self.batch.overflow=true;return;}
        // Record every native source-side candidate (not just deaths), so a
        // migrating victim cannot be struck again by the same logical blast.
        let mut victims=BTreeSet::new();
        for receiver in receivers{
            if let AreaDamageReceiver::Entity(event)=receiver{
                victims.insert(event.target_id);
                if victims.len()>MAX_LOCAL_VICTIMS{self.batch.overflow=true;return;}
            }
        }
        self.batch.notes.push(Note{impact:det.impact,damage,warhead:warhead.id.clone(),
            spread_bits:warhead.cell_spread_f64.to_bits(),source_id:det.source_id,
            source_house:house,local_victims:victims.into_iter().collect()});
    }
}
fn foreign_terminal(window:Window,det:&ProjectileDetonation,
    bullet:Option<&crate::sim::projectile::Projectile>)->bool{
    use crate::sim::projectile::{ProjectileDetonationReason,ProjectileTarget,ProjectileTrajectory};
    matches!(det.reason,ProjectileDetonationReason::Fuse)
        && matches!(det.target,ProjectileTarget::Entity(_)|ProjectileTarget::Cell{..})
        && bullet.is_some_and(|b|b.trajectory()==ProjectileTrajectory::Straight
            && b.guidance().is_none()&&!b.tracks_target()
            && b.target()==det.target&&b.position()==det.impact&&b.source_id()==det.source_id
            && b.payload().installed_weapon().is_some()
            && window.contains(b.launch_origin())&&window.contains(b.launch_target()))
}
fn supported(rules:&RuleSet,w:&WarheadType,impact:ProjectileCoord,damage:i32)->bool{
    // AP/HE stock ground receiver semantics only. Extension-specific
    // area effects, air, terrain, radiation and projectile flights are not
    // emulated by this fragment. A declared unsupported contact is counted.
    !rules.ares()&&!rules.phobos()&&!rules.kratos()
        && matches!(w.id.as_str(),"AP"|"HE")
        && w.cell_spread_f64.is_finite()&&w.cell_spread_f64>0.0&&w.cell_spread_f64<=MAX_SPREAD
        && damage>0&&(0..=512).contains(&impact.z)
        && !w.temporal&&!w.is_locomotor&&!w.parasite&&!w.ivan_bomb&&!w.mind_control
        && !w.radiation&&!w.nuke_maker&&!w.sonic&&!w.causes_delay_kill
}

#[derive(Clone,Debug,Default)]
pub struct FragmentReceipt {pub receiver_records:usize,pub excluded_records:usize,pub retired_receivers:usize,pub awards:Vec<KillAward>}

fn resolve_profile<'a>(rules:&'a RuleSet,warhead:&str,spread_bits:u64,impact:ProjectileCoord,damage:i32)
    ->Result<&'a WarheadType,String>{
    let w=rules.warhead(warhead).ok_or("federation warhead missing")?;
    if w.cell_spread_f64.to_bits()!=spread_bits||!supported(rules,w,impact,damage){
        return Err("federation impact profile mismatch".into());
    }
    Ok(w)
}
/// Offset enumeration is the native stock sweep. Only real, flat, owned
/// playable cells can produce records; never alias or clamp the center.
fn fragment_cells(world:&Simulation,w:&WarheadType,impact:ProjectileCoord)->Result<Vec<(u16,u16,bool)>,String>{
    let bounds=world.playfield_bounds().ok_or("missing impact playfield")?;
    let terrain=world.map.resolved_terrain.as_ref().ok_or("missing impact terrain")?;
    let(rx,ry,..)=projectile_impact_cell(impact);
    let mut result=Vec::new();
    for(dx,dy)in cell_spread::area_damage_cells(w.cell_spread_f64,false){
        let x=i32::from(rx as i16)+i32::from(dx);let y=i32::from(ry as i16)+i32::from(dy);
        if !bounds.contains_geometry_packed(x,y){continue;}
        let(Ok(x),Ok(y))=(u16::try_from(x),u16::try_from(y))else{continue;};
        let Some(t)=terrain.cell(x,y)else{continue;};
        if t.outside_playfield{continue;}
        if t.level!=0||t.slope_type!=0||t.has_ramp||t.has_bridge_deck{
            return Err("unsupported non-flat receiving fragment".into());
        }
        result.push((x,y,dx==0&&dy==0));
    }
    Ok(result)
}
impl Simulation {
    pub fn enable_federation_impacts(&mut self,window:Window){
        self.federation_impacts=Some(Journal{window,batch:Batch::default(),credit:None});
    }
    pub fn take_federation_impacts(&mut self)->Option<Batch>{
        self.federation_impacts.as_mut().map(|j|std::mem::take(&mut j.batch))
    }
    /// Avoid provisioning foreign Houses for empty guard/padding fragments.
    pub fn federation_fragment_has_occupants(&self,rules:&RuleSet,impact:ProjectileCoord,
        damage:i32,warhead:&str,spread_bits:u64)->Result<bool,String>{
        let w=resolve_profile(rules,warhead,spread_bits,impact,damage)?;
        Ok(fragment_cells(self,w,impact)?.into_iter().any(|(x,y,_)|
            self.substrate.occupancy.get(x,y).is_some_and(|c|c.iter_layer(MovementLayer::Ground)
                .any(|m|self.substrate.entities.is_live_on_map(m.entity_id)))))
    }
    /// Apply ground-only native receiver records inside this owner. Local
    /// source is optional and must be proved by the server's global directory.
    /// Do not invoke a new Bullet detonation, native center effects or export.
    pub fn federation_receive_fragment(&mut self,rules:&RuleSet,impact:ProjectileCoord,damage:i32,
        warhead:&str,spread_bits:u64,source_house:Option<InternedId>,source_id:Option<u64>,
        excluded:&BTreeSet<u64>,frame_effects:&mut FrameEffects<'_>)->Result<FragmentReceipt,String>{
        self.federation_receive_fragment_with_credit(rules,impact,damage,warhead,spread_bits,
            source_house,source_id,excluded,None,frame_effects)
    }
    pub fn federation_receive_fragment_with_credit(&mut self,rules:&RuleSet,impact:ProjectileCoord,damage:i32,
        warhead:&str,spread_bits:u64,source_house:Option<InternedId>,source_id:Option<u64>,
        excluded:&BTreeSet<u64>,credit_type:Option<&str>,frame_effects:&mut FrameEffects<'_>)->Result<FragmentReceipt,String>{
        if self.federation_impacts.is_none(){return Err("federation impact lane not enabled".into());}
        let w=resolve_profile(rules,warhead,spread_bits,impact,damage)?;
        let cells=fragment_cells(self,w,impact)?;
        if source_house.is_some_and(|h|self.houses.get(&h).is_none()){
            return Err("unbound fragment source House".into());
        }
        let source=source_id.filter(|&id|self.substrate.entities.is_live_on_map(id)
            && self.substrate.entities.owner_of(id)==source_house).unwrap_or(RAD_NO_ATTACKER);
        let wh=self.interner.intern(warhead);
        let(rx,ry,sub_x,sub_y,z)=projectile_impact_cell(impact);
        let context=combat_aoe::AoEReadContext{
            occupancy:Some(&self.substrate.occupancy),terrain:self.map.resolved_terrain.as_ref(),
            air_impact:Some(combat_aoe::AoEAirImpact{sub_x,sub_y,z_leptons:z}),
            impact_z:z.div_euclid(LEPTONS_PER_LEVEL as i32),
        };
        let Some(mut collector)=combat_aoe::AoECollector::begin_ground_fragment(
            &self.substrate.entities,rx,ry,damage,w,rules,&self.interner,
            self.resolved_rule_handles(),(source,source_house,wh).into(),&context,
            self.session.no_damage(),self.session.truce_harvester_types(rules,&self.interner),
        )else{return Ok(FragmentReceipt::default());};
        for(x,y,center)in cells{
            collector.capture_fragment_cell(x,y,center,&self.substrate.entities,&context);
            if collector.result.receivers.len()>MAX_FRAGMENT_RECEIVERS{
                return Err("federation fragment receiver capacity exceeded".into());
            }
        }
        let before=collector.result.receivers.len();
        collector.result.receivers.retain(|r|match r{
            AreaDamageReceiver::Entity(e)=>!excluded.contains(&e.target_id),
            AreaDamageReceiver::Terrain(_)=>false,
        });
        #[cfg(any(test, feature = "test-support"))]
        collector.result.hits.retain(|event|!excluded.contains(&event.target_id));
        let excluded_records=before-collector.result.receivers.len();
        let aoe=collector.finish(&self.substrate.entities,&context,w);
        let ids:BTreeSet<_>=aoe.receivers.iter().filter_map(|r|match r{
            AreaDamageReceiver::Entity(e)=>Some(e.target_id),_=>None,
        }).collect();
        let receiver_records=aoe.receivers.len();
        // No duplicate XP when the real source is already in this owner.
        if source==RAD_NO_ATTACKER && !rules.npatch_fixes(){
            if let (Some(house),Some(ty))=(source_house,credit_type){
                if stock_credit_type(ty)&&rules.object(ty).is_some_and(|o|o.trainable){
                    let journal=self.federation_impacts.as_mut().expect("enabled impact lane");
                    if journal.credit.is_some(){return Err("nested federation credit scope".into());}
                    journal.credit=Some(CreditScope{house,source_type:ty.to_string(),victims:ids.clone(),awards:vec![],active:None,warhead:wh});
                }
            }
        }
        let mut run=ReceiverRun::default().with_effects(frame_effects);
        let mut effects=DeathEffects::default();let mut pings=Vec::new();
        commit_area_with_dispatch_into(self,&mut run,&aoe.receivers,rules,Some(rules.overlay_registry()),&mut effects,&mut pings);
        // Close the credit scope before deferred/native tail effects. They
        // may destroy other objects but are not this fragment's receivers.
        let awards=self.federation_impacts.as_mut().and_then(|j|j.credit.take())
            .map_or_else(Vec::new,|c|c.awards);
        let receipt=DamageConsequences::immediate(effects,pings,run.finish()).commit(self,rules,frame_effects);
        if receipt.bridge_state_changed(){
            self.publish_trigger_effects([crate::sim::trigger_runtime::TriggerEffect::BridgeStateChanged]);
        }
        let retired_receivers=ids.iter().filter(|&&id|!self.substrate.entities.is_live_on_map(id)
            ||self.object_is_pending_delete(id)).count();
        Ok(FragmentReceipt{receiver_records,excluded_records,retired_receivers,awards})
    }
    /// Pay only a certified native RecordKill award at the current source
    /// owner. The recipient's native rank/promotion sample remains unchanged.
    pub fn federation_award_remote_kill(&mut self,rules:&RuleSet,actor:u64,owner:InternedId,
        type_name:&str,award:KillAward)->bool{
        if self.federation_impacts.is_none()||!stock_credit_type(type_name)||rules.ares()||rules.phobos()
            ||rules.kratos()||rules.npatch_fixes()||award.points<=0||award.recipient_cost<=0
            ||!self.substrate.entities.is_live_on_map(actor)||self.object_is_pending_delete(actor){return false;}
        let Some(e)=self.substrate.entities.get_mut(actor)else{return false;};
        if e.owner()!=owner||self.interner.resolve(e.type_ref())!=type_name
            ||!rules.object(type_name).is_some_and(|o|o.trainable)
            ||e.passenger_role().transporter().is_some(){return false;}
        e.veterancy.award_kill(award.recipient_cost,award.points,true,
            rules.general.veteran_ratio,rules.general.veteran_cap);
        true
    }
}
fn stock_credit_type(ty:&str)->bool{matches!(ty,"MTNK"|"HTNK"|"LTNK"|"TNKD"|"APOC")}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn padded_window_preserves_logical_impact_axes(){
        let plain=Window{size:32,padding:0,neighbours:[true,true,true,true]};
        let padded=Window{padding:8,..plain};
        for x in [0,17,32,47,65]{for y in [0,17,32,47,65]{
            let a=ProjectileCoord::new(x*256+17,y*256+201,37);
            let b=ProjectileCoord::new(a.x+16*256,a.y+16*256,a.z);
            assert_eq!(plain.axes(a),padded.axes(b));
            assert_eq!(plain.contains(a),padded.contains(b));
            assert_eq!(plain.touches(a,2.0),padded.touches(b,2.0));
        }}
    }
    #[test]
    fn window_filters_midfield_and_only_uses_present_neighbours(){
        let w=Window{size:32,padding:0,neighbours:[false,true,false,false]};
        let center=|x,y|ProjectileCoord::new(x*256+128,y*256+128,0);
        assert!(!w.touches(center(32,32),2.0));
        assert!(w.touches(center(47,17),2.0));
        assert!(!w.touches(center(17,47),2.0));
        assert_eq!(w.axes(center(47,17)),(62*256,31*256));
        assert!(w.contains(center(47,17)));
    }
    #[test]
    fn foreign_center_requires_existing_neighbour_and_native_terminal_evidence(){
        use crate::sim::projectile::{ProjectileDetonationReason,ProjectilePayload,
            ProjectileSpawn,ProjectileStore,ProjectileTarget,ProjectileTrajectory,
            ProjectileVelocity,ProjectileVisualState,ProjectileCollisionPolicy,TargetExpiryPolicy};
        let w=Window{size:32,padding:0,neighbours:[false,true,false,false]};
        let point=|x,y|ProjectileCoord::new(x*256+128,y*256+128,0);
        let origin=point(46,17);
        let outside=point(49,16);
        assert!(w.adjacent_center(outside,2.0));
        assert!(!w.adjacent_center(point(16,49),2.0));
        assert!(!w.adjacent_center(point(64,1),2.0));
        // The right/bottom corner cannot spill into a nonexistent row.
        assert!(!w.adjacent_center(point(65,32),2.0));
        let payload=ProjectilePayload::new(40,InternedId::from_index(3),None,false)
            .with_installed_weapon(Some(InternedId::from_index(4)));
        let target=ProjectileTarget::Cell{rx:47,ry:17};
        let mut det=ProjectileDetonation{projectile_id:1,source_id:7,target,
            impact:outside,payload,reason:ProjectileDetonationReason::Fuse};
        assert!(!foreign_terminal(w,&det,None));
        // Store-level synthetic terminal state, not a native battle proof.
        let mut bullets=ProjectileStore::new();
        bullets.spawn_at(1,0,ProjectileSpawn{
            native_unique_id:0,line_trail:None,flat:false,source_id:7,origin,target,
            initial_target_position:point(47,17),payload,speed_leptons_per_frame:64,
            velocity:ProjectileVelocity::new(64,0,0),trajectory:ProjectileTrajectory::Straight,
            guidance:None,visual:ProjectileVisualState::new(0,0,0),
            arm_frames:0,fuse_frames:Some(0),ranged_fuse:false,tracks_target:false,
            target_expiry:TargetExpiryPolicy::Expire,collision:ProjectileCollisionPolicy::NONE,
        },outside);
        let bullet=bullets.get(1);
        assert!(foreign_terminal(w,&det,bullet));
        det.reason=ProjectileDetonationReason::Collision;
        assert!(!foreign_terminal(w,&det,bullet));
        det.reason=ProjectileDetonationReason::Fuse;
        det.target=ProjectileTarget::DummyCell;
        assert!(!foreign_terminal(w,&det,bullet));
        det.target=target;
        det.impact=point(50,16);
        assert!(!foreign_terminal(w,&det,bullet));
    }
    #[test]
    fn fragment_uses_same_native_ground_receiver_and_exclusion(){
        // Existing retail fixture contract: absent local assets skip this
        // integration test. No retail assets are embedded in the branch.
        let Some(retail)=crate::rules::retail_ini_fixture::retail_battle_rules()else{return;};
        let rules=&retail.rules;
        let impact=ProjectileCoord::new(18*256+128,16*256+128,0);
        let w=rules.warhead("HE").expect("stock HE");
        assert!(supported(rules,w,impact,50),"stock ground HE profile");
        let mut world=crate::sim::arena_fixture::rival_arena(rules,1);
        crate::sim::world::intern_rule_type_ids(&mut world.interner,rules);
        world.resolve_type_handles(rules);
        let source=world.spawn_object("MTNK","Americans",10,10,0,rules).unwrap();
        let target=world.spawn_object("HTNK","Russians",18,16,0,rules).unwrap();
        let owner=world.substrate.entities.owner_of(source).unwrap();
        let health=|s:&Simulation|s.substrate.entities.get_with_core(target).unwrap().1.health().current();
        let before=health(&world);
        let mut ordinary=world.clone();
        ordinary.detonate_warhead_at(rules,Some(rules.overlay_registry()),impact,50,w,Some(source),
            &mut FrameEffects::default());
        world.enable_federation_impacts(Window{size:32,padding:0,neighbours:[false,true,false,false]});
        assert!(world.federation_fragment_has_occupants(rules,impact,50,"HE",w.cell_spread_f64.to_bits()).unwrap());
        let receipt=world.federation_receive_fragment(rules,impact,50,"HE",w.cell_spread_f64.to_bits(),
            Some(owner),Some(source),&BTreeSet::new(),&mut FrameEffects::default()).unwrap();
        assert!(receipt.receiver_records>0);
        assert!(health(&world)<before);
        assert_eq!(health(&world),health(&ordinary));
        let after=health(&world);
        let excluded=world.federation_receive_fragment(rules,impact,50,"HE",w.cell_spread_f64.to_bits(),
            Some(owner),Some(source),&BTreeSet::from([target]),&mut FrameEffects::default()).unwrap();
        assert!(excluded.excluded_records>0);
        assert_eq!(health(&world),after);
        assert!(world.take_federation_impacts().unwrap().notes.is_empty(),
            "a received fragment is not a new native Bullet detonation");
    }

    #[test]
    fn remote_credit_is_native_exact_zero_award_and_owner_checked(){
        let Some(retail)=crate::rules::retail_ini_fixture::retail_battle_rules()else{return;};
        let rules=&retail.rules;
        let mut world=crate::sim::arena_fixture::rival_arena(rules,1);
        crate::sim::world::intern_rule_type_ids(&mut world.interner,rules);
        world.resolve_type_handles(rules);
        let source=world.spawn_object("MTNK","Americans",10,10,0,rules).unwrap();
        let victim=world.spawn_object("HTNK","Russians",18,16,0,rules).unwrap();
        let owner=world.substrate.entities.owner_of(source).unwrap();
        let enemy=world.substrate.entities.owner_of(victim).unwrap();
        let impact=ProjectileCoord::new(18*256+128,16*256+128,0);
        let w=rules.warhead("HE").unwrap();
        world.enable_federation_impacts(Window{size:32,padding:0,neighbours:[false,true,false,false]});
        let before=world.substrate.entities.get(source).unwrap().veterancy;
        let receipt=world.federation_receive_fragment_with_credit(rules,impact,100000,"HE",w.cell_spread_f64.to_bits(),
            Some(owner),None,&BTreeSet::new(),Some("MTNK"),&mut FrameEffects::default()).unwrap();
        assert_eq!(receipt.awards.len(),1);
        let award=receipt.awards[0];
        assert!(award.points>0&&award.recipient_cost>0);
        assert_eq!(world.substrate.entities.get(source).unwrap().veterancy,before);
        assert!(!world.federation_award_remote_kill(rules,source,enemy,"MTNK",award));
        assert!(world.federation_award_remote_kill(rules,source,owner,"MTNK",award));
        let mut expected=before;
        expected.award_kill(award.recipient_cost,award.points,true,rules.general.veteran_ratio,rules.general.veteran_cap);
        assert_eq!(world.substrate.entities.get(source).unwrap().veterancy,expected);
    }

    #[test]
    fn receiving_playfield_clips_center_without_clamping_damage(){
        let Some(retail)=crate::rules::retail_ini_fixture::retail_battle_rules()else{return;};
        let rules=&retail.rules;
        let mut world=crate::sim::arena_fixture::rival_arena(rules,2);
        crate::sim::world::intern_rule_type_ids(&mut world.interner,rules);
        world.resolve_type_handles(rules);
        let victim=world.spawn_object("HTNK","Russians",19,16,0,rules).unwrap();
        let owner=world.interner.intern("Americans");
        let w=rules.warhead("HE").unwrap();
        let impact=ProjectileCoord::new(18*256+128,16*256+128,0);
        assert!(supported(rules,w,impact,50));
        let bounds=crate::sim::cell_rect::PlayfieldBounds{
            base:20,off_fc:11,off_100:-128,off_104:128,off_108:256};
        assert!(!bounds.contains_geometry_packed(18,16));
        assert!(bounds.contains_geometry_packed(19,16));
        world.set_playfield_bounds_for_test(Some(bounds));
        world.enable_federation_impacts(Window{size:32,padding:0,neighbours:[true,false,false,false]});
        let cells=fragment_cells(&world,w,impact).unwrap();
        assert!(!cells.iter().any(|&(_,_,center)|center));
        assert!(cells.contains(&(19,16,false)));
        let before=world.substrate.entities.get_with_core(victim).unwrap().1.health().current();
        let receipt=world.federation_receive_fragment(rules,impact,50,"HE",w.cell_spread_f64.to_bits(),
            Some(owner),None,&BTreeSet::new(),&mut FrameEffects::default()).unwrap();
        assert!(receipt.receiver_records>0);
        assert!(world.substrate.entities.get_with_core(victim).unwrap().1.health().current()<before);
    }

}
