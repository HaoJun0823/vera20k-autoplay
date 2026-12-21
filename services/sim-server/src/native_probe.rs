// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 11E.3b: disposable native freeze/thaw and staged admission probe, NOT a gameplay handoff.
//! Resolve legal interior gate candidates on two owners, retire a fresh
//! stock test unit on source, and only then construct one on destination.
//! The two native test houses are intentionally different local bindings.
//! The old probe runners are disposable; the joint owner reuses only
//! bounded native lifecycle helpers at committed frame boundaries.

use std::sync::{Arc, OnceLock, mpsc};
use std::time::Duration;
use vera20k_core::sim::runtime::SimRuntime;
use vera20k_core::sim::world::{ConcealOutcome, FrameEffects, PlacementEvidence, TickLane, UninitContext};
use vera20k_core::rules::object_type::ObjectCategory;
use crate::{LoadConfig, load_skirmish};
use crate::topology::{Grid, LocalCell, WorldCell};
use crate::federation::{prepare_with_ready, cancel, finish, validate_grid};

pub mod asynchronous;
pub mod joint;
pub(crate) mod proxy;
pub(crate) mod transfer;

/// Asset-free regression for the real transfer adapter's construction and
/// isolated restoration contract. Not a crossing or scheduling benchmark.
pub fn run_constructor_smoke()->Result<(),String>{
    transfer::constructor_smoke()
}
use vera20k_core::sim::intern::InternedId;

pub const DEPTH: u32 = 32;
pub const PROBE_TYPE: &str = "MTNK";
const WAIT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub region: usize,
    pub tangent: u32,
    /// Distance in lattice positions from the last inside tile position.
    pub depth: u32,
    pub world: WorldCell,
    pub local: LocalCell,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GatePair {
    pub source: Candidate,
    pub destination: Candidate,
}

/// At most one closest accepted candidate per tangent, bounded by pitch*DEPTH
/// lattice positions. The acceptance predicate belongs to the native owner.
/// Search inward, never assume the logical seam itself is playable.
pub fn candidates(grid:Grid, region:usize, peer:usize,
    mut accepts: impl FnMut(LocalCell)->bool) -> Vec<Candidate> {
    if crate::border::strip(grid,region,peer).is_none() { return Vec::new(); }
    let tile=grid.tile(region).expect("validated region");
    let other=grid.tile(peer).expect("validated peer");
    let pitch=grid.pitch();
    let horizontal=tile.v==other.v;
    let positive=if horizontal {other.u>tile.u} else {other.v>tile.v};
    let mut result=Vec::new();
    for tangent in 0..pitch {
        for depth in 0..DEPTH.min(pitch) {
            let normal=if positive {pitch-1-depth} else {depth};
            let (u,v)=if horizontal {(tile.u+normal,tile.v+tangent)}
                else {(tile.u+tangent,tile.v+normal)};
            let world=WorldCell{u,v};
            let Some((owner,local))=grid.unproject(world) else {continue;};
            if owner!=region || !accepts(local) {continue;}
            result.push(Candidate{region,tangent,depth,world,local});
            break;
        }
    }
    result
}

/// Sorted per-owner candidates; pair only equal tangent coordinates.
/// Prefer shallow total inset, then vicinity of seam midpoint.
pub fn pair(grid:Grid, source:&[Candidate], destination:&[Candidate])->Option<GatePair> {
    let mut best:Option<((u32,u32,u32),GatePair)>=None;
    let (mut a,mut b)=(0,0);
    while a<source.len() && b<destination.len() {
        let s=source[a];
        let d=destination[b];
        if s.tangent<d.tangent {a+=1;continue;}
        if s.tangent>d.tangent {b+=1;continue;}
        if crate::border::strip(grid,s.region,d.region).is_some() {
            let key=(s.depth+d.depth,s.tangent.abs_diff(grid.pitch()/2),s.tangent);
            if best.as_ref().is_none_or(|(old,_)|key<*old) {
                best=Some((key,GatePair{source:s,destination:d}));
            }
        }
        a+=1;b+=1;
    }
    best.map(|(_,p)|p)
}

