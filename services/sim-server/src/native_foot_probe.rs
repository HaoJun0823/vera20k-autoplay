// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Real Original Hard native commands/turns, strict per-frame observation,
//! native Foot custody roundtrip on every observed regional route change.
//! Separate correctness-only mode. Does not run partitioned gameplay.
use std::{collections::{BTreeMap,BTreeSet},fmt::{self,Write as _},fs::File,
    io::{BufWriter,Write},path::{Path,PathBuf}};
use vera20k_core::{map::entities::EntityCategory,sim::{command::Command,components::NavTargetRef,
    world::{Simulation,native_foot::NativeFootFrame,native_map::NativeMapFrame}}};
use crate::{LoadConfig,engine::{self,Engine},host::Driver,session,
    native_foot_partition::{NativeFootPartition,Residence,FootPublication},
    world_ownership::WorldOwnership};

#[derive(Debug,Clone)]
pub struct FootProbeConfig{
    pub cols:u16,pub rows:u16,pub halo:u16,
    pub orders:Option<PathBuf>,
    pub auto_orders:usize,
    pub min_crossings:usize,
    pub min_command_crossings:usize,
}

struct Fnv(u64);
impl fmt::Write for Fnv {
    fn write_str(&mut self,s:&str)->fmt::Result{
        for b in s.bytes(){self.0^=u64::from(b);self.0=self.0.wrapping_mul(0x100000001b3);}
        Ok(())
    }
}
fn digest(v:&impl fmt::Debug)->u64{
    let mut h=Fnv(0xcbf29ce484222325);
    write!(&mut h,"{v:?}").expect("infallible diagnostic digest");
    h.0
}
fn opt<T:ToString>(v:Option<T>)->String{v.map(|v|v.to_string()).unwrap_or_default()}
fn quote(s:&str)->String{format!("\"{}\"",s.replace('"',"\"\""))}
fn place(v:Option<Residence>)->String{
    match v{
        Some(Residence::Region(id))=>id.to_string(),
        Some(Residence::Outside)=>"outside".into(),
        Some(Residence::Suspended)=>"suspended".into(),
        None=>String::new(),
    }
}
fn capture(sim:&Simulation)->Result<(NativeMapFrame,NativeFootFrame),String>{
    let hash=sim.state_hash();
    let dummy=sim.resolved_terrain().ok_or("missing terrain")?.shared_cell_dummy().snapshot();
    let frame=sim.federation_capture_native_map()?;
    let feet=sim.federation_capture_native_foot()?;
    if hash!=sim.state_hash() || dummy!=sim.resolved_terrain().ok_or("missing terrain")?.shared_cell_dummy().snapshot(){
        return Err("Foot capture mutated native source".into());
    }
    Ok((frame,feet))
}

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
struct Order {frame:u64,id:u64,x:u16,y:u16}
fn parse_orders(text:&str,frames:u64)->Result<Vec<Order>,String>{
    let mut lines=text.lines();
    if lines.next().map(str::trim)!=Some("frame,id,x,y"){return Err("Foot order CSV header must be frame,id,x,y".into());}
    let mut result=Vec::new();
    let mut keys=BTreeSet::new();
    for (index,line) in lines.enumerate(){
        if line.trim().is_empty(){continue;}
        let c:Vec<_>=line.split(',').map(str::trim).collect();
        if c.len()!=4 {return Err(format!("invalid Foot order line {}",index+2));}
        let order=Order{frame:c[0].parse().map_err(|_|"invalid order frame")?,
            id:c[1].parse().map_err(|_|"invalid order stable id")?,
            x:c[2].parse().map_err(|_|"invalid order x")?,y:c[3].parse().map_err(|_|"invalid order y")?};
        if order.frame==0 || order.frame>frames || order.id==0 || !keys.insert((order.frame,order.id)){
            return Err("duplicate, zero or out-of-range Foot order".into());
        }
        result.push(order);
        if result.len()>100_000{return Err("Foot order plan exceeds diagnostic limit".into());}
    }
    result.sort_unstable_by_key(|o|(o.frame,o.id));
    Ok(result)
}

