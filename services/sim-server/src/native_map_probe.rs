// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Real retail bootstrap, single native stock oracle, region projection and
//! publication at sampled committed frontiers. Not a partitioned match/timer.
use std::{fmt::{self,Write as _},fs::File,io::{BufWriter,Write},collections::hash_map::DefaultHasher,hash::Hasher,path::Path};
use vera20k_core::{
    map::resolved_terrain::ResolvedTerrainGrid,
    sim::world::{Simulation,native_map::{NativeMapFrame,NativeMapCell}},
};
use crate::{LoadConfig,engine::{self,Engine},host::Driver,session,
    native_map_partition::{CellLookup,NativeMapPartition,Publication},world_ownership::WorldOwnership};

#[derive(Debug,Clone,Copy)]
pub struct MapProbeConfig {
    pub cols:u16,
    pub rows:u16,
    pub halo:u16,
    pub interval:u64,
}

struct Fnv(u64);
impl fmt::Write for Fnv{
    fn write_str(&mut self,text:&str)->fmt::Result{
        for byte in text.bytes(){self.0^=u64::from(byte);self.0=self.0.wrapping_mul(0x100000001b3);}
        Ok(())
    }
}
fn digest(value:&impl fmt::Debug)->u64{
    let mut h=Fnv(0xcbf29ce484222325);
    write!(&mut h,"{value:?}").expect("infallible diagnostic digest");
    h.0
}

fn checked_capture(sim:&Simulation)->Result<NativeMapFrame,String>{
    let before=sim.state_hash();
    let dummy=sim.resolved_terrain().ok_or("missing terrain")?.shared_cell_dummy().snapshot();
    let result=sim.federation_capture_native_map()?;
    if sim.state_hash()!=before || sim.resolved_terrain().ok_or("missing terrain")?.shared_cell_dummy().snapshot()!=dummy {
        return Err("native map extraction mutated original authority or fallback".into());
    }
    Ok(result)
}

fn file(dir:&Path,name:&str,header:&str)->std::io::Result<BufWriter<File>>{
    let mut out=BufWriter::new(File::create(dir.join(name))?);
    writeln!(out,"{header}")?;
    Ok(out)
}
fn optional<T:ToString>(v:Option<T>)->String{v.map(|x|x.to_string()).unwrap_or_default()}

struct Evidence{
    source:BufWriter<File>,
    owned:BufWriter<File>,
    halos:BufWriter<File>,
    summaries:BufWriter<File>,
    changes:BufWriter<File>,
    queries:BufWriter<File>,
    tubes:BufWriter<File>,
    bridges:BufWriter<File>,
    waypoints:BufWriter<File>,
    occupants:BufWriter<File>,
    anchors:BufWriter<File>,
    dictionary:BufWriter<File>,
    animations:BufWriter<File>,
    fringe:BufWriter<File>,
}

impl Evidence{
    fn new(dir:&Path)->std::io::Result<Self>{
        Ok(Self{
            source:file(dir,"source-cells.csv","frame,index,x,y,digest,tile,subtile,level,slope,land,zone,outside,bridge_flags,bridge_deck,retained_flags,raw_tube,overlay,overlay_data,smudge,ground_bits,deck_bits,occupants,dynamic_tile,path_ground,path_bridge,native_zone_rows,hidden_count,air_slot,reservation_mask")?,
            owned:file(dir,"owner-cells.csv","frame,owner,index,revision,digest")?,
            halos:file(dir,"halo-cells.csv","frame,subscriber,owner,index,revision,digest")?,
            summaries:file(dir,"frontiers.csv","frame,source_hash,allocated,owner_cells,halo_cells,changed_cells,halo_writes,globals_revision,globals_changed,source_globals,partition_globals,tubes,bridges,waypoints,tile_animations,houses,source_objects,source_trigger_hash,dictionary_names,fringe_cells")?,
            changes:file(dir,"publications.csv","frame,owner,index,prior_revision,revision,halo_writes")?,
            queries:file(dir,"queries.csv","frame,requester,raw_x,raw_y,native_index,route,owner,revision")?,
            tubes:file(dir,"tubes.csv","frame,id,numeric_id,entry_x,entry_y,exit_x,exit_y,direction,path_steps,digest")?,
            bridges:file(dir,"bridges.csv","frame,id,ax,ay,bx,by,active,high")?,
            waypoints:file(dir,"waypoints.csv","frame,index,x,y")?,
            occupants:file(dir,"occupants.csv","frame,cell_index,ordinal,stable_id,layer,sub_cell,building")?,
            anchors:file(dir,"anchors.csv","frame,stable_id,x,y,live,limbo,anchor_owner")?,
            dictionary:file(dir,"dictionary.csv","frame,index,name")?,
            animations:file(dir,"tile-animations.csv","frame,id,x,y,name,world_x,world_y,world_z,z_adjust")?,
            fringe:file(dir,"fringe.csv","frame,x,y,digest,ground_bits,deck_bits,occupants,hidden_count,air_slot,reservation_mask")?,
        })
    }