pub(crate) fn accepts(runtime:&SimRuntime, cell:LocalCell)->bool {
    let sim=&runtime.simulation;
    let (x,y)=(cell.x,cell.y);
    if !sim.playfield_bounds().is_some_and(|b|b.contains_geometry_packed(i32::from(x),i32::from(y))) {
        return false;
    }
    let Some(terrain)=sim.resolved_terrain() else {return false;};
    let Some(t)=terrain.cell(x,y) else {return false;};
    // Production API (the deck_bits convenience getter is test-only).
    let ((ground,_),(deck,_))=sim.raw_cell_occupation().occupants_both_at_xy(x,y);
    // Narrow conservative preflight, not a movement-path guarantee.
    t.level==0 && t.slope_type==0 && !t.has_ramp && !t.outside_playfield
        && t.zone_type==0 && !t.ground_walk_blocked && !t.terrain_object_blocks
        && !t.overlay_blocks && !t.has_bridge_deck && t.tube_index.is_none()
        && sim.occupancy().get(x,y).is_none_or(|c|c.is_empty())
        && ground==0 && deck==0
}

#[derive(Debug)]
struct Boot {
    candidates:Vec<Candidate>,
    owner:String,
    strength:i32,
}

fn inspect(runtime:&SimRuntime, grid:Grid, region:usize, peer:usize)->Result<Boot,String> {
    validate_grid(runtime,Some(grid),region)?;
    let sim=&runtime.simulation;
    let owner=sim.session().current_house().ok_or("native probe missing local house")?;
    let object=runtime.resources.rules.object(PROBE_TYPE).ok_or("native probe type unavailable")?;
    if object.category!=ObjectCategory::Vehicle || object.strength<=0 {
        return Err("native probe requires positive-strength stock vehicle type".into());
    }
    Ok(Boot{candidates:candidates(grid,region,peer,|c|accepts(runtime,c)),
        owner:sim.resolve(owner).to_owned(),strength:object.strength})
}

fn spawn(runtime:&mut SimRuntime, gate:Candidate, expected_health:i32)->Result<u64,String> {
    if !accepts(runtime,gate.local) {return Err("native probe gate no longer available".into());}
    let sim=&mut runtime.simulation;
    let owner=sim.session().current_house().ok_or("missing native probe house")?;
    let id=sim.spawn_object_with_map_overlays(PROBE_TYPE,owner,gate.local.x,gate.local.y,64,&runtime.resources.rules)
        .ok_or("native placement refused stock probe")?;
    let (actor,core)=sim.entities().get_with_core(id).ok_or("spawn result has no native record")?;
    if actor.owner()!=owner || sim.resolve(actor.type_ref())!=PROBE_TYPE
        || (actor.position.rx(),actor.position.ry())!=(gate.local.x,gate.local.y)
        || core.health().current()!=expected_health || !sim.entities().is_active(id)
        || !sim.entities().is_live_on_map(id) || !sim.in_logic_vector(id)
        || !sim.occupancy().contains_entity(gate.local.x,gate.local.y,id)
        || sim.object_is_pending_delete(id) {
        return Err("native probe did not become a full-health live marked vehicle".into());
    }
    Ok(id)
}

/// Deliberately narrow transferable evidence. No local interned ID,
/// native pointer, order, relationships, or arbitrary health setter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Snapshot {
    source_id: u64,
    health: i32,
    facing: u8,
    rank: u16,
}

fn snapshot(runtime:&SimRuntime,owner:InternedId,id:u64)->Result<Snapshot,String> {
    let sim=&runtime.simulation;
    let (actor,core)=sim.entities().get_with_core(id).ok_or("probe snapshot missing")?;
    if sim.resolve(actor.type_ref())!=PROBE_TYPE || actor.owner()!=owner
        || !sim.entities().is_object_alive(id) || core.health().current()<=0
        || sim.object_is_pending_delete(id) {
        return Err("unsupported probe snapshot".into());
    }
    let facing=sim.entities().body_facing_byte(id,sim.session().binary_frame())
        .ok_or("missing body facing")?;
    Ok(Snapshot{source_id:id,health:core.health().current(),facing,rank:actor.veterancy.rank()})
}