// Scenario generator only, not path admission. Ask native Move for the
// nearest real playable cell in a different owner, prefer the same reduced
// zone when available. Real locomotor/command admission may refuse or fail to
// arrive: those outcomes remain in evidence. Explicit CSV can test any legal
// destination, any local Foot and any frame, including congested traffic.
fn automatic_orders(sim:&Simulation,frame:&NativeMapFrame,part:&NativeFootPartition,count:usize)->Vec<Order>{
    let Some(house)=sim.session().current_house() else{return Vec::new();};
    part.rows().filter_map(|v|{
        let s=&v.row.state;
        let Residence::Region(owner)=v.row.residence else{return None;};
        if s.house!=house || !s.live || s.limbo || s.pending_delete || s.active_locomotor.is_none(){return None;}
        let anchor=s.physical_anchor()?;
        let own=part.map().owned_at(anchor)?.1;
        let candidate=frame.cells.iter().filter(|c|!c.terrain.outside_playfield
            && part.map().owned_at(c.coord()).is_some_and(|(o,_)|o!=owner))
            .min_by_key(|c|{
                let mismatch=own.value.reduced_zones.is_some() && own.value.reduced_zones!=c.reduced_zones;
                let dx=anchor.0.abs_diff(c.terrain.rx);let dy=anchor.1.abs_diff(c.terrain.ry);
                (mismatch,dx.max(dy),u32::from(dx)+u32::from(dy),c.storage_index)
            })?;
        Some(Order{frame:1,id:s.id,x:candidate.terrain.rx,y:candidate.terrain.ry})
    }).take(count).collect()
}

fn csv(dir:&Path,name:&str,header:&str)->std::io::Result<BufWriter<File>>{
    let mut out=BufWriter::new(File::create(dir.join(name))?);
    writeln!(out,"{header}")?;
    Ok(out)
}
struct Evidence{
    feet:BufWriter<File>,actors:BufWriter<File>,members:BufWriter<File>,air:BufWriter<File>,routes:BufWriter<File>,
    orders:BufWriter<File>,map_deltas:BufWriter<File>,staged:BufWriter<File>,frontiers:BufWriter<File>,
}
impl Evidence{
    fn new(dir:&Path)->std::io::Result<Self>{
        Ok(Self{
            feet:csv(dir,"feet.csv","frame,id,numeric_id,house,type_ref,type_name,category,locomotor,rx,ry,world_x,world_y,world_z,level,exact_z,sub_x_bits,sub_y_bits,live,limbo,on_bridge,layer,logic,display_entries,occupation_enabled,pending_delete,tube_id,tube_cursor,nav_kind,nav_x,nav_y,nav_id,residence,revision,route_epoch,digest,memberships,air_slots")?,
            actors:csv(dir,"actors.csv","frame,id,category")?,
            members:csv(dir,"memberships.csv","frame,id,x,y,cell_owner,ordinal,layer,sub_cell,building")?,
            air:csv(dir,"air-slots.csv","frame,id,x,y,cell_owner")?,
            routes:csv(dir,"routes.csv","frame,id,from,to,old_epoch,new_epoch,crossing,command_target_entered")?,
            orders:csv(dir,"orders.csv","frame,id,x,y,from,target_owner,accepted,source,route_epoch,foot_revision,read_route,cell_revision")?,
            map_deltas:csv(dir,"map-deltas.csv","frame,index,owner,prior_revision,revision,halo_writes")?,
            staged:csv(dir,"staged.csv","frame,id,from,to,numeric_id,source_hash_before,source_hash_after")?,
            frontiers:csv(dir,"frontiers.csv","frame,source_hash,feet,regional,suspended,outside,crossings,command_crossings,route_changes,cell_changes,halo_writes,staged")?,
        })
    }
    fn snapshot(&mut self,part:&NativeFootPartition,observation:&NativeFootFrame,source_hash:u64,publication:Option<&FootPublication>,
        commanded:&BTreeSet<u64>)->std::io::Result<()>{
        let tick=part.frontier();
        for &(id,category) in &observation.actors{writeln!(self.actors,"{tick},{id},{category:?}")?;}
        let mut regional=0;let mut suspended=0;let mut outside=0;
        for v in part.rows(){
            let s=&v.row.state;
            match v.row.residence{Residence::Region(_)=>regional+=1,Residence::Suspended=>suspended+=1,Residence::Outside=>outside+=1}
            let (kind,nx,ny,nid):( &str,Option<u16>,Option<u16>,Option<u64>)=match s.nav{
                Some(NavTargetRef::Cell{rx,ry})=>("cell",Some(rx),Some(ry),None),
                Some(NavTargetRef::Object{id})=>("object",None,None,Some(id)),
                None=>("none",None,None,None),
            };
            let fields=vec![
                tick.to_string(),s.id.to_string(),s.numeric_id.to_string(),s.house.index().to_string(),s.type_ref.index().to_string(),
                quote(&part.map().globals().dictionary[s.type_ref.index() as usize]),
                format!("{:?}",s.category),s.active_locomotor.map(|l|format!("{l:?}")).unwrap_or_default(),
                s.cell.0.to_string(),s.cell.1.to_string(),s.world.0.to_string(),s.world.1.to_string(),s.world.2.to_string(),
                s.stored_level.to_string(),opt(s.exact_z),s.subcell_bits.0.to_string(),s.subcell_bits.1.to_string(),
                s.live.to_string(),s.limbo.to_string(),s.on_bridge.to_string(),format!("{:?}",s.layer),s.logic.to_string(),
                s.display_entries.to_string(),s.occupation_enabled.to_string(),s.pending_delete.to_string(),
                opt(s.tube.map(|t|t.0)),opt(s.tube.map(|t|t.1)),kind.into(),opt(nx),opt(ny),opt(nid),
                place(Some(v.row.residence)),v.revision.to_string(),v.route_epoch.to_string(),format!("{:016x}",digest(&v.row)),
                v.row.memberships.len().to_string(),v.row.air_slots.len().to_string()];
            writeln!(self.feet,"{}",fields.join(","))?;
            for m in &v.row.memberships{
                writeln!(self.members,"{tick},{},{},{},{},{},{:?},{},{}",s.id,m.coord.0,m.coord.1,opt(m.cell_owner),
                    m.ordinal,m.layer,opt(m.sub_cell),m.building)?;
            }
            for &(coord,owner) in &v.row.air_slots{
                writeln!(self.air,"{tick},{},{},{},{}",s.id,coord.0,coord.1,opt(owner))?;
            }
        }
        if let Some(p)=publication{
            for cell in &p.cell_publications{
                writeln!(self.map_deltas,"{tick},{},{},{},{},{}",cell.index,cell.owner,cell.previous_revision,cell.revision,cell.halo_writes)?;
            }
            for d in &p.changes{
                writeln!(self.routes,"{tick},{},{},{},{},{},{},{}",d.id,place(d.from),place(d.to),opt(d.old_epoch),opt(d.new_epoch),
                    d.is_crossing(),commanded.contains(&d.id))?;
            }
        }
        let crossings=publication.map_or(0,|p|p.crossings.len());
        writeln!(self.frontiers,"{tick},{source_hash:016x},{},{regional},{suspended},{outside},{crossings},{},{},{},{},{crossings}",
            regional+suspended+outside,commanded.len(),publication.map_or(0,|p|p.changes.len()),
            publication.map_or(0,|p|p.cell_changes),publication.map_or(0,|p|p.halo_writes))?;
        Ok(())
    }
    fn finish(mut self)->std::io::Result<()>{
        for out in [&mut self.feet,&mut self.actors,&mut self.members,&mut self.air,&mut self.routes,&mut self.orders,&mut self.map_deltas,&mut self.staged,&mut self.frontiers]{out.flush()?;}
        Ok(())
    }
}