    fn source_cell(&mut self,tick:u64,cell:&NativeMapCell)->std::io::Result<()>{
        let t=&cell.terrain;
        let stack=cell.native_nonbridge_zones.map(|rows|rows.map(optional).join(":")).unwrap_or_default();
        writeln!(self.source,"{tick},{},{},{},{:016x},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            cell.storage_index,t.rx,t.ry,digest(cell),t.final_tile_index,t.final_sub_tile,t.level,t.slope_type,t.land_type,t.zone_type,
            t.outside_playfield,t.bridge_flags(),optional(t.bridge_deck_level_if_any()),optional(cell.retained_bridge_flags),
            cell.raw_tube_index,optional(cell.overlay.and_then(|v|v.overlay_id)),optional(cell.overlay.map(|v|v.overlay_data)),
            optional(cell.smudge.and_then(|v|v.type_id)),cell.raw_ground.0,cell.raw_deck.0,cell.occupants.len(),
            cell.dynamic_terrain.is_some(),optional(cell.path.map(|p|p.ground_walkable)),
            optional(cell.path.map(|p|p.bridge_walkable)),stack,cell.hidden_count,optional(cell.air_slot),cell.base_reservation_mask)?;
        for (ordinal,o) in cell.occupants.iter().enumerate(){
            writeln!(self.occupants,"{tick},{},{ordinal},{},{:?},{},{}",cell.storage_index,o.stable_id,o.layer,optional(o.sub_cell),o.building)?;
        }
        Ok(())
    }

    fn query(&mut self,terrain:&ResolvedTerrainGrid,map:&NativeMapPartition,requester:u16,raw:(i16,i16))->Result<(),String>{
        let native=terrain.native_fixed_cell_index(raw.0,raw.1);
        let (route,owner,revision,index)=match map.regions()[usize::from(requester)].lookup(raw){
            CellLookup::Owned(cell)=>("owned",Some(requester),Some(cell.revision),Some(cell.value.storage_index)),
            CellLookup::Halo{owner,cell}=>("halo",Some(owner),Some(cell.revision),Some(cell.value.storage_index)),
            CellLookup::Remote{owner,coord}=>{
                let (_,cell)=map.owned_at(coord).ok_or("remote route missing native cell")?;
                ("remote",Some(owner),None,Some(cell.value.storage_index))
            },
            CellLookup::GlobalDummy=>("global_dummy",None,None,None),
        };
        if native!=index{return Err(format!("native query differs at {raw:?} for owner {requester}"));}
        writeln!(self.queries,"{},{requester},{},{},{},{route},{},{}",map.frontier(),raw.0,raw.1,
            optional(native),optional(owner),optional(revision)).map_err(|e|e.to_string())
    }

    fn verify_queries(&mut self,sim:&Simulation,map:&NativeMapPartition,frame:&NativeMapFrame)->Result<(),String>{
        let terrain=sim.resolved_terrain().ok_or("missing source terrain")?;
        let side=terrain.cell_grid().side() as i16;
        // Verify EVERY physical storage coordinate and a fixed-stride alias
        // against the real native index lookup, including sparse holes.
        let mut missing=None;
        for y in 0..frame.height{for x in 0..frame.width{
            for raw in [(x as i16,y as i16),(x as i16-side,y as i16+1)] {
                let native=terrain.native_fixed_cell_index(raw.0,raw.1);
                let partition=map.canonical_owner(raw).and_then(|(coord,_)|map.owned_at(coord).map(|(_,cell)|cell.value.storage_index));
                if native!=partition{return Err(format!("native allocation/alias mismatch at {raw:?}"));}
            }
            if missing.is_none() && terrain.native_fixed_cell_index(x as i16,y as i16).is_none(){missing=Some((x as i16,y as i16));}
        }}
        for region in map.regions(){
            let owner=region.owner();
            if let Some(cell)=region.owned().next(){
                let (x,y)=cell.value.coord();
                self.query(terrain,map,owner,(x as i16,y as i16))?;
                self.query(terrain,map,owner,(x as i16-side,y as i16+1))?;
            }
            if let Some((&(x,y),_))=region.halo().next(){self.query(terrain,map,owner,(x as i16,y as i16))?;}
            // Sample a truly remote allocated cell, if a region has one. A
            // large halo on a tiny map can legitimately cover the entire map.
            let remote=map.regions().iter().filter(|r|r.owner()!=owner).find_map(|r|{
                [r.owned().next(),r.owned().next_back()].into_iter().flatten().find_map(|c|{
                    let (x,y)=c.value.coord();
                    let raw=(x as i16,y as i16);
                    matches!(region.lookup(raw),CellLookup::Remote{..}).then_some(raw)
                })
            });
            if let Some(raw)=remote{self.query(terrain,map,owner,raw)?;}
            if let Some(raw)=missing{self.query(terrain,map,owner,raw)?;}
            self.query(terrain,map,owner,(-1,-1))?;
        }
        Ok(())
    }