fn same_payload(runtime:&SimRuntime,owner:InternedId,id:u64,wanted:Snapshot)->Result<(),String> {
    let actual=snapshot(runtime,owner,id)?;
    if actual.health!=wanted.health || actual.rank!=wanted.rank || actual.facing!=wanted.facing {
        return Err("native snapshot fields changed".into());
    }
    Ok(())
}

fn held_isolated(runtime:&SimRuntime,owner:InternedId,gate:Candidate,id:u64,wanted:Snapshot)->Result<(),String> {
    same_payload(runtime,owner,id,wanted)?;
    let sim=&runtime.simulation;
    // is_active() is an *alive* predicate, not on-map execution eligibility.
    if !sim.entities().in_limbo(id) || sim.entities().is_live_on_map(id)
        || sim.in_logic_vector(id) || sim.occupancy().contains_entity(gate.local.x,gate.local.y,id)
        || sim.object_is_pending_delete(id) {
        return Err("held native probe is not isolated from map and logic".into());
    }
    Ok(())
}

fn held(runtime:&SimRuntime,owner:InternedId,gate:Candidate,id:u64,wanted:Snapshot)->Result<(),String> {
    held_isolated(runtime,owner,gate,id,wanted)?;
    if !accepts(runtime,gate.local) {return Err("held native probe gate unavailable".into());}
    Ok(())
}

fn freeze(runtime:&mut SimRuntime,owner:InternedId,gate:Candidate,id:u64,wanted:Snapshot)->Result<(),String> {
    same_payload(runtime,owner,id,wanted)?;
    let result=runtime.simulation.techno_limbo_with_context(id,UninitContext::new(&runtime.resources.rules));
    if result!=ConcealOutcome::Concealed {return Err("native Limbo refused".into());}
    held(runtime,owner,gate,id,wanted)
}

fn reveal(runtime:&mut SimRuntime,owner:InternedId,gate:Candidate,id:u64,wanted:Snapshot)->Result<(),String> {
    held(runtime,owner,gate,id,wanted)?;
    let result=runtime.simulation.reveal_constructed_object_at_height(
        id,gate.local.x,gate.local.y,wanted.facing,0,PlacementEvidence::EvaluateMark,
        &runtime.resources.rules,&mut FrameEffects::default());
    if result!=Some(id) {return Err("native Unlimbo refused same identity".into());}
    same_payload(runtime,owner,id,wanted)?;
    let sim=&runtime.simulation;
    let actor=sim.entities().get(id).ok_or("revealed probe not retained")?;
    if (actor.position.rx(),actor.position.ry())!=(gate.local.x,gate.local.y)
        || sim.entities().in_limbo(id) || !sim.entities().is_live_on_map(id)
        || !sim.in_logic_vector(id) || !sim.occupancy().contains_entity(gate.local.x,gate.local.y,id) {
        return Err("native Unlimbo did not register on map".into());
    }
    Ok(())
}

fn stage(runtime:&mut SimRuntime,owner:InternedId,gate:Candidate,wanted:Snapshot)->Result<u64,String> {
    if !accepts(runtime,gate.local) {return Err("stage gate unavailable".into());}
    let sim=&mut runtime.simulation;
    if sim.houses().get(&owner).is_none() {return Err("missing diagnostic destination binding".into());}
    let id=sim.construct_object_limbo_at_height(PROBE_TYPE,owner,gate.local.x,gate.local.y,
        wanted.facing,0,&runtime.resources.rules,&mut FrameEffects::default())
        .ok_or("destination held construction failed")?;
    held(runtime,owner,gate,id,wanted)?;
    Ok(id)
}