pub fn run(config:&LoadConfig,dir:&Path,mode_id:i32,frames:u64,tick_ms:u32,probe:FootProbeConfig)->Result<(),String>{
    if !(1..=900).contains(&frames) || tick_ms==0 || probe.halo>32 || probe.auto_orders>128
        || (probe.orders.is_some()&&probe.auto_orders!=0){
        return Err("Foot probe requires bounded separate correctness run and one order source".into());
    }
    let mode=session::validate_stock_config(config,mode_id)?;
    let explicit=probe.orders.as_ref().map(|p|std::fs::read_to_string(p).map_err(|e|e.to_string())
        .and_then(|s|parse_orders(&s,frames))).transpose()?;
    std::fs::create_dir(dir).map_err(|e|format!("new Foot evidence directory: {e}"))?;
    let (runtime,map_hash,header)=engine::load_namespace_mode(config,mode.clone(),None)?;
    session::validate_stock_runtime(config,&runtime,&mode)?;
    let layout=WorldOwnership::from_map(&header,probe.cols,probe.rows)?;
    let (rules_hash,inputs_hash)=(runtime.resources.rules.simulation_config_hash(),runtime.resources.rules.file_inputs_hash());
    let mut engine=Engine::new(runtime)?;
    let (frame,feet)=capture(&engine.runtime().simulation)?;
    let mut part=NativeFootPartition::bootstrap(layout,probe.halo,&frame,&feet)?;
    part.verify(&frame,&feet)?;
    let explicit_source=explicit.is_some();
    let orders=explicit.unwrap_or_else(||automatic_orders(&engine.runtime().simulation,&frame,&part,probe.auto_orders));
    let source=if explicit_source{"file"}else{"auto"};
    let mut cells=csv(dir,"cells.csv","index,x,y,owner").map_err(|e|e.to_string())?;
    for c in &frame.cells{
        let owner=part.map().owned_at(c.coord()).ok_or("missing real map owner")?.0;
        writeln!(cells,"{},{},{},{owner}",c.storage_index,c.terrain.rx,c.terrain.ry).map_err(|e|e.to_string())?;
    }
    cells.flush().map_err(|e|e.to_string())?;
    let mut catalog=csv(dir,"catalog.csv","type_name,category,configured_locomotor").map_err(|e|e.to_string())?;
    for object in engine.runtime().resources.rules.object_list.iter(){
        let category=EntityCategory::from(object.category);
        if category.is_foot(){
            writeln!(catalog,"{},{category:?},{:?}",quote(&object.id),object.locomotor).map_err(|e|e.to_string())?;
        }
    }
    catalog.flush().map_err(|e|e.to_string())?;
    let local_house=engine.runtime().simulation.session().current_house().ok_or("Foot source local house absent")?;
    let bounds=layout.bounds();
    std::fs::write(dir.join("manifest.csv"),format!(concat!(
        "key,value\nschema,12G-native-foot-v1\nbackend,NativeFootProbe\nstock_bootstraps,1\n",
        "partitioned_match,false\nnative_region_turns,0\nworld_membership_published,false\nclient,false\nperformance_evidence,false\n",
        "mode_id,{}\nseed,{}\ndifficulty,Hard\nmap_hash,{:016x}\nrules_hash,{:016x}\nrules_inputs_hash,{:016x}\n",
        "frames,{}\ntick_ms,{}\ncols,{}\nrows,{}\nhalo,{}\nwidth,{}\nheight,{}\nstride,{}\nx0,{}\ny0,{}\nx1,{}\ny1,{}\n",
        "orders,{}\norder_source,{}\nlocal_house,{}\nmin_crossings,{}\nmin_command_crossings,{}\ndigest,fnv1a64-debug-v1\n"),
        mode_id,config.seed,map_hash,rules_hash,inputs_hash,frames,tick_ms,probe.cols,probe.rows,probe.halo,frame.width,frame.height,
        frame.addressing.side(),bounds.x0,bounds.y0,bounds.x1,bounds.y1,orders.len(),source,local_house.index(),probe.min_crossings,probe.min_command_crossings))
        .map_err(|e|e.to_string())?;
    let mut evidence=Evidence::new(dir).map_err(|e|e.to_string())?;
    evidence.snapshot(&part,&feet,engine.runtime().simulation.state_hash(),None,&BTreeSet::new()).map_err(|e|e.to_string())?;
    drop(frame);
    let mut order_index=0;
    let mut active_orders=BTreeMap::<u64,u16>::new();
    let mut total_crossings=0usize;
    let mut total_command_crossings=0usize;
    for tick in 1..=frames{
        while order_index<orders.len()&&orders[order_index].frame==tick{
            let order=orders[order_index];order_index+=1;
            let from=part.row(order.id).map(|v|v.row.residence);
            let target=part.map().owned_at((order.x,order.y)).map(|(owner,_)|owner);
            // Resolve the real command target using the current owning
            // region's ticket before issuing the unchanged native Move. This
            // exercises the route/read fence, not all locomotor-path queries.
            let ticket=match from {
                Some(Residence::Region(owner))=>part.turn_ticket(order.id,owner).ok(),
                _=>None,
            };
            let read=if let (Some(ticket),Some(owner))=(ticket,target){
                let (_,receipt)=part.read_for_turn(ticket,(order.x as i16,order.y as i16))?;
                if receipt.owner!=owner{return Err("command target owner read mismatch".into());}
                part.validate_turn_reads(ticket,&[receipt])?;
                Some(receipt)
            }else{None};
            let accepted=part.row(order.id).is_some_and(|v|
                Some(v.row.state.house)==engine.runtime().simulation.session().current_house())
                && engine.submit(Command::Move{entity_id:order.id,target_rx:order.x,target_ry:order.y});
            if accepted{
                active_orders.remove(&order.id);
                if let (Some(Residence::Region(a)),Some(b))=(from,target){
                    if a!=b{active_orders.insert(order.id,b);}
                }
            }
            writeln!(evidence.orders,"{tick},{},{},{},{},{},{accepted},{source},{},{},{},{}",order.id,order.x,order.y,place(from),opt(target),
                opt(ticket.map(|t|t.route_epoch)),opt(ticket.map(|t|t.foot_revision)),
                read.map(|r|format!("{:?}",r.route)).unwrap_or_default(),opt(read.map(|r|r.revision)))
                .map_err(|e|e.to_string())?;
        }
        if !engine.step(tick_ms)?{return Err(format!("stock Foot source stopped before committed frame {tick}"));}
        let (frame,feet)=capture(&engine.runtime().simulation)?;
        if frame.tick!=tick{return Err("native source tick differs from Foot frontier".into());}
        let before=engine.runtime().simulation.state_hash();
        let mut audited=Vec::new();
        let publication=part.publish(&frame,&feet,|ids|{
            if ids.is_empty(){return Ok(());}
            let report=engine.runtime_mut().simulation.federation_foot_relocation_roundtrip(ids)?;
            if report.staged!=ids.len() || report.rolled_back!=ids.len() || report.hash_before!=before
                || report.hash_after!=before || !report.rng_equal || !report.owners_equal || report.tick!=tick{
                return Err("native live Foot custody receipt mismatch".into());
            }
            audited=report.rows.into_iter().map(|r|r.id).collect();
            if audited.as_slice()!=ids{return Err("native Foot custody IDs differ".into());}
            Ok(())
        })?;
        let after=engine.runtime().simulation.state_hash();
        if before!=after{return Err("native custody mutated stock source".into());}
        part.verify(&frame,&feet)?;
        let mut commanded=BTreeSet::new();
        for d in &publication.changes{
            if d.is_crossing(){
                if let Some(Residence::Region(to))=d.to{
                    if active_orders.get(&d.id)==Some(&to){
                        active_orders.remove(&d.id);
                        commanded.insert(d.id);
                    }
                }
                let row=part.row(d.id).ok_or("crossed Foot missing destination row")?;
                writeln!(evidence.staged,"{tick},{},{},{},{},{before:016x},{after:016x}",
                    d.id,place(d.from),place(d.to),row.row.state.numeric_id).map_err(|e|e.to_string())?;
            }
            // A limbo/outside transition does not count as a directed move
            // across two committed regional anchors. Do not credit later
            // re-entry to an earlier active order.
            if d.to.is_none() || matches!(d.to,Some(Residence::Suspended|Residence::Outside)){
                active_orders.remove(&d.id);
            }
        }
        if audited!=publication.crossings{return Err("unvalidated Foot crossing".into());}
        total_crossings+=publication.crossings.len();
        total_command_crossings+=commanded.len();
        evidence.snapshot(&part,&feet,after,Some(&publication),&commanded).map_err(|e|e.to_string())?;
    }
    evidence.finish().map_err(|e|e.to_string())?;
    std::fs::write(dir.join("coverage.csv"),format!("crossings,command_crossings\n{total_crossings},{total_command_crossings}\n"))
        .map_err(|e|e.to_string())?;
    if total_crossings<probe.min_crossings || total_command_crossings<probe.min_command_crossings {
        return Err(format!("Foot coverage gate CLOSED: crossings={total_crossings}, command_crossings={total_command_crossings}; no COMPLETE marker"));
    }
    std::fs::write(dir.join("COMPLETE"),"strict native Foot custody and map/route projection only\n").map_err(|e|e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn explicit_orders_have_unique_frame_actor_and_stable_order(){
        let orders=parse_orders("frame,id,x,y\n4,9,6,7\n1,8,3,4\n1,2,5,6\n",4).unwrap();
        assert_eq!(orders.iter().map(|o|(o.frame,o.id)).collect::<Vec<_>>(),vec![(1,2),(1,8),(4,9)]);
        for bad in ["frame,id,x,y\n0,1,2,3","frame,id,x,y\n5,1,2,3",
            "frame,id,x,y\n1,1,2,3\n1,1,3,4","frame,id,x,y\n1,0,2,3","frame,id,x,y\n1,1,-2,3"]{
            assert!(parse_orders(bad,4).is_err());
        }
    }
}
