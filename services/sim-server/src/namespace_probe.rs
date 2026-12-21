// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! 12E.2 native creation-lane correctness experiment. Loads one ordinary
//! retail control, then two fresh full-map copies with distinct creation
//! lanes and one admitted dictionary. These are deliberately NOT a partitioned
//! match and this runner must never be used as performance evidence.

use std::{collections::{BTreeMap, BTreeSet}, fmt::Write as _, path::Path};
use vera20k_core::{
    assets::asset_manager::AssetManager,
    headless_scenario::{HeadlessPlugins, HeadlessScenario},
    rules::ini_parser::IniFile,
    sim::{
        drivers::SimDrivers,
        headless_scenario::{self as loader, ScenarioModules, ScenarioPlugins},
        movement::ground_pose::position_world_coord,
        runtime::SimRuntime,
        world::{SimulationRngState, StableIdLane, native_namespace::{NativeDictionary, NativeNamespacePlan, WorldCoordinate}},
    },
    skirmish_launch::SkirmishLaunchSession,
};
use crate::{LoadConfig, engine::{self, Engine}, host::Driver, session, world_ownership::WorldOwnership};

#[derive(Clone, Copy)]
pub(crate) enum NamespaceLoad<'a> {
    Planned(&'a NativeNamespacePlan),
    Bootstrap(StableIdLane),
}
struct NamespacePlugins<'a>(NamespaceLoad<'a>);

impl ScenarioPlugins for NamespacePlugins<'_> {
    fn prepare_modules(&self, assets:&AssetManager, mod_module:Option<&[u8]>,
        mod_rules:&IniFile, map:&IniFile, player_budget:u32, mod_ai_seats:usize,
        automation_allowed:bool)->Result<Box<dyn ScenarioModules>,String>
    {
        HeadlessPlugins.prepare_modules(assets,mod_module,mod_rules,map,player_budget,mod_ai_seats,automation_allowed)
    }
    fn drivers(&self)->SimDrivers { HeadlessPlugins.drivers() }
    fn federation_namespace(&self)->Option<&NativeNamespacePlan> {
        match self.0 { NamespaceLoad::Planned(p)=>Some(p), NamespaceLoad::Bootstrap(_)=>None }
    }
    fn federation_bootstrap_lane(&self)->Option<StableIdLane> {
        match self.0 { NamespaceLoad::Bootstrap(lane)=>Some(lane), NamespaceLoad::Planned(_)=>None }
    }
}