fn discard(runtime:&mut SimRuntime,owner:InternedId,gate:Candidate,id:u64,wanted:Snapshot)->Result<(),String> {
    // A never-admitted constructor is safe to discard even if another
    // entity now occupies the proposed entry cell.
    held_isolated(runtime,owner,gate,id,wanted)?;
    if !runtime.simulation.discard_constructed_limbo(id,&runtime.resources.rules,&mut FrameEffects::default()) {
        return Err("native held constructor discard refused".into());
    }
    let sim=&runtime.simulation;
    if sim.entities().get(id).is_some() || sim.in_logic_vector(id)
        || sim.object_is_pending_delete(id) || sim.occupancy().contains_entity(gate.local.x,gate.local.y,id) {
        return Err("native held constructor still registered after discard".into());
    }
    Ok(())
}


fn advance(runtime:&mut SimRuntime)->Result<(),String> {
    let frame=runtime.advance_frame(&[],vera20k_core::headless_scenario::SIM_TICK_MS,
        TickLane::Ordinary,&mut FrameEffects::default()).map_err(|e|e.to_string())?;
    if !frame.tick.frame_committed || frame.network_waiting || frame.network_failure.is_some()
        || frame.outcome_waiting || frame.trigger_movie_waiting {
        return Err("native probe frame did not commit normally".into());
    }
    Ok(())
}

#[derive(Debug)]
struct Retired {
    id:u64,
    tick:u64,
    health:i32,
    snapshot:Snapshot,
    frozen_tick:u64,
}

fn retire(runtime:&mut SimRuntime, gate:Candidate, id:u64, snapshot:Snapshot, frozen_tick:u64)->Result<Retired,String> {
    // UnInit is destructive and broadcasts pointer expiry; not a reversible
    // freeze. The actor is fresh and the entire world disposable.
    runtime.simulation.uninit_with_context(id,UninitContext::new(&runtime.resources.rules));
    let sim=&runtime.simulation;
    if sim.entities().is_object_alive(id) || sim.entities().is_active(id)
        || sim.entities().is_live_on_map(id) || sim.occupancy().contains_entity(gate.local.x,gate.local.y,id)
        || !sim.object_is_pending_delete(id) {
        return Err("native probe UnInit did not produce inactive pending-delete state".into());
    }
    // Normal production frame-tail drain, never raw EntityStore removal.
    advance(runtime)?;
    let sim=&runtime.simulation;
    if sim.entities().get(id).is_some() || sim.object_is_pending_delete(id)
        || sim.in_logic_vector(id) || sim.occupancy().contains_entity(gate.local.x,gate.local.y,id) {
        return Err("native probe source still registered after committed deletion frame".into());
    }
    Ok(Retired{id,tick:sim.session().tick(),health:snapshot.health,snapshot,frozen_tick})
}

#[derive(Debug)]
struct Arrived {
    id:u64,
    tick:u64,
    health:i32,
    discarded_id:u64,
    staged_tick:u64,
    facing:u8,
    rank:u16,
}

#[derive(Debug)]
pub struct Report {
    pub pair:GatePair,
    pub source_candidates:usize,
    pub destination_candidates:usize,
    pub source_owner:String,
    pub destination_owner:String,
    pub source_id:u64,
    pub destination_id:u64,
    pub source_tick:u64,
    pub destination_tick:u64,
    pub health:i32,
    pub destination_health_after_frame:i32,
    pub source_frozen_tick:u64,
    pub destination_staged_tick:u64,
    pub destination_discarded_id:u64,
    pub facing:u8,
    pub rank:u16,
}