    fn checkpoint(&mut self,sim:&Simulation,map:&NativeMapPartition,frame:&NativeMapFrame,publi:Option<&Publication>)->Result<(),String>{
        map.verify_observation(frame)?;
        let tick=frame.tick;
        let mut owned=0;
        let mut halos=0;
        let before=sim.state_hash();
        let dummy=sim.resolved_terrain().ok_or("missing terrain")?.shared_cell_dummy().snapshot();
        self.verify_queries(sim,map,frame)?;
        if sim.state_hash()!=before || sim.resolved_terrain().ok_or("missing terrain")?.shared_cell_dummy().snapshot()!=dummy {
            return Err("native map diagnostic changed the source".into());
        }
        // Keep all IO in one error conversion boundary.
        (||->std::io::Result<()>{
            for cell in &frame.cells {self.source_cell(tick,cell)?;}
            for region in map.regions(){
                for cell in region.owned(){
                    owned+=1;
                    writeln!(self.owned,"{tick},{},{},{},{:016x}",region.owner(),cell.value.storage_index,cell.revision,digest(&cell.value))?;
                }
                for (&coord,cell) in region.halo(){
                    halos+=1;
                    let owner=map.owned_at(coord).expect("verified owner").0;
                    writeln!(self.halos,"{tick},{},{owner},{},{},{:016x}",region.owner(),cell.value.storage_index,cell.revision,digest(&cell.value))?;
                }
            }
            let mut halo_writes=0;
            let mut changed=0;
            if let Some(publication)=publi{
                for receipt in &publication.cells{
                    changed+=1;
                    halo_writes+=receipt.halo_writes;
                    writeln!(self.changes,"{tick},{},{},{},{},{}",receipt.owner,receipt.index,
                        receipt.previous_revision,receipt.revision,receipt.halo_writes)?;
                }
            }
            for (id,tube) in frame.globals.tubes.iter().enumerate(){
                let fact=&tube.fact;
                let steps=fact.path_steps.iter().map(ToString::to_string).collect::<Vec<_>>().join(":");
                writeln!(self.tubes,"{tick},{id},{},{},{},{},{},{},{},{:016x}",optional(tube.numeric_id),
                    fact.entry.0,fact.entry.1,fact.exit.0,fact.exit.1,fact.direction,steps,digest(tube))?;
            }
            for (id,b) in frame.globals.bridge_endpoints.iter().enumerate(){
                writeln!(self.bridges,"{tick},{id},{},{},{},{},{},{}",b.endpoint_a.0,b.endpoint_a.1,b.endpoint_b.0,b.endpoint_b.1,b.active,b.is_high())?;
            }
            for &(index,(x,y)) in &frame.globals.waypoints {writeln!(self.waypoints,"{tick},{index},{x},{y}")?;}
            let quote=|s:&str|format!("\"{}\"",s.replace('"',"\"\""));
            for (index,name) in frame.globals.dictionary.iter().enumerate(){
                writeln!(self.dictionary,"{tick},{index},{}",quote(name))?;
            }
            for (id,anim) in frame.globals.tile_animations.iter().enumerate(){
                writeln!(self.animations,"{tick},{id},{},{},{},{},{},{},{}",anim.rx,anim.ry,
                    quote(&anim.anim_name),anim.world_x,anim.world_y,anim.world_z,anim.z_adjust)?;
            }
            for f in &frame.globals.fringe{
                writeln!(self.fringe,"{tick},{},{},{:016x},{},{},{},{},{},{}",f.coord.0,f.coord.1,digest(f),
                    f.raw_ground.0,f.raw_deck.0,f.occupants.len(),f.hidden_count,optional(f.air_slot),f.base_reservation_mask)?;
            }
            for (id,actor) in sim.entities().iter_sorted(){
                let (x,y)=(actor.position.rx(),actor.position.ry());
                let live=sim.entities().is_live_on_map(id);
                let owner=if live{map.canonical_owner((x as i16,y as i16)).map(|(_,o)|o)}else{None};
                writeln!(self.anchors,"{tick},{id},{x},{y},{live},{},{}",sim.entities().in_limbo(id),optional(owner))?;
            }
            let mut trigger_hash=DefaultHasher::new();
            sim.trigger_runtime().hash_state(&mut trigger_hash);
            writeln!(self.summaries,"{tick},{before:016x},{},{owned},{halos},{changed},{halo_writes},{},{},{:016x},{:016x},{},{},{},{},{},{},{:016x},{},{}",
                frame.cells.len(),map.globals_revision(),publi.is_some_and(|p|p.globals_changed),
                digest(&frame.globals),digest(map.globals()),frame.globals.tubes.len(),frame.globals.bridge_endpoints.len(),
                frame.globals.waypoints.len(),frame.globals.tile_animations.len(),sim.houses().order().len(),
                sim.federation_identity_inventory().map_err(std::io::Error::other)?.len(),trigger_hash.finish(),frame.globals.dictionary.len(),frame.globals.fringe.len())?;
            Ok(())
        })().map_err(|e|e.to_string())
    }