pub(crate) fn load_session(retail:&Path,map:&str,seed:u32,launch:SkirmishLaunchSession,
    load:NamespaceLoad<'_>)->Result<HeadlessScenario,String>
{
    loader::load_session(&NamespacePlugins(load),retail,map,seed,launch)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Actor {
    native_numeric_id: i32,
    house: String,
    kind: String,
    category: String,
    rx: u16,
    ry: u16,
    level: u8,
    sub_x: i32,
    sub_y: i32,
    z: Option<i32>,
    world_x: i32,
    world_y: i32,
    world_z: i32,
    health: i32,
    limbo: bool,
    live_on_map: bool,
    anchor_owner: Option<u16>,
}

#[derive(Debug)]
struct Sample {
    tick: u64,
    next: u64,
    objects: BTreeMap<u64, &'static str>, // stable IDs, not ordinals
    normalized: BTreeMap<u64, &'static str>,
    actors: BTreeMap<u64, Actor>, // creation ordinals
    houses: Vec<(u32,String)>,
    dictionary: Vec<String>,
    numeric_cursor: u32,
    rng: SimulationRngState,
}

fn capture(runtime:&SimRuntime, plan:Option<&NativeNamespacePlan>, layout:WorldOwnership)
    ->Result<Sample,String>
{
    let sim=&runtime.simulation;
    let (objects,next)=if let Some(plan)=plan {
        let a=sim.federation_namespace_audit(plan)?;
        (a.objects,a.next_ordinal)
    }else{
        (sim.federation_identity_inventory()?,sim.next_stable_object_id())
    };
    let ordinal=|id|->Result<u64,String> {
        if let Some(plan)=plan {
            let (lane,n)=StableIdLane::decode(plan.lane.count(),id).ok_or("invalid lane stable ID")?;
            if lane!=plan.lane || n>=next{return Err("unissued or foreign identity in creation probe".into());}
            Ok(n)
        }else if id!=0&&id<next{Ok(id)}else{Err("invalid ordinary stable ID".into())}
    };
    let normalized=objects.iter().map(|(&id,&kind)|Ok((ordinal(id)?,kind)))
        .collect::<Result<BTreeMap<_,_>,String>>()?;
    if normalized.len()!=objects.len(){return Err("duplicate creation ordinal".into());}
    let mut actors=BTreeMap::new();
    for (id,entity) in sim.entities().iter_sorted() {
        let (_,hot)=sim.entities().get_with_hot(id).ok_or("native actor missing hot row")?;
        let pos=&entity.position;
        let p=position_world_coord(pos);
        let live_on_map=sim.entities().is_live_on_map(id);
        // Limbo/loaded objects cannot infer execution ownership from stale
        // pose. Only a live anchor is classified; complete membership remains
        // a future native world reconciliation contract.
        let anchor_owner=if live_on_map {
            Some(layout.coord_owner(WorldCoordinate{x:p.x,y:p.y,z:p.z})
                .ok_or_else(||format!("live anchor outside native extent: {id}"))?)
        }else{None};
        let row=Actor{
            native_numeric_id:entity.native_unique_id(),house:sim.resolve(entity.owner()).to_owned(),
            kind:sim.resolve(entity.type_ref()).to_owned(),category:format!("{:?}",entity.category()),
            rx:pos.rx(),ry:pos.ry(),level:pos.z(),sub_x:pos.sub_x().to_bits(),sub_y:pos.sub_y().to_bits(),
            z:pos.exact_z_leptons(),world_x:p.x,world_y:p.y,world_z:p.z,health:hot.health().current(),limbo:sim.entities().in_limbo(id),
            live_on_map,anchor_owner,
        };
        if actors.insert(ordinal(id)?,row).is_some(){return Err("duplicate entity ordinal".into());}
    }
    let houses=sim.houses().order().iter().map(|&id|(id.index(),sim.resolve(id).to_owned())).collect();
    let numeric_cursor=sim.native_unique_ids().ok_or("missing native Scenario cursor")?.value();
    let dictionary=NativeDictionary::from_interner(sim.interner())?.names().to_vec();
    Ok(Sample{tick:sim.session().tick(),next,objects,normalized,actors,houses,dictionary,numeric_cursor,rng:sim.rng_state()})
}

fn compare(a:&Sample,b:&Sample)->Result<(),String>{
    if a.tick!=b.tick{return Err("native tick differs".into());}
    if a.next!=b.next{return Err("creation count differs from stock control".into());}
    if a.normalized!=b.normalized{return Err("native object registry/creation ordinal differs from stock control".into());}
    if a.actors!=b.actors{return Err("native entity projection differs from stock control".into());}
    if a.houses!=b.houses{return Err("native House handles/order differs from stock control".into());}
    if !b.dictionary.starts_with(&a.dictionary){return Err("stock interner prefix differs".into());}
    if a.numeric_cursor!=b.numeric_cursor{return Err("stock numeric cursor differs".into());}
    if a.rng!=b.rng{return Err("one or more complete native RNG streams differ".into());}
    Ok(())
}

fn advance(engine:&mut Engine,frames:u64,tick_ms:u32)->Result<(),String>{
    for frame in 0..frames{
        if !engine.step(tick_ms)? {return Err(format!("native match stopped at {frame}/{frames}"));}
    }
    Ok(())
}
fn field(s:&str)->String{format!("\"{}\"",s.replace('"',"\"\""))}

fn write_samples(dir:&Path,label:&str,plan:Option<&NativeNamespacePlan>,samples:&[(u64,Sample)])
    ->Result<(),String>
{
    let mut objects=String::from("frame,stable_id,ordinal,registry\n");
    let mut actors=String::from("frame,ordinal,native_numeric_id,house,type,category,rx,ry,level,sub_x,sub_y,exact_z,world_x,world_y,world_z,health,limbo,live_on_map,anchor_owner\n");
    let mut summary=String::from("frame,tick,next_ordinal,objects,actors,native_numeric_cursor\n");
    let mut houses=String::from("frame,index,name\n");
    let mut dictionary=String::from("frame,index,name\n");
    let mut rng=String::from("frame,stream,disabled,index_a,index_b,words\n");
    for (frame,sample) in samples {
        writeln!(summary,"{frame},{},{},{},{},{}",sample.tick,sample.next,sample.objects.len(),sample.actors.len(),sample.numeric_cursor).unwrap();
        for (&id,kind) in &sample.objects {
            let ordinal=if let Some(p)=plan{StableIdLane::decode(p.lane.count(),id).ok_or("invalid stable ID")?.1}else{id};
            writeln!(objects,"{frame},{id},{ordinal},{}",field(kind)).unwrap();
        }
        for (&ordinal,a) in &sample.actors {
            let z=a.z.map(|n|n.to_string()).unwrap_or_default();
            let owner=a.anchor_owner.map(|n|n.to_string()).unwrap_or_default();
            writeln!(actors,"{frame},{ordinal},{},{},{},{},{},{},{},{},{},{z},{},{},{},{},{},{},{owner}",
                a.native_numeric_id,field(&a.house),field(&a.kind),field(&a.category),
                a.rx,a.ry,a.level,a.sub_x,a.sub_y,a.world_x,a.world_y,a.world_z,a.health,a.limbo,a.live_on_map).unwrap();
        }
        for (index,name) in &sample.houses{writeln!(houses,"{frame},{index},{}",field(name)).unwrap();}
        for (index,name) in sample.dictionary.iter().enumerate(){writeln!(dictionary,"{frame},{index},{}",field(name)).unwrap();}
        for (name,state) in [("scenario",&sample.rng.scenario),("main",&sample.rng.main),("mapgen",&sample.rng.mapgen)] {
            let mut words=String::new();
            for word in state.words.iter(){write!(words,"{word:08x}").unwrap();}
            writeln!(rng,"{frame},{name},{},{},{},{}",state.disabled,state.index_a,state.index_b,words).unwrap();
        }
    }
    for (name,content) in [("objects",objects),("actors",actors),("summary",summary),("houses",houses),("dictionary",dictionary),("rng",rng)]{
        std::fs::write(dir.join(format!("{label}-{name}.csv")),content).map_err(|e|e.to_string())?;
    }
    Ok(())
}

/// Sequential independent loads keep memory bounded. This tests native
/// constructors without timing or claiming cross-owner interaction. Numeric
/// IDs are explicitly reported, NOT assumed globally unique.
pub fn run(config:&LoadConfig,dir:&Path,mode_id:i32,frames:u64,tick_ms:u32)->Result<(),String>{
    if frames>900||tick_ms==0{return Err("namespace probe is a correctness run: use --ticks 1..900".into());}
    let mode=session::validate_stock_config(config,mode_id)?;
    std::fs::create_dir(dir).map_err(|e|format!("new namespace evidence directory: {e}"))?;
    let (control,map_hash,header)=engine::load_namespace_mode(config,mode.clone(),None)?;
    session::validate_stock_runtime(config,&control,&mode)?;
    let rules_hash=control.resources.rules.simulation_config_hash();
    let inputs_hash=control.resources.rules.file_inputs_hash();
    let layout=WorldOwnership::from_map(&header,2,1)?;
    let cols=2u16;
    let mut control=Engine::new(control)?;
    let boot=capture(control.runtime(),None,layout)?;
    let mut control_samples=vec![(0,boot)];
    // Discover the full ordinary name registry for this bounded fixture, then
    // seed BOTH fresh lanes identically before any authored objects exist.
    // Pre-interning may alter lookup semantics; the stock projection/RNG
    // comparison below deliberately fails if that changes the observed run.
    advance(&mut control,frames,tick_ms)?;
    if frames!=0{control_samples.push((frames,capture(control.runtime(),None,layout)?));}
    let dictionary=NativeDictionary::from_interner(control.runtime().simulation.interner())?;
    let mut registry=String::from("index,name\n");
    for (i,name) in dictionary.names().iter().enumerate(){writeln!(registry,"{i},{}",field(name)).unwrap();}
    std::fs::write(dir.join("dictionary.csv"),registry).map_err(|e|e.to_string())?;
    write_samples(dir,"control",None,&control_samples)?;
    drop(control);
    let bounds=layout.bounds();
    std::fs::write(dir.join("manifest.csv"),format!(
        "key,value\nschema,12E2-namespace-v1\nbackend,NamespaceProbe\nmatch_partitioned,false\nclient,false\nmode_id,{mode_id}\ndifficulty,Hard\nseed,{}\nmap,{}\nmap_hash,{map_hash:016x}\nrules_hash,{rules_hash:016x}\nrules_inputs_hash,{inputs_hash:016x}\nframes,{frames}\ntick_ms,{tick_ms}\nlanes,{cols}\nblock,{}\nnames,{}\nx0,{}\ny0,{}\nx1,{}\ny1,{}\nnative_numeric_namespace_shared,false\n",
        config.seed,field(&config.map),StableIdLane::BLOCK,dictionary.names().len(),bounds.x0,bounds.y0,bounds.x1,bounds.y1
    )).map_err(|e|e.to_string())?;

    let mut used:BTreeMap<u64,BTreeSet<u64>>=BTreeMap::new();
    let mut native_ids=BTreeMap::<u64,BTreeSet<i32>>::new();
    let mut collisions=BTreeMap::<u64,usize>::new();
    for owner in 0..cols {
        let plan=NativeNamespacePlan{lane:StableIdLane::new(owner,cols).ok_or("invalid creation lane")?,dictionary:dictionary.clone()};
        let (runtime,hash,header)=engine::load_namespace_mode(config,mode.clone(),Some(&plan))?;
        session::validate_stock_runtime(config,&runtime,&mode)?;
        if hash!=map_hash||runtime.resources.rules.simulation_config_hash()!=rules_hash
            ||runtime.resources.rules.file_inputs_hash()!=inputs_hash||WorldOwnership::from_map(&header,2,1)?!=layout
        {return Err("namespace probe loaded different stock content".into());}
        let mut engine=Engine::new(runtime)?;
        let mut samples=vec![(0,capture(engine.runtime(),Some(&plan),layout)?)];
        advance(&mut engine,frames,tick_ms)?;
        if frames!=0{samples.push((frames,capture(engine.runtime(),Some(&plan),layout)?));}
        write_samples(dir,&format!("lane-{owner}"),Some(&plan),&samples)?;
        for ((frame,a),(expected_frame,b)) in samples.iter().zip(&control_samples) {
            if frame!=expected_frame{return Err("mismatched checkpoint".into());}
            compare(b,a).map_err(|e|format!("lane {owner} frame {frame}: {e}"))?;
            let seen=used.entry(*frame).or_default();
            for &id in a.objects.keys(){if !seen.insert(id){return Err(format!("cross-lane stable ID collision: {id}"));}}
            let current:BTreeSet<_>=a.actors.values().map(|a|a.native_numeric_id).collect();
            let other=native_ids.entry(*frame).or_default();
            *collisions.entry(*frame).or_default()+=current.intersection(other).count();
            other.extend(current);
        }
    }
    let mut results=String::from("frame,unique_stable_ids,duplicate_native_numeric_values\n");
    for (frame,seen) in used{writeln!(results,"{frame},{},{}",seen.len(),collisions.get(&frame).copied().unwrap_or(0)).unwrap();}
    std::fs::write(dir.join("comparison.csv"),results).map_err(|e|e.to_string())?;
    std::fs::write(dir.join("COMPLETE"),"namespace probe only; no cross-Simulation activation\n").map_err(|e|e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_creation_lane_cannot_be_saved_as_an_ordinary_player_file() {
        use vera20k_core::sim::{snapshot::GameSnapshot,world::Simulation};
        let mut sim=Simulation::with_seed(7);
        let plan=NativeNamespacePlan{lane:StableIdLane::new(0,2).unwrap(),
            dictionary:NativeDictionary::new(Vec::new()).unwrap()};
        sim.federation_install_namespace(&plan).unwrap();
        let error=GameSnapshot::save_validated_with_presentation(&sim,0,0,"probe",0,&[],&[],
            None,None,None,None).unwrap_err();
        assert!(error.to_string().contains("dedicated authority checkpoint"));
    }
}