/// Only two disposable native worlds are loaded, each on its existing owner
/// thread seam. A one-shot handshake gates the test, never a live frame loop.
/// Both owner tasks are joined on every startup failure.
pub fn run(loads:Vec<LoadConfig>,grid:Grid)->Result<Report,String> {
    if loads.len()!=grid.count() || loads.len()<2 {return Err("native probe requires matching grid".into());}
    let source=0usize;
    let destination=(1..grid.count()).find(|&r|crate::border::strip(grid,source,r).is_some())
        .ok_or("native probe requires cardinal neighbor")?;
    let mut pick_source=None;
    let mut pick_destination=None;
    for (r,mut load) in loads.into_iter().enumerate() {
        load.passive_local=false;
        if r==source {pick_source=Some(load);}
        else if r==destination {pick_destination=Some(load);}
    }
    let source_load=pick_source.ok_or("missing source load")?;
    let destination_load=pick_destination.ok_or("missing destination load")?;
    let gates=Arc::new(OnceLock::<GatePair>::new());
    let (snapshot_tx,snapshot_rx)=mpsc::sync_channel::<Snapshot>(1);
    let (ready_tx,ready_rx)=mpsc::sync_channel::<()>(1);
    let (retired_tx,retired_rx)=mpsc::sync_channel::<Retired>(1);
    let a_gates=gates.clone();
    let (a,a_boot)=prepare_with_ready(source,move || {
        let mut runtime=load_skirmish(&source_load)?;
        let boot=inspect(&runtime,grid,source,destination)?;
        let strength=boot.strength;
        Ok((move || {
            let pair=*a_gates.get().ok_or("native probe gate not selected")?;
            let owner=runtime.simulation.session().current_house().ok_or("missing probe home")?;
            let id=spawn(&mut runtime,pair.source,strength)?;
            let wanted=snapshot(&runtime,owner,id)?;
            if wanted.health!=strength || wanted.facing!=64 || wanted.rank!=0 {
                return Err("probe requires fresh full-health rookie with specified facing".into());
            }
            // Abort rehearsal: freeze, keep the same native ID across a
            // committed frame, and restore it using ordinary Unlimbo.
            freeze(&mut runtime,owner,pair.source,id,wanted)?;
            advance(&mut runtime)?;
            held(&runtime,owner,pair.source,id,wanted)?;
            let frozen_tick=runtime.simulation.session().tick();
            reveal(&mut runtime,owner,pair.source,id,wanted)?;
            // Real preparation within the disposable probe. No source
            // actor is on the map while waiting for staging.
            freeze(&mut runtime,owner,pair.source,id,wanted)?;
            snapshot_tx.send(wanted).map_err(|_|"destination probe unavailable")?;
            ready_rx.recv_timeout(WAIT).map_err(|e|format!("destination staging: {e}"))?;
            held(&runtime,owner,pair.source,id,wanted)?;
            let retired=retire(&mut runtime,pair.source,id,wanted,frozen_tick)?;
            retired_tx.send(Retired{id:retired.id,tick:retired.tick,health:retired.health,
                snapshot:retired.snapshot,frozen_tick:retired.frozen_tick})
                .map_err(|_|"destination probe ended before retirement receipt")?;
            Ok(retired)
        },boot))
    })?;
    let b_gates=gates.clone();
    let result=prepare_with_ready(destination,move || {
        let mut runtime=load_skirmish(&destination_load)?;
        let boot=inspect(&runtime,grid,destination,source)?;
        let strength=boot.strength;
        Ok((move || {
            let pair=*b_gates.get().ok_or("native probe gate not selected")?;
            let owner=runtime.simulation.session().current_house().ok_or("missing probe home")?;
            let wanted=snapshot_rx.recv_timeout(WAIT).map_err(|e|format!("source snapshot: {e}"))?;
            if wanted.health!=strength || wanted.rank!=0 {return Err("unsupported native snapshot".into());}
            // First reservation is abandoned using the native constructor
            // cancellation path. Then a new local identity is held.
            let discarded_id=stage(&mut runtime,owner,pair.destination,wanted)?;
            discard(&mut runtime,owner,pair.destination,discarded_id,wanted)?;
            let id=stage(&mut runtime,owner,pair.destination,wanted)?;
            if id==discarded_id {return Err("reused discarded native identity".into());}
            advance(&mut runtime)?;
            held(&runtime,owner,pair.destination,id,wanted)?;
            let staged_tick=runtime.simulation.session().tick();
            ready_tx.send(()).map_err(|_|"source probe ended before ready")?;
            let retired=retired_rx.recv_timeout(WAIT).map_err(|e|format!("source retirement: {e}"))?;
            if retired.snapshot!=wanted || retired.id!=wanted.source_id {
                return Err("native retirement receipt does not match staged snapshot".into());
            }
            reveal(&mut runtime,owner,pair.destination,id,wanted)?;
            // Verify registration survives an ordinary destination frame.
            advance(&mut runtime)?;
            let sim=&runtime.simulation;
            let (actor,core)=sim.entities().get_with_core(id).ok_or("destination probe absent after frame")?;
            if !sim.entities().is_active(id) || !sim.entities().is_live_on_map(id) || !sim.in_logic_vector(id)
                || sim.object_is_pending_delete(id) || core.health().current()<=0
                || sim.session().current_house()!=Some(actor.owner()) || sim.resolve(actor.type_ref())!=PROBE_TYPE {
                return Err("destination probe ceased to be active after native frame".into());
            }
            let after=snapshot(&runtime,owner,id)?;
            if after.facing!=wanted.facing || after.rank!=wanted.rank || after.health!=wanted.health {
                return Err("destination snapshot changed after first active frame".into());
            }
            Ok(Arrived{id,tick:sim.session().tick(),health:core.health().current(),
                discarded_id,staged_tick,facing:after.facing,rank:after.rank})
        },boot))
    });
    let (b,b_boot)=match result {Ok(pair)=>pair,Err(e)=>{cancel(vec![a]);return Err(e);}};
    // a and b have different result types; cancel individually.
    let selected=pair(grid,&a_boot.candidates,&b_boot.candidates);
    let Some(selected)=selected.filter(|_|a_boot.strength==b_boot.strength) else {
        cancel(vec![a]);cancel(vec![b]);
        return Err("no matching playable interior gate or type strength mismatch".into());
    };
    if gates.set(selected).is_err() {cancel(vec![a]);cancel(vec![b]);return Err("gate already set".into());}
    let _=a.start.send(());
    let _=b.start.send(());
    let a_result=finish(a.task);
    let b_result=finish(b.task);
    let retired=a_result?;
    let arrived=b_result?;
    Ok(Report{pair:selected,source_candidates:a_boot.candidates.len(),destination_candidates:b_boot.candidates.len(),
        source_owner:a_boot.owner,destination_owner:b_boot.owner,source_id:retired.id,destination_id:arrived.id,
        source_tick:retired.tick,destination_tick:arrived.tick,health:retired.health,
        destination_health_after_frame:arrived.health,
        source_frozen_tick:retired.frozen_tick,destination_staged_tick:arrived.staged_tick,
        destination_discarded_id:arrived.discarded_id,facing:arrived.facing,rank:arrived.rank})
}