    fn finish(mut self)->std::io::Result<()>{
        for out in [&mut self.source,&mut self.owned,&mut self.halos,&mut self.summaries,
            &mut self.changes,&mut self.queries,&mut self.tubes,&mut self.bridges,&mut self.waypoints,&mut self.occupants,&mut self.anchors,&mut self.dictionary,&mut self.animations,&mut self.fringe]{
            out.flush()?;
        }
        Ok(())
    }
}

pub fn run(config:&LoadConfig,dir:&Path,mode_id:i32,frames:u64,tick_ms:u32,probe:MapProbeConfig)->Result<(),String>{
    if !(1..=900).contains(&frames) || probe.interval==0 || tick_ms==0 || probe.halo>32 {
        return Err("map probe requires finite correctness frames/interval and halo <= 32".into());
    }
    let mode=session::validate_stock_config(config,mode_id)?;
    std::fs::create_dir(dir).map_err(|e|format!("new map evidence directory: {e}"))?;
    // The source still executes a completely ordinary full native game. It
    // is not a second full-map copy in every region; it is the only oracle.
    let (runtime,map_hash,header)=engine::load_namespace_mode(config,mode.clone(),None)?;
    session::validate_stock_runtime(config,&runtime,&mode)?;
    let layout=WorldOwnership::from_map(&header,probe.cols,probe.rows)?;
    let (rules_hash,inputs_hash)=(runtime.resources.rules.simulation_config_hash(),runtime.resources.rules.file_inputs_hash());
    let mut engine=Engine::new(runtime)?;
    let frame=checked_capture(&engine.runtime().simulation)?;
    let (width,height,side)=(frame.width,frame.height,frame.addressing.side());
    // The source retains its sole actual Simulation for subsequent comparison.
    // The partition owns one projection per allocated cell and border replicas.
    let mut map=NativeMapPartition::bootstrap(layout,probe.halo,&frame)?;
    let mut evidence=Evidence::new(dir).map_err(|e|e.to_string())?;
    let bounds=layout.bounds();
    std::fs::write(dir.join("manifest.csv"),format!(concat!(
        "key,value\nschema,12F-native-map-v1\nbackend,NativeMapProbe\nstock_bootstraps,1\n",
        "partitioned_match,false\nclient,false\nperformance_evidence,false\n",
        "mode_id,{}\nseed,{}\ndifficulty,Hard\nmap_hash,{:016x}\nrules_hash,{:016x}\nrules_inputs_hash,{:016x}\n",
        "frames,{}\ninterval,{}\ntick_ms,{}\ncols,{}\nrows,{}\nhalo,{}\nwidth,{}\nheight,{}\nstride,{}\n",
        "x0,{}\ny0,{}\nx1,{}\ny1,{}\ndigest,fnv1a64-debug-v1\n"),
        mode_id,config.seed,map_hash,rules_hash,inputs_hash,frames,probe.interval,tick_ms,
        probe.cols,probe.rows,probe.halo,width,height,side,bounds.x0,bounds.y0,bounds.x1,bounds.y1)).map_err(|e|e.to_string())?;
    evidence.checkpoint(&engine.runtime().simulation,&map,&frame,None)?;
    drop(frame);
    for tick in 1..=frames{
        if !engine.step(tick_ms)?{return Err(format!("stock map oracle stopped at frame {tick}"));}
        if tick%probe.interval!=0 && tick!=frames{continue;}
        let frame=checked_capture(&engine.runtime().simulation)?;
        if frame.tick!=tick{return Err("source native tick does not match sample frontier".into());}
        let batch=map.prepare_observation(&frame)?;
        let publication=map.publish(batch)?;
        evidence.checkpoint(&engine.runtime().simulation,&map,&frame,Some(&publication))?;
    }
    evidence.finish().map_err(|e|e.to_string())?;
    std::fs::write(dir.join("COMPLETE"),"stock map projection and checked halo publication only\n").map_err(|e|e.to_string())?;
    Ok(())
}