#[cfg(test)]
mod tests {
    use super::*;
    use vera20k_core::map::playfield::PlayfieldBounds;

    #[test]
    fn native_margin_requires_interior_gate() {
        let grid=Grid::new(2,1,250).unwrap();
        let bounds=PlayfieldBounds::from_raw_local_size(250,250,[2,4,246,242]);
        let accept=|c:LocalCell|bounds.contains_geometry_packed(i32::from(c.x),i32::from(c.y));
        let a=candidates(grid,0,1,accept);
        let b=candidates(grid,1,0,accept);
        let p=pair(grid,&a,&b).unwrap();
        assert!(p.source.depth>=4 && p.destination.depth>=4);
        assert_eq!(p.source.tangent,p.destination.tangent);
        assert!(accept(p.source.local) && accept(p.destination.local));
        assert!(a.len()<=grid.pitch() as usize && b.len()<=grid.pitch() as usize);
        assert!(!crate::border::strip(grid,0,1).unwrap().contains(p.source.world));
    }

    #[test]
    fn no_pair_on_unavailable_edge_or_disjoint_tangents() {
        let grid=Grid::new(2,2,32).unwrap();
        assert!(candidates(grid,0,3,|_|true).is_empty());
        let a=candidates(grid,0,1,|_|true);
        let b=candidates(grid,1,0,|_|false);
        assert!(pair(grid,&a,&b).is_none());
        let vertical=candidates(grid,2,0,|_|true);
        assert!(!vertical.is_empty());
        assert!(vertical.iter().all(|c|grid.region_at(c.world)==Some(2)));
    }
}
